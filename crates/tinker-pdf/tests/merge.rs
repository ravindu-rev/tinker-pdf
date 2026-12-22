//! Documents merged through the facade (`docs/design/merge.md`): what a page
//! of either says of others still says the same, and what the catalog of each
//! holds is in the one.

mod written_support;

use std::collections::HashSet;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use tinker_pdf::{
    ByteSource, Destination, Document, DocumentEditor, Merge, MergeError, MergeOptions,
    MergeWarning, MergeWarningKind, Merged, NameKind, ObjRef, OutlineItem, Renaming, SliceSource,
    SourceMiss, WriteMode, WriteOptions, CHUNK_SIZE,
};
use tinker_pdf_cos::{limits, trees, Dict, Object, Resolve, Resolver, StreamData};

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

/// `sources` put into the document `first` holds, each under its name at its
/// index, and the result saved both ways.
fn merged(
    label: &str,
    first: &[u8],
    sources: &[(&Document, &str, u32)],
    renaming: Renaming,
) -> (Merged, Vec<(WriteMode, Document)>) {
    let doc = opened(first);
    let mut editor = doc.editor();
    let mut merge = Merge::new(&mut editor, MergeOptions { renaming });
    for (source, name, at) in sources {
        let pages = merge.insert(source, name, *at).expect("it is put in");
        assert_eq!(pages, *at..*at + source.page_count(), "{label}");
    }
    let merged = merge.finish();
    (merged, saves(label, first, &editor))
}

/// `sources` put one after another behind the document `first` holds.
fn joined(
    label: &str,
    first: &[u8],
    sources: &[(&Document, &str)],
    renaming: Renaming,
) -> (Merged, Vec<(WriteMode, Document)>) {
    let mut at = opened(first).page_count();
    let sources: Vec<(&Document, &str, u32)> = sources
        .iter()
        .map(|(source, name)| {
            let index = at;
            at += source.page_count();
            (*source, *name, index)
        })
        .collect();
    merged(label, first, &sources, renaming)
}

// ---- pages, and what says one ------------------------------------------------

/// Three pages, `width` points wide and each a point wider than the one before,
/// so that a page is known by its width wherever it stands, and everything that
/// can say one of them: by reference, by number and by name, in place and in an
/// object of its own, in a link, an action, a chain of them, an outline and the
/// entry the document opens by. Among them are a number and a name no page has,
/// and numbers and names that are of other files. Every such document has the
/// same names, and a file embedded under one that tells whose it is.
fn linked(width: u32) -> Vec<u8> {
    let wide = |page: u32| format!("/MediaBox [0 0 {} 50]", width + page);
    let link = |target: &str| {
        format!("<< /Type /Annot /Subtype /Link /Rect [0 0 9 9] /P 3 0 R {target} >>")
    };
    file(&[
        "<< /Type /Catalog /Pages 2 0 R /Outlines 18 0 R /OpenAction [1 /Fit] /Names 33 0 R \
         /Dests << /old [3 0 R /Fit] /by#20number [1 /Fit] >> >>",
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
        "[<< /Type /Annot /Subtype /Link /Rect [0 0 9 9] /Dest [1 /Fit] >> 23 0 R 24 0 R 25 0 R \
         26 0 R 27 0 R 28 0 R 29 0 R 30 0 R 31 0 R]",
        "[0 /Fit]",
        "<< /Type /Outlines /First 19 0 R /Last 21 0 R /Count 3 >>",
        "<< /Title (By number) /Parent 18 0 R /Next 20 0 R /Dest [2 /Fit] >>",
        "<< /Title (By reference) /Parent 18 0 R /Prev 19 0 R /Next 21 0 R /Dest [4 0 R /Fit] >>",
        "<< /Title (By action) /Parent 18 0 R /Prev 20 0 R /A << /S /GoTo /D [0 /Fit] >> >>",
        "<< /R /C /P 2 /A 0 >>",
        &link("/Dest (one)"),
        &link("/A << /S /GoTo /D (two) >>"),
        &link("/Dest /old"),
        &link("/A << /S /GoTo /D /by#20number >>"),
        &link("/Dest 32 0 R"),
        &link("/Dest (nowhere)"),
        &link("/A << /S /GoToR /F (other.pdf) /D (one) >>"),
        // Down into the file and up again, and then to what is on a page here,
        // and up again.
        &link("/A << /S /GoToE /D (one) /T << /R /C /N (file) /T << /R /P >> >> >>"),
        &link(
            "/A << /S /GoToE /D [2 /Fit] /T << /R /C /P (two) /A 0 /T << /R /P \
             /T << /R /C /P 0 /A 1 /T << /R /P >> >> >> >> >>",
        ),
        "(three)",
        "<< /Dests << /Names [(one) [4 0 R /Fit] (three) 17 0 R (two) << /D [2 /FitH 7] >>] >> \
         /EmbeddedFiles 34 0 R >>",
        &format!("<< /Names [(file) << /Type /Filespec /F (of {width}) >>] >>"),
    ])
}

