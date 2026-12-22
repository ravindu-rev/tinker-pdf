//! A document's revisions: how many there are, which bytes each is, and the
//! document as it was at each of them.

mod written_support;

use std::ops::Range;
use std::sync::{Arc, Mutex};

use tinker_pdf_cos::parse::parse_object_at;
use tinker_pdf_cos::{
    pages, ByteSource, CosDocument, CountingSource, DefectKind, Dict, Difference, DifferenceKind,
    DocumentBuilder, DocumentEditor, Encryption, LadderLevel, Name, ObjRef, Object, ObjectChange,
    ObjectChangeKind, PathStep, RevisionChanges, RevisionError, SliceSource, SourceMiss,
    StreamData, Warning, WarningKind, WarningSink, WriteMode, WriteOptions,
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

fn incremental() -> WriteOptions {
    WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    }
}

/// `bytes` saved once more, under a new title.
fn updated(bytes: &[u8]) -> Vec<u8> {
    let mut editor = DocumentEditor::new(opened(bytes));
    let _ = editor.set_title(&format!("Saved over {} bytes", bytes.len()));
    let saved = editor.save(&incremental());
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
        assert_eq!(doc.at_revision(number).err(), Some(none.clone()));
        assert_eq!(doc.roll_back(number).err(), Some(none));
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
    assert_eq!(doc.roll_back(1).err(), Some(RevisionError::NoObjects));
}

/// `bytes` saved under the password `open`.
fn locked_with_open(bytes: &[u8]) -> Vec<u8> {
    let saved = DocumentEditor::new(opened(bytes)).save(&WriteOptions {
        mode: WriteMode::Rewrite,
        encryption: Some(Encryption {
            user_password: "open".to_string(),
            owner_password: String::new(),
            permissions: -1,
            entropy: std::array::from_fn(|byte| byte as u8),
        }),
        ..WriteOptions::default()
    });
    let key = Key::Password("open");
    let locked = Locked {
        bytes: saved.clone(),
        key,
    };
    written_support::authored("a save, locked", locked);
    saved
}

fn unlocked(bytes: &[u8]) -> Arc<CosDocument> {
    let doc = opened(bytes);
    doc.authenticate("open").expect("its password");
    doc
}

