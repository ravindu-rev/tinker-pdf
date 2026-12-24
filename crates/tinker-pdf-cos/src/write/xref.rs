//! Cross-reference information as a write states it: the classic table (7.5.4)
//! and the stream that places what is in a container (7.5.8).

use std::collections::BTreeMap;

use super::container::Place;
use super::ready::{write_ready, Ready, ReadyStream};
use super::syntax::{is_text, Speller};
use super::Clear;
use crate::name::Name;
use crate::object::{Dict, Object};

/// The furthest into a file that a classic table places an object: it has ten
/// digits for it (7.5.4).
pub(super) const FURTHEST_IN_A_TABLE: u64 = 9_999_999_999;

/// One row of a cross-reference stream, before it is packed into `/W` fields.
///
/// Named rather than written as a tuple because the three forms are 7.5.8.2's
/// three types and the middle field means something different in each: a byte
/// offset in type 1 and a container's object number in type 2.
enum Row {
    /// Type 0: free. Object zero always is; nothing else here ever is.
    Free,
    /// Type 1: at this byte offset in the file, of this generation.
    AtOffset(u64, u16),
    /// Type 2: the k-th object of the container that has this number.
    InStream(u32, u16),
}

/// The rows of a cross-reference stream, each under the number of its object.
///
/// One per object that exists, and then `/Index` subsections over the runs —
/// the same device [`write_classic_rows`] uses, spelled the way 7.5.8.2 Table
/// 17 spells it. A row for every number up to the highest would cost what the
/// numbering allows instead of what the document holds:
/// `pdfjs/test/pdfs/bug1980958.pdf` holds four objects and numbers the last of
/// them `i32::MAX`.
///
/// A reader that ignores `/Index` reads the default `[0 Size]` and gets the
/// wrong rows, so this is not a free choice — but `/Index` is not optional
/// to support either.
pub(super) struct Rows(BTreeMap<u32, Row>);

impl Rows {
    /// Those of `written`, which lie loose in the file. Object zero heads the
    /// free list, and 7.5.8.2 keeps that requirement from the classic table.
    pub(super) fn of(written: impl Iterator<Item = ClassicRow>) -> Rows {
        let mut rows = BTreeMap::from([(0, Row::Free)]);
        for row in written {
            rows.insert(row.num, Row::AtOffset(row.offset, row.gen));
        }
        Rows(rows)
    }

    /// These, and those of `packed` in the containers that have the numbers
    /// `containers`. An object is only in one if it has no place of its own; one
    /// written twice would be a defect upstream of here, and the place is the
    /// entry a reader can act on.
    pub(super) fn and_packed(mut self, packed: &BTreeMap<u32, Place>, containers: &[u32]) -> Rows {
        for (num, place) in packed {
            if let Some(container) = containers.get(place.container) {
                let row = Row::InStream(*container, place.index);
                self.0.entry(*num).or_insert(row);
            }
        }
        self
    }

    /// The runs of numbers that follow one another, each its first and how many
    /// it has, as `/Index` states them.
    fn runs(&self) -> Vec<(u32, u32)> {
        let mut runs: Vec<(u32, u32)> = Vec::new();
        for num in self.0.keys() {
            match runs.last_mut() {
                Some((first, count)) if num - *first == *count => *count += 1,
                _ => runs.push((*num, 1)),
            }
        }
        runs
    }
}

/// What `rows` say, a row after another as `/W` (7.5.8.2 Table 17) splits
/// them, and that `/W`.
///
/// A row's second field is four bytes, which place an object anywhere in the
/// first 4 GiB, and wider where a file runs past them.
fn fields<'a>(rows: impl Iterator<Item = &'a Row> + Clone) -> (Vec<u8>, [i64; 3]) {
    let told: Vec<(u8, u64, u16)> = rows
        .map(|row| match *row {
            Row::Free => (0, 0, u16::MAX),
            Row::AtOffset(offset, gen) => (1, offset, gen),
            Row::InStream(container, index) => (2, u64::from(container), index),
        })
        .collect();
    let furthest = told.iter().map(|(_, second, _)| *second).max();
    let unused = furthest.unwrap_or(0).leading_zeros() as usize / 8;
    let unused = unused.min(4);
    let mut data = Vec::with_capacity(told.len() * (11 - unused));
    for (kind, second, third) in told {
        data.push(kind);
        data.extend_from_slice(second.to_be_bytes().get(unused..).unwrap_or_default());
        data.extend_from_slice(&third.to_be_bytes());
    }
    (data, [1, 8 - unused as i64, 2])
}