/// What something says of a page, or of a file.
#[derive(Clone, Debug, PartialEq)]
enum Says {
    /// The page this wide.
    Page(f64),
    /// No page.
    None,
    /// A page of another file, by this number.
    Elsewhere(i64),
    /// A page of another file, by this name.
    Named(Vec<u8>),
    /// The file embedded here that says this.
    File(Vec<u8>),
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

    /// The page a value says, which is a reference, a number, or the name of a
    /// destination that is one.
    fn page(&self, value: &Object) -> Says {
        let named = |name: &[u8]| {
            let there = Resolver::new(self.doc.cos()).resolve_named(name);
            let Some(Destination::Explicit { page_index, .. }) = there else {
                return None;
            };
            self.widths.get(page_index? as usize)
        };
        let found = match value {
            Object::Ref(r) => self.widths.iter().find(|(page, _)| page == r),
            Object::Int(at) => usize::try_from(*at).ok().and_then(|at| self.widths.get(at)),
            Object::String(name) => named(&name.bytes),
            Object::Name(name) => named(&self.doc.cos().name_bytes(*name).expect("a name")),
            _ => None,
        };
        found.map_or(Says::None, |(_, width)| Says::Page(*width))
    }

    /// What a destination says: its page, or a name that has one.
    fn target(&self, value: &Object) -> Says {
        let value = self.doc.cos().resolve(value);
        let first = value.as_array().and_then(<[Object]>::first);
        self.page(first.unwrap_or(&value))
    }

    /// What a value that means something in another file says there.
    fn elsewhere(&self, value: &Object) -> Says {
        let value = self.doc.cos().resolve(value);
        let first = value.as_array().and_then(<[Object]>::first);
        match first.unwrap_or(&value) {
            Object::Int(page) => Says::Elsewhere(*page),
            Object::String(name) => Says::Named(name.bytes.clone()),
            other => panic!("{other:?} says nothing in another file"),
        }
    }

    /// Reads the way an action goes to an embedded file, and says whether it
    /// ends in the document it starts in, `down` files above.
    fn way(&mut self, target: &Object, mut down: Option<usize>) -> bool {
        let cos = self.doc.cos();
        let mut next = cos.resolve(target);
        while let Some(target) = next.as_dict() {
            let entry = |key: &[u8]| {
                let value = cos.resolve_key(target, cos.intern(key));
                (!value.is_null()).then_some(value)
            };
            let is_child = entry(b"R").and_then(|r| r.as_name()) == Some(cos.intern(b"C"));
            let here = down == Some(0);
            if let Some(page) = entry(b"P") {
                self.said.push(match here {
                    true => self.page(&page),
                    false => self.elsewhere(&page),
                });
            }
            if let Some(name) = entry(b"N") {
                let name = name.as_string().expect("a name").bytes.clone();
                self.said.push(match here {
                    true => Says::File(file_named(self.doc, &name)),
                    false => Says::Named(name),
                });
            }
            down = down.and_then(|down| match is_child {
                true => Some(down + 1),
                false => down.checked_sub(1),
            });
            let further = cos.resolve_key(target, cos.intern(b"T"));
            next = further;
        }
        down == Some(0)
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
        // The way first, since it says where the destination is.
        let mut comes_back = false;
        if let Some(target) = dict.get(cos.intern(b"T")).filter(|_| does == "GoToE") {
            let from_here = !dict.contains_key(cos.intern(b"F"));
            comes_back = self.way(target, from_here.then_some(0));
        }
        for (key, value) in dict.iter() {
            let key = cos.name_bytes(*key).expect("a name of its");
            match (&*key, does.as_str()) {
                (b"Dest", _) | (b"D", "GoTo") => self.said.push(self.target(value)),
                (b"D", "GoToE") if comes_back => self.said.push(self.target(value)),
                (b"D", "GoToR" | "GoToE") => self.said.push(self.elsewhere(value)),
                (b"T", "GoToE") => {}
                _ => self.value(value),
            }
        }
    }
}