/// A revision is unlocked as far as the document is, whose key is its own, and
/// is not where it states another encryption.
#[test]
fn a_revision_is_as_unlocked_as_the_document() {
    let first = locked_with_open(&built(1, false));
    let locked = |bytes: &[u8]| CosDocument::open(bytes.to_vec()).expect("it opens");
    let mut editor = DocumentEditor::new(unlocked(&first));
    let _ = editor.set_title("After");
    let second = editor.save(&incremental());
    let key = Key::Password("open");
    let bytes = second.clone();
    written_support::authored("its update", Locked { bytes, key });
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
    // A save writes the bytes, so a roll back wants them all.
    *source.bytes.lock().expect("not poisoned") = middle..middle + 1;
    assert!(matches!(
        doc.roll_back(1),
        Err(RevisionError::SourceUnavailable(miss)) if miss.needed.contains(&middle)
    ));
    *source.bytes.lock().expect("not poisoned") = 0..0;
    assert_eq!(doc.revision_bytes(1), Ok(&first[..]));
    let editor = doc.roll_back(1).expect("it is all there");
    *source.bytes.lock().expect("not poisoned") = 0..u64::MAX;
    assert!(editor.save(&incremental()) == first, "and stays in hand");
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

// ---- rolled back ----------------------------------------------------------------

/// **A document rolled back to a revision and saved is that revision's bytes**,
/// for every save of every layout, and one edited since is the update that
/// revision would have had: what came after is gone, and the file goes on from
/// there as though no later save had been made.
#[test]
fn a_rolled_back_save_equals_its_revisions_prefix() {
    let rewrite = WriteOptions {
        mode: WriteMode::Rewrite,
        ..WriteOptions::default()
    };
    for (what, first) in [
        ("classic tables", built(2, false)),
        ("cross-reference streams", built(2, true)),
        ("a linearized file", linearized()),
        ("two sections", two_sections()),
        ("a hybrid", hybrid()),
        ("no line after its marker", ending("")),
        ("bytes after its line", ending("\nleft by a mail gateway")),
    ] {
        let mut last = first;
        for saves in 1..=3 {
            let doc = opened(&last);
            assert_eq!(doc.revision_count(), saves, "{what}");
            for number in 1..=saves {
                let what = format!("{what}, revision {number} of {saves}");
                let prefix = doc.revision_bytes(number).expect("it is there");
                let mut editor = doc.roll_back(number).expect("it opens");
                assert_eq!(editor.is_dirty(), prefix.len() < last.len(), "{what}");
                let as_it_was = |editor: &DocumentEditor| {
                    assert!(editor.save(&incremental()) == prefix, "{what}");
                    assert!(editor.save_update(&incremental()).is_empty(), "{what}");
                    assert_eq!(editor.changed_numbers(), [], "{what}");
                };
                as_it_was(&editor);
                let again = DocumentEditor::new(opened(prefix)).save(&rewrite);
                written_support::rewritten(&what, prefix, &again);
                assert!(editor.save(&rewrite) == again, "{what}: rewritten");

                let before = editor.checkpoint();
                let _ = editor.set_title(&format!("Saved over {} bytes", prefix.len()));
                let saved = editor.save(&incremental());
                assert!(saved == updated(prefix), "{what}: edited since");
                let update = editor.save_update(&incremental());
                assert!(saved == [prefix, &update].concat(), "{what}: its update");
                editor.restore(&before);
                as_it_was(&editor);
            }
            last = updated(&last);
        }
    }
}

/// A document the repair scanner rebuilt is one revision, its bytes as they
/// are: rolled back to it and saved, it is not repaired unless it is edited.
#[test]
fn a_repaired_document_rolls_back_to_the_bytes_it_has() {
    let mut lost = updated(&built(1, false));
    while let Some(at) = found(&lost, b"startxref") {
        lost[at] = b'S';
    }
    let doc = opened(&lost);
    assert_eq!(doc.ladder_level(), LadderLevel::Rescan);
    let mut editor = doc.roll_back(1).expect("it opens");
    assert!(!editor.is_dirty() && editor.save(&incremental()) == lost);
    let _ = editor.set_title("Repaired");
    let saved = editor.save(&incremental());
    let repaired = written_support::rewritten("a rebuilt file, edited", &lost, &saved);
    assert_eq!(repaired.ladder_level(), LadderLevel::Trust);
    assert_eq!(pages::collect(&repaired).len(), 1);
}

/// What a rolled back document of an encrypted file is edited to is sealed as
/// that file is, and what came after is not in it at all.
#[test]
fn a_rolled_back_document_is_edited_under_its_own_encryption() {
    let first = locked_with_open(&built(1, false));
    let titled = |mut editor: DocumentEditor, title: &str| {
        let _ = editor.set_title(title);
        assert_eq!(editor.check_save(&incremental()), Ok(()));
        let bytes = editor.save(&incremental());
        let key = Key::Password("open");
        let locked = Locked {
            bytes: bytes.clone(),
            key,
        };
        written_support::authored(title, locked);
        bytes
    };
    let second = titled(DocumentEditor::new(unlocked(&first)), "Taken back");
    let doc = unlocked(&second);
    let editor = doc.roll_back(1).expect("it opens");
    assert!(editor.save(&incremental()) == first);
    let other = titled(editor, "Put instead");
    assert!(other.starts_with(&first) && found(&other, b"Put instead").is_none());
    let changes = unlocked(&other).revision_changes(1, 2);
    let changes = changes.expect("both are open");
    assert_eq!(
        listed(&changes),
        listed(&doc.revision_changes(1, 2).expect("open"))
    );
    // The file's own bytes need no password.
    let locked = opened(&second);
    assert!(locked.roll_back(1).expect("it opens").save(&incremental()) == first);
}

// ---- what changed ---------------------------------------------------------------

/// A file of `objects`, numbered from one, the first the catalog, with `more`
/// in its trailer.
fn file(objects: &[&str], more: &str) -> Vec<u8> {
    let mut file = Hand::new();
    let mut offsets = vec![0];
    for (num, body) in (1..).zip(objects) {
        offsets.push(file.object(num, body));
    }
    let size = offsets.len();
    let table = file.table(
        &[(0, &offsets)],
        &format!("/Size {size} /Root 1 0 R {more}"),
    );
    file.end(table, "\n");
    file.bytes
}

/// `bytes` with an update by hand: each object's new body, or none for one it
/// frees.
fn updated_by_hand(bytes: &[u8], edits: &[(u32, Option<&str>)], trailer: &str) -> Vec<u8> {
    let prev = opened(bytes).revisions()[0].xref_at;
    let mut file = Hand {
        bytes: bytes.to_vec(),
    };
    let placed: Vec<(u32, Option<usize>)> = edits
        .iter()
        .map(|(num, body)| (*num, body.map(|body| file.object(*num, body))))
        .collect();
    let table = file.bytes.len();
    file.push("xref\n");
    for (num, at) in placed {
        file.push(&match at {
            Some(at) => format!("{num} 1\n{at:010} 00000 n \n"),
            None => format!("{num} 1\n0000000000 00001 f \n"),
        });
    }
    file.push(&format!("trailer\n<< {trailer} /Prev {prev} >>\n"));
    file.end(table, "\n");
    file.bytes
}

/// `doc` with the same edits made and saved by the editor.
fn updated_by_editor(doc: &Arc<CosDocument>, edits: &[(u32, Option<&str>)]) -> Vec<u8> {
    let parsed = |text: &str| {
        let mut sink = WarningSink::new();
        let parsed = parse_object_at(text.as_bytes(), 0, doc.names_table(), &mut sink);
        assert!(sink.is_empty(), "{text}: {:?}", sink.take());
        parsed.object
    };
    let mut editor = DocumentEditor::new(Arc::clone(doc));
    for (num, body) in edits {
        let r = ObjRef::new(*num, 0);
        if *num > doc.max_object_number() {
            while editor.upcoming().num <= *num {
                let _ = editor.allocate();
            }
        }
        match body.map(|body| (body, body.split_once("\nstream\n"))) {
            None => editor.delete(r),
            Some((body, None)) => editor.put_stated(r, parsed(body)),
            Some((_, Some((dict, data)))) => {
                let Object::Dict(dict) = parsed(dict) else {
                    panic!("a stream has a dictionary: {dict}");
                };
                let data = data.strip_suffix("\nendstream").expect("whole");
                let data = data.as_bytes().to_vec();
                editor.put_stream_stated(r, StreamData { dict, data });
            }
        }
    }
    editor.save(&incremental())
}

/// What `changes` lists, a line an object: its number, what became of it, and
/// where it parts.
fn listed(changes: &RevisionChanges) -> Vec<String> {
    assert!(changes.exact);
    (changes.objects.iter())
        .map(|ObjectChange { object, kind }| {
            let num = object.num;
            match kind {
                ObjectChangeKind::Added => format!("{num} added"),
                ObjectChangeKind::Removed => format!("{num} removed"),
                ObjectChangeKind::Changed(places) => {
                    format!("{num} changed{}", places_of(places))
                }
            }
        })
        .collect()
}

/// Each place's path and how two values part there.
fn places_of(places: &[Difference]) -> String {
    let mut line = String::new();
    for place in places {
        let path = (place.path.iter())
            .map(|step| match step {
                PathStep::Key(key) => format!("/{}", String::from_utf8_lossy(key)),
                PathStep::Index(at) => format!("/{at}"),
            })
            .collect::<String>();
        let how = match place.kind {
            DifferenceKind::OnlyLeft => "-",
            DifferenceKind::OnlyRight => "+",
            DifferenceKind::Value => "!",
            DifferenceKind::Data => "~",
            other => panic!("another kind: {other:?}"),
        };
        line += &format!(" {how}{path}");
    }
    line
}

/// The same lines for the two revisions the other way round.
fn turned(lines: &[&str]) -> Vec<String> {
    (lines.iter())
        .map(|line| {
            line.split(' ')
                .map(|word| match (word, word.split_at(1)) {
                    ("added", _) => "removed".to_string(),
                    ("removed", _) => "added".to_string(),
                    (_, ("+", path)) => format!("-{path}"),
                    (_, ("-", path)) => format!("+{path}"),
                    _ => word.to_string(),
                })
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect()
}

/// `data` through the ASCII hexadecimal filter.
fn in_hex(data: &str) -> String {
    let hex: String = data.bytes().map(|byte| format!("{byte:02x}")).collect();
    let length = hex.len() + 1;
    format!("<< /Filter /ASCIIHexDecode /Length {length} >>\nstream\n{hex}>\nendstream")
}

/// A stream of `data` as it is.
fn plain(data: &str, more: &str) -> String {
    let length = data.len();
    format!("<< /Length {length} {more}>>\nstream\n{data}\nendstream")
}

/// **The diff lists the objects whose values changed and no other**: not one
/// written again as it was, whatever its spelling, its filter or its key's
/// noise, nor one that names what it named under another number.
#[test]
fn the_value_diff_lists_exactly_the_changed_objects() {
    let (left, right) = ("0 0 m 9 9 l S", "1 1 m 8 8 l S");
    let first = file(
        &[
            "<< /Type /Catalog /Pages 2 0 R /Extra 9 0 R /Told 12 0 R >>",
            "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 5 0 R /Resources << >> >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 100] /Contents 6 0 R /Resources << >> >>",
            &plain(left, ""),
            &plain(right, ""),
            "<< /A 1 /B (ab) /C [1 2 3] /D null /E << /F /G >> >>",
            "[1 2 3]",
            "<< /Same 10 0 R /Other 11 0 R /List 8 0 R >>",
            "<< /Kept [1 (x)] /Round 10 0 R >>",
            "<< /Kept [1 (x)] /Round 11 0 R >>",
            &plain(left, "/Name /Told "),
            "<< /Title (Before) >>",
        ],
        "/Info 13 0 R",
    );
    let (again, told, copied) = (in_hex(right), plain(right, "/Name /Told "), in_hex(left));
    let edits: &[(u32, Option<&str>)] = &[
        // Its contents are a copy of what they were.
        (3, Some("<< /Rotate 90 /Type /Page /Parent 2 0 R /MediaBox [0 0 210 100] /Contents 20 0 R /Resources << >> >>")),
        (5, None),
        // Written again as they were.
        (6, Some(&again)),
        (7, Some("<< /E << /F /#47 >> /C [1.0 2 3] /B <6162> /A 1 >>")),
        (8, Some("[1 2]")),
        // One names a copy, all of it, and one does not; the list it names is
        // still the one it named.
        (9, Some("<< /Same 21 0 R /Other 22 0 R /List 8 0 R >>")),
        (12, Some(&told)),
        (13, Some("<< /Title (After) >>")),
        (20, Some(&copied)),
        (21, Some("<< /Round 21 0 R /Kept [1 (x)] >>")),
        (22, Some("<< /Round 22 0 R /Kept [1 (y)] >>")),
    ];
    let expected = [
        "3 changed !/MediaBox/2 +/Rotate",
        "5 removed",
        "8 changed -/2",
        "9 changed !/Other/Kept/1",
        "12 changed ~",
        "13 changed !/Title",
        "20 added",
        "21 added",
        "22 added",
    ];
    let streams = DocumentEditor::new(opened(&first)).save(&WriteOptions {
        mode: WriteMode::Rewrite,
        object_streams: true,
        ..WriteOptions::default()
    });
    written_support::rewritten("in object streams", &first, &streams);
    let by_hand = updated_by_hand(&first, edits, "/Size 23 /Root 1 0 R /Info 13 0 R");
    let by_editor = updated_by_editor(&opened(&first), edits);
    written_support::rewritten("an update", &first, &by_editor);
    let in_streams = updated_by_editor(&opened(&streams), edits);
    written_support::rewritten("an update of streams", &streams, &in_streams);
    let locked = locked_with_open(&first);
    let under_a_key = updated_by_editor(&unlocked(&locked), edits);
    let of = |bytes: &[u8]| Locked {
        bytes: bytes.to_vec(),
        key: Key::Password("open"),
    };
    written_support::rewritten("an update, locked", of(&locked), of(&under_a_key));
    for (what, doc) in [
        ("an update by hand", opened(&by_hand)),
        ("an update", opened(&by_editor)),
        ("object streams", opened(&in_streams)),
        ("encrypted", unlocked(&under_a_key)),
    ] {
        assert_eq!(doc.revision_count(), 2, "{what}");
        let changes = doc.revision_changes(1, 2).expect("both read");
        assert_eq!(listed(&changes), expected, "{what}");
        assert_eq!(changes.trailer, [], "{what}");
        assert!(!changes.is_unchanged(), "{what}");
        let back = doc.revision_changes(2, 1).expect("both read");
        assert_eq!(listed(&back), turned(&expected), "{what}, turned");
        for number in [1, 2] {
            let changes = doc.revision_changes(number, number).expect("it reads");
            assert!(changes.is_unchanged() && changes.storage.is_empty());
        }
        for (from, to) in [(0, 1), (1, 3)] {
            let refused = doc.revision_changes(from, to);
            assert_eq!(refused, Err(RevisionError::NoSuchRevision), "{what}");
        }
    }

    // Every difference names the object it is in on each side.
    let doc = opened(&by_hand);
    let changes = doc.revision_changes(1, 2).expect("both read");
    let places = |num| match &changes.objects.iter().find(|o| o.object.num == num) {
        Some(ObjectChange {
            kind: ObjectChangeKind::Changed(places),
            ..
        }) => places.iter().map(|p| (p.left, p.right)).collect(),
        other => panic!("{num}: {other:?}"),
    };
    let both = |left, right| (Some(ObjRef::new(left, 0)), Some(ObjRef::new(right, 0)));
    let found: Vec<_> = places(3);
    assert_eq!(found, [both(3, 3), both(3, 3)]);
    let found: Vec<_> = places(9);
    assert_eq!(found, [both(11, 22)]);
}

/// `bytes` with an update by hand that holds its objects in an object stream,
/// `store`, and places them with a cross-reference stream, `store + 1`.
fn updated_in_streams(bytes: &[u8], objects: &[(u32, &str)], store: u32) -> Vec<u8> {
    let prev = opened(bytes).revisions()[0].xref_at;
    let (mut header, mut data) = (String::new(), String::new());
    for (num, body) in objects {
        header += &format!("{num} {} ", data.len());
        data += &format!("{body} ");
    }
    let mut file = Hand {
        bytes: bytes.to_vec(),
    };
    let held = file.object(
        store,
        &format!(
            "<< /Type /ObjStm /N {} /First {} /Length {} >>\nstream\n{header}{data}\nendstream",
            objects.len(),
            header.len(),
            header.len() + data.len(),
        ),
    );
    let table = file.bytes.len();
    let mut rows: Vec<(u32, [u8; 7])> = (0..)
        .zip(objects)
        .map(|(at, (num, _))| (*num, (2, store, at)))
        .chain([
            (store, (1, held as u32, 0)),
            (store + 1, (1, table as u32, 0)),
        ])
        .map(|(num, (kind, field, last))| {
            let [a, b, c, d] = field.to_be_bytes();
            (num, [kind, a, b, c, d, 0, last])
        })
        .collect();
    rows.sort_unstable();
    let index: Vec<String> = rows.iter().map(|(num, _)| format!("{num} 1")).collect();
    file.push(&format!(
        "{} 0 obj\n<< /Type /XRef /Size {} /W [1 4 2] /Index [{}] /Root 1 0 R /Prev {prev} \
         /Length {} >>\nstream\n",
        store + 1,
        store + 2,
        index.join(" "),
        rows.len() * 7
    ));
    for (_, row) in rows {
        file.bytes.extend_from_slice(&row);
    }
    file.push("\nendstream\nendobj\n");
    file.end(table, "\n");
    file.bytes
}

/// The streams a save holds its objects in, and places them with, are told
/// apart from the objects: they are no object's value.
#[test]
fn the_streams_a_save_stores_objects_in_are_told_apart() {
    let first = file(
        &[
            "<< /Type /Catalog /Pages 2 0 R /List 3 0 R >>",
            "<< /Type /Pages /Kids [] /Count 0 >>",
            "[1 2]",
        ],
        "",
    );
    let pages = (2, "<< /Count 0 /Type /Pages /Kids [] >>");
    let second = updated_in_streams(&first, &[pages], 8);
    let third = updated_in_streams(&second, &[pages, (3, "[1 3]"), (4, "(new)")], 8);
    let doc = opened(&third);
    assert_eq!(
        (doc.ladder_level(), doc.warnings()),
        (LadderLevel::Trust, vec![])
    );
    assert_eq!(doc.revision_count(), 3);
    for (from, to, objects) in [
        (1, 2, &[][..]),
        (2, 3, &["3 changed !/1", "4 added"]),
        (1, 3, &["3 changed !/1", "4 added"]),
        (3, 1, &["3 changed !/1", "4 removed"]),
    ] {
        let changes = doc.revision_changes(from, to).expect("both read");
        assert_eq!(listed(&changes), objects, "{from} to {to}");
        assert_eq!(changes.trailer, [], "{from} to {to}");
        let storage: Vec<u32> = changes.storage.iter().map(|r| r.num).collect();
        assert_eq!(storage, [8, 9], "{from} to {to}");
        assert_eq!(changes.is_unchanged(), objects.is_empty());
    }

    // The table places an object where it was, and the stream there was written
    // again without it.
    let lost = updated_in_streams(&second, &[(3, "[1 3]")], 8);
    let changes = opened(&lost).revision_changes(2, 3).expect("both read");
    assert_eq!(listed(&changes), ["2 removed", "3 changed !/1"]);
}

/// What a locked document's strings and streams say cannot be compared, so it
/// is refused, and so is a revision under a key of its own.
#[test]
fn a_locked_document_is_not_compared() {
    let first = locked_with_open(&built(1, false));
    let edits: &[(u32, Option<&str>)] = &[(2, None)];
    let second = updated_by_editor(&unlocked(&first), edits);
    let doc = opened(&second);
    assert_eq!(doc.revision_changes(1, 2), Err(RevisionError::Locked));
    let changes = unlocked(&second).revision_changes(1, 2);
    assert_eq!(listed(&changes.expect("unlocked")), ["2 removed"]);

    // The first save states another first identifier than the update does, so
    // the password opens each of them alone (7.6.4.3).
    let mut other = second.clone();
    let id = found(&other, b"/ID").expect("the first save states one");
    let digit = id + found(&other[id..], b"<").expect("in hexadecimal") + 1;
    other[digit] = if other[digit] == b'0' { b'1' } else { b'0' };
    let doc = unlocked(&other);
    assert_eq!(doc.revision_changes(1, 2), Err(RevisionError::Locked));
}

/// A stream is what a reader reads of it: one whose own bytes no save touched
/// changes with the object that says how long it is, or how it is stored.
#[test]
fn a_stream_changes_with_what_its_dictionary_refers_to() {
    let inner = "0 0 m\nendstream\n9 9 l S";
    let first = file(
        &[
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [] /Count 0 /A 3 0 R /B 4 0 R /C 7 0 R >>",
            &format!("<< /Length 5 0 R >>\nstream\n{inner}\nendstream"),
            "<< /Length 5 /Filter 6 0 R >>\nstream\n6162>\nendstream",
            "5",
            "/ASCIIHexDecode",
            // How long it is says another object too, which stays.
            "<< /Length 8 0 R >>\nstream\nabc\nendstream",
            "3",
        ],
        "",
    );
    let whole = inner.len().to_string();
    let edits: &[(u32, Option<&str>)] = &[(5, Some(&whole)), (6, Some("/ASCII85Decode"))];
    let second = updated_by_hand(&first, edits, "/Size 9 /Root 1 0 R");
    let doc = opened(&second);
    let changes = doc.revision_changes(1, 2).expect("both read");
    assert_eq!(
        listed(&changes),
        ["3 changed ~", "4 changed ~", "5 changed !", "6 changed !"]
    );
}

/// The trailer is compared as an object is, but for what each save says there
/// of itself.
#[test]
fn the_trailers_are_compared_without_what_a_save_says_of_itself() {
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [] /Count 0 >>",
        "<< /Title (Told) >>",
    ];
    let first = file(&objects, "/ID [<01> <02>] /Info 3 0 R /Own (kept)");
    // The catalog is a copy of what it was, and a key of the file's own is new.
    let edits: &[(u32, Option<&str>)] = &[(4, Some(objects[0]))];
    let more = "/Size 5 /Root 4 0 R /ID [<01> <03>] /More 2 0 R";
    let doc = opened(&updated_by_hand(&first, edits, more));
    let changes = doc.revision_changes(1, 2).expect("both read");
    assert_eq!(listed(&changes), ["4 added"]);
    assert_eq!(places_of(&changes.trailer), " +/More");

    // A save of nothing changes nothing, though it states a new identifier.
    let again = "/Size 4 /Root 1 0 R /ID [<01> <04>]";
    let doc = opened(&updated_by_hand(&first, &[], again));
    let changes = doc.revision_changes(1, 2).expect("both read");
    assert!(changes.is_unchanged(), "{changes:?}");

    // And one that names another information dictionary changes the trailer.
    let edits: &[(u32, Option<&str>)] = &[(3, None), (4, Some("<< /Title (New) >>"))];
    let more = "/Size 5 /Root 1 0 R /Info 4 0 R";
    let doc = opened(&updated_by_hand(&first, edits, more));
    let changes = doc.revision_changes(1, 2).expect("both read");
    assert_eq!(listed(&changes), ["3 removed", "4 added"]);
    assert_eq!(places_of(&changes.trailer), " !/Info/Title");
}

/// An object listed for more places than are told is told of the first by
/// their paths, and a list that lost its head parts at each of them.
#[test]
fn an_object_that_parts_everywhere_is_told_of_so_many_places() {
    let numbers = |from: u32, to: u32| {
        let items: Vec<String> = (from..to).map(|n| n.to_string()).collect();
        format!("[{}]", items.join(" "))
    };
    let first = file(
        &[
            "<< /Type /Catalog /Pages 2 0 R /List 3 0 R >>",
            "<< /Type /Pages /Kids [] /Count 0 >>",
            &numbers(0, 5000),
        ],
        "",
    );
    let list = numbers(1, 5000);
    let edits: &[(u32, Option<&str>)] = &[(3, Some(&list))];
    let doc = opened(&updated_by_hand(&first, edits, "/Size 4 /Root 1 0 R"));
    let changes = doc.revision_changes(1, 2).expect("both read");
    let [ObjectChange {
        object,
        kind: ObjectChangeKind::Changed(places),
    }] = &changes.objects[..]
    else {
        panic!("one object: {changes:?}");
    };
    assert_eq!(object.num, 3);
    assert_eq!(places.len(), tinker_pdf_cos::limits::MAX_OBJECT_DIFFERENCES);
    assert!(changes.exact, "each was compared");
}

/// A streamed document is compared whole, and a source that cannot supply it
/// says which bytes it wanted: what is missing is never what changed.
#[test]
fn a_streamed_document_is_compared_whole_or_not_at_all() {
    let first = built(200, false);
    let second = updated(&first);
    let source = Arc::new(Lost {
        source: SliceSource::new(second.clone()),
        bytes: Mutex::new(0..0),
    });
    let doc = CosDocument::open_source(source.clone()).expect("it opens");
    let middle = first.len() as u64 / 3;
    *source.bytes.lock().expect("not poisoned") = middle..middle + 1;
    let missed = doc.revision_changes(1, 2).expect_err("it is not all there");
    let RevisionError::SourceUnavailable(miss) = missed else {
        panic!("another refusal: {missed:?}");
    };
    assert!(miss.needed.contains(&middle), "{miss:?}");
    *source.bytes.lock().expect("not poisoned") = 0..0;
    let buffered = opened(&second).revision_changes(1, 2);
    assert_eq!(listed(buffered.as_ref().expect("both read")).len(), 1);
    assert_eq!(doc.revision_changes(1, 2), buffered);
}

/// A generator of small numbers, the same on every run.
struct Dice(u64);

impl Dice {
    fn below(&mut self, sides: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % sides
    }
}

/// A value of `dice`'s choosing: a number, a reference to one of eight objects
/// or to none, null, or an array or a dictionary of more.
fn thrown(dice: &mut Dice, depth: u32) -> String {
    match dice.below(if depth == 0 { 6 } else { 9 }) {
        0 => "null".to_string(),
        1 | 2 => dice.below(2).to_string(),
        3..=5 => format!("{} 0 R", 3 + dice.below(9)),
        6 | 7 => {
            let items: Vec<String> = (0..dice.below(3))
                .map(|_| thrown(dice, depth - 1))
                .collect();
            format!("[{}]", items.join(" "))
        }
        _ => {
            let mut entries = String::new();
            for key in ["/A", "/B"] {
                if dice.below(3) > 0 {
                    entries += &format!("{key} {} ", thrown(dice, depth - 1));
                }
            }
            format!("<< {entries}>>")
        }
    }
}

/// Which pairs of objects say the same by the plainest reading of the rule:
/// taken all to, until a round finds none that part.
struct Said<'d> {
    older: &'d CosDocument,
    newer: &'d CosDocument,
    alike: std::collections::BTreeMap<(u32, u32), bool>,
}

impl Said<'_> {
    fn of<'d>(older: &'d CosDocument, newer: &'d CosDocument) -> Said<'d> {
        // Past every number the graphs name.
        let numbers = || 0..13;
        let mut said = Said {
            older,
            newer,
            alike: numbers()
                .flat_map(|one| numbers().map(move |other| ((one, other), true)))
                .collect(),
        };
        loop {
            let parted: Vec<(u32, u32)> = (said.alike.iter())
                .filter(|(_, alike)| **alike)
                .map(|(pair, _)| *pair)
                .filter(|pair| !said.pair(*pair))
                .collect();
            if parted.is_empty() {
                return said;
            }
            for pair in parted {
                said.alike.insert(pair, false);
            }
        }
    }

    fn pair(&self, (one, other): (u32, u32)) -> bool {
        let one = self.older.get(ObjRef::new(one, 0)).expect("a read");
        let other = self.newer.get(ObjRef::new(other, 0)).expect("a read");
        self.values(&one, &other)
    }

    /// `value` with the references that lead to it followed: the last of
    /// them, and what it names.
    fn end(doc: &CosDocument, value: &Object) -> (Option<u32>, Object) {
        let (mut last, mut value) = (None, value.clone());
        for _ in 0..40 {
            match value {
                Object::Ref(r) => {
                    last = Some(r.num);
                    value = (*doc.get(r).expect("a read")).clone();
                }
                _ => return (last, value),
            }
        }
        (None, Object::Null)
    }

    fn values(&self, one: &Object, other: &Object) -> bool {
        if let (Object::Ref(one), Object::Ref(other)) = (one, other) {
            if one.num == other.num {
                return true;
            }
        }
        let ((first, one), (second, other)) =
            (Said::end(self.older, one), Said::end(self.newer, other));
        match (first, second) {
            // What a number names in both is its own change; null is none.
            _ if one.is_null() || other.is_null() => one.is_null() && other.is_null(),
            (Some(first), Some(second)) if first == second => true,
            (Some(first), Some(second)) => self.alike[&(first, second)],
            _ => self.written(&one, &other),
        }
    }

    /// Two values in place, or one in place and what an object holds.
    fn written(&self, one: &Object, other: &Object) -> bool {
        match (one, other) {
            (Object::Array(ours), Object::Array(theirs)) => {
                ours.len() == theirs.len()
                    && (ours.iter().zip(theirs)).all(|(one, other)| self.values(one, other))
            }
            (Object::Dict(ours), Object::Dict(theirs)) => [&b"A"[..], b"B"].iter().all(|key| {
                let null = &Object::Null;
                let one = ours.get(self.older.intern(key)).unwrap_or(null);
                let other = theirs.get(self.newer.intern(key)).unwrap_or(null);
                self.values(one, other)
            }),
            _ => one == other,
        }
    }
}