/// What a stream's dictionary says of its own data (7.3.8.2 Table 5), which a
/// trailer read out of a cross-reference stream has of that stream.
const OF_ITS_DATA: [&[u8]; 8] = [
    b"Length",
    b"Filter",
    b"DecodeParms",
    b"DP",
    b"F",
    b"FFilter",
    b"FDecodeParms",
    b"DL",
];

/// Writes a cross-reference stream (7.5.8), object `num`, which begins at `at`
/// in the file and has `rows` and its own.
///
/// Needed rather than preferred once objects live in containers: a classic
/// table has only "free" and "at this offset", and no way to say "object N is
/// the k-th in stream M". And so it is for a file longer than such a table has
/// digits for ([`FURTHEST_IN_A_TABLE`]).
///
/// `num` is a number that nothing else in the file has: a reader reaches this
/// stream through `startxref` and `/Encrypt` through the trailer, so that two
/// objects of one number would go unnoticed until one was looked for by it.
pub(super) fn write_xref_stream(
    out: &mut Vec<u8>,
    (num, at): (u32, u64),
    mut rows: Rows,
    trailer: &Dict,
    speller: Speller<'_>,
) {
    let names = speller.names;
    rows.0.insert(num, Row::AtOffset(at, 0));
    let (data, widths) = fields(rows.0.values());
    // 7.5.5 Table 15: one more than the highest number in the file, whichever
    // object has it, in a container or not.
    let highest = rows.0.keys().next_back().copied().unwrap_or(num);

    let mut dict = Dict::new();

    // 7.5.8.2: a file with a cross-reference stream has no `trailer` keyword,
    // so /Root and the rest live in the stream's own dictionary.
    //
    // The caller's trailer goes in *first*. It is the trailer of the document
    // this one was built from, and it carries that document's /Size — which
    // is smaller than this one's, because the container and this stream are
    // both new objects. Merging it afterwards silently overwrote the correct
    // /Size with the stale one, and a reader that trusts /Size then drops
    // every entry past it: the container became unreachable, every packed
    // object read as null, and the file opened with no pages at all.
    //
    // But for how that document stored its own: a stream that is written here
    // under its filter, and is not coded by it, is one no reader decodes.
    let stored = OF_ITS_DATA.map(|key| names.intern(key));
    for (key, value) in trailer.iter().filter(|(key, _)| !stored.contains(key)) {
        dict.insert(*key, value.clone());
    }

    // The four the writer owns, and which no inherited value may override.
    dict.insert(Name::TYPE, Object::Name(names.intern(b"XRef")));
    dict.insert(Name::SIZE, Object::Int(i64::from(highest) + 1));
    dict.insert(Name::W, Object::Array(widths.map(Object::Int).to_vec()));
    // 7.5.8.2 Table 17: which object numbers the rows above describe. Its
    // default is `[0 Size]`.
    let runs = rows.runs().into_iter();
    let index = runs.flat_map(|(first, count)| [first, count].map(|n| Object::Int(n.into())));
    dict.insert(Name::INDEX, Object::Array(index.collect()));

    // Not compressed: a cross-reference stream is what a reader finds *first*,
    // by offset, before it knows anything about filters, and its entries are
    // already packed into fixed-width fields. In digits all the same where the
    // file is to be text, since nothing of it is.
    let is_armoured = speller.spelling.ascii && !is_text(&data);
    let made = ReadyStream::own(dict, data, Clear::Everything);
    let made = match is_armoured {
        true => made.in_digits(names),
        false => made,
    };
    // 7.6.2: a cross-reference stream is never encrypted — a reader finds it
    // before it knows there is an /Encrypt dictionary to look for.
    write_ready(out, num, Ready::Stream(made), speller, None, None);
}

/// Writes a classic cross-reference table (7.5.4).
///
/// Entries are grouped into contiguous subsections, which is what makes an
/// incremental update's table small: only the objects that changed appear.
pub(super) fn write_classic_xref(out: &mut Vec<u8>, offsets: &[(u32, u64)]) {
    let rows: Vec<ClassicRow> = offsets.iter().copied().map(ClassicRow::first).collect();
    write_classic_rows(out, &rows);
}