/// What the file embedded in `doc` as `name` says it is of.
fn file_named(doc: &Document, name: &[u8]) -> Vec<u8> {
    let cos = doc.cos();
    let found = tree(doc, "EmbeddedFiles").into_iter();
    let found = found.filter(|(held, _)| held == name).map(|(_, file)| file);
    let found = found.map(|file| {
        let file = cos.resolve(&file);
        let file = file.as_dict().and_then(|file| file.get(cos.intern(b"F")));
        file.and_then(Object::as_string)
            .expect("its name")
            .bytes
            .clone()
    });
    found.collect::<Vec<_>>().concat()
}

/// The entries of the tree the catalog's name dictionary has as `key`.
fn tree(doc: &Document, key: &str) -> Vec<(Vec<u8>, Object)> {
    let cos = doc.cos();
    let catalog = cos.catalog().expect("a catalog");
    let names = cos.resolve_key(&catalog, cos.intern(b"Names"));
    let names = names
        .as_dict()
        .and_then(|names| names.get(cos.intern(key.as_bytes())));
    names.map_or(Vec::new(), |root| trees::name_tree_of(cos, root))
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
/// each source says of pages, by their widths, what it said in its own document,
/// and of files, whichever way names that all of them have are told apart.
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
            page(201.0),
            Says::Elsewhere(5),
            Says::Elsewhere(0),
            page(202.0),
            Says::Elsewhere(0),
            Says::Elsewhere(2),
            Says::Elsewhere(0),
        ]
    );
    assert_eq!(said_on(&second, 1), [page(200.0), page(202.0)]);
    let file = Says::File(b"of 200".to_vec());
    assert_eq!(
        said_on(&second, 2),
        [
            page(201.0),
            page(201.0),
            page(202.0),
            page(200.0),
            page(201.0),
            page(200.0),
            Says::None,
            Says::Named(b"one".to_vec()),
            file,
            page(201.0),
            page(202.0),
            page(200.0),
            page(202.0),
        ]
    );

    let (second_at, third_at) = (|at| (&second, "second", at), |at| (&third, "third", at));
    let ways = [
        ("after", vec![second_at(3)]),
        ("before", vec![second_at(0)]),
        ("inside", vec![second_at(1)]),
        ("after, one by one", vec![second_at(3), third_at(6)]),
        ("one inside the other", vec![second_at(2), third_at(3)]),
        ("after and then before", vec![second_at(3), third_at(0)]),
    ];
    let ways = ways.iter().flat_map(|(way, sources)| {
        [Renaming::Numbered, Renaming::Named].map(|renaming| (way, sources, renaming))
    });
    for (way, sources, renaming) in ways {
        let mut expected = widths(&first);
        for (source, _, at) in sources {
            let at = *at as usize;
            expected.splice(at..at, widths(source));
        }
        let (_, docs) = merged(way, &bytes[0], sources, renaming);
        for (mode, doc) in docs {
            let what = format!("{way}, {renaming:?}, {mode:?}");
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
    let mut merge = Merge::new(&mut editor, MergeOptions::default());
    assert_eq!(merge.append(&doc, "again"), Ok(3..6));
    let merged = merge.finish();
    // Its destinations are the copies' own. The file is one both have alike.
    let renamed: Vec<String> = merged.renamed.iter().map(ToString::to_string).collect();
    let expected = ["one", "three", "two", "old", "by number"];
    let expected = expected.map(|name| format!("destination {name:?} is \"{name}_2\""));
    assert_eq!(renamed, expected);
    for (mode, saved) in saves("into itself", &bytes, &editor) {
        assert_eq!(widths(&saved), [widths(&doc), widths(&doc)].concat());
        assert_eq!(tree(&saved, "EmbeddedFiles").len(), 1, "{mode:?}");
        for page in 0..6 {
            assert_eq!(said_on(&saved, page), said_on(&doc, page % 3), "{mode:?}");
        }
        let named = |name: &[u8]| Resolver::new(saved.cos()).resolve_named(name);
        for (name, page) in [(&b"one"[..], 1), (b"one_2", 4), (b"old", 0), (b"old_2", 3)] {
            let Some(Destination::Explicit { page_index, .. }) = named(name) else {
                panic!("{mode:?}: {name:?} is no destination");
            };
            assert_eq!(page_index, Some(page), "{mode:?}: {name:?}");
        }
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
        let mut merge = Merge::new(&mut editor, MergeOptions::default());
        for source in sources {
            merge.append(source, "").expect("it is put in");
        }
        assert_eq!(merge.finish(), Merged::default());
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
        let mut merge = Merge::new(&mut editor, MergeOptions::default());
        merge.append(&source, "one").expect("it is put in");
        merge.insert(&source, "two", 0).expect("and again");
        assert_eq!(merge.editor().page_count(), 9);
    }
    assert_eq!(editor.page_count(), 3);
    assert_eq!(editor.upcoming(), next);
    assert_eq!(saved(&editor, WriteMode::Rewrite), before);

    // One with nothing put in changes nothing at all, finished or not.
    let state = editor.revision();
    drop(Merge::new(&mut editor, MergeOptions::default()));
    Merge::new(&mut editor, MergeOptions::default()).finish();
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
        let mut merge = Merge::new(&mut editor, MergeOptions::default());
        let refused = merge.insert(source, "", at).expect_err("it is refused");
        merge.finish();
        assert_eq!(editor.revision(), state, "{refused}");
        refused
    };
    let past = MergeError::PastLastPage { index: 4, pages: 3 };
    assert_eq!(refused(&source, 4), past);

    let locked = opened(&fixture("encrypted-aes256.pdf"));
    assert_eq!(refused(&locked, 0), MergeError::SourceLocked);
    let into = |editor: &mut DocumentEditor| {
        let mut merge = Merge::new(editor, MergeOptions::default());
        merge.append(&source, "")
    };
    let mut into_locked = locked.editor();
    assert_eq!(into(&mut into_locked), Err(MergeError::DocumentLocked));
    locked.authenticate("open-sesame").expect("its password");
    assert!(into(&mut into_locked).is_ok());

    let treeless = opened(&file(&["<< /Type /Catalog /Pages 9 0 R >>", "[1 2]"]));
    assert_eq!(into(&mut treeless.editor()), Err(MergeError::NoPageTree));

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
    let mut merge = Merge::new(&mut editor, MergeOptions::default());
    assert_eq!(
        merge.append(&streamed, ""),
        Ok(3..6),
        "asked again, it is there"
    );
}

