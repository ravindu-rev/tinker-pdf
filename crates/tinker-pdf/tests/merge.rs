//! Documents merged through the facade (`docs/design/merge.md`): what a page
//! of either says of others still says the same.

mod written_support;

use std::collections::HashSet;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use tinker_pdf::{
    ByteSource, Document, DocumentEditor, Merge, MergeError, ObjRef, OutlineItem, SliceSource,
    SourceMiss, WriteMode, WriteOptions, CHUNK_SIZE,
};
use tinker_pdf_cos::{Dict, Object, Resolve, StreamData};

/// `objects` as a file of its own, numbered from one, the first the catalog.
fn file(objects: &[&str]) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (index, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", index + 1).as_bytes());
    }
    let xref = out.len();
    let size = objects.len() + 1;
    out.extend_from_slice(format!("xref\n0 {size}\n0000000000 65535 f \n").as_bytes());
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    let trailer = format!("trailer\n<< /Size {size} /Root 1 0 R >>\n");
    out.extend_from_slice(format!("{trailer}startxref\n{xref}\n%%EOF\n").as_bytes());
    out
}

fn opened(bytes: &[u8]) -> Document {
    Document::open(bytes).expect("the fixture opens")
}

/// The committed document `name`.
fn fixture(name: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testdata");
    std::fs::read(path.join(name)).expect("the fixture is there")
}

/// `editor` saved as `mode` says.
fn saved(editor: &DocumentEditor, mode: WriteMode) -> Vec<u8> {
    editor.save(&WriteOptions {
        mode,
        ..WriteOptions::default()
    })
}

/// `editor`, made over `input`, saved both ways, each save held and reopened.
fn saves(label: &str, input: &[u8], editor: &DocumentEditor) -> Vec<(WriteMode, Document)> {
    [WriteMode::Incremental, WriteMode::Rewrite]
        .into_iter()
        .map(|mode| {
            let label = format!("{label}, {mode:?}");
            let input = written_support::Handed::from(input).with_copies(editor.copies());
            let doc = written_support::rewritten(&label, input, saved(editor, mode));
            (mode, doc)
        })
        .collect()
}

/// `sources` put into the document `first` holds, each at its index, and the
/// result saved both ways.
fn merged(label: &str, first: &[u8], sources: &[(&Document, u32)]) -> Vec<(WriteMode, Document)> {
    let doc = opened(first);
    let mut editor = doc.editor();
    let mut merge = Merge::new(&mut editor);
    for (source, at) in sources {
        let pages = merge.insert(source, *at).expect("it is put in");
        assert_eq!(pages, *at..*at + source.page_count(), "{label}");
    }
    merge.finish();
    saves(label, first, &editor)
}

// ---- pages, and what says one ------------------------------------------------

