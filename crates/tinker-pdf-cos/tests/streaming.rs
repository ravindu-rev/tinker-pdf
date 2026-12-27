//! Opening a document over a [`ByteSource`] (`docs/design/streaming-open.md`).
//!
//! The property under test is the one ruling 4 makes non-negotiable: **arrival
//! is not an input.** The same bytes produce the same objects, the same
//! warnings and the same ladder level whether they arrived as one buffer, as
//! aligned chunks, or one byte at a time from the most hostile conforming
//! source that can be written.

mod written_support;

use std::ops::Range;
use std::sync::{Arc, Mutex};

use tinker_pdf_cos::limits::{OBJECT_WINDOW, XREF_SECTION_WINDOW};
use tinker_pdf_cos::{
    pages, AuthLevel, ByteSource, CosDocument, CountingSource, DocumentBuilder, DocumentEditor,
    Encryption, LadderLevel, Name, ObjRef, Object, OpenError, ShreddedSource, SliceSource,
    SourceMiss, WarningKind, WriteMode, WriteOptions, XrefEntry, CHUNK_SIZE,
};

/// A minimal, honest document: a catalog, an empty page tree, a classic table.
fn a_document() -> Vec<u8> {
    let body = b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n\
xref\n0 3\n\
0000000000 65535 f \n\
0000000009 00000 n \n\
0000000058 00000 n \n\
trailer\n<< /Size 3 /Root 1 0 R >>\nstartxref\n110\n%%EOF\n";
    body.to_vec()
}

/// A source that answers only the ranges a host has fed it.
///
/// The wasm host loop in miniature: a read outside what has been fed is a miss
/// naming what it wanted, the test feeds that, and asks again.
struct Fed {
    bytes: Vec<u8>,
    available: Mutex<Vec<Range<u64>>>,
    /// What it had to refuse. A real host records the same thing for the same
    /// reason: it is the list it has to go and fetch.
    missed: Mutex<Vec<Range<u64>>>,
}

impl Fed {
    fn new(bytes: Vec<u8>) -> Fed {
        Fed {
            bytes,
            available: Mutex::new(Vec::new()),
            missed: Mutex::new(Vec::new()),
        }
    }

    /// The ranges refused since this was last asked, and forgets them.
    fn take_missed(&self) -> Vec<Range<u64>> {
        std::mem::take(&mut self.missed.lock().expect("no panic here"))
    }

    fn feed(&self, range: Range<u64>) {
        self.available.lock().expect("no panic here").push(range);
    }

    fn has(&self, at: u64) -> bool {
        self.available
            .lock()
            .expect("no panic here")
            .iter()
            .any(|r| r.contains(&at))
    }
}

impl ByteSource for Fed {
    fn len(&self) -> u64 {
        self.bytes.len() as u64
    }

    fn read(&self, range: Range<u64>) -> Result<Arc<[u8]>, SourceMiss> {
        let end = range.end.min(self.len());
        if range.start >= end {
            return Ok(Arc::from(&[][..]));
        }
        if !self.has(range.start) {
            self.missed
                .lock()
                .expect("no panic here")
                .push(range.clone());
            return Err(SourceMiss::at(range));
        }
        let mut at = range.start;
        while at < end && self.has(at) {
            at += 1;
        }
        let from = range.start as usize;
        let to = at as usize;
        Ok(Arc::from(&self.bytes[from..to]))
    }
}

/// What a document says about itself, as plain values two opens can be
/// compared on.
///
/// `WholeFileFetched` is left out of the warning count on purpose, and it is
/// the only thing left out. It is the one warning a streamed document has that
/// a buffered one cannot: it is about transport rather than about the
/// document, and counting it would make every whole-file operation look like a
/// difference in what the two paths *read*.
fn observed(doc: &CosDocument) -> (LadderLevel, usize, Vec<u8>, Option<i64>, usize) {
    let root = doc.resolve_key(doc.trailer(), Name::ROOT);
    let pages = root
        .as_dict()
        .map(|d| doc.resolve_key(d, Name::PAGES))
        .unwrap_or_else(|| Arc::new(tinker_pdf_cos::Object::Null));
    let count = pages.as_dict().and_then(|d| d.get_int(Name::COUNT));
    let warnings = doc
        .warnings()
        .iter()
        .filter(|w| w.kind != WarningKind::WholeFileFetched)
        .count();
    (
        doc.ladder_level(),
        warnings,
        doc.bytes().to_vec(),
        count,
        doc.xref().len(),
    )
}

#[test]
fn a_buffer_a_slice_source_and_a_shredded_source_open_the_same_document() {
    let bytes = a_document();
    let buffered = CosDocument::open(bytes.clone()).expect("it opens");
    let sliced = CosDocument::open_source(Arc::new(SliceSource::new(bytes.clone())))
        .expect("it opens over a slice source");
    let shredded = CosDocument::open_source(Arc::new(ShreddedSource::new(SliceSource::new(
        bytes.clone(),
    ))))
    .expect("it opens one byte at a time");

    assert_eq!(observed(&buffered), observed(&sliced));
    assert_eq!(
        observed(&buffered),
        observed(&shredded),
        "a source that answers one byte at a time is the same document"
    );
    assert_eq!(buffered.ladder_level(), LadderLevel::Trust);
    assert!(buffered.warnings().is_empty(), "the fixture is honest");
}

#[test]
fn a_document_from_a_buffer_is_never_streamed_and_always_whole() {
    let doc = CosDocument::open(a_document()).expect("it opens");
    assert!(!doc.is_streamed());
    assert!(doc.whole_file_fetched());

    let streamed =
        CosDocument::open_source(Arc::new(SliceSource::new(a_document()))).expect("it opens");
    assert!(streamed.is_streamed());
}

/// The instruments do not change what is read, only what is counted.
#[test]
fn counting_a_source_changes_no_value_it_passes_through() {
    let bytes = a_document();
    let counter = Arc::new(CountingSource::new(SliceSource::new(bytes.clone())));
    let counted = CosDocument::open_source(counter.clone()).expect("it opens");
    let plain = CosDocument::open(bytes).expect("it opens");
    assert_eq!(observed(&counted), observed(&plain));
    assert!(counter.bytes_read() > 0, "something was read");
}

/// A source that has nothing yet is a document that does not open, rather
/// than one that opens empty.
#[test]
fn a_source_that_answers_nothing_refuses_rather_than_opening_empty() {
    let source = Arc::new(Fed::new(a_document()));
    assert!(CosDocument::open_source(source).is_err());
}

/// The retry converges: a host that feeds what a miss asked for and opens
/// again gets the answer a buffer would have given.
#[test]
fn feeding_what_a_miss_named_converges_on_the_buffer_answer() {
    let bytes = a_document();
    let source = Arc::new(Fed::new(bytes.clone()));
    assert!(
        CosDocument::open_source(source.clone()).is_err(),
        "nothing has been fed yet"
    );
    source.feed(0..bytes.len() as u64);
    let fed = CosDocument::open_source(source).expect("it opens once the bytes are there");
    let plain = CosDocument::open(bytes).expect("it opens");
    assert_eq!(observed(&fed), observed(&plain));
}

/// The same document with object 2's cross-reference entry pointing at
/// nothing, which is ladder level 2: a lying offset, repaired from the scan.
fn a_damaged_document() -> Vec<u8> {
    let mut bytes = a_document();
    let table = bytes
        .windows(9)
        .position(|w| w == b"xref\n0 3\n")
        .expect("the fixture carries a classic table");
    // The third line of the table, whose first ten bytes are the offset.
    let entry = table + 9 + 2 * 20;
    bytes
        .get_mut(entry..entry + 10)
        .expect("an entry")
        .copy_from_slice(b"0000000004");
    bytes
}