// ---- names ------------------------------------------------------------------

/// A page `width` points wide, whose catalog has something in each tree of its
/// name dictionary, and in one no table lists: under `alike`, what every such
/// document has; under `both`, what is of this one; and under `width` itself,
/// what has no other's name. Each says whose it is.
fn naming(width: u32) -> Vec<u8> {
    let width = &*width.to_string();
    let says = |of: &str| format!("/Says ({of})");
    let stream = |of: &str| {
        let data = format!("BT ({of}) Tj ET");
        let (length, says) = (data.len(), says(of));
        format!("<< /Length {length} {says} >>\nstream\n{data}\nendstream")
    };
    // A tree of the three, each as `thing` writes it by its name and whose it
    // is.
    let named = |key: &str, thing: &dyn Fn(&str, &str) -> String| {
        let things = [(width, width), ("alike", "all"), ("both", width)];
        let things = things.map(|(name, of)| format!("({name}) {}", thing(name, of)));
        format!("/{key} << /Names [{}] >>", things.join(" "))
    };
    // One whose things are dictionaries with `entries`.
    let of_dicts = |key: &str, entries: &str| {
        named(key, &|name, of| {
            let entries = entries.replace("NAME", name);
            format!("<< {entries} {} >>", says(of))
        })
    };
    let trees = [
        of_dicts("EmbeddedFiles", "/Type /Filespec"),
        of_dicts("JavaScript", "/S /JavaScript /JS (0)"),
        of_dicts("Renditions", "/S /MR /N (NAME)"),
        of_dicts("AlternatePresentations", "/Subtype /Slideshow"),
        of_dicts(
            "Templates",
            "/Type /Template /MediaBox [0 0 9 9] /Resources << >>",
        ),
        of_dicts("Vendor", ""),
        of_dicts("URLS", "/Type /SpiderContentSet"),
        of_dicts("IDS", "/Type /SpiderContentSet"),
        named("AP", &|_, of| {
            let at = if of == "all" { 4 } else { 5 };
            format!("{at} 0 R")
        }),
        named("Pages", &|_, _| "3 0 R".to_string()),
        named("Dests", &|name, _| {
            let page = if name == "both" { "0" } else { "3 0 R" };
            format!("[{page} /Fit]")
        }),
        format!("/Private << {} >>", says(width)),
        format!("/Same << {} >>", says("all")),
    ];
    file(&[
        &format!(
            "<< /Type /Catalog /Pages 2 0 R /Names << {} >> >>",
            trees.concat()
        ),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        &format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} 50] /Resources << >> \
             /TemplateInstantiated /both /Annots [<< /Type /Annot /Subtype /Link /Rect [0 0 9 9] \
             /Dest (both) >>] >>"
        ),
        &stream("all"),
        &stream(width),
    ])
}