/// Three pages, `width` points wide and each a point wider than the one before,
/// so that a page is known by its width wherever it stands, and everything that
/// can say one of them: by reference and by number, in place and in an object of
/// its own, in a link, an action, a chain of them, an outline and the entry the
/// document opens by. Among them are a number no page has, and numbers that are
/// of other files.
fn linked(width: u32) -> Vec<u8> {
    let wide = |page: u32| format!("/MediaBox [0 0 {} 50]", width + page);
    let link = |target: &str| {
        format!("<< /Type /Annot /Subtype /Link /Rect [0 0 9 9] /P 3 0 R {target} >>")
    };
    file(&[
        "<< /Type /Catalog /Pages 2 0 R /Outlines 18 0 R /OpenAction [1 /Fit] >>",
        "<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R] /Count 3 >>",
        &format!(
            "<< /Type /Page /Parent 2 0 R {} /Resources << >> /Annots [6 0 R 7 0 R 8 0 R 9 0 R \
             10 0 R 11 0 R 12 0 R 13 0 R 14 0 R 15 0 R] >>",
            wide(0)
        ),
        &format!(
            "<< /Type /Page /Parent 2 0 R {} /Resources << >> /AA << /O << /S /GoTo \
             /D [0 /Fit] >> /C << /S /GoTo /D [5 0 R /Fit] >> >> >>",
            wide(1)
        ),
        &format!(
            "<< /Type /Page /Parent 2 0 R {} /Resources << >> /Annots 16 0 R >>",
            wide(2)
        ),
        &link("/Dest [5 0 R /Fit]"),
        &link("/Dest [2 /XYZ 0.123456789 10 null]"),
        &link("/Dest 17 0 R"),
        &link("/A << /S /GoTo /D [4 0 R /FitH 5] >>"),
        &link("/A << /S /GoTo /D [2 /Fit] /Next << /S /GoTo /D 17 0 R >> >>"),
        &link("/Dest [9 /Fit]"),
        &link("/A << /S /GoToR /F (other.pdf) /D [2 /Fit] >>"),
        &link("/A << /S /GoToE /D [0 /Fit] /T << /R /C /P 1 /A 0 /T << /R /C /P 5 /A 0 >> >> >>"),
        &link("/A << /S /GoToE /D [0 /Fit] /T 22 0 R >>"),
        &link("/A << /S /GoToE /F (host.pdf) /D [0 /Fit] /T << /R /C /P 2 /A 0 >> >>"),
        "[<< /Type /Annot /Subtype /Link /Rect [0 0 9 9] /Dest [1 /Fit] >>]",
        "[0 /Fit]",
        "<< /Type /Outlines /First 19 0 R /Last 21 0 R /Count 3 >>",
        "<< /Title (By number) /Parent 18 0 R /Next 20 0 R /Dest [2 /Fit] >>",
        "<< /Title (By reference) /Parent 18 0 R /Prev 19 0 R /Next 21 0 R /Dest [4 0 R /Fit] >>",
        "<< /Title (By action) /Parent 18 0 R /Prev 20 0 R /A << /S /GoTo /D [0 /Fit] >> >>",
        "<< /R /C /P 2 /A 0 >>",
    ])
}

/// What something says of a page.
#[derive(Clone, Debug, PartialEq)]
enum Says {
    /// The page this wide.
    Page(f64),
    /// No page.
    None,
    /// A page of another file, by this number.
    Elsewhere(i64),
}

/// Reads what a page's objects say of pages, in the order they are written.
struct Reader<'d> {
    doc: &'d Document,
    widths: Vec<(ObjRef, f64)>,
    seen: HashSet<u32>,
    said: Vec<Says>,
}

impl Reader<'_> {
    fn new(doc: &Document) -> Reader<'_> {
        let widths = tinker_pdf_cos::pages::collect(doc.cos())
            .iter()
            .map(|page| (page.reference, page.media_box.width()))
            .collect();
        Reader {
            doc,
            widths,
            seen: HashSet::new(),
            said: Vec::new(),
        }
    }

    /// The page a value says, which is a reference or a number.
    fn page(&self, value: &Object) -> Says {
        let found = match value {
            Object::Ref(r) => self.widths.iter().find(|(page, _)| page == r),
            Object::Int(at) => usize::try_from(*at).ok().and_then(|at| self.widths.get(at)),
            _ => None,
        };
        found.map_or(Says::None, |(_, width)| Says::Page(*width))
    }

    /// Reads `value` and what it leads to, but no page from another.
    fn value(&mut self, value: &Object) {
        let cos = self.doc.cos();
        if let Object::Ref(r) = value {
            if self.widths.iter().any(|(page, _)| page == r) || !self.seen.insert(r.num) {
                return;
            }
        }
        let value = cos.resolve(value);
        if let Some(items) = value.as_array() {
            items.iter().for_each(|item| self.value(item));
        }
        let Some(dict) = value.as_dict() else {
            return;
        };
        let does = cos.resolve_key(dict, cos.intern(b"S"));
        let does = does.as_name().and_then(|name| cos.name_bytes(name));
        let does = String::from_utf8(does.map_or(Vec::new(), |name| name.to_vec()));
        let does = does.expect("the fixture's names are ASCII");
        for (key, value) in dict.iter() {
            let key = cos.name_bytes(*key).expect("a name of its");
            let first = cos.resolve(value);
            let first = first.as_array().and_then(<[Object]>::first);
            match (&*key, does.as_str(), first) {
                (b"Dest", _, Some(page)) | (b"D", "GoTo", Some(page)) => {
                    self.said.push(self.page(page));
                }
                (b"D", "GoToR" | "GoToE", Some(Object::Int(page))) => {
                    self.said.push(Says::Elsewhere(*page));
                }
                (b"T", "GoToE", _) => {
                    let target = cos.resolve(value);
                    let target = target.as_dict().expect("a target");
                    let page = cos.resolve_key(target, cos.intern(b"P"));
                    let elsewhere = dict.contains_key(cos.intern(b"F"));
                    self.said.push(match (elsewhere, &*page) {
                        (true, Object::Int(page)) => Says::Elsewhere(*page),
                        (_, page) => self.page(page),
                    });
                    let inner = target.get_dict(cos.intern(b"T"));
                    let inner = inner.and_then(|inner| inner.get_int(cos.intern(b"P")));
                    self.said.extend(inner.map(Says::Elsewhere));
                }
                _ => self.value(value),
            }
        }
    }
}

