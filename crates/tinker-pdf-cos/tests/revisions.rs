//! A document's revisions: how many there are, which bytes each is, and the
//! document as it was at each of them.

mod written_support;

use std::ops::Range;
use std::sync::{Arc, Mutex};

use tinker_pdf_cos::{
    pages, ByteSource, CosDocument, CountingSource, DefectKind, Dict, DocumentBuilder,
    DocumentEditor, Encryption, LadderLevel, Name, ObjRef, Object, RevisionError, SliceSource,
    SourceMiss, Warning, WarningKind, WriteMode, WriteOptions,
};
use written_support::{Expected, Key, Locked};

/// `count` pages, each its own width.
fn built(count: u32, object_streams: bool) -> Vec<u8> {
    let mut builder = DocumentBuilder::new();
    for page in 0..count {
        builder.add_page(100.0 + f64::from(page), 100.0, |_| {});
    }
    let bytes = builder.finish();
    written_support::authored("the first save", &bytes);
    if !object_streams {
        return bytes;
    }
    let saved = DocumentEditor::new(opened(&bytes)).save(&WriteOptions {
        mode: WriteMode::Rewrite,
        object_streams: true,
        ..WriteOptions::default()
    });
    written_support::authored("the first save, in object streams", &saved);
    saved
}

/// The same laid out for its first page to arrive first (Annex F).
fn linearized() -> Vec<u8> {
    let saved = DocumentEditor::new(opened(&built(3, false))).save(&WriteOptions {
        mode: WriteMode::Rewrite,
        linearize: true,
        ..WriteOptions::default()
    });
    written_support::authored("the first save, linearized", &saved);
    saved
}

fn opened(bytes: &[u8]) -> Arc<CosDocument> {
    Arc::new(CosDocument::open(bytes.to_vec()).expect("it opens"))
}

/// `bytes` saved once more, under a new title.
fn updated(bytes: &[u8]) -> Vec<u8> {
    let mut editor = DocumentEditor::new(opened(bytes));
    let _ = editor.set_title(&format!("Saved over {} bytes", bytes.len()));
    let saved = editor.save(&WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    });
    assert!(saved.starts_with(bytes), "an update appends");
    if found(bytes, b"/Linearized").is_none() {
        written_support::rewritten("an update", bytes, &saved);
        return saved;
    }
    // What the file states of its layout is of the length it had, which is how
    // a reader knows it for an ordinary file now (Table F.1).
    written_support::expecting(
        "an update of a linearized file",
        &saved,
        &["/L", "/T"].map(|entry| Expected::Defect(DefectKind::LinearizedParameterWrong { entry })),
    );
    saved
}

/// Where `needle` first occurs.
fn found(bytes: &[u8], needle: &[u8]) -> Option<usize> {
    bytes
        .windows(needle.len())
        .position(|window| window == needle)
}

/// Every revision's bytes, in order.
fn ranges(doc: &CosDocument) -> Vec<Range<u64>> {
    let ranges: Vec<Range<u64>> = (1..=doc.revision_count())
        .map(|number| doc.revision_range(number).expect("counted"))
        .collect();
    for number in [0, doc.revision_count() + 1, u32::MAX] {
        let none = RevisionError::NoSuchRevision;
        assert_eq!(doc.revision_range(number), Err(none.clone()));
        assert_eq!(doc.revision_bytes(number), Err(none.clone()));
        assert_eq!(doc.at_revision(number).err(), Some(none));
    }
    ranges
}

/// The ranges between the lengths a file had after each save.
fn between(lengths: &[usize]) -> Vec<Range<u64>> {
    let mut start = 0;
    let mut ranges = Vec::new();
    for length in lengths {
        ranges.push(start..*length as u64);
        start = *length as u64;
    }
    ranges
}

/// **A file saved again and again holds a revision for each save, of exactly
/// the bytes that save wrote**, whatever its first save laid out: classic
/// tables, cross-reference streams, or two sections around a first page.
#[test]
fn revisions_are_counted_with_their_ranges() {
    for (what, first) in [
        ("classic tables", built(2, false)),
        ("cross-reference streams", built(2, true)),
        ("a linearized file", linearized()),
    ] {
        let mut bytes = first;
        let mut lengths = vec![bytes.len()];
        for saves in 1..=5 {
            let doc = opened(&bytes);
            assert_eq!(doc.ladder_level(), LadderLevel::Trust, "{what}, {saves}");
            assert_eq!(doc.revision_count(), saves, "{what}, saved {saves} times");
            assert_eq!(ranges(&doc), between(&lengths), "{what}, {saves} saves");
            bytes = updated(&bytes);
            lengths.push(bytes.len());
        }
    }
}