/// What `value` says it is of: a page by its width, a destination by its page's,
/// and several things together.
fn of_whom(doc: &Document, value: &Object) -> String {
    let cos = doc.cos();
    let pages = tinker_pdf_cos::pages::collect(cos);
    let page = match value {
        Object::Ref(r) => pages.iter().find(|page| page.reference == *r),
        Object::Int(at) => usize::try_from(*at).ok().and_then(|at| pages.get(at)),
        _ => None,
    };
    if let Some(page) = page {
        return format!("page {}", page.media_box.width());
    }
    let read = cos.resolve(value);
    if let Some(items) = read.as_array() {
        let items = items.iter().filter(|item| !matches!(item, Object::Name(_)));
        return items
            .map(|item| of_whom(doc, item))
            .collect::<Vec<_>>()
            .join(" and ");
    }
    let says = read
        .as_dict()
        .and_then(|dict| dict.get(cos.intern(b"Says")));
    let says = says
        .and_then(Object::as_string)
        .expect("it says whose it is");
    String::from_utf8(says.bytes.clone()).expect("ASCII")
}

/// **A joined document has what each had under its names**: every tree of the
/// name dictionary, those no table lists among them, with one thing for what
/// documents have alike, and a name that is taken renamed as each policy says.
/// What says a renamed name says the new one, and lands where it did.
#[test]
fn name_trees_merge_and_rename() {
    let bytes = [100, 200, 300].map(naming);
    let [_, second, third] = [0, 1, 2].map(|at| opened(&bytes[at]));
    // The third agrees with the second in nothing, and is put in twice.
    let sources = [(&second, "second"), (&third, "third"), (&third, "again")];
    for renaming in [Renaming::Numbered, Renaming::Named] {
        let label = format!("{renaming:?}");
        let (merged, docs) = joined(&label, &bytes[0], &sources, renaming);
        let new = |name: &str, document: usize| match renaming {
            Renaming::Named => format!("{}_{name}", ["", "second", "third", "again"][document]),
            // Only the third has its width, and has it twice.
            _ if name == "300" => "300_2".to_string(),
            _ => format!("{name}_{}", document + 1),
        };
        let entry = |name: &str, whose: &str| (name.to_string(), whose.to_string());
        // What is of one document alone: once in the document it is in twice.
        let own = |prefix: &str| {
            let own = |width: &str| entry(width, &format!("{prefix}{width}"));
            vec![own("100"), own("200"), own("300")]
        };
        let both = vec![entry("both", "100"), entry(&new("both", 1), "200")];
        let both = [both, vec![entry(&new("both", 2), "300")]].concat();
        let things = [own(""), vec![entry("alike", "all")], both].concat();
        // A page is its document's, however alike two are.
        let mut pages = own("page ");
        pages.push(entry(&new("300", 3), "page 300"));
        for name in ["alike", "both"] {
            pages.push(entry(name, "page 100"));
            pages.push(entry(&new(name, 1), "page 200"));
            pages.push(entry(&new(name, 2), "page 300"));
            pages.push(entry(&new(name, 3), "page 300"));
        }
        let sets = [own(""), vec![entry("alike", "all")]].concat();
        let mut every: Vec<(&str, Vec<(String, String)>)> = Vec::new();
        for key in [
            "EmbeddedFiles",
            "JavaScript",
            "Renditions",
            "AlternatePresentations",
        ] {
            every.push((key, things.clone()));
        }
        for key in ["Templates", "Vendor", "AP"] {
            every.push((key, things.clone()));
        }
        every.push(("Pages", pages.clone()));
        every.push(("Dests", pages));
        let urls = vec![entry("both", "100 and 200 and 300")];
        every.push(("URLS", [sets.clone(), urls].concat()));
        every.push(("IDS", [sets, vec![entry("both", "100")]].concat()));

        for (mode, doc) in &docs {
            let what = format!("{renaming:?}, {mode:?}");
            for (key, expected) in &mut every {
                expected.sort();
                let found = tree(doc, key).into_iter().map(|(name, value)| {
                    let name = String::from_utf8(name).expect("ASCII");
                    (name, of_whom(doc, &value))
                });
                let found: Vec<(String, String)> = found.collect();
                assert_eq!(&found, expected, "{what}: /{key}");
            }
            // What is no tree is the document's.
            for (key, whose) in [("Private", "100"), ("Same", "all")] {
                let held = doc.editor().entry_at(&format!("/Root/Names/{key}"));
                assert_eq!(of_whom(doc, &held.expect("it is there")), whose, "{what}");
            }
            // The page of each says its own destination, template and rendition.
            let cos = doc.cos();
            for (page, width) in (0..).zip([100.0, 200.0, 300.0, 300.0]) {
                assert_eq!(said_on(doc, page), [Says::Page(width)], "{what}");
                let of_page = |path: &str| {
                    let path = format!("/Root/Pages/Kids/{page}/{path}");
                    doc.editor().object_at(&path).expect("the page has it")
                };
                let template = of_page("TemplateInstantiated");
                let template = cos.name_bytes(template.as_name().expect("a name"));
                let templates = tree(doc, "Templates");
                let template = templates
                    .iter()
                    .find(|(name, _)| template.as_deref() == Some(name));
                let (_, template) = template.expect("the template is there");
                assert_eq!(of_whom(doc, template), width.to_string(), "{what}");
            }
            for (name, rendition) in tree(doc, "Renditions") {
                let rendition = cos.resolve(&rendition);
                let says = rendition
                    .as_dict()
                    .and_then(|dict| dict.get(cos.intern(b"N")));
                let says = says
                    .and_then(Object::as_string)
                    .expect("its name")
                    .bytes
                    .clone();
                assert_eq!(says, name, "{what}: a rendition says its own name");
            }
        }

        // Every name that is another here is told of, and nothing else.
        let renamed = |document: usize, kind: &NameKind| -> Vec<(String, String)> {
            let renamed = merged.renamed.iter();
            renamed
                .filter(|renamed| renamed.document == document && renamed.kind == *kind)
                .map(|renamed| (renamed.old_text(), renamed.new_text()))
                .collect()
        };
        let vendor = NameKind::Other("Vendor".to_string());
        for kind in [
            NameKind::Script,
            NameKind::Template,
            NameKind::Rendition,
            vendor,
        ] {
            let both = |document| vec![entry("both", &new("both", document))];
            assert_eq!(renamed(1, &kind), both(1), "{kind}");
            assert_eq!(renamed(2, &kind), both(2), "{kind}");
            // What the third has twice it has once, under the name it was given.
            assert_eq!(renamed(3, &kind), both(2), "{kind}");
        }
        for kind in [NameKind::Destination, NameKind::Page] {
            let names = [
                (1, vec!["alike", "both"]),
                (3, vec!["300", "alike", "both"]),
            ];
            for (document, names) in names {
                let expected = names.iter().map(|name| entry(name, &new(name, document)));
                assert_eq!(
                    renamed(document, &kind),
                    expected.collect::<Vec<_>>(),
                    "{kind}"
                );
            }
        }
        for key in ["URLS", "IDS"] {
            assert_eq!(renamed(1, &NameKind::Other(key.to_string())), []);
        }
        let not_carried = |document: usize| MergeWarning {
            document,
            kind: MergeWarningKind::NotCarried {
                entry: "Names/Private".to_string(),
            },
        };
        assert_eq!(merged.warnings, [1, 2, 3].map(not_carried));
    }
}