/// What everything on page `index` of `doc` says of pages.
fn said_on(doc: &Document, index: usize) -> Vec<Says> {
    let mut reader = Reader::new(doc);
    let (page, _) = reader.widths[index];
    let object = doc.cos().get(page).expect("the page");
    let dict = object.as_dict().expect("a page");
    for key in [&b"AA"[..], b"Annots"] {
        if let Some(value) = dict.get(doc.cos().intern(key)) {
            reader.value(value);
        }
    }
    reader.said
}

/// The pages of `doc`, by their widths.
fn widths(doc: &Document) -> Vec<f64> {
    let pages = tinker_pdf_cos::pages::collect(doc.cos());
    pages.iter().map(|page| page.media_box.width()).collect()
}

/// Where an outline leads, item by item, by the widths of the pages.
fn outline(doc: &Document) -> Vec<(String, Option<f64>)> {
    let widths = widths(doc);
    let items = doc.outline();
    let items = OutlineItem::flatten(&items);
    let to = |item: &OutlineItem| match item.destination {
        Some(tinker_pdf::Destination::Explicit { page_index, .. }) => {
            page_index.and_then(|at| widths.get(at as usize).copied())
        }
        _ => None,
    };
    items
        .into_iter()
        .map(|(_, item)| (item.title.clone(), to(item)))
        .collect()
}

/// **Links and destinations in every document land on their own pages in the
/// merged one**, however they say them and wherever the pages went: each page of
/// each source says of pages, by their widths, what it said in its own document.
#[test]
fn links_land_on_the_right_pages() {
    let bytes = [100, 200, 300].map(linked);
    let [first, second, third] = [0, 1, 2].map(|at| opened(&bytes[at]));
    let page = Says::Page;
    // What the fixture says, so that what follows compares something.
    assert_eq!(
        said_on(&second, 0),
        [
            page(202.0),
            page(202.0),
            page(200.0),
            page(201.0),
            page(202.0),
            page(200.0),
            Says::None,
            Says::Elsewhere(2),
            Says::Elsewhere(0),
            page(201.0),
            Says::Elsewhere(5),
            Says::Elsewhere(0),
            page(202.0),
            Says::Elsewhere(0),
            Says::Elsewhere(2),
        ]
    );
    assert_eq!(said_on(&second, 1), [page(200.0), page(202.0)]);
    assert_eq!(said_on(&second, 2), [page(201.0)]);

    let ways: [(&str, Vec<(&Document, u32)>); 6] = [
        ("after", vec![(&second, 3)]),
        ("before", vec![(&second, 0)]),
        ("inside", vec![(&second, 1)]),
        ("after, one by one", vec![(&second, 3), (&third, 6)]),
        ("one inside the other", vec![(&second, 2), (&third, 3)]),
        ("after and then before", vec![(&second, 3), (&third, 0)]),
    ];
    for (way, sources) in &ways {
        let mut expected = widths(&first);
        for (source, at) in sources {
            let at = *at as usize;
            expected.splice(at..at, widths(source));
        }
        for (mode, doc) in merged(way, &bytes[0], sources) {
            let what = format!("{way}, {mode:?}");
            assert_eq!(widths(&doc), expected, "{what}");
            for (at, width) in expected.iter().enumerate() {
                let origin = [&first, &second, &third][(*width as usize) / 100 - 1];
                let said = said_on(origin, (*width as usize) % 100);
                assert_eq!(said_on(&doc, at), said, "{what}: page {width}");
            }
            assert_eq!(outline(&doc), outline(&first), "{what}");
            let opens = doc.editor().entry_at("/Root/OpenAction/0");
            let reader = Reader::new(&doc);
            let opens = reader.page(&opens.expect("it is there"));
            assert_eq!(opens, page(101.0), "{what}: where it opens");
            // A coordinate a file states is not rounded on the way.
            for at in (0..expected.len()).filter(|at| expected[*at] % 100.0 == 0.0) {
                let stated = format!("/Root/Pages/Kids/{at}/Annots/1/Dest/2");
                let stated = doc.editor().object_at(&stated);
                assert_eq!(stated, Ok(Object::Real(0.123_456_789)), "{what}");
            }
        }
    }
}