/// Everything a document holds: each number's object, a stream's data with
/// it, the trailer, how many pages it has, and what opening it met.
type Held = (
    Vec<(ObjRef, Arc<Object>, Option<Vec<u8>>)>,
    Dict,
    usize,
    Vec<Warning>,
);

fn held(doc: &CosDocument) -> Held {
    let objects = (0..=doc.max_object_number())
        .map(|num| {
            let at = ObjRef::new(num, 0);
            let object = doc.get(at).expect("a read");
            let data = object.as_stream();
            let data = data.map(|_| doc.stream_decoded(at).expect("its data reads"));
            (at, object, data)
        })
        .collect();
    let pages = pages::collect(doc).len();
    (objects, doc.trailer().clone(), pages, doc.warnings())
}

/// **Revision n is the file's own bytes up to where that save ended, and the
/// document opened as of it is the one those bytes were**, for every save of
/// every layout.
#[test]
fn revision_n_is_its_prefix() {
    for (what, first) in [
        ("classic tables", built(2, false)),
        ("cross-reference streams", built(2, true)),
        ("a linearized file", linearized()),
        ("two sections", two_sections()),
        ("a hybrid", hybrid()),
    ] {
        let mut saves = vec![first];
        for _ in 0..4 {
            saves.push(updated(saves.last().expect("the first")));
        }
        let doc = opened(saves.last().expect("the last"));
        assert_eq!(doc.revision_count() as usize, saves.len());
        for (number, save) in (1..).zip(&saves) {
            let bytes = doc.revision_bytes(number).expect("it is there");
            assert!(bytes == &save[..], "{what}: revision {number}");
            let then = doc.at_revision(number).expect("it opens");
            assert!(then.bytes() == &save[..], "{what}: opened at {number}");
            assert_eq!(then.revision_count(), number, "{what}: opened at {number}");
            assert_eq!(then.ladder_level(), LadderLevel::Trust, "{what}, {number}");
            assert_eq!(held(&then), held(&opened(save)), "{what}, {number}");
        }
    }
}

/// Bytes past the last revision are none's, and the last revision is without
/// them.
#[test]
fn a_revision_leaves_out_what_follows_the_last() {
    let first = ending("\r\nleft by a mail gateway");
    let doc = opened(&first);
    let ends = first.len() - "left by a mail gateway".len();
    assert_eq!(doc.revision_bytes(1), Ok(&first[..ends]));
    let then = doc.at_revision(1).expect("it opens");
    assert_eq!(then.bytes(), &first[..ends]);
}

/// A save that wrote no object is no document, and says so.
#[test]
fn a_revision_of_no_objects_does_not_open() {
    let mut file = Hand::new();
    let nothing = file.table(&[(0, &[0])], "/Size 1");
    file.end(nothing, "\n");
    let ends = file.bytes.len();
    let catalog = file.object(1, "<< /Type /Catalog /Pages 2 0 R >>");
    let pages = file.object(2, "<< /Type /Pages /Kids [] /Count 0 >>");
    let table = file.table(
        &[(1, &[catalog, pages])],
        &format!("/Size 3 /Root 1 0 R /Prev {nothing}"),
    );
    file.end(table, "\n");
    let doc = opened(&file.bytes);
    assert_eq!(doc.revision_bytes(1), Ok(&file.bytes[..ends]));
    assert_eq!(doc.revision_bytes(2), Ok(&file.bytes[..]));
    assert_eq!(doc.at_revision(1).err(), Some(RevisionError::NoObjects));
}