/// A page `width` wide with links to each of `says`, and `names` in the catalog,
/// which may say the object `table` as `4 0 R`.
fn saying(width: u32, says: &[&str], names: &str, table: &str) -> Vec<u8> {
    let link = |to: &&str| format!("<< /Type /Annot /Subtype /Link /Rect [0 0 9 9] {to} >>");
    let links: String = says.iter().map(link).collect();
    file(&[
        &format!("<< /Type /Catalog /Pages 2 0 R {names} >>"),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        &format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} 50] /Resources << >> \
             /Annots [{links}] >>"
        ),
        table,
    ])
}

/// **A link that leads nowhere goes on leading nowhere**: a name that no
/// destination of its own document has, or no file embedded in it, is not found
/// among another's, whichever of the two comes first.
#[test]
fn a_name_that_names_nothing_is_not_anothers() {
    let has = |name: &str| {
        format!(
            "/Names << /Dests << /Names [({name}) [3 0 R /Fit]] >> \
             /EmbeddedFiles << /Names [({name}) << /Type /Filespec /F (of it) >>] >> >>"
        )
    };
    let to_file = |name: &str| format!("/A << /S /GoToE /D [0 /Fit] /T << /R /C /N ({name}) >> >>");
    let says = |names: &[&str]| -> Vec<String> {
        let says = names.iter();
        says.flat_map(|name| [format!("/Dest ({name})"), to_file(name)])
            .collect()
    };
    let of = |width: u32, names: &[&str], own: &str| {
        let says = says(names);
        let says: Vec<&str> = says.iter().map(String::as_str).collect();
        saying(width, &says, &has(own), "null")
    };
    // Each has one of the names, and says all of them and one that none has.
    let names = ["ours", "theirs", "last", "nobody's"];
    let bytes = [
        of(100, &names, "ours"),
        of(200, &names, "theirs"),
        of(300, &names, "last"),
    ];
    let [first, second, third] = [0, 1, 2].map(|at| opened(&bytes[at]));
    let sources = [(&second, "second"), (&third, "third")];
    let (merged, docs) = joined("names of none", &bytes[0], &sources, Renaming::Numbered);
    // The ones that name something and that another says are told of.
    let renamed: Vec<String> = merged.renamed.iter().map(ToString::to_string).collect();
    let renamed_to = |kind: &str, name: &str, new: &str| format!("{kind} {name:?} is {new:?}");
    assert_eq!(
        renamed,
        [
            renamed_to("destination", "theirs", "theirs_2"),
            renamed_to("embedded file", "theirs", "theirs_2"),
            renamed_to("destination", "last", "last_2"),
            renamed_to("embedded file", "last", "last_2"),
        ]
    );
    for (mode, doc) in docs {
        for (at, origin) in [&first, &second, &third].into_iter().enumerate() {
            let said = said_on(origin, 0);
            let lands = |says: &Says| matches!(says, Says::Page(_));
            assert_eq!(said.iter().filter(|says| lands(says)).count(), 1);
            assert_eq!(said_on(&doc, at), said, "{mode:?}: page {at}");
        }
    }
}

