//! A document's revisions: how many there are, and which bytes each is.

mod written_support;

use std::ops::Range;
use std::sync::Arc;

use tinker_pdf_cos::{
    CosDocument, DefectKind, DocumentBuilder, DocumentEditor, LadderLevel, ObjRef, WarningKind,
    WriteMode, WriteOptions,
};
use written_support::Expected;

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
    assert_eq!(doc.revision_range(0), None);
    assert_eq!(doc.revision_range(doc.revision_count() + 1), None);
    assert_eq!(doc.revision_range(u32::MAX), None);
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