/// A damaged document reads the same values whichever way it arrived.
///
/// This is the half of "arrival is not an input" that the eager offset probe
/// used to carry: a buffered open decides at open that it needs the repair
/// scanner, and a streamed open defers that decision to the first read that
/// finds an entry lying. Both must reach the same object.
#[test]
fn a_lying_offset_is_repaired_on_both_paths() {
    let bytes = a_damaged_document();
    let buffered = CosDocument::open(bytes.clone()).expect("it opens");
    let streamed = CosDocument::open_source(Arc::new(ShreddedSource::new(SliceSource::new(
        bytes.clone(),
    ))))
    .expect("it opens");

    assert_eq!(buffered.ladder_level(), LadderLevel::Patch);
    assert_eq!(
        streamed.ladder_level(),
        LadderLevel::Trust,
        "provisional: the probe that would have said Patch is the one deferred"
    );

    let from_buffer = buffered.get(ObjRef::new(2, 0)).expect("a page tree");
    let from_source = streamed.get(ObjRef::new(2, 0)).expect("a page tree");
    assert_eq!(from_buffer, from_source, "the same object, both ways");
    assert!(
        from_buffer.as_dict().is_some(),
        "and it is the real object rather than a null"
    );

    // The repair cost the whole source, and said so before it spent it.
    assert!(streamed.whole_file_fetched());
    let kinds: Vec<WarningKind> = streamed.warnings().iter().map(|w| w.kind).collect();
    assert!(
        kinds.contains(&WarningKind::WholeFileFetched),
        "a streamed repair declares its whole-file fetch: {kinds:?}"
    );
    assert!(!buffered
        .warnings()
        .iter()
        .any(|w| w.kind == WarningKind::WholeFileFetched));
}

/// The document's own bytes, asked of a streamed open, are fetched once and
/// declared once: the first call fetches the file and warns
/// `WholeFileFetched`, and a second fetches nothing and warns nothing.
#[test]
fn a_streamed_documents_bytes_are_fetched_once_and_said_once() {
    let bytes = a_document();
    let counter = Arc::new(CountingSource::new(SliceSource::new(bytes.clone())));
    let streamed = CosDocument::open_source(counter.clone()).expect("it opens");
    let whole = |doc: &CosDocument| {
        doc.warnings()
            .iter()
            .filter(|w| w.kind == WarningKind::WholeFileFetched)
            .count()
    };
    assert!(
        !streamed.whole_file_fetched(),
        "the open read part of the file"
    );
    assert_eq!(whole(&streamed), 0);

    assert_eq!(streamed.bytes(), &bytes[..], "the bytes are the file's");
    let read = counter.bytes_read();
    assert!(streamed.whole_file_fetched());
    assert_eq!(whole(&streamed), 1, "the fetch is declared");

    assert_eq!(streamed.bytes(), &bytes[..]);
    assert_eq!(
        counter.bytes_read(),
        read,
        "the second call fetches nothing"
    );
    assert_eq!(whole(&streamed), 1, "and declares nothing");

    let buffered = CosDocument::open(bytes.clone()).expect("it opens");
    assert_eq!(buffered.bytes(), &bytes[..]);
    assert_eq!(whole(&buffered), 0, "a buffer fetches nothing");
}

/// The completion call gives back the eager answer.
#[test]
fn completing_validation_restores_the_verdict_a_buffer_would_have_given() {
    for bytes in [a_document(), a_damaged_document()] {
        let buffered = CosDocument::open(bytes.clone()).expect("it opens");
        let streamed =
            CosDocument::open_source(Arc::new(SliceSource::new(bytes.clone()))).expect("it opens");
        assert_eq!(
            streamed.complete_validation(),
            buffered.ladder_level(),
            "provisional then completed equals a whole-buffer open"
        );
        assert_eq!(
            buffered.complete_validation(),
            buffered.ladder_level(),
            "and it reads nothing for a document that was never streamed"
        );
    }
}

/// A document whose `startxref` keyword is gone, which is ladder level 3:
/// the tables cannot be found at all and the scanner becomes truth.
fn a_rescanned_document() -> Vec<u8> {
    let mut bytes = a_document();
    let at = bytes
        .windows(9)
        .position(|w| w == b"startxref")
        .expect("the fixture carries one");
    bytes[at..at + 9].copy_from_slice(b"startxrEf");
    bytes
}

/// A rescan is one forward pass over everything, so a streamed document says
/// so before it spends the file.
#[test]
fn a_rescan_on_a_streamed_source_declares_its_whole_file_fetch() {
    let bytes = a_rescanned_document();
    let buffered = CosDocument::open(bytes.clone()).expect("it opens");
    let streamed =
        CosDocument::open_source(Arc::new(SliceSource::new(bytes.clone()))).expect("it opens");

    assert_eq!(buffered.ladder_level(), LadderLevel::Rescan);
    assert_eq!(
        streamed.ladder_level(),
        LadderLevel::Rescan,
        "the rescan decision needs no eager probe, so it is not deferred"
    );
    assert_eq!(observed(&buffered), observed(&streamed));

    let kinds: Vec<WarningKind> = streamed.warnings().iter().map(|w| w.kind).collect();
    assert!(
        kinds.contains(&WarningKind::WholeFileFetched),
        "a streamed rescan declares its fetch: {kinds:?}"
    );
    assert!(
        kinds.contains(&WarningKind::DocumentRescanned),
        "and still says why: {kinds:?}"
    );
    assert!(streamed.whole_file_fetched());
    assert!(!buffered
        .warnings()
        .iter()
        .any(|w| w.kind == WarningKind::WholeFileFetched));
}

/// The wasm host loop, in miniature and bounded.
///
/// A host that cannot answer a range knows which range it was: its own `read`
/// saw it. So the loop needs nothing from the engine but a refusal -- feed
/// what was asked for, call again, and because parsing is pure and the store
/// and chunk cache keep what they built, the retry repeats no completed work.
/// The bound is what makes it a test rather than a hope: a loop that could not
/// finish would spin here instead of converging.
#[test]
fn a_host_that_feeds_what_it_was_asked_for_converges_in_bounded_rounds() {
    let bytes = a_document();
    let source = Arc::new(Fed::new(bytes.clone()));
    let mut rounds = 0usize;
    let streamed = loop {
        rounds += 1;
        assert!(rounds <= 16, "the host loop has not converged in {rounds}");
        let handle: Arc<dyn ByteSource> = Arc::clone(&source) as Arc<dyn ByteSource>;
        match CosDocument::open_source(handle) {
            Ok(doc) => break doc,
            Err(_) => {
                let wanted = source.take_missed();
                assert!(
                    !wanted.is_empty(),
                    "a refusal that named no range is a loop that cannot end"
                );
                for range in wanted {
                    source.feed(range);
                }
            }
        }
    };
    assert!(rounds > 1, "the first call really did miss");

    let buffered = CosDocument::open(bytes).expect("it opens");
    assert_eq!(
        observed(&streamed),
        observed(&buffered),
        "the loop converged on the answer a buffer would have given"
    );
}

/// A feed that stops **inside** a chunk refuses, and the retry converges.
///
/// The interruption lands where a whole-chunk feed could never put it, which
/// is what makes this different from the test above. It is deliberately *not*
/// the guard for "a half-filled chunk is never published": opening again
/// builds a new chunk cache, so a poisoned chunk cannot survive between two
/// opens. `a_miss_never_publishes_a_null_the_host_could_still_fix` is that
/// guard, and it holds one document across the miss.
#[test]
fn a_feed_that_stops_inside_a_chunk_refuses_and_then_converges() {
    let bytes = a_document();
    assert!(
        bytes.len() > 200,
        "the fixture must be longer than the prefix fed below"
    );
    let source = Arc::new(Fed::new(bytes.clone()));

    // A prefix that ends inside the first chunk and inside the document.
    source.feed(0..120);
    let handle: Arc<dyn ByteSource> = Arc::clone(&source) as Arc<dyn ByteSource>;
    assert!(
        CosDocument::open_source(handle).is_err(),
        "the first chunk cannot be completed from a 120-byte prefix"
    );

    source.feed(120..bytes.len() as u64);
    let handle: Arc<dyn ByteSource> = Arc::clone(&source) as Arc<dyn ByteSource>;
    let after = CosDocument::open_source(handle).expect("it opens once the rest arrives");
    let buffered = CosDocument::open(bytes.clone()).expect("it opens");
    assert_eq!(
        observed(&after),
        observed(&buffered),
        "the retry read a chunk that had been cached half-full"
    );
    assert_eq!(
        after.bytes().len(),
        bytes.len(),
        "and the document is all of its bytes, not the prefix that arrived first"
    );
}

/// A document of several chunks, so a range can be withheld from the middle
/// of it without withholding the head or the tail.
fn a_multi_chunk_document() -> Vec<u8> {
    let mut builder = DocumentBuilder::new();
    for index in 0..12 {
        builder.add_page(200.0, 100.0, |page| {
            let shade = (index % 5) as f64 / 5.0;
            let mut ops = Vec::new();
            for step in 0..80 {
                let x = (step % 20) as f64 * 8.0;
                let y = (step / 20) as f64 * 20.0;
                ops.extend_from_slice(
                    format!("{shade:.3} 0.4 0.6 rg {x:.2} {y:.2} 6.00 9.00 re f ").as_bytes(),
                );
            }
            page.raw(&ops);
        });
    }
    built("a multi chunk document", builder)
}

