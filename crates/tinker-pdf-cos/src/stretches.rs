//! What each stretch of a file is: the objects in it, those that the document has and those that
//! it has no more, its cross-reference, and what is between them.
//!
//! The walk goes from the first byte to the last and gives every byte to one stretch, whatever
//! the file holds, so that the lengths of the stretches are the length of the file. An object ends
//! where a reader has it end: a stream where its length or the word after it says (7.3.8.2). What
//! is no object, no cross-reference and no comment is a stretch of its own.

use std::collections::BTreeSet;
use std::ops::Range;

use crate::doc::CosDocument;
use crate::ends::Within;
use crate::lexer::{is_whitespace, Lexer};
use crate::name::Name;
use crate::object::{ObjRef, Object};
use crate::parse::{parse_indirect_at, parse_object_at};
use crate::source::Bytes;
use crate::store::ResolveCtx;
use crate::streams::resolve_extent;
use crate::validate::header_at;
use crate::xref::XrefEntry;

/// What a stretch of a file is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StretchOf {
    /// An object that the document has, where its cross-reference has it: from its number to its
    /// `endobj`.
    Object(ObjRef),
    /// An object that the document has no more, or has elsewhere: one that a later revision
    /// replaced or freed (7.5.6).
    Former(ObjRef),
    /// An object of a number that no entry of the cross-reference is of.
    Unlisted(ObjRef),
    /// Where the objects are: a cross-reference table and its trailer, `startxref` and what it
    /// says, and `%%EOF` (7.5.4, 7.5.5); and the objects that say so, a cross-reference stream
    /// (7.5.8), and the parameters and the hint tables of a linearized file (Annex F).
    CrossReference(Option<ObjRef>),
    /// The header, other comments, and the white space between everything else (7.2.3, 7.5.2).
    Between,
    /// Bytes that are none of these.
    Unknown,
}

/// A stretch of a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stretch {
    /// The bytes it is.
    pub bytes: Range<u64>,
    /// What they are.
    pub of: StretchOf,
}

/// The stretches of the file `doc` is read from, in their order, with no byte in none and none in
/// two. The whole file is read for it.
///
/// Plumbing, for what tells a person how a file spends its bytes.
#[doc(hidden)]
#[must_use]
pub fn stretches(doc: &CosDocument) -> Vec<Stretch> {
    let buf = doc.bytes();
    let entries = doc.xref().iter().filter_map(|(num, entry)| match entry {
        XrefEntry::Offset { offset, .. } => Some((offset, num)),
        _ => None,
    });
    let mut entries: Vec<(u64, u32)> = entries.collect();
    crate::sort::ascending(&mut entries);
    let view = Bytes::Whole(buf);
    let mut walk = Walk {
        doc,
        buf,
        entries,
        within: Within::all(&view, &doc.ends),
        hints: BTreeSet::new(),
        passed: 0,
        out: Vec::new(),
    };
    let mut at = 0u64;
    while at < buf.len() as u64 {
        let (end, of) = walk.next(at);
        let end = end.clamp(at + 1, buf.len() as u64);
        walk.add(at..end, of);
        at = end;
    }
    walk.out
}

/// The numbers of the objects in the object stream `container`, in their order, each with how much
/// of what it decodes to is the object's. Empty for one that cannot be read.
///
/// Plumbing, as [`stretches`] is.
#[doc(hidden)]
#[must_use]
pub fn packed(doc: &CosDocument, container: u32) -> Vec<(u32, u64)> {
    let (mut ctx, mut sink) = (ResolveCtx::new(), doc.sink());
    let Some(stream) = doc.object_stream(container, &mut ctx, &mut sink) else {
        return Vec::new();
    };
    let mut starts: Vec<u64> = stream.entries.iter().map(|(_, at)| *at).collect();
    crate::sort::ascending(&mut starts);
    let end = stream.data.len() as u64;
    let of = |(num, at): &(u32, u64)| {
        let next = starts.get(starts.partition_point(|start| start <= at));
        (*num, next.copied().unwrap_or(end).saturating_sub(*at))
    };
    stream.entries.iter().map(of).collect()
}