/// A revision is unlocked as far as the document is, whose key is its own, and
/// is not where it states another encryption.
#[test]
fn a_revision_is_as_unlocked_as_the_document() {
    let first = DocumentEditor::new(opened(&built(1, false))).save(&WriteOptions {
        mode: WriteMode::Rewrite,
        encryption: Some(Encryption {
            user_password: "open".to_string(),
            owner_password: String::new(),
            permissions: -1,
            entropy: std::array::from_fn(|byte| byte as u8),
        }),
        ..WriteOptions::default()
    });
    let locked = |bytes: &[u8]| CosDocument::open(bytes.to_vec()).expect("it opens");
    let unlocked = |bytes: &[u8]| {
        let doc = locked(bytes);
        doc.authenticate("open").expect("its password");
        Arc::new(doc)
    };
    let mut editor = DocumentEditor::new(unlocked(&first));
    let _ = editor.set_title("After");
    let second = editor.save(&WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    });
    for (what, bytes) in [("the first save, locked", &first), ("its update", &second)] {
        let key = Key::Password("open");
        let bytes = bytes.clone();
        written_support::authored(what, Locked { bytes, key });
    }
    let title = |doc: &CosDocument| {
        let info = doc.resolve_key(doc.trailer(), Name::INFO);
        let info = info.as_dict().cloned().unwrap_or_default();
        info.get_string(doc.intern(b"Title"))
            .map(|title| title.bytes.clone())
    };
    let doc = unlocked(&second);
    assert_eq!(title(&doc).as_deref(), Some(&b"After"[..]));
    let then = doc.at_revision(1).expect("it opens");
    assert_eq!(then.auth_level(), doc.auth_level());
    assert_eq!(held(&then), held(&unlocked(&first)));

    let still = locked(&second).at_revision(1).expect("it opens");
    assert_eq!(still.auth_level(), locked(&first).auth_level());
    assert_ne!(still.auth_level(), doc.auth_level());

    // The first save's identifier, which a key may be made with (7.6.4.3), is
    // here another's.
    let mut other = second.clone();
    let id = found(&other, b"/ID").expect("the first save states one");
    let digit = id + found(&other[id..], b"<").expect("in hexadecimal") + 1;
    other[digit] = if other[digit] == b'0' { b'1' } else { b'0' };
    let then = unlocked(&other).at_revision(1).expect("it opens");
    assert_eq!(then.auth_level(), locked(&first).auth_level());
}

/// A revision of a streamed document is read from its source as it is needed,
/// no further than it reaches.
#[test]
fn a_revision_of_a_streamed_document_is_streamed() {
    for (what, first) in [
        ("classic tables", built(60, false)),
        ("a linearized file", linearized()),
    ] {
        let second = updated(&first);
        let source = Arc::new(CountingSource::new(SliceSource::new(second.clone())));
        let doc = CosDocument::open_source(source.clone()).expect("it opens");
        assert_eq!(doc.revision_count(), 2, "{what}");
        assert_eq!(ranges(&doc), between(&[first.len(), second.len()]));
        source.reset();
        let then = doc.at_revision(1).expect("it opens");
        assert!(then.is_streamed() && !then.whole_file_fetched(), "{what}");
        assert!(then.bytes() == &first[..], "{what}");
        assert!(!source.touched(&(first.len() as u64..u64::MAX)), "{what}");
        assert_eq!(held(&then).0, held(&opened(&first)).0, "{what}");
        assert!(!doc.whole_file_fetched(), "{what}");
        assert_eq!(doc.revision_bytes(1), Ok(&first[..]), "{what}");
        assert!(doc.whole_file_fetched(), "its bytes are the document's own");
        // In hand, it is opened from there.
        source.reset();
        let then = doc.at_revision(1).expect("it opens");
        assert!(then.bytes() == &first[..] && source.reads() == 0, "{what}");
    }
}

/// A source that stops answering for some of its bytes.
struct Lost {
    source: SliceSource,
    bytes: Mutex<Range<u64>>,
}

impl ByteSource for Lost {
    fn len(&self) -> u64 {
        self.source.len()
    }

    fn read(&self, range: Range<u64>) -> Result<Arc<[u8]>, SourceMiss> {
        let lost = self.bytes.lock().expect("not poisoned").clone();
        match range.start < lost.end && lost.start < range.end {
            true => Err(SourceMiss::at(range)),
            false => self.source.read(range),
        }
    }
}