/// Destinations go in the kind of table they were in, while it has room: a
/// dictionary has as many entries as one is read to have, and those of a source
/// that would be past them go to the tree, with what says them by a name object
/// saying them by a string.
#[test]
fn a_full_dictionary_of_destinations_overflows_into_the_tree() {
    let table = |prefix: &str, count: usize| {
        let entries = (0..count).map(|at| format!("/{prefix}{at} [3 0 R /Fit]"));
        entries.collect::<String>()
    };
    let of = |width: u32, says: &[&str], table: &str| {
        saying(width, says, "/Dests 4 0 R", &format!("<< {table} >>"))
    };
    let room = 3;
    let full = table("a", limits::MAX_DICT_ENTRIES - room);
    let bytes = of(100, &["/Dest /a0"], &full);
    let fits = opened(&of(200, &["/Dest /b2"], &table("b", room)));
    let past = format!("/a0 [3 0 R /Fit] {}", table("c", 2));
    let says = ["/Dest /c1", "/A << /S /GoTo /D /a0 >>"];
    let past = opened(&of(300, &says, &past));
    let sources = [(&fits, "fits"), (&past, "past")];
    let (_, docs) = joined("overflow", &bytes, &sources, Renaming::Numbered);
    for (mode, doc) in docs {
        let dictionary = doc.editor().object_at("/Root/Dests").expect("it is there");
        let dictionary = dictionary.as_dict().expect("a dictionary");
        assert_eq!(dictionary.len(), limits::MAX_DICT_ENTRIES, "{mode:?}");
        let in_tree = tree(&doc, "Dests").into_iter().map(|(name, _)| name);
        let in_tree: Vec<Vec<u8>> = in_tree.collect();
        assert_eq!(in_tree, [&b"a0_2"[..], b"c0", b"c1"], "{mode:?}");
        let says = |page: u32, path: &str| {
            let path = format!("/Root/Pages/Kids/{page}/Annots/{path}");
            doc.editor().object_at(&path).expect("what the link says")
        };
        assert!(says(1, "0/Dest").as_name().is_some(), "{mode:?}");
        assert!(says(2, "0/Dest").as_string().is_some(), "{mode:?}");
        assert!(says(2, "1/A/D").as_string().is_some(), "{mode:?}");
        for (page, widths) in [(0, vec![100.0]), (1, vec![200.0]), (2, vec![300.0, 300.0])] {
            let pages: Vec<Says> = widths.into_iter().map(Says::Page).collect();
            assert_eq!(said_on(&doc, page), pages, "{mode:?}");
        }
    }
}