/// The first byte at or after `at` that is no white space.
fn past_space(buf: &[u8], at: u64) -> u64 {
    let from = usize::try_from(at).unwrap_or(usize::MAX).min(buf.len());
    let rest = buf.get(from..).unwrap_or_default();
    let space = rest.iter().take_while(|byte| is_whitespace(**byte));
    from as u64 + space.count() as u64
}

struct Walk<'a> {
    doc: &'a CosDocument,
    buf: &'a [u8],
    /// Where the document has its objects, in the order of the offsets, each with its number.
    entries: Vec<(u64, u32)>,
    /// Where the streams end is looked for in these.
    within: Within<'a>,
    /// Where the file says that its hint tables are (Table F.1's `/H`).
    hints: BTreeSet<u64>,
    /// Where the white space and the comments begin that the walk is past.
    passed: u64,
    out: Vec<Stretch>,
}

impl Walk<'_> {
    /// Notes that `bytes` are `of`, with what is the same before them.
    fn add(&mut self, bytes: Range<u64>, of: StretchOf) {
        let first = self.rest(bytes.start).first();
        if !first.is_some_and(|first| is_whitespace(*first) || *first == b'%') {
            self.passed = bytes.end;
        }
        let is_an_object = !matches!(
            of,
            StretchOf::CrossReference(None) | StretchOf::Between | StretchOf::Unknown
        );
        match self.out.last_mut() {
            Some(last) if last.of == of && !is_an_object => last.bytes.end = bytes.end,
            _ => self.out.push(Stretch { bytes, of }),
        }
    }

    fn rest(&self, at: u64) -> &[u8] {
        let at = usize::try_from(at).unwrap_or(usize::MAX);
        self.buf.get(at..).unwrap_or_default()
    }

    /// Whether the document has its object `num` where one of that number stands at `at`. Its
    /// entry leads there, or to the white space and the comments before it, which a reader
    /// passes over (7.2.3).
    fn is_listed(&self, num: u32, at: u64) -> bool {
        let Some(XrefEntry::Offset { offset, .. }) = self.doc.xref().get(num) else {
            return false;
        };
        let leads_here = || {
            let mut lexer = Lexer::at(self.buf, offset);
            lexer.skip_space();
            lexer.offset() == at
        };
        offset == at || ((self.passed..at).contains(&offset) && leads_here())
    }

    /// Where the first object stands within `bytes` that the document has there.
    fn listed_within(&self, bytes: Range<u64>) -> Option<u64> {
        let from = self
            .entries
            .partition_point(|(offset, _)| *offset < bytes.start);
        let entries = self.entries.get(from..).unwrap_or_default().iter();
        let mut within = entries.take_while(|(offset, _)| *offset < bytes.end);
        let is_there = |(offset, num): &&(u64, u32)| {
            header_at(self.buf, *offset).is_some_and(|object| object.num == *num)
        };
        within.find(is_there).map(|(offset, _)| *offset)
    }

    /// What begins at `at`, and where it ends.
    fn next(&mut self, at: u64) -> (u64, StretchOf) {
        let rest = self.rest(at);
        let Some(first) = rest.first() else {
            return (at, StretchOf::Between);
        };
        if is_whitespace(*first) {
            return (past_space(self.buf, at), StretchOf::Between);
        }
        if *first == b'%' {
            let line = rest
                .iter()
                .take_while(|byte| !matches!(byte, b'\r' | b'\n'));
            let end = at + line.count() as u64;
            // 7.5.5: the last line of a revision.
            return match rest.starts_with(b"%%EOF") {
                true => (at + 5, StretchOf::CrossReference(None)),
                false => (end, StretchOf::Between),
            };
        }
        if first.is_ascii_digit() {
            if let Some(object) = header_at(self.buf, at) {
                let (end, is_a_table) = self.object(at);
                let of = if is_a_table {
                    StretchOf::CrossReference(Some(object))
                } else if self.is_listed(object.num, at) {
                    StretchOf::Object(object)
                } else if self.doc.xref().get(object.num).is_some() {
                    StretchOf::Former(object)
                } else {
                    StretchOf::Unlisted(object)
                };
                return (end, of);
            }
        }
        for (word, end) in [
            (&b"xref"[..], Walk::table as fn(&Self, u64) -> u64),
            (b"trailer", Walk::trailer),
            (b"startxref", Walk::number),
        ] {
            let is_whole = rest
                .get(word.len())
                .is_none_or(|byte| !crate::lexer::is_regular(*byte));
            if rest.starts_with(word) && is_whole {
                let end = end(self, at + word.len() as u64);
                return (end, StretchOf::CrossReference(None));
            }
        }
        // To the next word, or to an object that the document has within this one. Whatever else
        // is there is not looked at again.
        let word = rest.iter().take_while(|byte| !is_whitespace(**byte));
        let end = at + word.count() as u64;
        let end = self.listed_within(at + 1..end).unwrap_or(end);
        (end, StretchOf::Unknown)
    }

    /// Where the object whose number stands at `at` ends, past its `endobj` where that follows
    /// its value, and whether it says where the others are.
    fn object(&mut self, at: u64) -> (u64, bool) {
        let mut sink = self.doc.sink();
        let names = self.doc.names_table();
        let Some(parsed) = parse_indirect_at(self.buf, at, names, &mut sink) else {
            return (at, false);
        };
        let own = parsed.object.as_dict();
        let entry = |key: &[u8]| {
            own.zip(names.lookup(key))
                .and_then(|(own, key)| own.get(key))
        };
        let kind = entry(b"Type").and_then(|kind| names.bytes(kind.as_name()?));
        let is_linearized = entry(b"Linearized").is_some();
        if is_linearized {
            let tables = entry(b"H").and_then(Object::as_array).unwrap_or_default();
            // An offset and a length for each.
            let offsets = tables.iter().step_by(2).filter_map(Object::as_int);
            self.hints
                .extend(offsets.filter_map(|at| u64::try_from(at).ok()));
        }
        let is_a_table =
            is_linearized || kind.as_deref() == Some(b"XRef") || self.hints.contains(&at);
        let end = match &parsed.object {
            Object::Stream(stream) => {
                // Its length may be an object of its own.
                let length = self.doc.resolve_key(&stream.dict, Name::LENGTH).as_int();
                let length = length.and_then(|length| u64::try_from(length).ok());
                let start = stream.data_start;
                match resolve_extent(&mut self.within, start, length, None, &mut sink) {
                    Ok(extent) => extent.closed.unwrap_or(extent.data.end),
                    // Not of bytes that are all here.
                    Err(_) => start,
                }
            }
            _ => parsed.end_offset,
        };
        let word = past_space(self.buf, end);
        let end = match self.rest(word).starts_with(b"endobj") {
            true => word + b"endobj".len() as u64,
            false => end,
        };
        (end, is_a_table)
    }

    /// Where the table ends whose `xref` ends at `at`, its trailer in it.
    fn table(&self, at: u64) -> u64 {
        let mut end = at;
        loop {
            let word = past_space(self.buf, end);
            let rest = self.rest(word);
            let digits = rest.iter().take_while(|byte| byte.is_ascii_digit()).count();
            let is_kind = matches!(rest, [b'n' | b'f'])
                || matches!(rest, [b'n' | b'f', next, ..] if is_whitespace(*next));
            let long = if is_kind { 1 } else { digits };
            if long == 0 || header_at(self.buf, word).is_some() {
                break;
            }
            end = word + long as u64;
        }
        let word = past_space(self.buf, end);
        match self.rest(word).starts_with(b"trailer") {
            true => self.trailer(word + b"trailer".len() as u64),
            false => end,
        }
    }

    /// Where the dictionary ends that stands behind a `trailer` that ends at `at`.
    fn trailer(&self, at: u64) -> u64 {
        let word = past_space(self.buf, at);
        if !self.rest(word).starts_with(b"<<") {
            return at;
        }
        let mut sink = self.doc.sink();
        parse_object_at(self.buf, word, self.doc.names_table(), &mut sink).end_offset
    }

    /// Where the number ends that stands behind a `startxref` that ends at `at`.
    fn number(&self, at: u64) -> u64 {
        let word = past_space(self.buf, at);
        let digits = self
            .rest(word)
            .iter()
            .take_while(|byte| byte.is_ascii_digit());
        match digits.count() {
            0 => at,
            long => word + long as u64,
        }
    }
}