/// A slot that could not be read must not become a published null.
///
/// This is the risk table's first row, and the one an ordinary retry test
/// cannot reach: opening again builds a new chunk cache, so a poisoned slot
/// only shows when **one** document reads, misses, and reads again after the
/// host has supplied the range. The null is correct as an answer -- 7.3.10
/// says a missing object is null and ruling 2 says degrade -- and wrong as a
/// memory, because the object is not missing, its bytes had not arrived.
#[test]
fn a_miss_never_publishes_a_null_the_host_could_still_fix() {
    let bytes = a_multi_chunk_document();
    let len = bytes.len() as u64;
    assert!(len > 6 * CHUNK_SIZE, "the fixture spans several chunks");

    // An object in the middle of the file, found through the buffered open so
    // that the choice does not depend on the path under test.
    let buffered = CosDocument::open(bytes.clone()).expect("it opens");
    let middle = len / 2;
    let (target, at) = buffered
        .xref()
        .iter()
        .filter_map(|(num, entry)| match entry {
            XrefEntry::Offset { offset, .. } => Some((num, offset)),
            _ => None,
        })
        .min_by_key(|(_, offset)| offset.abs_diff(middle))
        .expect("the fixture has objects in the middle");
    let expected = buffered.get(ObjRef::new(target, 0)).expect("it reads");
    assert!(
        !matches!(*expected, Object::Null),
        "the object chosen is a real one"
    );

    // Everything except the one chunk that object lives in.
    let hole = (at / CHUNK_SIZE) * CHUNK_SIZE..((at / CHUNK_SIZE) + 1) * CHUNK_SIZE;
    let source = Arc::new(Fed::new(bytes.clone()));
    source.feed(0..hole.start);
    source.feed(hole.end.min(len)..len);

    let handle: Arc<dyn ByteSource> = Arc::clone(&source) as Arc<dyn ByteSource>;
    let doc = CosDocument::open_source(handle).expect("the head and tail are enough to open");
    let absent = doc.get(ObjRef::new(target, 0)).expect("it reads");
    assert!(
        matches!(*absent, Object::Null),
        "an object whose bytes are absent reads as null"
    );

    // The host goes and fetches what it refused, and the same document reads
    // the object it could not read before.
    source.feed(hole);
    let arrived = doc.get(ObjRef::new(target, 0)).expect("it reads");
    assert_eq!(
        *arrived, *expected,
        "the null was remembered, so the retry read the miss's answer"
    );
}

/// A count whose walk missed keeps no page index: the pages it found are that
/// call's answer, and the count after the host has fed the bytes walks again
/// and finds them all. The two pages sit in a chunk of their own between two
/// fillers, so the open reads none of them.
#[test]
fn a_count_that_missed_keeps_no_page_index() {
    let chunk = CHUNK_SIZE as usize;
    let bodies = [
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 2 /Kids [4 0 R 5 0 R] >>".to_vec(),
        filler(3),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 100] >>".to_vec(),
        filler(3),
    ];
    let (bytes, offsets, table) = by_hand(&bodies);
    let hole = (offsets[3] / chunk * chunk) as u64..((offsets[5] / chunk + 1) * chunk) as u64;
    assert!(
        offsets[2] < hole.start as usize && (hole.end as usize) < table,
        "the pages' chunk holds neither the head nor the table"
    );

    let source = Arc::new(Fed::new(bytes.clone()));
    source.feed(0..hole.start);
    source.feed(hole.end..bytes.len() as u64);
    let doc = CosDocument::open_source(Arc::clone(&source) as Arc<dyn ByteSource>)
        .expect("it opens without the pages' bytes");
    assert!(
        tinker_pdf_cos::pages::count(&doc) < 2,
        "a walk without the pages' bytes cannot find both"
    );
    assert!(!source.take_missed().is_empty(), "the walk missed");
    source.feed(hole);
    assert_eq!(
        tinker_pdf_cos::pages::count(&doc),
        2,
        "fed, the next count walks again rather than reading a kept index"
    );
}

/// A stream of `chunks` chunks of nothing that anything refers to, which parts
/// what stands before it from what stands after.
fn filler(chunks: usize) -> Vec<u8> {
    stream("", &vec![b'x'; chunks * CHUNK_SIZE as usize])
}

/// A stream whose dictionary holds `entries` beside its length.
fn stream(entries: &str, data: &[u8]) -> Vec<u8> {
    let mut body = format!("<< {entries} /Length {} >>\nstream\n", data.len()).into_bytes();
    body.extend_from_slice(data);
    body.extend_from_slice(b"\nendstream");
    body
}

/// `bodies` as the objects of a file, numbered from 1 and in this order, and
/// where each begins.
fn body_of(bodies: &[Vec<u8>]) -> (Vec<u8>, Vec<usize>) {
    let mut bytes = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (at, body) in bodies.iter().enumerate() {
        offsets.push(bytes.len());
        bytes.extend_from_slice(format!("{} 0 obj\n", at + 1).as_bytes());
        bytes.extend_from_slice(body);
        bytes.extend_from_slice(b"\nendobj\n");
    }
    (bytes, offsets)
}