/// A source that cannot supply a revision's bytes says which it wanted, and
/// once it can the revision is there: a miss is never an answer.
#[test]
fn a_revision_whose_bytes_are_missing_says_which() {
    let first = built(200, false);
    let second = updated(&first);
    let source = Arc::new(Lost {
        source: SliceSource::new(second.clone()),
        bytes: Mutex::new(0..0),
    });
    let doc = CosDocument::open_source(source.clone()).expect("it opens");
    // Bytes no open reads: the middle of the first save's pages.
    let middle = first.len() as u64 / 3;
    *source.bytes.lock().expect("not poisoned") = middle..middle + 1;
    let missed = doc.revision_bytes(1).expect_err("it is not all there");
    let RevisionError::SourceUnavailable(miss) = missed else {
        panic!("another refusal: {missed:?}");
    };
    assert!(miss.needed.contains(&middle), "{miss:?}");
    *source.bytes.lock().expect("not poisoned") = 0..1;
    assert!(matches!(
        doc.at_revision(1),
        Err(RevisionError::SourceUnavailable(_))
    ));
    *source.bytes.lock().expect("not poisoned") = 0..0;
    assert_eq!(doc.revision_bytes(1), Ok(&first[..]));
}

/// A linearized file opened from its head is one revision, which ends with its
/// last line as it does opened from a buffer.
#[test]
fn a_linearized_file_opened_from_its_head_is_one_revision() {
    let first = linearized();
    let doc = CosDocument::open_source(Arc::new(SliceSource::new(first.clone())));
    let doc = doc.expect("it opens");
    assert!(doc.first_page_end().is_some(), "from its head");
    assert_eq!(ranges(&doc), between(&[first.len()]));
    assert_eq!(doc.revision_bytes(1), Ok(&first[..]));
    assert_eq!(held(&doc.at_revision(1).expect("it opens")).0, held(&doc).0);
}

/// A file written by hand, its offsets kept as it grows.
struct Hand {
    bytes: Vec<u8>,
}

impl Hand {
    fn new() -> Hand {
        Hand {
            bytes: b"%PDF-1.7\n".to_vec(),
        }
    }

    /// Writes object `num`, and says where.
    fn object(&mut self, num: u32, body: &str) -> usize {
        let at = self.bytes.len();
        self.push(&format!("{num} 0 obj\n{body}\nendobj\n"));
        at
    }

    fn push(&mut self, text: &str) {
        self.bytes.extend_from_slice(text.as_bytes());
    }

    /// A classic section of the runs `(first, offsets)`, and says where; the
    /// trailer is `trailer`, and nothing after it is written.
    fn table(&mut self, runs: &[(u32, &[usize])], trailer: &str) -> usize {
        let at = self.bytes.len();
        self.push("xref\n");
        for (first, offsets) in runs {
            self.push(&format!("{first} {}\n", offsets.len()));
            for (nth, offset) in offsets.iter().enumerate() {
                match *first as usize + nth {
                    0 => self.push("0000000000 65535 f \n"),
                    _ => self.push(&format!("{offset:010} 00000 n \n")),
                }
            }
        }
        self.push(&format!("trailer\n<< {trailer} >>\n"));
        at
    }

    fn end(&mut self, startxref: usize, marker: &str) {
        self.push(&format!("startxref\n{startxref}\n%%EOF{marker}"));
    }
}