/// A document put into itself is there twice, and the copies' links are among
/// the copies: a page of the copy leads to one of the copy.
#[test]
fn a_document_merged_into_itself_links_among_its_copies() {
    let bytes = linked(100);
    let doc = opened(&bytes);
    let mut editor = doc.editor();
    let mut merge = Merge::new(&mut editor);
    assert_eq!(merge.append(&doc), Ok(3..6));
    merge.finish();
    for (mode, saved) in saves("into itself", &bytes, &editor) {
        assert_eq!(widths(&saved), [widths(&doc), widths(&doc)].concat());
        let pages = saved.editor().page_refs();
        let first = |page: usize| {
            let entry = saved
                .editor()
                .entry_at(&format!("/Root/Pages/Kids/{page}/Annots/0/Dest/0"));
            entry.expect("the first link's page")
        };
        assert_eq!(first(0), Object::Ref(pages[2]), "{mode:?}");
        assert_eq!(first(3), Object::Ref(pages[5]), "{mode:?}");
        // By number, and so by reference in the copy and as it was in the
        // document, whose pages have not moved.
        let second = |page: usize| {
            let path = format!("/Root/Pages/Kids/{page}/Annots/1/Dest/0");
            saved.editor().entry_at(&path).expect("the second link's")
        };
        assert_eq!(second(0), Object::Int(2), "{mode:?}");
        assert_eq!(second(3), Object::Ref(pages[5]), "{mode:?}");
    }
}

/// **A merge of documents whose pages share nothing writes what importing each
/// page writes**, to the byte, and one of documents whose pages do writes what
/// they share once.
#[test]
fn pages_merge_to_what_importing_them_gives() {
    let first = opened(&fixture("simple-text.pdf"));
    let alone = |text: &str| {
        let content = format!("BT /F1 9 Tf 9 9 Td ({text}) Tj ET");
        file(&[
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 90.123456789 50] /Contents 4 0 R \
             /Resources << /Font << /F1 5 0 R >> >> >>",
            &format!(
                "<< /Length {} >>\nstream\n{content}\nendstream",
                content.len()
            ),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
        ])
    };
    let imported = |sources: &[&Document]| {
        let mut editor = first.editor();
        for source in sources {
            for page in 0..source.page_count() {
                let end = editor.page_count();
                editor.import_page(source.cos(), page, end).expect("a page");
            }
        }
        editor
    };
    let merged = |sources: &[&Document]| {
        let mut editor = first.editor();
        let mut merge = Merge::new(&mut editor);
        for source in sources {
            merge.append(source).expect("it is put in");
        }
        merge.finish();
        editor
    };
    let [one, two] = ["One", "Two"].map(|text| opened(&alone(text)));
    for mode in [WriteMode::Incremental, WriteMode::Rewrite] {
        let sources = [&one, &two];
        let ours = saved(&merged(&sources), mode);
        assert_eq!(ours, saved(&imported(&sources), mode), "{mode:?}");
    }

    // Three pages that draw with one font, which is not a stream for a save to
    // find twice.
    let shared = opened(&fixture("simple-text.pdf"));
    let fonts = |editor: &DocumentEditor| {
        let font = editor.intern(b"Font");
        let named = |num: &u32| {
            let object = Resolve::get(editor, ObjRef::new(*num, 0)).ok()?;
            let kind = object.as_dict()?.get_name(editor.intern(b"Type"))?;
            (kind == font).then_some(())
        };
        let numbers = editor.object_numbers();
        numbers.iter().filter(|num| named(num).is_some()).count()
    };
    let own = fonts(&first.editor());
    let once = fonts(&merged(&[&shared]));
    assert_eq!(once - own, own, "a source's fonts are copied once");
    assert!(
        fonts(&imported(&[&shared])) > once,
        "and not a page at a time"
    );
}