/// [`body_of`] with a table (7.5.4) after it, the first object the catalog; and
/// where that begins.
fn by_hand(bodies: &[Vec<u8>]) -> (Vec<u8>, Vec<usize>, usize) {
    let (mut bytes, offsets) = body_of(bodies);
    let (table, size) = (bytes.len(), bodies.len() + 1);
    bytes.extend_from_slice(format!("xref\n0 {size}\n0000000000 65535 f \n").as_bytes());
    for offset in &offsets {
        bytes.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    let trailer = format!("trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{table}\n%%EOF\n");
    bytes.extend_from_slice(trailer.as_bytes());
    (bytes, offsets, table)
}

/// A file whose objects 4 to 63 are in object stream 3 (7.5.7), which no filter
/// makes shorter than its three chunks, and one of which spells a number twice
/// signed; and where the stream begins.
fn a_file_of_an_object_stream() -> (Vec<u8>, usize) {
    let mut at = String::new();
    let mut members = String::new();
    for number in 4..64 {
        at.push_str(&format!("{number} {} ", members.len()));
        let value = if number == 40 { "--7" } else { "7" };
        members.push_str(&format!(
            "<< /Is {number} /Has {value} /Says ({}) >> ",
            "s".repeat(180)
        ));
    }
    let entries = format!("/Type /ObjStm /N 60 /First {}", at.len());
    let (mut bytes, offsets) = body_of(&[
        b"<< /Type /Catalog /Pages 2 0 R /Members [4 0 R 63 0 R] >>".to_vec(),
        b"<< /Type /Pages /Count 0 /Kids [] >>".to_vec(),
        stream(&entries, format!("{at}{members}").as_bytes()),
        filler(2),
    ]);
    // Number 4 is a member of the stream, so that the filler has the number after
    // the last of them.
    let from = offsets[3];
    bytes.splice(from..from + b"4 0 obj".len(), *b"64 0 obj");
    let table = bytes.len();
    let mut rows = vec![0, 0, 0, 0, 0, 0, 0];
    let mut row = |kind: u8, second: usize, third: usize| {
        rows.push(kind);
        rows.extend_from_slice(&(second as u32).to_be_bytes());
        rows.extend_from_slice(&(third as u16).to_be_bytes());
    };
    for offset in &offsets[..3] {
        row(1, *offset, 0);
    }
    for index in 0..60 {
        row(2, 3, index);
    }
    row(1, from, 0);
    row(1, table, 0);
    let xref = stream("/Type /XRef /Size 66 /W [1 4 2] /Root 1 0 R", &rows);
    bytes.extend_from_slice(b"65 0 obj\n");
    bytes.extend_from_slice(&xref);
    bytes.extend_from_slice(format!("\nendobj\nstartxref\n{table}\n%%EOF\n").as_bytes());
    (bytes, offsets[2])
}

/// A file with a stream whose length, filter and parameters are objects in chunks
/// of their own, and one whose length is not what its reference says.
fn a_file_of_values_apart() -> Vec<u8> {
    // Two rows of three columns, each stated by what it adds to the one above it
    // (7.4.4.4), in a block that is stored as it is and in hexadecimal digits.
    let coded = |length: &str| {
        let dict = format!("<< /Length {length} /Filter 6 0 R /DecodeParms [null 8 0 R] >>");
        [dict.as_bytes(), b"\nstream\n", CODED, b"\nendstream"].concat()
    };
    const CODED: &[u8] = b"7801 01 0800 F7FF 02010203 02010101 0048000E>";
    let length = CODED.len().to_string();
    by_hand(&[
        b"<< /Type /Catalog /Pages 2 0 R /Has [3 0 R 10 0 R] >>".to_vec(),
        b"<< /Type /Pages /Count 0 /Kids [] >>".to_vec(),
        coded("4 0 R"),
        length.into_bytes(),
        filler(2),
        b"[/ASCIIHexDecode /FlateDecode]".to_vec(),
        filler(2),
        b"<< /Predictor 12 /Columns 3 >>".to_vec(),
        filler(2),
        coded("11 0 R"),
        b"9".to_vec(),
        filler(2),
    ])
    .0
}

/// A file one of whose objects is not where its table has it, which only a scan
/// of the whole of it finds.
fn a_file_with_a_misplaced_object() -> Vec<u8> {
    let (mut bytes, offsets, table) = by_hand(&[
        b"<< /Type /Catalog /Pages 2 0 R /Has 4 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 0 /Kids [] >>".to_vec(),
        filler(2),
        b"<< /Is /Found >>".to_vec(),
        filler(2),
    ]);
    let stated = format!("{:010} 00000 n", offsets[3]);
    let at = table
        + bytes[table..]
            .windows(stated.len())
            .position(|row| row == stated.as_bytes())
            .expect("its row");
    let elsewhere = format!("{:010} 00000 n", offsets[3] + 5);
    bytes.splice(at..at + stated.len(), elsewhere.into_bytes());
    bytes
}

/// Twenty pages, each with content of its own and every one with the first's
/// font.
fn twenty_pages() -> CosDocument {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F0", b"Helvetica");
    for index in 0..20 {
        builder.add_page(200.0, 100.0 + index as f64, |page| {
            for line in 0..60 {
                let said = format!("line {line} of page {index}, {}", line * index * 7919);
                page.text(b"F0", 1.0, 10.0, 90.0 - line as f64, &said);
            }
        });
    }
    CosDocument::open(built("twenty pages", builder)).expect("it opens")
}

/// The key every sealed file here opens with.
const PASSWORD: &str = "open me";

/// How they are sealed.
fn encryption() -> Encryption {
    Encryption {
        user_password: PASSWORD.to_string(),
        owner_password: "own me".to_string(),
        permissions: -1,
        entropy: std::array::from_fn(|at| at as u8),
    }
}

/// [`twenty_pages`] saved as `options` say, sealed or not.
#[track_caller]
fn saved(label: &str, options: WriteOptions, is_sealed: bool) -> Vec<u8> {
    let editor = DocumentEditor::new(Arc::new(twenty_pages()));
    let bytes = editor.save(&WriteOptions {
        encryption: is_sealed.then(encryption),
        ..options
    });
    if is_sealed {
        let key = written_support::Key::Password(PASSWORD);
        let bytes = bytes.clone();
        written_support::authored(label, written_support::Locked { bytes, key });
    } else {
        written_support::authored(label, &bytes);
    }
    bytes
}

/// **An editor has what its document was read from, though the source gives no more.** That of
/// a document which nobody has opened has its texts as they are stored, to write them back,
/// where a reader is told nothing by them (7.6.2). It takes the bytes to be read a second time,
/// and they are not asked for again.
#[test]
fn an_editor_asks_for_nothing_that_has_come() {
    let mut builder = DocumentBuilder::new();
    builder.set_info(b"Title", "a title");
    builder.add_page(200.0, 100.0, |_| {});
    let titled = CosDocument::open(built("titled", builder)).expect("it opens");
    let bytes = DocumentEditor::new(Arc::new(titled)).save(&WriteOptions {
        encryption: Some(encryption()),
        ..WriteOptions::default()
    });
    let key = written_support::Key::Password(PASSWORD);
    let locked = written_support::Locked {
        bytes: bytes.clone(),
        key,
    };
    written_support::authored("titled, sealed", locked);

    let length = bytes.len() as u64;
    let source = Arc::new(Fed::new(bytes));
    source.feed(0..length);
    let document = CosDocument::open_source(Arc::<Fed>::clone(&source)).expect("it opens");
    let document = Arc::new(document);
    let key = document.intern(b"Title");
    let title = |document: &CosDocument| {
        let info = document.trailer().get_ref(Name::INFO).expect("it has one");
        let info = document.get(info).expect("the information");
        let title = info.as_dict().and_then(|info| info.get_string(key));
        title.expect("it has one").bytes.clone()
    };
    assert_eq!(title(&document), b"");
    source.available.lock().expect("no panic here").clear();

    let editor = DocumentEditor::new(Arc::clone(&document));
    let stored = title(editor.document());
    assert!(!stored.is_empty() && stored != b"a title");
    assert_eq!(source.take_missed(), []);
}

/// An update appended to [`twenty_pages`] that turns the first of them, and a
/// filler beside, so that the table it chains to is in a chunk that nothing of the
/// update is in; and where that table is.
fn an_updated_file() -> (Vec<u8>, u64) {
    let document = Arc::new(twenty_pages());
    let table = document.last_startxref();
    let mut editor = DocumentEditor::new(Arc::clone(&document));
    assert!(editor.rotate_page(0, 90));
    let apart = editor.allocate();
    let mut dict = tinker_pdf_cos::Dict::new();
    dict.insert(Name::LENGTH, Object::Int(3 * CHUNK_SIZE as i64));
    let data = vec![b'x'; 3 * CHUNK_SIZE as usize];
    editor.put_stream(apart, tinker_pdf_cos::StreamData { dict, data });
    let bytes = editor.save(&WriteOptions {
        mode: WriteMode::Incremental,
        compress: false,
        ..WriteOptions::default()
    });
    written_support::authored("an update", &bytes);
    (bytes, table)
}

/// A file whose streams end where no length says it, each in chunks of its own:
/// two that have lost their `endstream`, with a text and with a stream behind them,
/// one whose length lies, and one that holds a file with streams of its own.
fn a_file_of_lost_ends() -> Vec<u8> {
    let far = "a line of it\n".repeat(CHUNK_SIZE as usize / 10);
    let lost = |stated: u32, data: &str| format!("<< /Length {stated} >> stream\n{data}");
    let inner = format!("1 0 obj << /Length 9 >> stream\n{far}\nendstream endobj\n");
    let bodies = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Count 0 /Kids [] >>".to_string(),
        lost(900, "BT (one) Tj ET"),
        format!("({far})"),
        format!("{}\nendstream", lost(3, &far)),
        format!(
            "{}\nendstream",
            lost(7, &format!("%PDF-1.7\n{inner}{inner}%%EOF"))
        ),
        lost(0, "BT (two) Tj ET"),
        format!("{}\nendstream", lost(1, "3")),
    ];
    by_hand(&bodies.map(String::into_bytes)).0
}

/// Every kind of file whose parts lie apart, and how each is told by.
fn files_of_parts() -> Vec<(&'static str, Vec<u8>)> {
    let plain = || WriteOptions {
        mode: WriteMode::Rewrite,
        object_streams: false,
        ..WriteOptions::default()
    };
    let front = || WriteOptions {
        linearize: true,
        ..plain()
    };
    let packed = || WriteOptions {
        object_streams: true,
        ..plain()
    };
    vec![
        ("an object stream", a_file_of_an_object_stream().0),
        ("values apart", a_file_of_values_apart()),
        ("a misplaced object", a_file_with_a_misplaced_object()),
        ("packed", saved("packed", packed(), false)),
        ("sealed", saved("sealed", plain(), true)),
        (
            "sealed and packed",
            saved("sealed and packed", packed(), true),
        ),
        ("linearized", saved("linearized", front(), false)),
        (
            "linearized, sealed",
            saved("linearized, sealed", front(), true),
        ),
        ("updated", an_updated_file().0),
        ("lost ends", a_file_of_lost_ends()),
    ]
}