/// A one-page file laid out as Annex F lays one: the first page's objects and
/// their section, which ends in an `%%EOF` of its own as F.3.4 lets it, then
/// the others and theirs.
fn two_sections() -> Vec<u8> {
    let mut file = Hand::new();
    let page = file.object(
        3,
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Resources << >> >>",
    );
    let front = file.table(&[(3, &[page])], "/Size 4 /Root 1 0 R /Prev 0000000000");
    file.end(0, "\n");
    let catalog = file.object(1, "<< /Type /Catalog /Pages 2 0 R >>");
    let pages = file.object(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>");
    let main = file.table(&[(0, &[0, catalog, pages])], "/Size 3");
    file.end(front, "\n");
    let at = found(&file.bytes, b"/Prev 0000000000").expect("it was written");
    let stated = format!("/Prev {main:010}");
    file.bytes[at..at + stated.len()].copy_from_slice(stated.as_bytes());
    file.bytes
}

/// A one-page file whose table names a cross-reference stream too (7.5.8.4),
/// which alone places the page's object.
fn hybrid() -> Vec<u8> {
    let mut file = Hand::new();
    let catalog = file.object(1, "<< /Type /Catalog /Pages 2 0 R >>");
    let pages = file.object(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>");
    let page = file.object(
        3,
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Resources << >> >>",
    );
    let stream = file.bytes.len();
    file.push("4 0 obj\n<< /Type /XRef /Size 5 /W [1 4 2] /Index [3 2] /Length 14 >>\nstream\n");
    for offset in [page, stream] {
        file.bytes.push(1);
        file.bytes.extend_from_slice(&(offset as u32).to_be_bytes());
        file.bytes.extend_from_slice(&[0, 0]);
    }
    file.push("\nendstream\nendobj\n");
    let table = file.table(
        &[(0, &[0, catalog, pages])],
        &format!("/Size 5 /Root 1 0 R /XRefStm {stream}"),
    );
    file.end(table, "\n");
    file.bytes
}

/// A one-page file ending in `marker` after its `%%EOF`.
fn ending(marker: &str) -> Vec<u8> {
    let mut file = Hand::new();
    let catalog = file.object(1, "<< /Type /Catalog /Pages 2 0 R >>");
    let pages = file.object(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>");
    let page = file.object(
        3,
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Resources << >> >>",
    );
    let table = file.table(&[(0, &[0, catalog, pages, page])], "/Size 4 /Root 1 0 R");
    file.end(table, marker);
    file.bytes
}

/// A revision is not a section: a linearized file's two are one, and a hybrid
/// table's stream is the table's.
#[test]
fn sections_written_together_are_one_revision() {
    for (what, first) in [("two sections", two_sections()), ("a hybrid", hybrid())] {
        let doc = opened(&first);
        assert_eq!(doc.ladder_level(), LadderLevel::Trust, "{what}");
        assert!(doc.warnings().is_empty(), "{what}: {:?}", doc.warnings());
        assert!(!doc.get(ObjRef::new(3, 0)).expect("a read").is_null());
        assert_eq!(ranges(&doc), between(&[first.len()]), "{what}");
        let second = updated(&first);
        let third = updated(&second);
        let lengths = [first.len(), second.len(), third.len()];
        assert_eq!(
            ranges(&opened(&third)),
            between(&lengths),
            "{what}, updated"
        );
    }
}

/// A revision ends with the line its `%%EOF` is on, whichever way that line
/// ends, and what follows the last one is none's.
#[test]
fn a_revision_ends_with_its_last_line() {
    for (marker, ends) in [
        ("\n", 1),
        ("\r\n", 2),
        ("\r", 1),
        ("", 0),
        ("\n\n", 1),
        ("\n\r\n", 1),
        ("\r\n\0\0\0\0", 2),
        ("\nleft by a mail gateway", 1),
        (" ", 0),
    ] {
        let first = ending(marker);
        let end = first.len() - marker.len() + ends;
        let doc = opened(&first);
        assert_eq!(ranges(&doc), between(&[end]), "{marker:?}");
        // What is between it and an update is the update's, but for the line
        // feed an update gives a file that ends without one.
        let second = updated(&first);
        let end = end + usize::from(matches!(marker, "" | "\r"));
        assert_eq!(
            ranges(&opened(&second)),
            between(&[end, second.len()]),
            "{marker:?}"
        );
    }
}

/// A chain that breaks ends the count there, and a file no section of which
/// reads is one revision to its last byte; each says so.
#[test]
fn a_chain_that_breaks_ends_the_count() {
    let first = built(1, false);
    let second = updated(&first);
    let third = updated(&second);
    let doc = opened(&third);
    let older = doc.revisions()[1].xref_at;
    assert_eq!(doc.revision_count(), 3);

    // The newest section names one where there is none.
    let mut broken = third.clone();
    let stated = format!("/Prev {older}");
    let at = broken
        .windows(stated.len())
        .rposition(|window| window == stated.as_bytes())
        .expect("the newest section names the one before");
    broken[at + stated.len() - 1] ^= 1;
    let doc = opened(&broken);
    assert_eq!(ranges(&doc), between(&[third.len()]));
    assert!(doc
        .warnings()
        .iter()
        .any(|warning| warning.kind == WarningKind::XrefUnreadable));

    // None of them does.
    let mut lost = third.clone();
    while let Some(at) = found(&lost, b"startxref") {
        lost[at] = b'S';
    }
    lost.extend_from_slice(b"and more");
    let doc = opened(&lost);
    assert_eq!(doc.ladder_level(), LadderLevel::Rescan);
    assert_eq!(ranges(&doc), between(&[lost.len()]));
}