/// One in-use row of a table: an object, where its `N G obj` header is, and the
/// generation that header states.
#[derive(Clone, Copy)]
pub(super) struct ClassicRow {
    pub(super) num: u32,
    pub(super) offset: u64,
    pub(super) gen: u16,
}

impl ClassicRow {
    /// That of object `num` at `offset` in a file that has none of a later
    /// generation than the first.
    pub(super) fn first((num, offset): (u32, u64)) -> ClassicRow {
        ClassicRow {
            num,
            offset,
            gen: 0,
        }
    }
}

/// The head of the free list, object zero, in a section of its own.
pub(super) const CLASSIC_FREE_HEAD: &[u8] = b"0 1\n0000000000 65535 f \n";

/// Begins a section of a classic table: `count` rows, from the one of object
/// `first`.
pub(super) fn classic_section(out: &mut Vec<u8>, first: u32, count: u32) {
    // Object zero heads the free list, so a run starting at 1 must include it
    // or readers reject the table.
    if first == 1 {
        out.extend_from_slice(format!("0 {}\n", count.saturating_add(1)).as_bytes());
        out.extend_from_slice(b"0000000000 65535 f \n");
    } else {
        out.extend_from_slice(format!("{first} {count}\n").as_bytes());
    }
}

/// A row of a classic table: 7.5.4 has exactly twenty bytes of it, including
/// the trailing two-character end-of-line.
pub(super) fn classic_row(out: &mut Vec<u8>, offset: u64, gen: u16) {
    out.extend_from_slice(format!("{offset:010} {gen:05} n \n").as_bytes());
}