/// `object` as `doc` spells it: two documents number their names each in its own
/// order.
fn spelled(doc: &CosDocument, object: &Object) -> String {
    let name = |name: &Name| {
        let bytes = doc.name_bytes(*name).expect("it is one of the document's");
        String::from_utf8_lossy(&bytes).into_owned()
    };
    let dict = |dict: &tinker_pdf_cos::Dict| {
        let entries = dict
            .iter()
            .map(|(key, value)| format!("/{} {}", name(key), spelled(doc, value)));
        entries.collect::<Vec<_>>().join(" ")
    };
    match object {
        Object::Name(value) => format!("/{}", name(value)),
        Object::Array(items) => {
            let items = items.iter().map(|item| spelled(doc, item));
            format!("[{}]", items.collect::<Vec<_>>().join(" "))
        }
        Object::Dict(entries) => format!("<<{}>>", dict(entries)),
        Object::Stream(stream) => format!(
            "<<{}>> of {:?} at {}",
            dict(&stream.dict),
            stream.len_hint,
            stream.data_start
        ),
        other => format!("{other:?}"),
    }
}

/// What `doc` answers of each of its objects up to `last`: the object, and where
/// it is a stream what is stored of it and what that decodes to.
fn asked(doc: &CosDocument, last: u32) -> Vec<[String; 3]> {
    let answer = |number: u32| {
        let r = ObjRef::new(number, 0);
        let object = doc.get(r).expect("a read never fails");
        let read = |data: Result<Vec<u8>, _>| match data {
            Ok(data) => String::from_utf8_lossy(&data).into_owned(),
            Err(tinker_pdf_cos::CosError::NotAStream(_)) => String::new(),
            Err(other) => panic!("object {number}: {other}"),
        };
        [
            spelled(doc, &object),
            read(doc.stream_raw(r)),
            read(doc.stream_decoded(r)),
        ]
    };
    (1..=last).map(answer).collect()
}

/// What `doc` warns of, in no order.
fn told(doc: &CosDocument) -> Vec<String> {
    let mut said: Vec<String> = doc.warnings().iter().map(|w| format!("{w:?}")).collect();
    said.sort();
    said
}

/// Opens what `source` has, with the password where it wants one.
fn opened(source: &Arc<Fed>) -> Result<CosDocument, OpenError> {
    let doc = CosDocument::open_source(Arc::clone(source) as Arc<dyn ByteSource>)?;
    if doc.is_encrypted() {
        let level = doc.authenticate(PASSWORD).expect("its password");
        assert_eq!(level, AuthLevel::User);
    }
    Ok(doc)
}

/// **Arrival is not an input**, whatever has not arrived. Every file is opened
/// without each of its chunks, each two of them in a row and each of its ends, and
/// asked for all it has. Each answer is what the whole file gives, or null, or a
/// stream of nothing; and once the host has fed the hole, the same document gives
/// every one of the whole file's, and has warned of what the whole file warns of,
/// once each. (A sealed file is opened without each of its chunks alone: every
/// open of one works its key out.)
///
/// Where the hole is in what an open reads, the open says so instead, by the range
/// it wants, and has asked for nothing that is not in the hole.
#[test]
fn what_had_not_arrived_is_remembered_by_nothing() {
    // What is read of the ends is what a buffer has of them, and not of one another.
    let of_ends = CosDocument::open(a_file_of_lost_ends()).expect("it opens");
    let data = |num: u32| {
        let data = of_ends.stream_raw(ObjRef::new(num, 0)).expect("a stream");
        String::from_utf8(data).expect("a text")
    };
    assert_eq!(
        [data(3), data(7), data(8)],
        ["BT (one) Tj ET", "BT (two) Tj ET", "3"]
    );
    assert!(data(5).ends_with("a line of it\n") && data(6).ends_with("%%EOF"));

    for (label, bytes) in files_of_parts() {
        let len = bytes.len() as u64;
        let buffered = CosDocument::open(bytes.clone()).expect("it opens");
        let last = buffered.xref().max_number();
        let source = Arc::new(Fed::new(bytes.clone()));
        source.feed(0..len);
        let whole = opened(&source).expect("it opens");
        let (every, warned) = (asked(&whole, last), told(&whole));
        let page_count = pages::count(&whole);

        let chunks = len.div_ceil(CHUNK_SIZE);
        assert!(chunks > 4, "{label}: {chunks} chunks");
        let kinds = if whole.is_encrypted() { 1 } else { 3 };
        let holes = (0..chunks).flat_map(|from| {
            let holes = [from..from + 1, from..from + 2, from..chunks];
            holes.into_iter().take(kinds)
        });
        let (mut refused, mut nulls) = (0, 0);
        for hole in holes {
            let hole = hole.start * CHUNK_SIZE..(hole.end * CHUNK_SIZE).min(len);
            let source = Arc::new(Fed::new(bytes.clone()));
            source.feed(0..hole.start);
            source.feed(hole.end..len);
            let doc = match opened(&source) {
                Ok(doc) => doc,
                Err(OpenError::SourceUnavailable(miss)) => {
                    refused += 1;
                    assert!(
                        hole.contains(&miss.needed.start) && miss.needed.end <= len,
                        "{label} without {hole:?} wants {miss}"
                    );
                    let wanted = source.take_missed();
                    let is_in_it = |range: &Range<u64>| hole.contains(&range.start);
                    assert!(wanted.iter().all(is_in_it), "{label}: {hole:?}, {wanted:?}");
                    continue;
                }
                Err(other) => panic!("{label} without {hole:?}: {other}"),
            };
            for (at, (got, want)) in asked(&doc, last).iter().zip(&every).enumerate() {
                let is_so =
                    |part: usize, nothing: &str| got[part] == want[part] || got[part] == nothing;
                assert!(
                    is_so(0, "Null") && is_so(1, "") && is_so(2, ""),
                    "{label} without {hole:?}: object {} is {got:?} for {want:?}",
                    at + 1
                );
                nulls += usize::from(got != want);
            }
            let _ = pages::at(&doc, 7);
            let _ = pages::count(&doc);
            source.feed(hole.clone());
            assert_eq!(asked(&doc, last), every, "{label} once {hole:?} was fed");
            assert_eq!(pages::count(&doc), page_count, "{label}, {hole:?}");
            assert_eq!(told(&doc), warned, "{label} once {hole:?} was fed");
        }
        assert!(refused > 0 && nulls > 0, "{label}: {refused}, {nulls}");
    }
}

/// A file that its readers have something to say of: a page tree that comes round
/// on itself and counts itself wrong, a thread that leads nowhere through a bead with
/// no rectangle, a portfolio with a column of no known kind, and an attachment that is
/// not what it says it is; each beside a sound one, and all in chunks apart.
fn a_file_to_speak_of() -> Vec<u8> {
    let page = |width: u32| {
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} 100] >>").into_bytes()
    };
    by_hand(&[
        b"<< /Type /Catalog /Pages 2 0 R /Threads [8 0 R 9 0 R] /Collection 15 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 3 /Kids [4 0 R 5 0 R 6 0 R] >>".to_vec(),
        filler(2),
        page(200),
        page(300),
        b"<< /Type /Pages /Parent 2 0 R /Kids [2 0 R] >>".to_vec(),
        filler(2),
        b"<< /F 10 0 R >>".to_vec(),
        b"<< /F 12 0 R >>".to_vec(),
        b"<< /N 11 0 R /V 11 0 R /P 4 0 R /R [0 0 10 10] >>".to_vec(),
        b"<< /N 10 0 R /V 10 0 R /P 5 0 R /R [0 0 10 10] >>".to_vec(),
        b"<< /N 13 0 R /P 4 0 R >>".to_vec(),
        b"<< /P 5 0 R /R [0 0 10 10] >>".to_vec(),
        filler(2),
        b"<< /Type /Collection /Schema 16 0 R /Folders 17 0 R >>".to_vec(),
        b"<< /A << /Subtype /Size /N (Size) >> /B << /Subtype /Heard /N (Of) >> >>".to_vec(),
        b"<< /ID 0 /Name (root) /Child 18 0 R >>".to_vec(),
        b"<< /ID 1 /Name (one) /Parent 17 0 R >>".to_vec(),
        filler(2),
        stream("/Type /EmbeddedFile /Params 22 0 R", b"abc"),
        stream("/Type /EmbeddedFile /Params 22 0 R", b"abcd"),
        // The sum is the one that RFC 1321 has of the three letters.
        b"<< /Size 3 /CheckSum <900150983CD24FB0D6963F7D28E17F72> >>".to_vec(),
        filler(2),
    ])
    .0
}