/// A tree has as many entries as one is read to have, and what a source has past
/// them is left out and told of. One that the document has read to its end is
/// not written again, for what it has past that is not known.
#[test]
fn names_past_what_is_read_are_dropped_and_told_of() {
    let table = |prefix: &str, count: usize| {
        let entries = (0..count).map(|at| format!("({prefix}{at:06}) [3 0 R /Fit]"));
        format!("<< /Names [{}] >>", entries.collect::<String>())
    };
    let of = |width: u32, says: &[&str], table: &str| {
        saying(width, says, "/Names << /Dests 4 0 R >>", table)
    };
    let two = opened(&of(200, &["/Dest (b000001)"], &table("b", 2)));
    let dropped = |count: usize| MergeWarning {
        document: 1,
        kind: MergeWarningKind::EntriesDropped {
            names: NameKind::Destination,
            count,
        },
    };

    let bytes = of(100, &[], &table("a", limits::MAX_TREE_ENTRIES - 1));
    let (merged, docs) = joined("room for one", &bytes, &[(&two, "two")], Renaming::Numbered);
    assert_eq!(merged.warnings, [dropped(1)]);
    for (mode, doc) in docs {
        let entries = tree(&doc, "Dests");
        assert_eq!(entries.len(), limits::MAX_TREE_ENTRIES, "{mode:?}");
        let last = entries.last().map(|(name, _)| &name[..]);
        assert_eq!(last, Some(&b"b000000"[..]), "{mode:?}");
        assert_eq!(said_on(&doc, 1), [Says::None], "{mode:?}");
    }

    let full = opened(&of(100, &[], &table("a", limits::MAX_TREE_ENTRIES)));
    let mut editor = full.editor();
    let mut merge = Merge::new(&mut editor, MergeOptions::default());
    merge.append(&two, "two").expect("it is put in");
    assert_eq!(merge.finish().warnings, [dropped(2)]);
    let table = editor.entry_at("/Root/Names/Dests");
    assert_eq!(table, Ok(Object::Ref(ObjRef::new(4, 0))));
}

/// **What many objects share is written out for each of them up to a bound**, and
/// what is past it is told of: a destination of a megabyte that hundreds of links
/// name by one reference, and an array of content sets that thousands of URLs do.
#[test]
fn what_objects_share_is_written_out_up_to_a_bound() {
    let into = |first: &[u8], source: &[u8]| {
        let mut editor = opened(first).editor();
        let mut merge = Merge::new(&mut editor, MergeOptions::default());
        merge.append(&opened(source), "").expect("it is put in");
        let merged = merge.finish();
        (editor, merged.warnings)
    };
    let of_source = |kind: MergeWarningKind| MergeWarning { document: 1, kind };

    let long = format!("[0 /Fit ({})]", "x".repeat(1 << 20));
    let links = saying(200, &["/Dest 4 0 R"; 200], "", &long);
    let (editor, warnings) = into(&saying(100, &[], "", "null"), &links);
    assert_eq!(warnings, [of_source(MergeWarningKind::NotAllRewritten)]);
    let page = editor.get(editor.page_refs()[1]).expect("a page");
    let page = page.as_dict().expect("a dictionary");
    let annots = editor.resolve_key(page, editor.intern(b"Annots"));
    let links = annots.as_array().expect("its links").iter();
    let dest = editor.intern(b"Dest");
    let written = links.filter(|link| {
        let link = link.as_dict().expect("a link");
        link.get_array(dest).is_some()
    });
    let written = written.count();
    assert!((16..64).contains(&written), "{written} of them");

    let urls = |sets: usize, of: u32| {
        let urls = (0..2_000).map(|at| format!("(u{at:04}) 4 0 R"));
        let urls = urls.collect::<String>();
        let sets = format!("{of} ").repeat(sets);
        saying(
            of,
            &[],
            &format!("/Names << /URLS << /Names [{urls}] >> >>"),
            &format!("[{sets}]"),
        )
    };
    let dropped = |warnings: &[MergeWarning]| {
        let dropped = warnings.iter().filter_map(|warning| match warning.kind {
            MergeWarningKind::EntriesDropped { count, .. } => Some(count),
            _ => None,
        });
        dropped.sum::<usize>()
    };
    // Few of a source's for a URL that has many, and many for one that has few.
    let (_, warnings) = into(&urls(10_000, 100), &urls(1, 200));
    assert!((1_800..2_000).contains(&dropped(&warnings)), "{warnings:?}");
    let (_, warnings) = into(&urls(1, 100), &urls(10_000, 200));
    let joined = limits::MAX_TREE_ENTRIES / 10_000;
    assert_eq!(dropped(&warnings), (2_000 - joined) * 10_000);
}