/// [`write_classic_xref`] over rows in ascending number order, each stating
/// the generation its object's header gives, whether the update writes that
/// ([`Speller::at`]) or leaves it where it lies ([`Standing`]).
pub(super) fn write_classic_rows(out: &mut Vec<u8>, offsets: &[ClassicRow]) {
    out.extend_from_slice(b"xref\n");

    if offsets.is_empty() {
        // A table with only the free head; the specification requires object
        // zero to exist and be free.
        out.extend_from_slice(CLASSIC_FREE_HEAD);
        return;
    }

    // 7.5.4: object zero is the head of the free list, and it is not optional.
    // The run-merging below writes it as part of a subsection that starts at
    // one; a document whose lowest object number is two or more — which is
    // every rewrite of a file that had a free slot low down — used to get no
    // free head at all. Seventy-two corpus files produced such a table, and
    // this engine's own reader never looked: the strict validator is what
    // found it.
    if offsets.first().is_some_and(|row| row.num > 1) {
        out.extend_from_slice(CLASSIC_FREE_HEAD);
    }

    let mut index = 0usize;
    while index < offsets.len() {
        let start = match offsets.get(index) {
            Some(row) => row.num,
            None => break,
        };

        // Find how far the run of consecutive numbers extends.
        let mut end = index;
        while let (Some(a), Some(b)) = (offsets.get(end), offsets.get(end + 1)) {
            if b.num.saturating_sub(a.num) == 1 {
                end += 1;
            } else {
                break;
            }
        }

        let rows = offsets.get(index..=end).unwrap_or_default();
        classic_section(out, start, u32::try_from(rows.len()).unwrap_or(u32::MAX));
        for row in rows {
            classic_row(out, row.offset, row.gen);
        }

        index = end + 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::ObjRef;
    use crate::write::{rewrite, ObjectSet, WriteOptions};

    /// A document whose trailer is a coded cross-reference stream's dictionary,
    /// as most files written since PDF 1.5 have it, is packed into a file whose
    /// own such stream is read as it is stored: without the other's filter, its
    /// parameters or its length.
    #[test]
    fn a_trailer_says_nothing_of_how_the_stream_it_is_written_in_is_stored() {
        let names = crate::name::NameTable::new();
        let named = |name: &[u8]| Object::Name(names.intern(name));
        let dict = |entries: Vec<(&[u8], Object)>| {
            let mut dict = Dict::new();
            for (key, value) in entries {
                dict.insert(names.intern(key), value);
            }
            dict
        };
        let (root, pages) = (ObjRef::new(1, 0), ObjRef::new(2, 0));
        let mut objects = ObjectSet::new();
        let catalog = dict(vec![
            (b"Type", named(b"Catalog")),
            (b"Pages", Object::Ref(pages)),
        ]);
        objects.insert(root.num, Object::Dict(catalog));
        let tree = dict(vec![
            (b"Type", named(b"Pages")),
            (b"Kids", Object::Array(Vec::new())),
            (b"Count", Object::Int(0)),
        ]);
        objects.insert(pages.num, Object::Dict(tree));
        let predicted = dict(vec![
            (b"Predictor", Object::Int(12)),
            (b"Columns", Object::Int(5)),
        ]);
        let trailer = dict(vec![
            (b"Type", named(b"XRef")),
            (b"W", Object::Array([1, 3, 1].map(Object::Int).to_vec())),
            (b"Size", Object::Int(9)),
            (b"Length", Object::Int(31)),
            (b"Filter", named(b"FlateDecode")),
            (b"DecodeParms", Object::Dict(predicted)),
            (b"Root", Object::Ref(root)),
        ]);

        for armour in [false, true] {
            let options = WriteOptions {
                object_streams: true,
                armour,
                ..WriteOptions::default()
            };
            let bytes = rewrite(&objects, &trailer, &options, &names);
            let doc = crate::written_support::authored("packed anew", &bytes);
            assert_eq!(
                doc.catalog().and_then(|dict| dict.get_ref(Name::PAGES)),
                Some(pages)
            );
            let filter = doc.trailer().get(Name::FILTER).and_then(Object::as_name);
            let filter = filter.and_then(|name| doc.name_bytes(name));
            assert_eq!(filter.as_deref(), armour.then_some(&b"ASCIIHexDecode"[..]));
            assert!(!doc.trailer().contains_key(Name::DECODE_PARMS));
        }
    }

    #[test]
    fn the_cross_reference_table_always_has_its_free_head() {
        let mut out = Vec::new();
        write_classic_xref(&mut out, &[(1, 100), (2, 200)]);
        let text = String::from_utf8_lossy(&out);

        assert!(text.starts_with("xref\n0 3\n"), "got {text}");
        assert!(text.contains("0000000000 65535 f \n"), "the free head");
        assert!(text.contains("0000000100 00000 n \n"), "object one");

        // Every entry is exactly twenty bytes.
        for line in text.lines().skip(2) {
            if line.ends_with(" n ") || line.ends_with(" f ") {
                assert_eq!(line.len() + 1, 20, "entry {line:?} is not 20 bytes");
            }
        }
    }

    /// Four bytes place an object in the first 4 GiB of a file, and the last
    /// of them; one past them has every row's field widened.
    #[test]
    fn an_offset_is_stated_in_as_many_bytes_as_it_takes() {
        let near = [
            Row::Free,
            Row::AtOffset(u64::from(u32::MAX), 0),
            Row::InStream(0x0102_0304, 0x0506),
        ];
        let (data, widths) = fields(near.iter());
        assert_eq!(widths, [1, 4, 2]);
        assert_eq!(
            data,
            [
                [0, 0, 0, 0, 0, 255, 255],
                [1, 255, 255, 255, 255, 0, 0],
                [2, 1, 2, 3, 4, 5, 6],
            ]
            .concat()
        );

        let far = [Row::Free, Row::AtOffset(1 << 32, 0), Row::InStream(9, 1)];
        let (data, widths) = fields(far.iter());
        assert_eq!(widths, [1, 5, 2]);
        assert_eq!(
            data,
            [
                [0, 0, 0, 0, 0, 0, 255, 255],
                [1, 1, 0, 0, 0, 0, 0, 0],
                [2, 0, 0, 0, 0, 9, 0, 1],
            ]
            .concat()
        );
        let furthest = fields([Row::AtOffset(u64::MAX, 0)].iter());
        assert_eq!(furthest.1, [1, 8, 2]);
    }

    #[test]
    fn non_consecutive_objects_become_separate_subsections() {
        let mut out = Vec::new();
        write_classic_xref(&mut out, &[(1, 10), (2, 20), (7, 70)]);
        let text = String::from_utf8_lossy(&out);
        assert!(text.contains("0 3\n"), "the first run, with the free head");
        assert!(text.contains("7 1\n"), "and a second subsection: {text}");
    }
}