/// What the readers of `doc` find: its pages, its threads, its portfolio and its
/// attachments.
fn found(doc: &CosDocument) -> Vec<String> {
    let file = |number| {
        let stream = ObjRef::new(number, 0);
        format!(
            "{:?}",
            tinker_pdf_cos::embedded::embedded_file_data(doc, stream)
        )
    };
    let pages: Vec<ObjRef> = pages::collect(doc)
        .iter()
        .map(|page| page.reference)
        .collect();
    vec![
        format!("{:?}", pages::at(doc, 1).map(|page| page.media_box)),
        format!("{pages:?} of {}", pages::count(doc)),
        format!("{:?}", tinker_pdf_cos::articles::article_threads(doc)),
        format!("{:?}", tinker_pdf_cos::collection::portfolio(doc)),
        file(20),
        file(21),
    ]
}

/// What there is to say of a document is said of what it holds, by each of its
/// readers once all that it reads is here, and by none of them of what is not here
/// yet: a page, a bead or a checksum that has not arrived is no fault of the file's.
#[test]
fn nothing_is_said_of_what_has_not_arrived() {
    let bytes = a_file_to_speak_of();
    let len = bytes.len() as u64;
    let kinds = |doc: &CosDocument| {
        let kinds = doc
            .warnings()
            .into_iter()
            .map(|said| (said.kind, said.object));
        let mut kinds: Vec<_> = kinds.collect();
        kinds.sort_by_key(|said| format!("{said:?}"));
        kinds.dedup();
        kinds
    };
    let buffered = CosDocument::open(bytes.clone()).expect("it opens");
    let every = found(&buffered);
    let of = |number| Some(ObjRef::new(number, 0));
    let mut said = vec![
        (WarningKind::PageCountMismatch, None),
        (WarningKind::PageTreeCycle, of(2)),
        (WarningKind::BeadUnplaced, of(12)),
        (WarningKind::ArticleBroken, None),
        (WarningKind::PortfolioBroken, None),
        (WarningKind::EmbeddedFileChecksum, of(21)),
        (WarningKind::EmbeddedFileSize, of(21)),
    ];
    said.sort_by_key(|said| format!("{said:?}"));
    assert_eq!(kinds(&buffered), said);

    let mut short = 0;
    for from in 0..len.div_ceil(CHUNK_SIZE) {
        let hole = from * CHUNK_SIZE..((from + 1) * CHUNK_SIZE).min(len);
        let source = Arc::new(Fed::new(bytes.clone()));
        source.feed(0..hole.start);
        source.feed(hole.end..len);
        let Ok(doc) = opened(&source) else {
            continue;
        };
        short += usize::from(found(&doc) != every);
        let early = kinds(&doc);
        assert!(
            early.iter().all(|kind| said.contains(kind)),
            "without {hole:?} it said {early:?}"
        );
        source.feed(hole.clone());
        assert_eq!(found(&doc), every, "once {hole:?} was fed");
        assert_eq!(kinds(&doc), said, "once {hole:?} was fed");
    }
    assert!(short >= 4, "each of the four parts was missed: {short}");
}

/// A linearized file whose second page has the numbers above the first's, where F.3.1 has
/// them the other way round, and the chunks between the two.
fn a_file_numbered_the_other_way() -> Vec<u8> {
    let page = |contents: u32| {
        let entries = format!("/Parent 3 0 R /MediaBox [0 0 9 9] /Contents {contents} 0 R");
        format!("<< /Type /Page {entries} >>").into_bytes()
    };
    let head = [
        b"<< /Type /Catalog /Pages 3 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 2 /Kids [4 0 R 6 0 R] >>".to_vec(),
        page(5),
        stream("", b"0 0 4 4 re f"),
    ];
    let tail = [page(7), stream("", b"5 5 4 4 re f"), filler(2)];
    // What stands in the file of where its parts are is as long whatever it says, so it is
    // written once to find them and once more to say them.
    let mut at = [0; 8];
    let mut said = [0; 4];
    loop {
        let [len, end, main, front] = said;
        let mut bytes = b"%PDF-1.7\n".to_vec();
        let mut found = [0; 8];
        let mut object = |bytes: &mut Vec<u8>, number: usize, body: &[u8]| {
            found[number - 1] = bytes.len();
            bytes.extend_from_slice(format!("{number} 0 obj\n").as_bytes());
            bytes.extend_from_slice(body);
            bytes.extend_from_slice(b"\nendobj\n");
        };
        let rows = |rows: &[usize]| -> String {
            let row = |at: &usize| format!("{at:010} 00000 n \n");
            rows.iter().map(row).collect()
        };
        let parameters =
            format!("<< /Linearized 1 /L {len:010} /O 4 /E {end:010} /N 2 /T {main:010} >>");
        object(&mut bytes, 1, parameters.as_bytes());
        let first = bytes.len();
        let table = format!(
            "xref\n1 5\n{}trailer\n<< /Size 9 /Root 2 0 R /Prev {main:010} >>\n\
             startxref\n0\n%%EOF\n",
            rows(&at[..5])
        );
        bytes.extend_from_slice(table.as_bytes());
        for (number, body) in (2..).zip(&head) {
            object(&mut bytes, number, body);
        }
        let first_end = bytes.len();
        for (number, body) in (6..).zip(&tail) {
            object(&mut bytes, number, body);
        }
        let second = bytes.len();
        let table = format!(
            "xref\n0 1\n0000000000 65535 f \n6 3\n{}trailer\n<< /Size 9 >>\n\
             startxref\n{front:010}\n%%EOF\n",
            rows(&at[5..])
        );
        bytes.extend_from_slice(table.as_bytes());
        let told = [bytes.len(), first_end, second, first];
        if (at, said) == (found, told) {
            return bytes;
        }
        (at, said) = (found, told);
    }
}

/// A new object takes a number that no object of the file has: of a linearized one whose
/// main table has not come that is by what the first page's trailer says of both, and the
/// table is fetched only for a file where that is not what the first page's comes to.
#[test]
fn a_new_object_takes_no_number_of_a_table_that_is_not_here() {
    let next = |doc: CosDocument| DocumentEditor::new(Arc::new(doc)).upcoming().num;
    let bytes = a_file_numbered_the_other_way();
    let len = bytes.len() as u64;
    let whole = CosDocument::open(bytes.clone()).expect("it opens");
    assert_eq!((whole.ladder_level(), next(whole)), (LadderLevel::Trust, 9));

    let source = Arc::new(Fed::new(bytes.clone()));
    source.feed(0..CHUNK_SIZE);
    let doc = opened(&source).expect("its first page is there");
    assert!(!doc.main_table_fetched());
    assert_eq!(doc.max_object_number(), 8);
    source.feed(CHUNK_SIZE..len);
    assert_eq!(doc.max_object_number(), 8);
    assert!(doc.main_table_fetched());
    assert_eq!(next(doc), 9);

    let linearized = WriteOptions {
        linearize: true,
        ..WriteOptions::default()
    };
    let bytes = saved("linearized", linearized, false);
    let of_the_whole = next(CosDocument::open(bytes.clone()).expect("it opens"));
    let source = Arc::new(Fed::new(bytes.clone()));
    source.feed(0..bytes.len() as u64);
    let doc = Arc::new(opened(&source).expect("it opens"));
    let editor = DocumentEditor::new(Arc::clone(&doc));
    assert_eq!(editor.upcoming().num, of_the_whole);
    assert!(!doc.main_table_fetched());
}

/// A file so long that nobody holds it: `front`, then zeros up to `back_at`, then `back`.
struct Vast {
    front: Vec<u8>,
    back_at: u64,
    back: Vec<u8>,
}

impl ByteSource for Vast {
    fn len(&self) -> u64 {
        self.back_at + self.back.len() as u64
    }

    fn read(&self, range: Range<u64>) -> Result<Arc<[u8]>, SourceMiss> {
        assert!(range.end - range.start < 1 << 24, "all of it was asked for");
        let byte = |at: u64| match at.checked_sub(self.back_at) {
            Some(at) => self.back.get(at as usize).copied().unwrap_or(0),
            None => self.front.get(at as usize).copied().unwrap_or(0),
        };
        Ok((range.start..range.end.min(self.len())).map(byte).collect())
    }
}