/// A merge that is not finished leaves the editor as it was: with its own
/// edits, and without the pages, the objects and the numbers.
#[test]
fn a_merge_not_finished_is_undone() {
    let bytes = linked(100);
    let doc = opened(&bytes);
    let source = opened(&linked(200));
    let mut editor = doc.editor();
    assert!(editor.rotate_page(0, 90));
    let before = saved(&editor, WriteMode::Rewrite);
    let next = editor.upcoming();
    {
        let mut merge = Merge::new(&mut editor);
        merge.append(&source).expect("it is put in");
        merge.insert(&source, 0).expect("and again");
        assert_eq!(merge.editor().page_count(), 9);
    }
    assert_eq!(editor.page_count(), 3);
    assert_eq!(editor.upcoming(), next);
    assert_eq!(saved(&editor, WriteMode::Rewrite), before);

    // One with nothing put in changes nothing at all, finished or not.
    let state = editor.revision();
    drop(Merge::new(&mut editor));
    Merge::new(&mut editor).finish();
    assert_eq!(editor.revision(), state);
}

/// A source that is supplied in ranges, until it is not.
struct Failing {
    bytes: SliceSource,
    fails: AtomicBool,
}

impl ByteSource for Failing {
    fn len(&self) -> u64 {
        self.bytes.len()
    }

    fn read(&self, range: Range<u64>) -> Result<Arc<[u8]>, SourceMiss> {
        if self.fails.load(Ordering::Relaxed) {
            return Err(SourceMiss::at(range));
        }
        self.bytes.read(range)
    }
}

/// Everything that keeps a document from being put in is found before anything
/// is changed, and named.
#[test]
fn a_document_is_refused_before_anything_changes() {
    let bytes = linked(100);
    let doc = opened(&bytes);
    let source = opened(&linked(200));
    let mut editor = doc.editor();
    let state = editor.revision();
    let mut refused = |source: &Document, at: u32| {
        let mut merge = Merge::new(&mut editor);
        let refused = merge.insert(source, at).expect_err("it is refused");
        merge.finish();
        assert_eq!(editor.revision(), state, "{refused}");
        refused
    };
    let past = MergeError::PastLastPage { index: 4, pages: 3 };
    assert_eq!(refused(&source, 4), past);

    let locked = opened(&fixture("encrypted-aes256.pdf"));
    assert_eq!(refused(&locked, 0), MergeError::SourceLocked);
    let mut into_locked = locked.editor();
    let answer = Merge::new(&mut into_locked).append(&source);
    assert_eq!(answer, Err(MergeError::DocumentLocked));
    locked.authenticate("open-sesame").expect("its password");
    assert!(Merge::new(&mut into_locked).append(&source).is_ok());

    let treeless = opened(&file(&["<< /Type /Catalog /Pages 9 0 R >>", "[1 2]"]));
    let mut into_treeless = treeless.editor();
    let answer = Merge::new(&mut into_treeless).append(&source);
    assert_eq!(answer, Err(MergeError::NoPageTree));

    // Streamed, and larger than what opening it reads.
    let mut long = opened(&linked(200)).editor();
    let blob = long.allocate();
    long.put_stream(
        blob,
        StreamData {
            dict: Dict::new(),
            data: vec![b'x'; 16 * CHUNK_SIZE as usize],
        },
    );
    let long = saved(&long, WriteMode::Rewrite);
    let source = Arc::new(Failing {
        bytes: SliceSource::new(long),
        fails: AtomicBool::new(false),
    });
    let streamed = Document::open_streaming(source.clone()).expect("it opens");
    source.fails.store(true, Ordering::Relaxed);
    assert!(matches!(
        refused(&streamed, 0),
        MergeError::SourceUnavailable(_)
    ));
    source.fails.store(false, Ordering::Relaxed);
    let mut merge = Merge::new(&mut editor);
    assert_eq!(
        merge.append(&streamed),
        Ok(3..6),
        "asked again, it is there"
    );
}