/// **Whatever a save makes of a graph, the diff lists what the plainest
/// reading of the rule does**, over many small graphs full of rings,
/// references to nothing and references that move.
#[test]
fn a_diff_of_any_graph_is_what_the_rule_says() {
    let mut dice = Dice(0x5eed_1234_9876_abcd);
    let (mut listed_in_all, mut unlisted) = (0, 0);
    for round in 0..600 {
        let mut bodies = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [] /Count 0 >>".to_string(),
        ];
        bodies.extend((3..10).map(|_| thrown(&mut dice, 2)));
        let first = file(&bodies.iter().map(String::as_str).collect::<Vec<_>>(), "");
        let edits: Vec<(u32, Option<String>)> = (3..11)
            .filter_map(|num| match dice.below(8) {
                0..=2 => None,
                3 => Some((num, None)),
                4 | 5 => Some((num, Some(thrown(&mut dice, 2)))),
                // Another's value, so that references to either may move.
                _ => {
                    let other = 2 + dice.below(7) as usize;
                    Some((num, Some(bodies[other].clone())))
                }
            })
            .collect();
        let edits: Vec<(u32, Option<&str>)> = (edits.iter())
            .map(|(num, body)| (*num, body.as_deref()))
            .collect();
        let doc = opened(&updated_by_hand(&first, &edits, "/Size 11 /Root 1 0 R"));
        for (from, to) in [(1, 2), (2, 1)] {
            let (older, newer) = (doc.at_revision(from), doc.at_revision(to));
            let (older, newer) = (older.expect("it opens"), newer.expect("it opens"));
            let said = Said::of(&older, &newer);
            let expected: Vec<u32> = (0..=older.max_object_number().max(newer.max_object_number()))
                .filter(|num| !said.pair((*num, *num)))
                .collect();
            let changes = doc.revision_changes(from, to).expect("both read");
            let found: Vec<u32> = changes.objects.iter().map(|o| o.object.num).collect();
            assert_eq!(
                found,
                expected,
                "round {round}, {from} to {to}: {}",
                String::from_utf8_lossy(doc.bytes())
            );
            listed_in_all += found.len();
            unlisted += edits.len() - found.len().min(edits.len());
        }
    }
    // The graphs are neither all alike nor all apart.
    assert!(
        listed_in_all > 1000 && unlisted > 1000,
        "{listed_in_all}, {unlisted}"
    );
}