/// An update of a file past ten digits of bytes, which are what a classic table places an
/// object in, places what it writes by a cross-reference stream.
#[cfg(target_pointer_width = "64")]
#[test]
fn an_update_past_ten_digits_is_placed_by_a_stream() {
    // The objects of a short file, and its table where the file ends.
    let bytes = saved("short", WriteOptions::default(), false);
    let table = bytes.windows(6).rposition(|at| at == b"\nxref\n");
    let (front, table) = bytes.split_at(table.expect("it has a table") + 1);
    let said = table.windows(9).rposition(|at| at == b"startxref");
    let back_at = 10_000_000_000;
    let mut back = table[..said.expect("it says where")].to_vec();
    back.extend_from_slice(format!("startxref\n{back_at}\n%%EOF\n").as_bytes());
    let open = |back: &[u8]| {
        let source = Vast {
            front: front.to_vec(),
            back_at,
            back: back.to_vec(),
        };
        CosDocument::open_source(Arc::new(source)).expect("it opens")
    };
    let count = pages::count(&open(&back));
    for (turned, sections) in [(0, 2), (1, 3)] {
        let doc = open(&back);
        assert_eq!(doc.ladder_level(), LadderLevel::Trust);
        let mut editor = DocumentEditor::new(Arc::new(doc));
        assert!(editor.rotate_page(turned, 90));
        let added = editor.allocate();
        editor.put(added, Object::Int(7));
        let section = editor.save_update(&WriteOptions::default());
        assert!(
            section.windows(10).any(|at| at == b"/Type /XRe"),
            "a stream"
        );
        back.extend_from_slice(&section);

        let doc = open(&back);
        assert_eq!(doc.ladder_level(), LadderLevel::Trust);
        assert_eq!(doc.revisions().len(), sections);
        assert_eq!(doc.get(added).ok().and_then(|at| at.as_int()), Some(7));
        let pages = pages::collect(&doc);
        assert_eq!(pages.len(), count as usize);
        let rotated: Vec<u16> = pages.iter().take(3).map(|page| page.rotation).collect();
        assert_eq!(rotated, [90, if turned == 1 { 90 } else { 0 }, 0]);
    }
}

/// Several edits that are to be made of all the document or not at all are, whatever has not
/// arrived: without what one of them reads the range is the answer, and the editor, its
/// journal and the numbers it gives out are as they were; with it, all of them are made.
#[test]
fn edits_that_miss_are_put_back() {
    let bytes = saved("plain", WriteOptions::default(), false);
    let len = bytes.len() as u64;
    let save = |editor: &DocumentEditor| editor.save(&WriteOptions::default());
    let edit = |editor: &mut DocumentEditor| {
        let note = editor.allocate();
        editor.put(note, Object::Int(7));
        let named = editor.intern(b"Note");
        editor.update_catalog(|catalog| {
            catalog.insert(named, Object::Ref(note));
        }) && editor.rotate_page(7, 90)
            && editor.delete_page(3)
            && editor.append_content(15, b"0 0 9 9 re f")
    };
    let whole = CosDocument::open(bytes.clone()).expect("it opens");
    let mut editor = DocumentEditor::new(Arc::new(whole));
    let untouched = save(&editor);
    assert_eq!(editor.if_arrived(edit), Ok(true));
    let made = save(&editor);
    assert_ne!(made, untouched);

    let mut refused = 0;
    for from in 0..len.div_ceil(CHUNK_SIZE) {
        let hole = from * CHUNK_SIZE..((from + 1) * CHUNK_SIZE).min(len);
        let source = Arc::new(Fed::new(bytes.clone()));
        source.feed(0..hole.start);
        source.feed(hole.end..len);
        let Ok(doc) = opened(&source) else {
            continue;
        };
        let mut editor = DocumentEditor::new(Arc::new(doc));
        editor.keep_journal();
        let done = editor.if_arrived(edit);
        source.feed(hole.clone());
        if let Err(miss) = &done {
            refused += 1;
            assert!(hole.contains(&miss.needed.start), "{hole:?}: {miss}");
            let journal = editor.journal().expect("it is kept");
            assert!(journal.done.is_empty(), "without {hole:?}: {journal:?}");
            assert_eq!(save(&editor), untouched, "without {hole:?}");
            assert_eq!(editor.if_arrived(edit), Ok(true), "once {hole:?} was fed");
        }
        assert_eq!(save(&editor), made, "without {hole:?}");
        assert_eq!(editor.undo().as_deref(), Some("if_arrived"));
        assert_eq!(save(&editor), untouched, "without {hole:?}, undone");

        // The same between a begin and an end.
        let source = Arc::new(Fed::new(bytes.clone()));
        source.feed(0..hole.start);
        source.feed(hole.end..len);
        let doc = opened(&source).expect("it opened above");
        let mut editor = DocumentEditor::new(Arc::new(doc));
        editor.keep_journal();
        let attempt = editor.begin_attempt();
        let edited = edit(&mut editor);
        let ended = editor.end_attempt(attempt);
        assert_eq!(ended.map(|()| edited), done, "without {hole:?}");
        source.feed(hole.clone());
        if done.is_err() {
            assert_eq!(save(&editor), untouched, "without {hole:?}, begun");
            assert_eq!(editor.undo(), None);
        } else {
            assert_eq!(save(&editor), made, "without {hole:?}, begun");
            assert_eq!(editor.undo().as_deref(), Some("if_arrived"));
        }
    }
    assert!(refused > 1, "{refused}");
}

/// The objects of a stream that has arrived in part are none of them known, and
/// all of them are once it is here; what is odd about one of them is said then,
/// and once.
#[test]
fn an_object_stream_that_arrives_in_part_holds_what_it_holds() {
    let (bytes, at) = a_file_of_an_object_stream();
    let hole = (at as u64 / CHUNK_SIZE + 1) * CHUNK_SIZE;
    let hole = hole..hole + CHUNK_SIZE;
    let source = Arc::new(Fed::new(bytes.clone()));
    source.feed(0..hole.start);
    source.feed(hole.end..bytes.len() as u64);
    let doc = opened(&source).expect("it opens");
    let member = |number: u32| spelled(&doc, &doc.get(ObjRef::new(number, 0)).expect("it reads"));
    for number in [4, 40, 63] {
        assert_eq!(member(number), "Null", "object {number}");
    }
    assert_eq!(
        told(&doc),
        [""; 0],
        "there is nothing to say of what is not here"
    );
    source.feed(hole);
    for number in [4, 40, 63, 40] {
        assert!(
            member(number).starts_with(&format!("<</Is Int({number}) /Has ")),
            "object {number} is {}",
            member(number)
        );
    }
    let kinds: Vec<WarningKind> = doc.warnings().iter().map(|w| w.kind).collect();
    assert_eq!(kinds, [WarningKind::DoubledSign]);
}

/// An update's file whose first table has not arrived is not opened by the
/// update's alone: what the update did not write would read as null for as long as
/// the document was open. The refusal names the table, and the open after that
/// finds everything.
#[test]
fn an_open_without_the_first_table_says_so() {
    let (bytes, table) = an_updated_file();
    let hole = table / CHUNK_SIZE * CHUNK_SIZE;
    let hole = hole..hole + CHUNK_SIZE;
    let source = Arc::new(Fed::new(bytes.clone()));
    source.feed(0..hole.start);
    source.feed(hole.end..bytes.len() as u64);
    let refusal = opened(&source)
        .map(|_| ())
        .expect_err("a table is not here");
    let OpenError::SourceUnavailable(miss) = refusal else {
        panic!("{refusal}");
    };
    assert!(hole.contains(&miss.needed.start), "{miss}");
    source.feed(hole);
    let doc = opened(&source).expect("it opens");
    assert_eq!(pages::count(&doc), 20);
}

/// A sealed file whose `/Encrypt` dictionary has not arrived is not opened as one
/// that is not sealed.
#[test]
fn an_open_without_the_encryption_dictionary_says_so() {
    // The dictionary is written last, just before the table: a file is looked for in
    // which a chunk ends between where the two begin.
    let sealed = |padding: usize| {
        let mut editor = DocumentEditor::new(Arc::new(twenty_pages()));
        let r = editor.allocate();
        let dict = tinker_pdf_cos::Dict::new();
        let data = vec![b'x'; 256 * padding];
        editor.put_stream(r, tinker_pdf_cos::StreamData { dict, data });
        let bytes = editor.save(&WriteOptions {
            mode: WriteMode::Rewrite,
            object_streams: false,
            compress: false,
            encryption: Some(encryption()),
            ..WriteOptions::default()
        });
        let buffered = CosDocument::open(bytes.clone()).expect("it opens");
        let encrypt = buffered.intern(b"Encrypt");
        let r = buffered.trailer().get_ref(encrypt).expect("it is sealed");
        let Some(XrefEntry::Offset { offset, .. }) = buffered.xref().get(r.num) else {
            panic!("the dictionary is an object of its own");
        };
        let hole = offset / CHUNK_SIZE * CHUNK_SIZE;
        let hole = hole..hole + CHUNK_SIZE;
        (!hole.contains(&buffered.last_startxref())).then_some((bytes, hole))
    };
    let (bytes, hole) = (0..CHUNK_SIZE as usize / 256)
        .find_map(sealed)
        .expect("a chunk ends in one of the dictionaries");
    let key = written_support::Key::Password(PASSWORD);
    let locked = bytes.clone();
    written_support::authored("sealed", written_support::Locked { bytes: locked, key });
    let source = Arc::new(Fed::new(bytes.clone()));
    source.feed(0..hole.start);
    source.feed(hole.end..bytes.len() as u64);
    let refusal = opened(&source).map(|_| ()).expect_err("it is not here");
    assert!(
        matches!(&refusal, OpenError::SourceUnavailable(miss) if hole.contains(&miss.needed.start)),
        "{refusal}"
    );
}

/// What `builder` writes, held to the validate-on-save helper as a document
/// this engine wrote from nothing it did not write.
#[track_caller]
fn built(label: &str, builder: tinker_pdf_cos::DocumentBuilder) -> Vec<u8> {
    let bytes = builder.finish();
    written_support::authored(label, &bytes);
    bytes
}

/// `objects`, each with all that stands behind its number, and where each
/// begins.
fn laid_down(objects: &[String]) -> (Vec<u8>, Vec<usize>) {
    let mut bytes = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (index, object) in objects.iter().enumerate() {
        offsets.push(bytes.len());
        bytes.extend_from_slice(format!("{} {object}", index + 1).as_bytes());
    }
    (bytes, offsets)
}

/// All that `doc` has: the rung it opened on, its trailer, its revisions, each
/// object up to `last`, a long one by how it begins, and what was said.
fn all_of(doc: &CosDocument, last: u32) -> (String, Vec<[String; 3]>, Vec<String>) {
    let trailer = spelled(doc, &Object::Dict(doc.trailer().clone()));
    let opened = format!("{:?}, {trailer}, {:?}", doc.ladder_level(), doc.revisions());
    let short = |told: String| format!("{} of {told:.90}", told.len());
    let objects = asked(doc, last).into_iter().map(|told| told.map(short));
    (opened, objects.collect(), told(doc))
}

/// What is read of `bytes` from a source is what is read of them in a buffer.
fn reads_alike(bytes: Vec<u8>, last: u32, of: &str) {
    let buffered = CosDocument::open(bytes.clone()).expect("it opens");
    let streamed = CosDocument::open_source(Arc::new(SliceSource::new(bytes)));
    let streamed = streamed.expect("it opens");
    assert_eq!(all_of(&streamed, last), all_of(&buffered, last), "{of}");
}

/// **Where a window ends says nothing of the file.** What is read from a source
/// is read in as many bytes as are guessed to do and in more where they do not,
/// and they do not where the reader came to the end of them: half of `stream` is
/// a word that is none, half a reference a number, and half a trailer one that
/// says less. So a window is had end at each byte of what tells, for an object,
/// for a table and for a cross-reference stream, and each is what it is in a
/// buffer.
#[test]
fn what_a_window_ends_in_reads_as_it_does_in_a_buffer() {
    let catalog = "0 obj << /Type /Catalog /Pages 2 0 R >> endobj\n".to_string();
    let pages = "0 obj << /Type /Pages /Kids [] /Count 0 >> endobj\n".to_string();
    // As much as no window has that begins before it.
    let past = |window: u64| format!("0 obj ({}) endobj\n", "f".repeat(3 * window as usize));
    let in_a_table = |objects: &[String]| {
        let (mut bytes, offsets) = laid_down(objects);
        let (table, size) = (bytes.len(), offsets.len() + 1);
        let rows = offsets.iter().map(|at| format!("{at:010} 00000 n \n"));
        let end = format!(
            "xref\n0 {size}\n0000000000 65535 f \n{}trailer\n<< /Size {size} /Root 1 0 R >>\n\
             startxref\n{table}\n%%EOF\n",
            rows.collect::<String>()
        );
        bytes.extend_from_slice(end.as_bytes());
        bytes
    };
    let far = past(OBJECT_WINDOW);
    for body in [
        "<< /Length 4 /A (b) >>\nstream\nDATA\nendstream",
        "<< /Length 4 >>stream\r\nDATA\r\nendstream",
        "<< /Length 4 >> stream\rDATA endstream",
        "<< /Length 4 >> stream  \nDATA\nendstream",
        "<< /Length 4 >> stream \t \r\nDATA\nendstream",
        "<< /Length 7 >> stream \t DATA\nendstream",
        "<< /Length 4 >> % one\nstream\nDATA\nendstream",
        "<< /A [1 2 0 R] /B << /C <0a0b> >> >>",
        "[ /Name#20 1.5 -7 true null (a (b) c) ]",
        "2 0 R",
        "2 0 % R\n",
        "12345",
        "-1.25",
        "/Name#20of",
        "(a \\(text\\))",
        "<0a0b0>",
        "true",
    ] {
        for behind in ["\nendobj\n", " endobj ", " % of it\nendobj\n", "\n"] {
            let told = format!("\n{body}{behind}");
            for cut in 0..told.len() + 3 {
                let before = "3 0 obj %";
                let blank = "-".repeat(OBJECT_WINDOW as usize - before.len() - cut);
                let object = format!("0 obj %{blank}{told}");
                let bytes = in_a_table(&[catalog.clone(), pages.clone(), object, far.clone()]);
                reads_alike(bytes, 4, &format!("{cut} of {told:?}"));
            }
        }
    }

    // A table that a window ends in, from its second run of rows on.
    let far = past(XREF_SECTION_WINDOW);
    let info = "/Info << /Title (a title) >> /ID [<01234567> <89abcdef>]";
    let (bytes, offsets) = laid_down(&[catalog.clone(), pages.clone(), far.clone()]);
    let table = bytes.len();
    let rows = 380;
    let first = "0000000000 00000 f \n".repeat(rows - 1);
    let first = format!("0000000000 65535 f \n{first}");
    let entries = offsets.iter().map(|at| format!("{at:010} 00000 n \n"));
    let told = format!(
        "1 3\n{}trailer\n<< /Size {} /Root 1 0 R {info} >>\nstartxref\n{table}\n%%EOF\n",
        entries.collect::<String>(),
        rows + 1
    );
    for cut in 0..told.len() {
        let head = format!("xref\n1000 {rows}\n");
        let blank = XREF_SECTION_WINDOW as usize - head.len() - first.len() - cut;
        let blank = " ".repeat(blank);
        let more = " ".repeat(500);
        let mut bytes = bytes.clone();
        bytes.extend_from_slice(format!("{head}{blank}{first}{told}").as_bytes());
        // The window is not the last of the file.
        let at = bytes.len() - "%%EOF\n".len();
        bytes.splice(at..at, more.bytes());
        reads_alike(bytes, 3, &format!("a table, {cut}"));
    }

    // And the dictionary of a cross-reference stream (7.5.8).
    let (bytes, offsets) = laid_down(&[catalog, pages, far]);
    let table = bytes.len();
    let mut rows = vec![0u8; 6];
    for at in offsets.iter().chain([&table]) {
        rows.push(1);
        rows.extend_from_slice(&u32::try_from(*at).expect("a small file").to_be_bytes());
        rows.push(0);
    }
    let told = format!(
        "\n/Type /XRef /Size 5 /W [1 4 1] /Root 1 0 R {info} /Length {} >> stream\r\n",
        rows.len()
    );
    for cut in 0..told.len() + 3 {
        let before = "4 0 obj << %";
        let blank = "-".repeat(XREF_SECTION_WINDOW as usize - before.len() - cut);
        let mut bytes = bytes.clone();
        bytes.extend_from_slice(format!("{before}{blank}{told}").as_bytes());
        bytes.extend_from_slice(&rows);
        let more = " ".repeat(500);
        let end = format!("\nendstream endobj\nstartxref\n{table}\n{more}%%EOF\n");
        bytes.extend_from_slice(end.as_bytes());
        reads_alike(bytes, 4, &format!("a cross-reference stream, {cut}"));
    }
}
