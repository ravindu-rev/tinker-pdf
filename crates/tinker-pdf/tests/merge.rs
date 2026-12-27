//! Documents merged through the facade (`docs/design/merge.md`): what a page
//! of either says of others still says the same, and what the catalog of each
//! holds is in the one.

mod written_support;

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use tinker_pdf::{
    merge_documents, ByteSource, Destination, DeveloperExtension, Document, DocumentEditor,
    FieldKind, LayerNode, LayerOptions, Merge, MergeError, MergeOptions, MergeRefusal, MergeSource,
    MergeWarning, MergeWarningKind, Merged, NameKind, ObjRef, OutlineItem, OutlineMode,
    OutputIntent, PdfACoverage, PdfUaPart, Renamed, Renaming, RenderOptions, SliceSource,
    SourceMiss, StructElement, StructKid, Usage, WriteMode, WriteOptions, CHUNK_SIZE,
};
use tinker_pdf_cos::{limits, trees, Dict, Name, Object, PdfString, Resolve, Resolver, StreamData};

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
    let options = MergeOptions {
        renaming,
        ..MergeOptions::default()
    };
    merged_as(label, first, sources, options)
}

/// [`merged`], as `options` has it.
fn merged_as(
    label: &str,
    first: &[u8],
    sources: &[(&Document, &str, u32)],
    options: MergeOptions,
) -> (Merged, Vec<(WriteMode, Document)>) {
    let doc = opened(first);
    let mut editor = doc.editor();
    let mut merge = Merge::new(&mut editor, options);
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
/// entry the document opens by. Among them are a number no page has, which one has
/// once another document is put in, a name of one and one of nothing, and numbers
/// and names that are of other files. Every such document has the same names, and a
/// file embedded under one that tells whose it is.
fn linked(width: u32) -> Vec<u8> {
    linking(width, "4")
}

/// [`linked`], with `past` for the number that no page has.
fn linking(width: u32, past: &str) -> Vec<u8> {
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
        &link(&format!("/Dest [{past} /Fit]")),
        &link("/A << /S /GoToR /F (other.pdf) /D [2 /Fit] >>"),
        &link("/A << /S /GoToE /D [0 /Fit] /T << /R /C /P 1 /A 0 /T << /R /C /P 5 /A 0 >> >> >>"),
        &link("/A << /S /GoToE /D [0 /Fit] /T 22 0 R >>"),
        &link("/A << /S /GoToE /F (host.pdf) /D [0 /Fit] /T << /R /C /P 2 /A 0 >> >>"),
        &format!(
            "[<< /Type /Annot /Subtype /Link /Rect [0 0 9 9] /Dest [1 /Fit] >> 23 0 R 24 0 R \
             25 0 R 26 0 R 27 0 R 28 0 R 29 0 R 30 0 R 31 0 R {} {}]",
            link(&format!(
                "/A << /S /GoToE /D [0 /Fit] /T << /R /C /P {past} /A 0 >> >>"
            )),
            link("/Dest (past)")
        ),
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
        &format!(
            "<< /Dests << /Names [(one) [4 0 R /Fit] (past) [{past} /Fit] (three) 17 0 R \
             (two) << /D [2 /FitH 7] >>] >> /EmbeddedFiles 34 0 R >>"
        ),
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
            Says::None,
            Says::Elsewhere(0),
            Says::None,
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
            for origin in [&first, &second, &third] {
                let items = outline(origin);
                let is_its =
                    |(_, page): &(String, Option<f64>)| items.iter().any(|(_, own)| own == page);
                let mut there = outline(&doc);
                there.retain(is_its);
                let is_in = expected.contains(&widths(origin)[0]);
                assert_eq!(there, if is_in { items } else { Vec::new() }, "{what}");
            }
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
    let expected = ["one", "past", "three", "two", "old", "by number"];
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

/// 7.3.10: a page tree may have its lists of kids, its counts and its turns as
/// objects of their own, in the document merged into and in the one put in.
#[test]
fn pages_merge_from_trees_whose_lists_stand_apart() {
    let apart = |width: u32| {
        let page = |parent: u32, width: u32| {
            format!("<< /Type /Page /Parent {parent} 0 R /MediaBox [0 0 {width} 50] >>")
        };
        file(&[
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids 6 0 R /Count 7 0 R /Rotate 8 0 R >>",
            &page(2, width),
            "<< /Type /Pages /Parent 2 0 R /Kids 9 0 R /Count 1 >>",
            &page(4, width + 1),
            "[3 0 R 4 0 R]",
            "2",
            "90",
            "[5 0 R]",
        ])
    };
    let [first, second] = [100, 200].map(apart);
    let source = opened(&second);
    let (merged, saves) = joined(
        "trees whose lists stand apart",
        &first,
        &[(&source, "second")],
        Renaming::Numbered,
    );
    assert_eq!(told(&merged), (vec![], vec![]));
    for (mode, doc) in saves {
        assert_eq!(widths(&doc), [100.0, 101.0, 200.0, 201.0], "{mode:?}");
        let pages = tinker_pdf_cos::pages::collect(doc.cos());
        assert!(pages.iter().all(|page| page.rotation == 90), "{mode:?}");
    }
}

/// **A merge of documents whose pages share nothing writes what importing each
/// page writes**, to the byte, whatever the document they are put into has that
/// they have none of, but a number of a page that it has not; and one of documents
/// whose pages do writes what they share once.
#[test]
fn pages_merge_to_what_importing_them_gives() {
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
    let imported = |first: &Document, sources: &[&Document]| {
        let mut editor = first.editor();
        for source in sources {
            for page in 0..source.page_count() {
                let end = editor.page_count();
                editor.import_page(source.cos(), page, end).expect("a page");
            }
        }
        editor
    };
    let merged = |first: &Document, sources: &[&Document]| {
        let mut editor = first.editor();
        let mut merge = Merge::new(&mut editor, MergeOptions::default());
        for source in sources {
            merge.append(source, "").expect("it is put in");
        }
        (merge.finish(), editor)
    };
    let first = opened(&fixture("simple-text.pdf"));
    let has_all = [
        linking(100, "null"),
        naming(100),
        Vec::from(seven_tagged()).swap_remove(0),
    ];
    let has_all = has_all.map(|bytes| opened(&bytes));
    let [one, two] = ["One", "Two"].map(|text| opened(&alone(text)));
    for first in has_all.iter().chain([&first]) {
        for mode in [WriteMode::Incremental, WriteMode::Rewrite] {
            let sources = [&one, &two];
            let (told, ours) = merged(first, &sources);
            assert_eq!(told.renamed, []);
            let ours = saved(&ours, mode);
            assert_eq!(ours, saved(&imported(first, &sources), mode), "{mode:?}");
        }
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
    let (told, once) = merged(&first, &[&shared]);
    assert_eq!(told, Merged::default());
    let once = fonts(&once);
    assert_eq!(once - own, own, "a source's fonts are copied once");
    assert!(
        fonts(&imported(&first, &[&shared])) > once,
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

/// **A list of documents is merged as one after another are**, each where it is
/// said to go in or after the last: the same file, the same report and the
/// pages [`Merge::insert`] answers with. One that is refused is named by its
/// place, and those before it are taken out.
#[test]
fn a_list_of_documents_is_merged_as_each_of_them_is() {
    let bytes = linked(100);
    let (cover, annex) = (opened(&linked(200)), opened(&linked(300)));
    let by_one = |editor: &mut DocumentEditor| {
        let mut merge = Merge::new(editor, MergeOptions::default());
        let pages = [
            merge.insert(&cover, "cover", 0),
            merge.append(&annex, "annex"),
            merge.insert(&cover, "", 2),
        ];
        (
            pages.map(|pages| pages.expect("it is put in")),
            merge.finish(),
        )
    };
    let source = |document: &Document, name: &str, index| MergeSource {
        document: document.clone(),
        name: name.to_owned(),
        index,
    };
    let sources = [
        source(&cover, "cover", Some(0)),
        source(&annex, "annex", None),
        source(&cover, "", Some(2)),
    ];
    let doc = opened(&bytes);
    let (mut one, mut all) = (doc.editor(), doc.editor());
    let (pages, merged) = by_one(&mut one);
    let made = merge_documents(&mut all, &sources, MergeOptions::default()).expect("they are in");
    assert_eq!((&made.pages[..], &made.merged), (&pages[..], &merged));
    for mode in [WriteMode::Rewrite, WriteMode::Incremental] {
        assert_eq!(saved(&all, mode), saved(&one, mode));
    }
    let made = merge_documents(&mut all, &[], MergeOptions::default()).expect("none is in");
    assert!(made.pages.is_empty() && made.merged.renamed.is_empty());

    let mut editor = doc.editor();
    let state = saved(&editor, WriteMode::Rewrite);
    let sources = [
        source(&cover, "cover", None),
        source(&annex, "annex", Some(99)),
    ];
    let refused = merge_documents(&mut editor, &sources, MergeOptions::default());
    let error = MergeError::PastLastPage {
        index: 99,
        pages: 6,
    };
    let refusal = MergeRefusal { source: 1, error };
    assert_eq!(
        refusal.to_string(),
        "document 1: index 99 is past the end of 6 pages"
    );
    assert_eq!(refused, Err(refusal));
    assert_eq!(saved(&editor, WriteMode::Rewrite), state);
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

// ---- forms ------------------------------------------------------------------

/// A page `width` points wide with a form: `form` is what its dictionary has,
/// which is object `4 0 R`, and `annots` the page's annotations, `5 0 R` and on,
/// a field and its widget in one where they are one. `more` follows them.
fn formed(width: u32, form: &str, annots: &[&str], more: &[&str]) -> Vec<u8> {
    let listed = (5..).take(annots.len()).map(|num| format!("{num} 0 R "));
    let listed = listed.collect::<String>();
    let page = format!(
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} 100] /Resources << >> \
         /Annots [{listed}] >>"
    );
    let form = format!("<< {form} >>");
    let annots = annots.iter().map(|entries| {
        let entries = entries.trim();
        format!("<< /Type /Annot /P 3 0 R /F 4 {entries} >>")
    });
    let annots: Vec<String> = annots.collect();
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R /AcroForm 4 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        &page,
        &form,
    ];
    objects.extend(annots.iter().map(String::as_str));
    objects.extend(more);
    file(&objects)
}

/// A text field that is its own widget, `line` lines up the page.
fn text_field(name: &str, line: u32, entries: &str) -> String {
    let (low, high) = (line * 18 + 2, line * 18 + 18);
    format!("/Subtype /Widget /FT /Tx /T ({name}) /Rect [5 {low} 95 {high}] {entries}")
}

/// What has a field be the sum of the fields `of`.
#[cfg(feature = "scripts")]
fn sums(of: &str) -> String {
    let script = format!("AFSimple_Calculate\\(\"SUM\", \"{of}\"\\);");
    format!("/AA << /C << /S /JavaScript /JS ({script}) >> >>")
}

/// What `doc` has at `path` in the field called `name`.
fn in_field(doc: &Document, name: &str, path: &str) -> Option<Object> {
    let editor = doc.editor();
    let fields = editor.fields();
    let field = fields.iter().find(|field| field.name == name);
    let field = field.unwrap_or_else(|| panic!("no field {name:?}"));
    let path = format!("{} 0 R{path}", field.reference.num);
    editor.object_at(&path).ok()
}

/// The names of the fields of `doc`, in order.
fn field_names(doc: &Document) -> Vec<String> {
    let fields = doc.editor().fields().into_iter();
    fields.map(|field| field.name).collect()
}

/// What a merge says it renamed and what it warns of, as text.
fn told(merged: &Merged) -> (Vec<String>, Vec<String>) {
    let renamed = merged.renamed.iter().map(ToString::to_string).collect();
    let warnings = merged.warnings.iter();
    let warnings = warnings.map(|warning| format!("{}: {}", warning.document, warning.kind));
    (renamed, warnings.collect())
}

/// **A merged document of two forms fills both**: every field by the name it has
/// here, the fields that are worked out from others in the order each form has
/// them, and what a filled field draws is what it draws in its own document, in
/// the font its own form has under the name the other has for another.
#[cfg(feature = "scripts")]
#[test]
fn two_forms_merge_and_fill() {
    // The fields are listed in another order than they are worked out in, and the
    // font each form calls /F has a width of its own, which places the text.
    let form = |width: u32, names: [&str; 5], says: &str, font: (&str, u32)| {
        let [name, one, two, sum, double] = names;
        let fields = [
            text_field(name, 0, ""),
            text_field(double, 1, &sums(&format!("{sum},{sum}"))),
            text_field(sum, 2, &sums(&format!("{one},{two}"))),
            text_field(one, 3, ""),
            text_field(two, 4, "/Q 1 /DA (/F 7 Tf 0 0 1 rg)"),
        ];
        let form = format!(
            "/Fields [5 0 R 6 0 R 7 0 R 8 0 R 9 0 R] /CO [7 0 R 6 0 R] \
             /DR << /Font << /F 10 0 R >> >> {says}"
        );
        let widths = format!("{} ", font.1).repeat(95);
        let font = format!(
            "<< /Type /Font /Subtype /Type1 /BaseFont /{} /FirstChar 32 /LastChar 126 \
             /Widths [{widths}] >>",
            font.0
        );
        formed(
            width,
            &form,
            &fields.each_ref().map(String::as_str),
            &[&font],
        )
    };
    let names = ["name", "a", "b", "total", "twice"];
    let first = form(100, names, "/DA (/F 10 Tf 0 g)", ("Courier", 600));
    let of_second = ["name", "p", "q", "sum", "double"];
    let says = "/DA (/F 12 Tf 1 0 0 rg) /Q 2";
    let second = form(200, of_second, says, ("Helvetica", 900));

    let fill = |editor: &mut DocumentEditor, names: &[&str; 5], values: [&str; 3]| {
        for (name, value) in names.iter().zip(values) {
            assert_eq!(editor.fill_field(name, value), Ok(Vec::new()), "{name}");
        }
    };
    let work_out = |editor: &mut DocumentEditor| {
        let worked_out = editor.recalculate().expect("the scripts run");
        let (names, values): (Vec<_>, Vec<_>) = worked_out.changed.into_iter().unzip();
        (names, values)
    };
    // Each filled in its own document, which is what it is to be here.
    let (ours, theirs) = (["Ann", "1", "2"], ["Bob", "10", "20"]);
    let alone = |bytes: &[u8], names, values| {
        let mut editor = opened(bytes).editor();
        fill(&mut editor, names, values);
        work_out(&mut editor);
        let mut docs = saves("alone", bytes, &editor);
        docs.remove(0).1
    };
    let (ours_alone, theirs_alone) = (
        alone(&first, &names, ours),
        alone(&second, &of_second, theirs),
    );
    let drawn = |doc: &Document, name: &str| {
        let widget = in_field(doc, name, "").expect("the field");
        let widget = widget.as_dict().expect("a dictionary");
        let cos = doc.cos();
        let drawn = cos.resolve_key(widget, cos.intern(b"AP"));
        let drawn = drawn.as_dict().and_then(|ap| ap.get_ref(cos.intern(b"N")));
        let drawn = drawn.unwrap_or_else(|| panic!("{name} draws nothing"));
        let content = cos.stream_decoded(drawn).expect("what it draws");
        String::from_utf8(content).expect("the fixture is ASCII")
    };

    let source = opened(&second);
    let (merged, docs) = joined("forms", &first, &[(&source, "")], Renaming::Numbered);
    let renamed = [
        "field \"name\" is \"name_2\"",
        "/Font resource \"F\" is \"F_2\"",
    ];
    assert_eq!(
        told(&merged),
        (renamed.map(String::from).to_vec(), Vec::new())
    );
    for (mode, doc) in docs {
        let what = format!("{mode:?}");
        let mut editor = doc.editor();
        let here = ["name_2", "p", "q", "sum", "double"];
        fill(&mut editor, &names, ours);
        fill(&mut editor, &here, theirs);
        let worked_out = work_out(&mut editor);
        let order = ["total", "twice", "sum", "double"].map(String::from);
        let sums = ["3", "6", "30", "60"].map(String::from);
        assert_eq!(worked_out, (order.to_vec(), sums.to_vec()), "{what}");

        let bytes = doc.cos().bytes().to_vec();
        for (_, filled) in saves(&format!("filled, {what}"), &bytes, &editor) {
            let all = [&names[..], &here].concat();
            for (at, field) in filled.editor().fields().iter().enumerate() {
                let order = [0, 4, 3, 1, 2];
                assert_eq!(field.name, all[at / 5 * 5 + order[at % 5]], "{what}");
            }
            for (ours, name) in names.iter().zip(&here) {
                assert_eq!(drawn(&filled, ours), drawn(&ours_alone, ours), "{what}");
                let there = of_second[here.iter().position(|n| n == name).expect("one")];
                let there = drawn(&theirs_alone, there).replace("/F ", "/F_2 ");
                assert_eq!(drawn(&filled, name), there, "{what}: {name}");
            }
            for (at, alone) in [&ours_alone, &theirs_alone].into_iter().enumerate() {
                let options = RenderOptions::default();
                let page = filled.page(at as u32).expect("a page").render(&options);
                let alone = alone.page(0).expect("a page").render(&options);
                assert!(page.data == alone.data, "{what}: page {at}");
            }
        }
    }
}

/// A form whose buttons hide, send and reset its fields and whose signature
/// locks one, saying them by their names, in a list and behind a reference, one
/// by its place in another field and one by a reference; and of three such forms
/// each says the one field that only it has, and those only the others do.
fn asking(width: u32) -> Vec<u8> {
    let button = |name: &str, line: u32, action: &str| {
        let (low, high) = (line * 9, line * 9 + 9);
        format!(
            "/Subtype /Widget /FT /Btn /Ff 65536 /T ({name}) /TU ({name} of {width}) \
             /Rect [5 {low} 95 {high}] /A << {action} >>"
        )
    };
    let field = |name: &str, line: u32, entries: &str| {
        text_field(name, line, &format!("/TU ({name} of {width}) {entries}"))
    };
    let annots = [
        field("leaf", 0, "/Parent 14 0 R"),
        // In a field without a name, its own in UTF-16.
        format!(
            "/Subtype /Widget /FT /Tx /T <FEFF03B1> /TU (alpha of {width}) /Rect [5 20 95 38] \
             /Parent 15 0 R"
        ),
        field(&format!("only {width}"), 2, ""),
        button("hides", 6, "/S /Hide /T (top.leaf)"),
        button(
            "hides many",
            7,
            "/S /Hide /T [<FEFF03B1> 5 0 R (only 100) (only 200) (only 300) 17 0 R] \
             /Next << /S /SubmitForm /F (http://example.org) /Fields [(top) 6 0 R] >>",
        ),
        button("resets", 8, "/S /ResetForm /Fields 16 0 R"),
        format!(
            "/Subtype /Widget /FT /Sig /T (signs) /TU (signs of {width}) /Rect [5 81 95 90] \
             /Lock << /Type /SigFieldLock /Action /Include /Fields [(top.leaf)] >>"
        ),
        "/Subtype /Text /Rect [90 90 99 99] /Contents (no field) /T (top)".to_string(),
        "/Subtype /Widget /Rect [0 0 0 0] /Parent 14 0 R".to_string(),
    ];
    formed(
        width,
        "/Fields [14 0 R 15 0 R 7 0 R 8 0 R 9 0 R 10 0 R 11 0 R]",
        &annots.each_ref().map(String::as_str),
        &[
            "<< /T (top) /Kids [5 0 R 13 0 R] >>",
            "<< /Kids [6 0 R] >>",
            "[(hides) 17 0 R (top.leaf)]",
            "(resets)",
        ],
    )
}

/// What the actions and the locks on page `index` of `doc` say of fields: for
/// each name, and each reference, the tooltips of the fields it is of.
fn asked_on(doc: &Document, index: usize) -> Vec<Vec<String>> {
    let cos = doc.cos();
    let entry = |dict: &Dict, key: &str| {
        let value = cos.resolve_key(dict, cos.intern(key.as_bytes()));
        value.as_ref().clone()
    };
    let tooltip = |r: ObjRef| {
        let field = cos.get(r).expect("a field");
        let tooltip = entry(field.as_dict().expect("a field"), "TU");
        let tooltip = tooltip.as_string().expect("each says whose it is");
        String::from_utf8(tooltip.bytes.clone()).expect("in ASCII")
    };
    let fields = doc.editor().fields();
    let called = |value: &Object| -> Vec<String> {
        if let Object::Ref(r) = value {
            if cos.resolve(value).as_dict().is_some() {
                return vec![tooltip(*r)];
            }
        }
        let name = cos.resolve(value);
        let name = tinker_pdf_cos::decode_text_string(&name.as_string().expect("a name").bytes);
        let of = |field: &str| field == name || field.starts_with(&format!("{name}."));
        let found = fields.iter().filter(|field| of(&field.name));
        found.map(|field| tooltip(field.reference)).collect()
    };

    let page = tinker_pdf_cos::pages::collect(cos)[index].reference;
    let page = cos.get(page).expect("the page");
    let annots = entry(page.as_dict().expect("a page"), "Annots");
    let mut said = Vec::new();
    for annot in annots.as_array().expect("its annotations") {
        let annot = cos.resolve(annot);
        let annot = annot.as_dict().expect("one").clone();
        let mut open = vec![entry(&annot, "A"), entry(&annot, "Lock")];
        while let Some(value) = open.pop() {
            let Some(dict) = value.as_dict() else {
                continue;
            };
            for key in ["T", "Fields"] {
                match entry(dict, key) {
                    Object::Array(items) => said.extend(items.iter().map(called)),
                    Object::Null => {}
                    name => said.push(called(&name)),
                }
            }
            open.push(entry(dict, "Next"));
        }
    }
    said
}

/// **What says a field says its own document's**: an action's names and a
/// lock's, however they are written, are those the fields have here, and a name
/// its own document has no field of is not another document's.
#[test]
fn what_says_a_field_says_its_own_documents() {
    let bytes = [100, 200, 300].map(asking);
    let [first, second, third] = [0, 1, 2].map(|at| opened(&bytes[at]));
    let of = |names: &[&str], width: u32| -> Vec<String> {
        names
            .iter()
            .map(|name| format!("{name} of {width}"))
            .collect()
    };
    // What the fixture says, so that what follows compares something.
    let expected = [
        of(&["leaf"], 200),
        of(&["alpha"], 200),
        of(&["leaf"], 200),
        Vec::new(),
        of(&["only 200"], 200),
        Vec::new(),
        of(&["resets"], 200),
        of(&["leaf"], 200),
        of(&["alpha"], 200),
        of(&["hides"], 200),
        of(&["resets"], 200),
        of(&["leaf"], 200),
        of(&["leaf"], 200),
    ];
    assert_eq!(asked_on(&second, 0), expected);

    let own = [
        "top.leaf",
        "\u{3b1}",
        "only",
        "hides",
        "hides many",
        "resets",
        "signs",
    ];
    let ways = [
        (
            Renaming::Numbered,
            ["_2", "_3"].map(|n| (String::new(), n.to_string())),
        ),
        // A full stop in a document's name is no field's in another.
        (
            Renaming::Named,
            ["b_1_", "b_2_"].map(|n| (n.to_string(), String::new())),
        ),
    ];
    for (renaming, called) in ways {
        let sources = [(&second, "b.1"), (&third, "b.2")];
        let (merged, docs) = joined("asking", &bytes[0], &sources, renaming);
        assert_eq!(merged.warnings, []);
        let kinds = merged.renamed.iter().map(|renamed| &renamed.kind);
        assert!(kinds.clone().all(|kind| *kind == NameKind::Field));
        // The one that only it has too: the others say it, and mean nothing.
        assert_eq!(kinds.count(), 2 * own.len());

        let mut names = Vec::new();
        let nothing = (String::new(), String::new());
        for ((front, back), width) in [&nothing, &called[0], &called[1]].into_iter().zip(1..) {
            names.extend(own.iter().map(|name| match *name {
                // Taken by nothing but what says it.
                "only" if !back.is_empty() => format!("only {width}00_2"),
                "only" => format!("{front}only {width}00"),
                "top.leaf" => format!("{front}top{back}.leaf"),
                name => format!("{front}{name}{back}"),
            }));
        }
        for (mode, doc) in docs {
            assert_eq!(field_names(&doc), names, "{mode:?}");
            for (page, source) in [&first, &second, &third].into_iter().enumerate() {
                assert_eq!(
                    asked_on(&doc, page),
                    asked_on(source, 0),
                    "{mode:?}: {page}"
                );
            }
            // What an annotation that is no field has as /T is no field's name.
            let note = doc.editor().entry_at("/Root/Pages/Kids/1/Annots/7/T");
            let note = note.expect("the note's title");
            assert_eq!(
                note.as_string().map(|title| &title.bytes[..]),
                Some(&b"top"[..])
            );
        }
    }
}

/// What a form says for its fields, they say where the joined form says another:
/// each that says none, in the default resources' names here. A document without
/// a form has the source's.
#[test]
fn what_a_form_says_for_its_fields_they_say() {
    let form = |width: u32, says: &str| {
        let fields = [
            text_field("plain", 0, ""),
            text_field("own", 1, "/DA (/F 7 Tf) /Q 2"),
            text_field("in", 2, "/Parent 8 0 R"),
        ];
        let form = format!("/Fields [5 0 R 6 0 R 8 0 R] /DR << /Font << /F 9 0 R >> >> {says}");
        let font = format!("<< /Type /Font /Subtype /Type1 /BaseFont /Of{width} >>");
        let fields = fields.each_ref().map(String::as_str);
        formed(
            width,
            &form,
            &fields,
            &["<< /T (group) /Kids [7 0 R] >>", &font],
        )
    };
    let first = form(100, "/DA (/F 10 Tf 0 g)");
    let second = form(200, "/DA (/F 12 Tf 1 0 0 rg) /Q 1");
    let third = form(300, "/DA (/F 10 Tf 0 g) /Q 0");
    let (second, third) = (opened(&second), opened(&third));

    let says = |doc: &Document, name: &str| {
        let fields = doc.editor().fields();
        let field = fields.iter().find(|field| field.name == name);
        let field = field.unwrap_or_else(|| panic!("no {name}"));
        let da = field.default_appearance.clone().expect("one");
        let quadding = tinker_pdf_cos::fill::quadding(doc.cos(), field);
        (String::from_utf8(da).expect("ASCII"), quadding)
    };
    let all = |doc: &Document, back: &str| {
        let names = ["plain", "own", "group"];
        let names = names.map(|name| match name {
            "group" => format!("group{back}.in"),
            name => format!("{name}{back}"),
        });
        names.map(|name| says(doc, &name))
    };
    let expected = |plain: &str, quadding: i64, font: &str| {
        let plain = (format!("/{font} {plain}"), quadding);
        [plain.clone(), (format!("/{font} 7 Tf"), 2), plain]
    };
    let sources = [(&second, ""), (&third, "")];
    let (_, docs) = joined("says", &first, &sources, Renaming::Numbered);
    for (mode, doc) in docs {
        assert_eq!(all(&doc, ""), expected("10 Tf 0 g", 0, "F"), "{mode:?}");
        let theirs = expected("12 Tf 1 0 0 rg", 1, "F_2");
        assert_eq!(all(&doc, "_2"), theirs, "{mode:?}");
        assert_eq!(all(&doc, "_3"), expected("10 Tf 0 g", 0, "F_3"), "{mode:?}");
        // One that is in another says it there, and what is said is not said over.
        assert_eq!(in_field(&doc, "group_2.in", "/DA"), None, "{mode:?}");
        assert_eq!(in_field(&doc, "plain_3", "/Q"), None, "{mode:?}");
    }

    // The first source's form is the document's, and the next one's joins it.
    let (merged, docs) = joined("none", &linked(100), &sources, Renaming::Numbered);
    assert_eq!(merged.warnings, []);
    for (mode, doc) in docs {
        assert_eq!(
            all(&doc, ""),
            expected("12 Tf 1 0 0 rg", 1, "F"),
            "{mode:?}"
        );
        assert_eq!(in_field(&doc, "plain", "/DA"), None, "{mode:?}");
        assert_eq!(all(&doc, "_2"), expected("10 Tf 0 g", 0, "F_2"), "{mode:?}");
    }
}

/// The default resources of both documents are there, category by category, the
/// same thing under one name once; and a default appearance names by each what
/// its own document has under it, or, where that is nothing, what it named: no
/// other document's, but for the name every reader knows a standard font by.
#[test]
fn default_resources_join_and_default_appearances_name_their_own() {
    let form = |width: u32, resources: &str, says: &[&str]| {
        let annots: Vec<String> = says
            .iter()
            .map(|da| format!("/Subtype /FreeText /Rect [5 5 95 95] /Contents (Hi) /DA ({da})"))
            .collect();
        let annots: Vec<&str> = annots.iter().map(String::as_str).collect();
        formed(width, &format!("/Fields [] {resources}"), &annots, &[])
    };
    let font = |base: &str| format!("<< /Type /Font /Subtype /Type1 /BaseFont /{base} >>");
    let resources = |of: u32, more: &str| {
        format!(
            "/DR << /Font << /F {} /Same {} {more} >> /ExtGState << /F << /LW {of} >> >> \
             /ColorSpace << /F [/CalGray << /WhitePoint [1 1 1] /Gamma {of} >>] >> \
             /Pattern << /F << /PatternType 2 /Shading << /ShadingType 2 /ColorSpace \
             /DeviceGray /Coords [0 0 {of} 0] /Function << /FunctionType 2 /Domain [0 1] \
             /N 1 >> >> >> >> /ProcSet [/PDF /Of{of}] /Vendor << /F {of} >> /Odd {of} >>",
            font(&format!("Of{of}")),
            font("Same")
        )
    };
    let says = [
        "/F gs /F cs 0.5 scn /F CS /F SCN /F 9 Tf",
        "/DeviceRGB cs 1 0 0 sc /Same 9 Tf % /F gs",
        "/Pattern cs /F scn/F 9 Tf",
        "/Helv 9 Tf",
        "/ZaDb 9 Tf",
        "/Lost 9 Tf",
        "F 9 Tf /F",
    ];
    let usual = format!("/Helv {}", font("Helvetica"));
    let known = format!(
        "{usual} /ZaDb {} /Lost {}",
        font("Other"),
        font("Helvetica")
    );
    let first = form(100, &resources(100, &known), &says);
    let second = opened(&form(200, &resources(200, ""), &says));
    let third = opened(&form(300, &resources(300, &usual), &says));
    let (merged, docs) = joined(
        "resources",
        &first,
        &[(&second, ""), (&third, "")],
        Renaming::Numbered,
    );
    let (renamed, warnings) = told(&merged);
    let kinds = ["Font", "ExtGState", "ColorSpace", "Pattern", "Vendor"];
    let expected = [2, 3]
        .iter()
        .flat_map(|at| kinds.map(|kind| format!("/{kind} resource \"F\" is \"F_{at}\"")));
    assert_eq!(renamed, expected.collect::<Vec<_>>());
    let odd = "/AcroForm/DR/Odd is not the same in both, and was left out";
    assert_eq!(warnings, [format!("1: {odd}"), format!("2: {odd}")]);

    for (mode, doc) in docs {
        let editor = doc.editor();
        let at = |path: &str| {
            let there = editor.object_at(&format!("/Root/AcroForm/DR/{path}"));
            there.unwrap_or_else(|_| panic!("{mode:?}: {path} is there"))
        };
        let keys = |path: &str| {
            let dict = at(path);
            let dict = dict.as_dict().expect("a dictionary").clone();
            let names = dict.iter().map(|(key, _)| editor.name_bytes(*key));
            let names = names.map(|name| String::from_utf8(name.expect("one").to_vec()));
            names.collect::<Result<Vec<_>, _>>().expect("in ASCII")
        };
        assert_eq!(
            keys("Font"),
            ["F", "Same", "Helv", "ZaDb", "Lost", "F_2", "F_3"],
            "{mode:?}"
        );
        for kind in &kinds[1..] {
            assert_eq!(keys(kind), ["F", "F_2", "F_3"], "{mode:?}: {kind}");
        }
        for (name, of) in [("F", 100), ("F_2", 200), ("F_3", 300)] {
            assert_eq!(at(&format!("ExtGState/{name}/LW")), Object::Int(of));
            assert_eq!(at(&format!("ColorSpace/{name}/1/Gamma")), Object::Int(of));
            assert_eq!(at(&format!("Vendor/{name}")), Object::Int(of));
        }
        assert_eq!(at("ProcSet").as_array().map(<[Object]>::len), Some(4));
        assert_eq!(at("Odd"), Object::Int(100));

        for (page, f) in ["F", "F_2", "F_3"].iter().enumerate() {
            // What is lost in its own document is so here.
            let lost = f.trim_start_matches('F');
            let expected = [
                format!("/{f} gs /{f} cs 0.5 scn /{f} CS /{f} SCN /{f} 9 Tf"),
                says[1].to_string(),
                format!("/Pattern cs /{f} scn/{f} 9 Tf"),
                "/Helv 9 Tf".to_string(),
                format!("/ZaDb{lost} 9 Tf"),
                format!("/Lost{lost} 9 Tf"),
                says[6].to_string(),
            ];
            for (annot, expected) in expected.iter().enumerate() {
                let da = format!("/Root/Pages/Kids/{page}/Annots/{annot}/DA");
                let da = editor.entry_at(&da).expect("it says one");
                let da = da
                    .as_string()
                    .map(|da| String::from_utf8_lossy(&da.bytes).into_owned());
                assert_eq!(da.as_ref(), Some(expected), "{mode:?}: {page}");
            }
        }
    }

    // One the document says and has nothing under is what the source has there,
    // where that is what every reader takes the name for, and nothing else.
    let bare = form(100, "", &["/Helv 9 Tf", "/F 9 Tf"]);
    let (merged, docs) = joined("bare", &bare, &[(&third, "")], Renaming::Numbered);
    assert_eq!(told(&merged).0, ["/Font resource \"F\" is \"F_2\""]);
    for (mode, doc) in docs {
        let there = |name: &str| {
            let path = format!("/Root/AcroForm/DR/Font/{name}");
            doc.editor().object_at(&path).is_ok()
        };
        let there = ["Helv", "F", "F_2"].map(there);
        assert_eq!(there, [true, false, true], "{mode:?}");
    }
}

/// What a source's form has that the joined one cannot is told of: the
/// signatures of its own bytes, an XFA form, and an entry the other has another
/// of. The rest is in the form.
#[test]
fn what_a_form_leaves_behind_is_told_of() {
    let signature = "<< /Type /Sig /Filter /Adobe.PPKLite /SubFilter /adbe.pkcs7.detached \
                     /ByteRange [0 1 2 3] /Contents <00> >>";
    let form = |width: u32, says: &str| {
        let sign = |name: &str, line: u32, entries: &str| {
            format!(
                "/Subtype /Widget /FT /Sig /T ({name}) /Rect [5 {} 95 {}] {entries}",
                line * 18,
                line * 18 + 18
            )
        };
        let fields = [
            sign("signed", 0, "/V 11 0 R"),
            sign("unsigned", 1, ""),
            // Its value is in the field it is in.
            "/Subtype /Widget /T (deep) /Rect [5 36 95 54] /Parent 9 0 R".to_string(),
            text_field("text", 3, "/V (kept)"),
        ];
        let form = format!("/Fields [5 0 R 6 0 R 9 0 R 8 0 R] {says}");
        let within = format!("<< /T (in) /FT /Sig /V {signature} /Kids [10 0 R] >>");
        let fields = fields.each_ref().map(String::as_str);
        let more = [
            &within,
            "<< /T (between) /Parent 9 0 R /Kids [7 0 R] >>",
            signature,
        ];
        formed(width, &form, &fields, &more)
    };
    let xfa = "/XFA [(template) (x)]";
    let first = form(100, &format!("/SigFlags 2 /Own (ours) /Both (ours) {xfa}"));
    let says = format!("/SigFlags 3 /NeedAppearances true /Both (theirs) /Theirs (new) {xfa}");
    let second = opened(&form(200, &says));
    let sources = [(&second, "again"), (&second, "twice")];
    let (merged, docs) = joined("behind", &first, &sources, Renaming::Named);
    let signature = |document: usize, field: &str| {
        let field = field.to_string();
        let kind = MergeWarningKind::SignatureDropped { field };
        MergeWarning { document, kind }
    };
    let both = MergeWarningKind::NotCarried {
        entry: "AcroForm/Both".to_string(),
    };
    let xfa = MergeWarningKind::XfaNotJoined;
    let warning = |document, kind: &MergeWarningKind| MergeWarning {
        document,
        kind: kind.clone(),
    };
    let expected = [
        signature(1, "signed"),
        signature(1, "in.between.deep"),
        warning(1, &both),
        warning(1, &xfa),
        warning(0, &xfa),
        signature(2, "signed"),
        signature(2, "in.between.deep"),
        warning(2, &both),
        warning(2, &xfa),
    ];
    assert_eq!(merged.warnings, expected);
    for (mode, doc) in docs {
        let signed = |name: &str| {
            let fields = doc.editor().fields();
            let field = fields.iter().find(|field| field.name == name);
            let field = field.unwrap_or_else(|| panic!("no {name}"));
            assert_eq!(field.kind, FieldKind::Signature);
            let editor = doc.editor();
            let mut at = Some(field.reference);
            while let Some(r) = at {
                let object = Resolve::get(&editor, r).expect("a field");
                let dict = object.as_dict().expect("a field");
                if dict.contains_key(editor.intern(b"V")) {
                    return true;
                }
                at = dict.get_ref(editor.intern(b"Parent"));
            }
            false
        };
        for (name, is_signed) in [
            ("signed", true),
            ("in.between.deep", true),
            ("again_signed", false),
            ("again_in.between.deep", false),
            ("twice_unsigned", false),
        ] {
            assert_eq!(signed(name), is_signed, "{mode:?}: {name}");
        }
        let text = in_field(&doc, "twice_text", "/V");
        let text = text.as_ref().and_then(Object::as_string);
        assert_eq!(
            text.map(|text| &text.bytes[..]),
            Some(&b"kept"[..]),
            "{mode:?}"
        );
        let says = |key: &str| {
            doc.editor()
                .object_at(&format!("/Root/AcroForm/{key}"))
                .ok()
        };
        assert_eq!(says("SigFlags"), Some(Object::Int(3)), "{mode:?}");
        assert_eq!(
            says("NeedAppearances"),
            Some(Object::Bool(true)),
            "{mode:?}"
        );
        let text = |key: &str| {
            let says = says(key);
            let text = says.as_ref().and_then(Object::as_string);
            text.map(|text| String::from_utf8_lossy(&text.bytes).into_owned())
        };
        let entries = ["Own", "Both", "Theirs"].map(text);
        let expected = ["ours", "ours", "new"].map(|text| Some(text.to_string()));
        assert_eq!(entries, expected, "{mode:?}");
        assert!(says("XFA").is_some(), "{mode:?}");
    }

    // A source without any adds no form.
    let plain = opened(&linked(200));
    let (_, docs) = joined("none", &linked(100), &[(&plain, "")], Renaming::Numbered);
    for (mode, doc) in docs {
        assert!(doc.editor().entry_at("/Root/AcroForm").is_err(), "{mode:?}");
    }
}

/// **Scripts are not edited, and one that says a renamed name is told of**, once
/// a name with how many do: in a field, in an annotation, in the catalog, in a
/// stream, in one the document has alike.
#[test]
fn scripts_that_say_a_renamed_name_are_told_of() {
    let form = |width: u32, own: &str| {
        let script = "getField\\('top.leaf'\\).value + event.value; // 'plain'";
        let calls = "f\\(\"plain, other\", 'plain', /'other'/\\);";
        let calls = format!("/AA << /C << /S /JavaScript /JS ({calls}) >> >>");
        let leaves = format!("/A << /S /JavaScript /JS ({script}) >>");
        let annots = [
            text_field("plain", 0, &calls),
            text_field("leaf", 1, "/Parent 9 0 R"),
            text_field("other", 2, "/AA << /K << /S /JavaScript /JS 10 0 R >> >>"),
            format!("/Subtype /Link /Rect [0 90 9 99] {leaves}"),
        ];
        let data = "getDest(\"place\"); getField(\"top.\" + 'plain');";
        let stream = format!("<< /Length {} >>\nstream\n{data}\nendstream", data.len());
        let bytes = formed(
            width,
            "/Fields [5 0 R 9 0 R 7 0 R]",
            &annots.each_ref().map(String::as_str),
            &["<< /T (top) /Kids [6 0 R] >>", &stream],
        );
        // What every document opens with, and what only this one does.
        let mut editor = opened(&bytes).editor();
        let page = Object::Ref(editor.page_refs()[0]);
        let fit = Object::Name(editor.intern(b"Fit"));
        for (path, value) in [
            ("/Root/Names", "<< >>"),
            ("/Root/Names/JavaScript", "<< >>"),
        ] {
            let empty = editor.set_entry(path, Object::Dict(Dict::new()));
            assert!(empty.is_ok(), "{path} {value}");
        }
        let script = |editor: &DocumentEditor, script: &str| {
            let mut action = Dict::new();
            let kind = Object::Name(editor.intern(b"JavaScript"));
            action.insert(editor.intern(b"S"), kind);
            let script = tinker_pdf_cos::PdfString::literal(script.as_bytes().to_vec());
            action.insert(editor.intern(b"JS"), Object::String(script));
            Object::Dict(action)
        };
        let all = script(&editor, "function f() { return getField('other'); }");
        let own = script(&editor, own);
        let name = |name: &[u8]| Object::String(tinker_pdf_cos::PdfString::literal(name.to_vec()));
        let names = vec![name(b"all"), all, name(b"own"), own];
        let set = editor.set_entry("/Root/Names/JavaScript/Names", Object::Array(names));
        assert!(set.is_ok());
        let mut dests = Dict::new();
        dests.insert(editor.intern(b"place"), Object::Array(vec![page, fit]));
        let set = editor.set_entry("/Root/Dests", Object::Dict(dests));
        assert!(set.is_ok());
        saved(&editor, WriteMode::Rewrite)
    };
    let first = form(100, "0");
    let second = opened(&form(200, "run('own', \"Total: plain.\", 'x,top')"));
    let (merged, docs) = joined("scripts", &first, &[(&second, "")], Renaming::Numbered);
    let said = |kind: NameKind, name: &str, scripts: usize| {
        let name = name.to_string();
        MergeWarning {
            document: 1,
            kind: MergeWarningKind::ScriptNames {
                kind,
                name,
                scripts,
            },
        }
    };
    let expected = [
        said(NameKind::Destination, "place", 1),
        said(NameKind::Script, "own", 1),
        said(NameKind::Field, "plain", 2),
        said(NameKind::Field, "top", 3),
        said(NameKind::Field, "other", 2),
    ];
    assert_eq!(merged.warnings, expected);
    for (mode, doc) in docs {
        let script = in_field(&doc, "plain_2", "/AA/C/JS");
        let script = script.as_ref().and_then(Object::as_string);
        let script = script.map(|script| String::from_utf8_lossy(&script.bytes).into_owned());
        let expected = "f(\"plain, other\", 'plain', /'other'/);";
        assert_eq!(script.as_deref(), Some(expected), "{mode:?}");
    }

    // Nothing is told of where nothing was renamed.
    let plain = linked(100);
    let (merged, _) = joined("alone", &plain, &[(&second, "")], Renaming::Numbered);
    assert_eq!(merged.warnings, []);
}

/// What many fields share, a name of a megabyte, the field they are in, a list
/// of the fields an action resets, is read for each of them up to a bound, and
/// what is past it is told of. The fields are there all the same.
#[test]
fn what_fields_share_is_read_up_to_a_bound() {
    const FIELDS: usize = 200;
    let long = "x".repeat(1 << 20);
    let form = |width: u32, field: &str, root: &str, shared: &str| {
        let annots = vec![field; FIELDS];
        let nums = (5..5 + FIELDS).map(|num| format!("{num} 0 R "));
        let nums = nums.collect::<String>();
        let root = root.replace("FIELDS", &nums);
        let [root_at, shared_at] = [5 + FIELDS, 6 + FIELDS];
        let fields = match root.is_empty() {
            true => nums,
            false => format!("{root_at} 0 R"),
        };
        let field = field.replace("SHARED", &format!("{shared_at} 0 R"));
        let field = field.replace("ROOT", &format!("{root_at} 0 R"));
        let annots: Vec<&str> = annots.iter().map(|_| field.as_str()).collect();
        let root = if root.is_empty() { "null" } else { &root };
        formed(
            width,
            &format!("/Fields [{fields}]"),
            &annots,
            &[root, shared],
        )
    };
    let widget = "/Subtype /Widget /Rect [0 0 9 9]";
    let button = format!("{widget} /FT /Btn /Ff 65536 /T (a)");
    let names = format!("[{}]", "(a) ".repeat(1 << 16));
    let shapes = [
        (
            format!("{widget} /FT /Tx /T SHARED"),
            "",
            format!("({long})"),
        ),
        (
            format!("{widget} /FT /Sig /T (a) /V << >> /Parent ROOT"),
            &*format!("<< /T ({long}) /Kids [FIELDS] >>"),
            "null".to_string(),
        ),
        (
            format!("{button} /A << /S /ResetForm /Fields SHARED >>"),
            "",
            names,
        ),
        (
            format!("{widget} /FT /Tx /T (a) /DA SHARED"),
            "",
            format!("(/F 9 Tf % {long})"),
        ),
    ];
    for (field, root, shared) in &shapes {
        let bytes = form(200, field, root, shared);
        let first = form(100, &field.replace("SHARED", "(a)"), "", "null");
        let mut editor = opened(&first).editor();
        let mut merge = Merge::new(&mut editor, MergeOptions::default());
        merge.append(&opened(&bytes), "").expect("it is put in");
        let merged = merge.finish();
        let cut = |warning: &&MergeWarning| warning.kind == MergeWarningKind::NotAllRewritten;
        let cut = merged.warnings.iter().filter(cut).count();
        assert_eq!(cut, 1, "{field}");
        let names = merged.warnings.iter().map(|warning| match &warning.kind {
            MergeWarningKind::SignatureDropped { field } => field.len(),
            _ => 0,
        });
        assert!(names.sum::<usize>() < 64 << 20, "{field}");
        let listed = editor
            .object_at("/Root/AcroForm/Fields")
            .expect("its fields");
        let listed = listed.as_array().map(<[Object]>::len);
        let added = if root.is_empty() { FIELDS } else { 1 };
        assert_eq!(listed, Some(FIELDS + added), "{field}");
    }
}

/// The fields, their order and the default resources can each be an object that
/// is something else as well, a page's annotations and its resources, and that
/// stays what it is; one that was the form's alone is gone with it.
#[test]
fn what_else_a_part_of_the_form_is_stays_as_it_is() {
    let form = |width: u32, annots: &str| {
        file(&[
            "<< /Type /Catalog /Pages 2 0 R \
             /AcroForm << /Fields 5 0 R /CO 5 0 R /DR 6 0 R >> >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            &format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} 100] /Resources 6 0 R \
                 /Annots {annots} >>"
            ),
            &format!("<< /Type /Annot {} >>", text_field("one", 0, "")),
            "[4 0 R]",
            &format!("<< /Font << /F << /Type /Font /Subtype /Type1 /BaseFont /Of{width} >> >> >>"),
        ])
    };
    for annots in ["5 0 R", "[4 0 R]"] {
        let first = form(100, annots);
        let source = opened(&form(200, annots));
        let mut editor = opened(&first).editor();
        let mut merge = Merge::new(&mut editor, MergeOptions::default());
        merge.append(&source, "").expect("it is put in");
        merge.finish();
        let list = editor.get(ObjRef::new(5, 0)).unwrap_or(Object::Null);
        assert_eq!(list.as_array().is_some(), annots == "5 0 R", "{annots}");
        for (mode, doc) in saves(annots, &first, &editor) {
            let editor = doc.editor();
            let count = |path: &str| {
                let there = editor.object_at(path).expect("it is there");
                let list = there.as_array().map(<[Object]>::len);
                list.or(there.as_dict().map(Dict::len))
            };
            for (path, expected) in [
                ("/Root/AcroForm/Fields", 2),
                ("/Root/AcroForm/CO", 2),
                ("/Root/AcroForm/DR/Font", 2),
                ("/Root/Pages/Kids/0/Annots", 1),
                ("/Root/Pages/Kids/0/Resources/Font", 1),
                ("/Root/Pages/Kids/1/Annots", 1),
                ("/Root/Pages/Kids/1/Resources/Font", 1),
            ] {
                assert_eq!(count(path), Some(expected), "{annots}, {mode:?}: {path}");
            }
        }
    }
}

// ---- structure --------------------------------------------------------------

/// An element of a [`Tagged`] document: how many it is in, what its dictionary
/// has besides what every one has, and the page it has a line of text on.
type Element<'t> = (usize, &'t str, Option<usize>);

/// A document of three pages, each `width` points wide and each a point wider
/// than the one before, tagged with `elements` and in every other way as PDF/UA
/// asks of one. A line of text is letters no other line of any has: which of
/// the documents it is in, and which of its elements.
#[derive(Clone, Copy, Default)]
struct Tagged<'t> {
    width: usize,
    /// What its metadata says it conforms to.
    claims: &'t str,
    /// Those the tree has, in their order, unless the root says what it holds.
    elements: &'t [Element<'t>],
    /// What the catalog has besides, and the root of the tree.
    catalog: &'t str,
    root: &'t str,
    /// What the first page has besides.
    page: &'t str,
    /// What is filed in the parent tree besides the pages.
    filed: &'t str,
    /// The objects from [`MORE`] on.
    more: &'t [&'t str],
}

/// The number of the object that is the first element, and of the first of
/// [`Tagged::more`].
const ELEMENTS: usize = 15;
const MORE: usize = 40;

/// What the catalog of a tagged document in English has.
const MARKED: &str = "/MarkInfo << /Marked true >> /Lang (en)";

/// What a document says that is accessible as PDF/A and the first part of PDF/UA
/// have it, and one that is as the second, which is about PDF 2.0.
const ACCESSIBLE: &str = "pdfuaid:part=\"1\" pdfaid:part=\"2\" pdfaid:conformance=\"A\"";
const ACCESSIBLE_2: &str = "pdfuaid:part=\"2\" pdfuaid:rev=\"2024\"";

impl Tagged<'_> {
    /// The line of the element `at`.
    fn line(&self, at: usize) -> String {
        let letter = |at: usize| char::from(b'A' + u8::try_from(at).expect("a letter"));
        String::from_iter([letter(self.width / 100 - 1), letter(at)])
    }

    fn packet(&self) -> String {
        let claims = self.claims;
        let spaces = [
            ("pdfuaid", "http://www.aiim.org/pdfua/ns/id/"),
            ("pdfaid", "http://www.aiim.org/pdfa/ns/id/"),
            ("dc", "http://purl.org/dc/elements/1.1/"),
        ];
        let spaces = spaces.map(|(name, uri)| format!("xmlns:{name}=\"{uri}\""));
        let spaces = spaces.join(" ");
        format!(
            "<?xpacket begin=\"\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n\
             <x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF \
             xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"><rdf:Description \
             rdf:about=\"\" {spaces} {claims}><dc:title><rdf:Alt>\
             <rdf:li xml:lang=\"x-default\">Tagged</rdf:li></rdf:Alt></dc:title>\
             </rdf:Description></rdf:RDF></x:xmpmeta>\n<?xpacket end=\"w\"?>"
        )
    }

    fn file(&self) -> Vec<u8> {
        // The elements that have a line on each page, in the order of the lines.
        let mut marked: [Vec<usize>; 3] = Default::default();
        let mut elements = Vec::new();
        for (at, (depth, entries, page)) in self.elements.iter().enumerate() {
            let above = self.elements[..at].iter().rposition(|(d, ..)| d < depth);
            let parent = above.map_or(3, |above| ELEMENTS + above);
            let (mut kids, mut on) = (String::new(), String::new());
            if let Some(page) = page {
                kids = format!("{} ", marked[*page].len());
                on = format!("/Pg {} 0 R", 9 + page);
                marked[*page].push(at);
            }
            let after = self.elements.iter().enumerate().skip(at + 1);
            let after = after.take_while(|(_, (d, ..))| d > depth);
            for (kid, _) in after.filter(|(_, (d, ..))| *d == depth + 1) {
                kids.push_str(&format!("{} 0 R ", ELEMENTS + kid));
            }
            // One that says itself what it holds is left to.
            let kids = match entries.contains("/K ") {
                true => String::new(),
                false => format!("/K [{kids}]"),
            };
            elements.push(format!(
                "<< /Type /StructElem /P {parent} 0 R {entries} {on} {kids} >>"
            ));
        }
        let refs = |elements: &[usize]| -> String {
            let refs = elements.iter().map(|at| format!("{} 0 R ", ELEMENTS + at));
            refs.collect()
        };
        let filed = marked.iter().enumerate();
        let filed = filed.map(|(page, marked)| format!("{page} [{}] ", refs(marked)));
        let filed = filed.collect::<String>();
        let tops = self.elements.iter().enumerate();
        let tops = tops.filter(|(_, (depth, ..))| *depth == 0);
        let tops: Vec<usize> = tops.map(|(at, _)| at).collect();
        let root = match self.root.contains("/K ") {
            true => self.root.to_string(),
            false => format!("{} /K [{}]", self.root, refs(&tops)),
        };
        let stream = |entries: &str, data: &str| {
            let length = data.len();
            format!("<< {entries} /Length {length} >>\nstream\n{data}\nendstream")
        };
        // A table directory with one entry: all of a program that is looked at.
        let program = "00010000000100100003000468656164000000000000001C00000036>";
        let mut objects = vec![
            format!(
                "<< /Type /Catalog /Pages 2 0 R /Metadata 4 0 R /StructTreeRoot 3 0 R \
                 /ViewerPreferences << /DisplayDocTitle true >> {} >>",
                self.catalog
            ),
            "<< /Type /Pages /Kids [9 0 R 10 0 R 11 0 R] /Count 3 >>".to_string(),
            format!("<< /Type /StructTreeRoot /ParentTree 8 0 R {root} >>"),
            stream("/Type /Metadata /Subtype /XML", &self.packet()),
            format!(
                "<< /Type /Font /Subtype /TrueType /BaseFont /ABCDEF+Acme /FirstChar 65 \
                 /LastChar 90 /Widths [{}] /Encoding /WinAnsiEncoding /FontDescriptor 6 0 R >>",
                "500 ".repeat(26)
            ),
            "<< /Type /FontDescriptor /FontName /ABCDEF+Acme /Flags 32 /FontBBox [0 0 1000 1000] \
             /ItalicAngle 0 /Ascent 800 /Descent -200 /CapHeight 700 /StemV 80 /FontFile2 7 0 R >>"
                .to_string(),
            stream("/Length1 28 /Filter /ASCIIHexDecode", program),
            format!("<< /Nums [{filed} {}] >>", self.filed),
        ];
        for page in 0..3 {
            let besides = if page == 0 { self.page } else { "" };
            objects.push(format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} 200] /Contents {} 0 R \
                 /Resources << /Font << /F1 5 0 R >> >> /StructParents {page} /Tabs /S {besides} >>",
                self.width + page,
                12 + page
            ));
        }
        for marked in &marked {
            let lines = marked.iter().enumerate().map(|(mcid, at)| {
                let (line, up) = (self.line(*at), 180 - 12 * mcid);
                format!("/P << /MCID {mcid} >> BDC BT /F1 9 Tf 9 {up} Td ({line}) Tj ET EMC\n")
            });
            objects.push(stream("", &lines.collect::<String>()));
        }
        objects.extend(elements);
        assert!(objects.len() < MORE, "the elements have no more room");
        if !self.more.is_empty() {
            objects.resize(MORE - 1, "null".to_string());
            objects.extend(self.more.iter().map(ToString::to_string));
        }
        file(&objects.iter().map(String::as_str).collect::<Vec<_>>())
    }
}

/// The lines each page of `doc` has, by their marks.
fn lines(doc: &Document) -> Vec<Vec<String>> {
    let cos = doc.cos();
    let pages = tinker_pdf_cos::pages::collect(cos);
    let lines = pages.iter().map(|page| {
        let page = cos.get(page.reference).expect("a page");
        let page = page.as_dict().expect("a dictionary");
        let Some(contents) = page.get_ref(cos.intern(b"Contents")) else {
            return Vec::new();
        };
        let text = cos.stream_decoded(contents).expect("they decode");
        let text = String::from_utf8(text).expect("they are ASCII");
        let lines = text
            .split("EMC")
            .filter_map(|part| part.split(['(', ')']).nth(1));
        lines.map(ToString::to_string).collect()
    });
    lines.collect()
}

/// What `doc` says of its structure: each element as the type it stands for,
/// with what it holds, and each line as itself; nothing where it has none.
fn shape(doc: &Document) -> String {
    fn shape(kids: &[StructKid], lines: &[Vec<String>]) -> String {
        let kids = kids.iter().map(|kid| match kid {
            StructKid::Element(element) => {
                let holds = shape(&element.kids, lines);
                format!("{}({holds})", element.standard_type)
            }
            StructKid::Content { page, mcid, .. } => match page {
                Some(page) => lines[*page as usize][*mcid as usize].clone(),
                None => "of no page".to_string(),
            },
            StructKid::Object(_) => "object".to_string(),
        });
        kids.collect::<Vec<_>>().join(" ")
    }
    let tree = doc.structure();
    tree.map_or(String::new(), |tree| shape(&tree.kids, &lines(doc)))
}

/// What a line of text is, as the structure has it.
#[derive(Clone, Debug, PartialEq)]
struct Tag {
    line: String,
    /// How wide its page is.
    width: f64,
    /// The types of the elements it is in, outermost first, as the role maps
    /// have them.
    kinds: Vec<String>,
    lang: String,
    /// What the class of its element says stands before it.
    space: Option<i64>,
    /// The lines of the cells that are its headers.
    heads: Vec<String>,
}

/// Every tagged line of `doc`, in the order of the structure. What the parent
/// tree files under each is held to be the element it is in.
fn tags(doc: &Document) -> Vec<Tag> {
    /// All that is content of the elements among `kids`, each with those it is
    /// in, outermost first.
    fn contents<'t>(
        kids: &'t [StructKid],
        within: &[&'t StructElement],
        out: &mut Vec<(Vec<&'t StructElement>, &'t StructKid)>,
    ) {
        for kid in kids {
            match kid {
                StructKid::Element(element) => {
                    contents(&element.kids, &[within, &[element]].concat(), out);
                }
                content => out.push((within.to_vec(), content)),
            }
        }
    }

    let cos = doc.cos();
    let entry = |dict: &Dict, key: &str| cos.resolve_key(dict, cos.intern(key.as_bytes()));
    let catalog = cos.catalog().expect("a catalog");
    let root = entry(&catalog, "StructTreeRoot");
    let root = root.as_dict().expect("a tree");
    let classes = entry(root, "ClassMap");
    let parents = root.get(cos.intern(b"ParentTree")).expect("a parent tree");
    let parents = trees::number_tree_of(cos, parents);
    let filed = |r: ObjRef, key: &str| {
        let holder = cos.get(r).expect("an object");
        let number = entry(holder.as_dict().expect("a dictionary"), key);
        let filed = parents
            .iter()
            .find(|(filed, _)| Some(*filed) == number.as_int());
        filed.expect("something is filed").1.clone()
    };
    let lang = entry(&catalog, "Lang");
    let lang = lang
        .as_string()
        .map_or("", |lang| std::str::from_utf8(&lang.bytes).expect("ASCII"));

    let tree = doc.structure().expect("a tree");
    assert!(tree.warnings.is_empty(), "{:?}", tree.warnings);
    let (pages, lines) = (tinker_pdf_cos::pages::collect(cos), lines(doc));
    let line = |kid: &StructKid| match kid {
        StructKid::Content { page, mcid, .. } => {
            let page = page.expect("its page") as usize;
            (page, *mcid as usize, lines[page][*mcid as usize].clone())
        }
        _ => panic!("no line"),
    };
    let mut out = Vec::new();
    let mut all = Vec::new();
    contents(&tree.kids, &[], &mut all);
    for (within, content) in all {
        let element = within.last().expect("an element");
        let at = element.reference.map(Object::Ref).expect("one of its own");
        if let StructKid::Object(r) = content {
            assert_eq!(filed(*r, "StructParent"), at, "{}", element.raw_type);
            continue;
        }
        let (page, mark, line_of_it) = line(content);
        let filed = cos.resolve(&filed(pages[page].reference, "StructParents"));
        let filed = filed.as_array().and_then(|filed| filed.get(mark));
        assert_eq!(filed, Some(&at), "{line_of_it}");
        let object = cos.resolve(&at);
        let class = entry(object.as_dict().expect("an element"), "C").as_name();
        let space = class.and_then(|class| {
            let class = classes.as_dict().and_then(|classes| classes.get(class));
            let class = cos.resolve(class.expect("the class is there"));
            entry(class.as_dict().expect("attributes"), "SpaceBefore").as_int()
        });
        let heads = element.table.iter().flat_map(|table| &table.headers);
        let heads = heads.map(|id| {
            let head = tree.element_by_id(id).expect("its header");
            line(head.kids.first().expect("a header has a line")).2
        });
        let said = within
            .iter()
            .rev()
            .find_map(|element| element.lang.as_deref());
        out.push(Tag {
            line: line_of_it,
            width: pages[page].media_box.width(),
            kinds: within
                .iter()
                .map(|element| element.standard_type.clone())
                .collect(),
            // The letters of a language have no case.
            lang: said.unwrap_or(lang).to_lowercase(),
            space,
            heads: heads.collect(),
        });
    }
    out
}

/// Seven documents that have the same names for different types, classes and
/// identifiers, each of which PDF/UA finds nothing wrong with: one with numbered
/// headings and one that numbers its own otherwise, one whose headings say no
/// level, one in another language that is no one `Document`, one that is a
/// heading and what it is the heading of, and two with types in a namespace,
/// which says different things of them, whose headings are of either sort.
fn seven_tagged() -> [Vec<u8>; 7] {
    let table = "/ID (cell) /A << /O /Table /Scope /Column >> /S /TH";
    let cell = "/A << /O /Table /Headers [(cell)] >> /S /TD";
    let first = Tagged {
        width: 100,
        claims: ACCESSIBLE,
        catalog: MARKED,
        root: "/RoleMap << /Body /P /Titled /H1 /Under /H2 >> \
               /ClassMap << /wide << /O /Layout /SpaceBefore 1 >> >> \
               /IDTree << /Names [(cell) 22 0 R] >> /ParentTreeNextKey 3",
        elements: &[
            (0, "/S /Document", None),
            (1, "/S /Titled", Some(0)),
            (1, "/S /Body /C /wide", Some(0)),
            (1, "/S /Sect", None),
            (2, "/S /Under", Some(1)),
            (2, "/S /Table", None),
            (3, "/S /TR", None),
            (4, table, Some(1)),
            (4, cell, Some(1)),
            (1, "/S /Sect", None),
            (2, "/S /H3", Some(2)),
            (2, "/S /Body /C /wide", Some(2)),
        ],
        ..Tagged::default()
    };
    let second = Tagged {
        width: 200,
        claims: ACCESSIBLE,
        catalog: MARKED,
        root: "/RoleMap << /Body /H1 /Titled /Plain /Plain /P /Sect /Sect >> \
               /ClassMap 40 0 R /IDTree << /Names [(cell) 20 0 R (note) 21 0 R] >>",
        elements: &[
            (0, "/S /Document", None),
            (1, "/S /Body", Some(0)),
            (1, "/S /Titled /C /wide", Some(0)),
            (1, "/S /Table", None),
            (2, "/S /TR", None),
            (3, table, Some(1)),
            (1, "/S /Note /ID (note)", Some(1)),
            (1, "/S /H2 /C 41 0 R", Some(1)),
            (1, "/S /Titled /C [/wide 0]", Some(2)),
            (1, "/S /Body", Some(2)),
        ],
        more: &[
            "<< /wide 42 0 R >>",
            "/wide",
            "<< /O /Layout /SpaceBefore 2 >>",
        ],
        ..Tagged::default()
    };
    let third = Tagged {
        width: 300,
        claims: ACCESSIBLE,
        catalog: MARKED,
        root: "/RoleMap << /Body /H /Titled /Under /Under /Part >>",
        elements: &[
            (0, "/S /Document", None),
            (1, "/S /Body", Some(0)),
            (1, "/S /P", Some(0)),
            (1, "/S /Titled", None),
            (2, "/S /H", Some(1)),
            (2, "/S /Sect", None),
            (3, "/S /Body", Some(1)),
            (3, "/S /P", Some(1)),
            (1, "/S /Titled", None),
            (2, "/S /H", Some(2)),
        ],
        ..Tagged::default()
    };
    let fourth = Tagged {
        width: 400,
        claims: ACCESSIBLE,
        catalog: "/MarkInfo 40 0 R /Lang (fr)",
        root: "/RoleMap << /Under /Link >>",
        elements: &[
            (0, "/S /H1", Some(0)),
            (0, "/S /P /Lang (de)", Some(0)),
            (0, "/S /Under /K [2 << /Type /OBJR /Obj 41 0 R >>]", Some(0)),
            (0, "/S /Sect", None),
            (1, "/S /H2", Some(1)),
            (1, "/S /P", Some(2)),
        ],
        page: "/Annots [41 0 R]",
        filed: "9 17 0 R",
        more: &[
            "<< /Marked true >>",
            "<< /Type /Annot /Subtype /Link /Rect [9 9 99 99] /Contents (On) /StructParent 9 \
             /F 4 /Dest [11 0 R /Fit] >>",
        ],
    };
    let fifth = Tagged {
        width: 500,
        claims: ACCESSIBLE,
        catalog: "/MarkInfo << /Marked true >> /Lang (EN)",
        elements: &[
            (0, "/S /H", Some(0)),
            (0, "/S /P", Some(0)),
            (0, "/S /Sect", None),
            (1, "/S /H", Some(1)),
            (1, "/S /P", Some(2)),
        ],
        ..Tagged::default()
    };
    let [sixth, seventh] = in_namespaces(ACCESSIBLE);
    [first, second, third, fourth, fifth, sixth, seventh].map(|tagged| tagged.file())
}

/// The last two of [`seven_tagged`], which conform to what `claims` says.
fn in_namespaces(claims: &str) -> [Tagged<'_>; 2] {
    let root = "/Namespaces [40 0 R 41 0 R] /RoleMap << /Word /Sect >> \
                /ClassMap << /wide << /O /Layout /SpaceBefore 6 >> >>";
    let sixth = Tagged {
        width: 600,
        claims,
        catalog: MARKED,
        root,
        elements: &[
            (0, "/S /Document /NS 40 0 R", None),
            (1, "/S /Titled /NS 41 0 R", Some(0)),
            (1, "/S /Word /NS 41 0 R", Some(0)),
            (1, "/S /Word", None),
            (2, "/S /H2 /NS 40 0 R", Some(1)),
            (2, "/S /Word /NS 41 0 R /C /wide", Some(1)),
            (1, "/S /Word", None),
            (2, "/S /H2 /NS 40 0 R", Some(2)),
            (2, "/S /P /NS 40 0 R", Some(2)),
        ],
        more: &[
            "<< /Type /Namespace /NS (http://iso.org/pdf2/ssn) >>",
            "<< /Type /Namespace /NS (urn:own) \
             /RoleMapNS << /Word [/P 40 0 R] /Titled [/H1 40 0 R] >> >>",
        ],
        ..Tagged::default()
    };
    let seventh = Tagged {
        width: 700,
        root: "/Namespaces [40 0 R 41 0 R] /RoleMap << /Word /P >>",
        elements: &[
            (0, "/S /Document /NS 40 0 R", None),
            (1, "/S /H /NS 40 0 R", Some(0)),
            (1, "/S /Titled /NS 41 0 R", Some(0)),
            (1, "/S /Word /NS 41 0 R", None),
            (2, "/S /H /NS 40 0 R", Some(1)),
            (2, "/S /Titled /NS 41 0 R", Some(1)),
            (1, "/S /Word", Some(2)),
        ],
        more: &[
            "<< /Type /Namespace /NS (http://iso.org/pdf2/ssn) >>",
            "<< /Type /Namespace /NS (urn:own) \
             /RoleMapNS << /Word [/Sect 40 0 R] /Titled [/P 40 0 R] >> >>",
        ],
        ..sixth
    };
    [sixth, seventh]
}

/// The level each heading that says none is of, by its line, where a document
/// it is put with has headings that say theirs.
const LEVELS: [(&str, &str); 8] = [
    ("CB", "H1"),
    ("CE", "H2"),
    ("CG", "H3"),
    ("CJ", "H2"),
    ("EA", "H1"),
    ("ED", "H2"),
    ("GB", "H1"),
    ("GE", "H2"),
];

/// Holds what `doc` has of `sources` to what they say themselves, whether their
/// headings are numbered there or `are_plain`: each has its lines in the order
/// they were in, with nothing of another among them but in the one others are
/// in the middle of.
fn same_tags(doc: &Document, sources: &[&Document], are_plain: bool, what: &str) {
    let mut found = tags(doc);
    for source in sources {
        let expected = tags(source).into_iter().map(|mut tag| {
            let level = LEVELS.iter().find(|(line, _)| *line == tag.line);
            if let (Some((_, level)), false) = (level, are_plain) {
                *tag.kinds.last_mut().expect("a type") = level.to_string();
            }
            tag
        });
        let expected: Vec<Tag> = expected.collect();
        let is_theirs = |tag: &Tag| expected.iter().any(|theirs| theirs.line == tag.line);
        let (mut theirs, others): (Vec<Tag>, Vec<Tag>) = found.into_iter().partition(is_theirs);
        assert_eq!(theirs.len(), expected.len(), "{what}");
        for (tag, expected) in theirs.iter_mut().zip(&expected) {
            // It may be in a `Document` more than it was.
            let kinds = tag.kinds.len() - expected.kinds.len();
            let more: Vec<String> = tag.kinds.drain(..kinds).collect();
            assert!(
                more.iter().all(|kind| kind == "Document"),
                "{what}: {more:?}"
            );
        }
        assert_eq!(theirs, expected, "{what}");
        found = others;
    }
    assert_eq!(found, [], "{what}");
}

/// **What PDF/UA finds nothing wrong with in two documents, it finds nothing
/// wrong with in the one they are merged into**, wherever the pages went, though
/// they have the same names for different types, classes and identifiers, and
/// headings of different sorts; nor what PDF/A asks of what is tagged. Each line
/// of text is of what it was, in the language it was in.
#[test]
fn a_merged_tagged_document_passes_what_each_source_passed() {
    let bytes = seven_tagged();
    let docs: Vec<Document> = bytes.iter().map(|bytes| opened(bytes)).collect();
    let passes = |doc: &Document, what: &str| {
        let verdict = doc.validate_pdfua();
        assert_eq!(verdict.part, Some(PdfUaPart::One), "{what}");
        assert!(
            verdict.findings.is_empty(),
            "{what}: {:#?}",
            verdict.findings
        );
        let verdict = doc.validate_pdfa_with(PdfACoverage::STRUCTURE);
        let claim = verdict.flavour.map(|flavour| flavour.to_string());
        assert_eq!(claim.as_deref(), Some("PDF/A-2A"), "{what}");
        assert!(
            verdict.findings.is_empty(),
            "{what}: {:#?}",
            verdict.findings
        );
    };
    for (at, doc) in docs.iter().enumerate() {
        passes(doc, &format!("{at} itself"));
    }
    let is_plain = |at: usize| [2, 4, 6].contains(&at);
    for (one, first) in bytes.iter().enumerate() {
        for (two, source) in docs.iter().enumerate() {
            for at in 0..=3 {
                let what = format!("{two} at {at} of {one}");
                let (_, saved) = merged(&what, first, &[(source, "two", at)], Renaming::Numbered);
                for (mode, doc) in saved {
                    let what = format!("{what}, {mode:?}");
                    passes(&doc, &what);
                    if one != two {
                        let are_plain = is_plain(one) && is_plain(two);
                        same_tags(&doc, &[&docs[one], source], are_plain, &what);
                    }
                }
            }
        }
    }

    // All of them in one, one after another and each inside the one before.
    let all: Vec<&Document> = docs.iter().collect();
    for step in [3, 1] {
        let sources = (1..).zip(&docs[1..]);
        let sources = sources.map(|(nth, doc)| (doc, "one", nth * step));
        let sources: Vec<(&Document, &str, u32)> = sources.collect();
        let what = format!("all, every {step} pages");
        let (_, saved) = merged(&what, &bytes[0], &sources, Renaming::Named);
        for (mode, doc) in saved {
            let what = format!("{what}, {mode:?}");
            passes(&doc, &what);
            same_tags(&doc, &all, false, &what);
        }
    }
}

/// `sources` put into the document `first` holds as [`merged`] has it, one
/// result of the two saves, which say the same of their structure.
fn tagged(
    label: &str,
    first: &[u8],
    sources: &[(&Document, &str, u32)],
) -> ((Vec<String>, Vec<String>), Document) {
    let (merged, mut docs) = merged(label, first, sources, Renaming::Numbered);
    let (_, doc) = docs.pop().expect("a rewrite");
    let (_, updated) = docs.pop().expect("an update");
    assert_eq!(shape(&doc), shape(&updated), "{label}");
    (told(&merged), doc)
}

/// The dictionary at `path` of `doc`, each value as the name, the number or the
/// kind of thing it is.
fn entries(doc: &Document, path: &str) -> Vec<(String, String)> {
    let editor = doc.editor();
    let dict = editor.object_at(path).expect("it is there");
    let name = |name: Name| {
        let bytes = editor.name_bytes(name).expect("a name");
        String::from_utf8_lossy(&bytes).into_owned()
    };
    let dict = dict.as_dict().expect("a dictionary").iter();
    let said = |value: &Object| match &*editor.resolve(value) {
        Object::Name(value) => name(*value),
        Object::Dict(dict) => format!("{} entries", dict.len()),
        value => format!("{value:?}"),
    };
    let entries = dict.map(|(key, value)| (name(*key), said(value)));
    entries.collect()
}

/// **A type, a class and an identifier are renamed where the document has them
/// for something else**, under either way of naming, and a source that agrees
/// with one before it shares what that was given; an identifier is one
/// element's, whoever agrees. What no element says comes under its own name or
/// not at all.
#[test]
fn types_classes_and_identifiers_are_renamed_where_they_are_taken() {
    let bytes = seven_tagged();
    let [first, second] = [0, 1].map(|at| opened(&bytes[at]));
    for (renaming, new) in [
        (Renaming::Numbered, ["_2"; 2]),
        (Renaming::Named, ["one_", "one_"]),
    ] {
        let called = |name: &str| match renaming {
            Renaming::Numbered => format!("{name}{}", new[0]),
            _ => format!("{}{name}", new[0]),
        };
        let sources = [(&second, "one"), (&second, "two"), (&first, "three")];
        let (merged, docs) = joined("types", &bytes[0], &sources, renaming);
        let again = match renaming {
            Renaming::Numbered => ["cell_3", "note_2", "cell_4"],
            _ => ["two_cell", "two_note", "three_cell"],
        };
        let said = |of: &str, name: &str, new: &str| format!("{of} {name:?} is {new:?}");
        let one = [
            said("structure type", "Body", &called("Body")),
            said("structure type", "Titled", &called("Titled")),
            said("attribute class", "wide", &called("wide")),
        ];
        let two = [
            said("structure element", "cell", again[0]),
            said("structure element", "note", again[1]),
        ];
        let expected = [
            &one[..],
            &[said("structure element", "cell", &called("cell"))],
            &one[..],
            &two[..],
            &[said("structure element", "cell", again[2])],
        ];
        assert_eq!(told(&merged), (expected.concat(), Vec::new()));
        for (mode, doc) in docs {
            let entry = |key: &str, value: &str| (key.to_string(), value.to_string());
            // What the second maps its `Titled` to is of no element, and so
            // comes under its own name, which nothing had.
            let mut roles = entries(&doc, "/Root/StructTreeRoot/RoleMap");
            roles.sort();
            let mut expected = [
                entry("Body", "P"),
                entry("Titled", "H1"),
                entry("Under", "H2"),
                entry(&called("Body"), "H1"),
                entry(&called("Titled"), "Plain"),
                entry("Plain", "P"),
            ];
            expected.sort();
            assert_eq!(roles, expected, "{mode:?}");
            let classes = entries(&doc, "/Root/StructTreeRoot/ClassMap");
            let expected = [
                entry("wide", "2 entries"),
                entry(&called("wide"), "2 entries"),
            ];
            assert_eq!(classes, expected, "{mode:?}");
            let ids = doc.editor().entry_at("/Root/StructTreeRoot/IDTree");
            let ids = trees::name_tree_of(doc.cos(), &ids.expect("a tree of identifiers"));
            let ids = ids.iter().map(|(id, element)| {
                let element = doc.cos().resolve(element);
                let said = element
                    .as_dict()
                    .and_then(|dict| dict.get(doc.cos().intern(b"ID")));
                let said = said.and_then(Object::as_string).map(|id| &id.bytes);
                assert_eq!(said, Some(id), "{mode:?}: what it leads to says it");
                String::from_utf8_lossy(id).into_owned()
            });
            let ids: Vec<String> = ids.collect();
            let mut expected = vec!["cell", "note"];
            let called = called("cell");
            expected.extend([&called[..], again[0], again[1], again[2]]);
            expected.sort_unstable();
            assert_eq!(ids, expected, "{mode:?}");
        }
    }
}

/// A standard type is what the standard has it for, and one that an element of a
/// namespace says is that namespace's: neither can be called something else, and
/// so where a document's role map has another meaning for one that another
/// document says, it is its own elements that are.
#[test]
fn a_type_that_can_be_called_nothing_else_is_freed_for_what_says_it() {
    let own = Tagged {
        width: 100,
        catalog: MARKED,
        root: "/RoleMap << /Document /Part /H1 /P /Own /H1 /Word /Sect >>",
        elements: &[
            (0, "/S /Document", None),
            (1, "/S /H1", Some(0)),
            (1, "/S /Own", Some(0)),
            (1, "/S /Word", None),
            (2, "/S /P", Some(1)),
        ],
        ..Tagged::default()
    };
    let standard = Tagged {
        width: 200,
        root: "/RoleMap << /Word /P >>",
        elements: &[
            (0, "/S /Document", None),
            (1, "/S /H1", Some(0)),
            (1, "/S /Word /NS 40 0 R", Some(1)),
        ],
        more: &["<< /Type /Namespace /NS (urn:own) >>"],
        ..own
    };
    let (own, standard) = (own.file(), standard.file());
    let own_is = "Part(P(AB) P(AC) Sect(P(AE)))";
    let standard_is = "Document(H1(BB) P(BC))";
    assert_eq!(shape(&opened(&own)), own_is);
    assert_eq!(shape(&opened(&standard)), standard_is);

    let renamed = ["Document", "H1", "Word"].map(|kind| {
        let new = format!("{kind}_2");
        format!("structure type {kind:?} is {new:?}")
    });
    let one = [(&opened(&standard), "", 3)];
    let (merged, _) = merged("into its own", &own, &one, Renaming::Numbered);
    assert!(merged.renamed.iter().all(|renamed| renamed.document == 0));
    let ((mut said, warnings), doc) = tagged("into its own", &own, &one);
    said.sort();
    assert_eq!((&said[..], &warnings[..]), (&renamed[..], &[][..]));
    assert_eq!(shape(&doc), format!("{own_is} {standard_is}"));
    let roles = entries(&doc, "/Root/StructTreeRoot/RoleMap");
    let own_maps = |key: &str, role: &str| (key.to_string(), role.to_string());
    let expected = [
        own_maps("Own", "H1_2"),
        own_maps("Word", "P"),
        own_maps("Document_2", "Part"),
        own_maps("H1_2", "P"),
        own_maps("Word_2", "Sect"),
    ];
    assert_eq!(roles, expected);

    let one = [(&opened(&own), "", 3)];
    let ((mut said, warnings), doc) = tagged("its own into", &standard, &one);
    said.sort();
    assert_eq!((&said[..], &warnings[..]), (&renamed[..], &[][..]));
    assert_eq!(shape(&doc), format!("{standard_is} {own_is}"));

    // A `Document` that the merge makes is one, whatever the document's are: the
    // source has the heading of what holds it.
    let headed = Tagged {
        width: 300,
        root: "",
        elements: &[(0, "/S /H", Some(0)), (0, "/S /P", Some(1))],
        more: &[],
        ..Tagged::default()
    };
    let (told, doc) = tagged("made", &own, &[(&opened(&headed.file()), "", 3)]);
    assert_eq!(told.0, ["structure type \"Document\" is \"Document_2\""]);
    assert_eq!(shape(&doc), format!("{own_is} Document(H(CA) P(CB))"));
}

/// Two sources that have the same type, one of them for one that a namespace
/// calls so: that is what it stays, and the later has another name for it.
#[test]
fn a_type_of_a_namespace_stays_what_it_is() {
    let of = |width, root, elements| Tagged {
        width,
        catalog: MARKED,
        root,
        elements,
        more: &["<< /Type /Namespace /NS (urn:own) >>"],
        ..Tagged::default()
    };
    let plain = of(100, "", &[(0, "/S /P", Some(0))]).file();
    let spaced = of(
        200,
        "/RoleMap << /Word /P >>",
        &[(0, "/S /Word /NS 40 0 R", Some(0))],
    );
    let other = of(
        300,
        "/RoleMap << /Word /Sect >>",
        &[(0, "/S /Word", Some(0))],
    );
    let [spaced, other] = [spaced, other].map(|tagged| opened(&tagged.file()));
    let sources = [(&spaced, "", 3), (&other, "", 6)];
    let ((said, _), doc) = tagged("a namespace's first", &plain, &sources);
    assert_eq!(said, ["structure type \"Word\" is \"Word_2\""]);
    assert_eq!(shape(&doc), "P(AA) P(BA) Sect(CA)");
}

/// Everything of a source is filed under a number that nothing of the document
/// is, nor says it is, wherever its numbers end, and an object that says one
/// that its own document files nothing under says none.
#[test]
fn what_is_filed_is_under_a_number_of_its_own() {
    let square = "/Type /Annot /Subtype /Square /Rect [9 9 99 99] /F 4";
    let first = Tagged {
        width: 100,
        catalog: MARKED,
        root: "/ParentTreeNextKey 2147483645",
        elements: &[(0, "/S /P", Some(0)), (0, "/S /P", Some(2))],
        page: "/Annots [40 0 R]",
        more: &[&format!("<< {square} /StructParent 3 >>")],
        ..Tagged::default()
    };
    let link = "/S /Link /K [0 << /Type /OBJR /Obj 40 0 R >>]";
    let second = Tagged {
        width: 200,
        root: "",
        elements: &[(0, link, Some(0)), (0, "/S /P", Some(1))],
        page: "/Annots [40 0 R 41 0 R]",
        filed: "9 15 0 R",
        more: &[
            "<< /Type /Annot /Subtype /Link /Rect [9 9 99 99] /StructParent 9 /Dest [0 /Fit] >>",
            &format!("<< {square} /StructParent 8 >>"),
        ],
        ..first
    };
    let first = first.file();
    let second = opened(&second.file());
    let (told, doc) = tagged("numbers", &first, &[(&second, "", 3)]);
    assert_eq!(told, (Vec::new(), Vec::new()));
    same_tags(&doc, &[&opened(&first), &second], true, "numbers");
    // The numbers of its parent tree, and the one it says is next.
    let numbers = |doc: &Document| {
        let editor = doc.editor();
        let at = |path: &str| editor.entry_at(&format!("/Root/StructTreeRoot/{path}"));
        let filed = trees::number_tree_of(doc.cos(), &at("ParentTree").expect("a parent tree"));
        let next = at("ParentTreeNextKey").ok().and_then(|next| next.as_int());
        let filed = filed.iter().map(|(number, _)| *number);
        (filed.collect::<Vec<_>>(), next)
    };
    let expected = [0, 1, 2, 4, 5, 2_147_483_645, 2_147_483_646];
    assert_eq!(numbers(&doc), (expected.to_vec(), Some(2_147_483_647)));
    let editor = doc.editor();
    let says = |path: &str| editor.object_at(&format!("/Root/Pages/Kids/{path}")).ok();
    assert_eq!(says("0/Annots/0/StructParent"), Some(Object::Int(3)));
    assert_eq!(says("3/Annots/1/StructParent"), None);

    // What a document with no tree says is as much its own.
    let untagged = file(&[
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 50 50] /StructParents 7 >>",
    ]);
    let (_, doc) = tagged("numbers of nothing", &untagged, &[(&second, "", 1)]);
    assert_eq!(numbers(&doc), (vec![8, 9, 10, 11], Some(12)));
    same_tags(&doc, &[&second], true, "numbers of nothing");
}

/// Whether a document is tagged, and in what language it is, it says for its own
/// pages: what another says of its is said on its elements, where it can be, and
/// told of where it cannot. A document with no pages says what the first with
/// some does.
#[test]
fn a_document_says_of_its_tags_what_its_own_pages_are() {
    let with = |width, catalog| {
        let elements = &[(0, "/S /P", Some(0)), (0, "/S /P /Lang (de)", Some(1))];
        let of = Tagged {
            width,
            catalog,
            elements,
            ..Tagged::default()
        };
        of.file()
    };
    let bare = |catalog: &str| {
        let catalog = format!("<< /Type /Catalog /Pages 2 0 R {catalog} >>");
        file(&[&catalog, "<< /Type /Pages /Kids [] /Count 0 >>"])
    };
    let untagged = |catalog: &str| {
        let catalog = format!("<< /Type /Catalog /Pages 2 0 R {catalog} >>");
        file(&[
            &catalog,
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 50 50] /Resources << >> >>",
        ])
    };
    let tagged_here = "1: the document it is in says that it is tagged, and it does not";
    let tagged_there = "1: it says that it is tagged, and the document it is in does not";
    let no_language = "1: /Lang is not the same in both, and was left out";
    let titled_there = "1: /ViewerPreferences is not the same in both, and was left out";
    let english = with(100, MARKED);
    let french = "/MarkInfo << /Marked true /Suspects true /UserProperties true >> /Lang (fr)";
    let every = [
        ("Marked", true),
        ("Suspects", true),
        ("UserProperties", true),
    ];
    // The document, what is put in, what the joined document says of its tags
    // and its language, what each line of the source is in, and what is told.
    type Case<'c> = (
        &'c str,
        Vec<u8>,
        Vec<u8>,
        &'c [(&'c str, bool)],
        Option<&'c str>,
        &'c [&'c str],
        &'c [&'c str],
    );
    let cases: [Case<'_>; 10] = [
        (
            "alike",
            english.clone(),
            with(200, MARKED),
            &every[..1],
            Some("en"),
            &["en", "de"],
            &[],
        ),
        (
            "another",
            english.clone(),
            with(200, french),
            &every,
            Some("en"),
            &["fr", "de"],
            &[],
        ),
        (
            "not marked",
            english.clone(),
            with(200, "/Lang (EN)"),
            &every[..1],
            Some("en"),
            &["en", "de"],
            &[tagged_here],
        ),
        (
            "says no language",
            english.clone(),
            with(200, "/MarkInfo << /Marked true >>"),
            &every[..1],
            Some("en"),
            &["en", "de"],
            &[],
        ),
        (
            "into one that says nothing",
            with(100, ""),
            with(200, french),
            &every[1..],
            None,
            &["fr", "de"],
            &[tagged_there],
        ),
        (
            "untagged",
            english.clone(),
            untagged(""),
            &every[..1],
            Some("en"),
            &[],
            &[tagged_here],
        ),
        (
            "untagged, in another",
            english,
            untagged("/Lang (fr)"),
            &every[..1],
            Some("en"),
            &[],
            &[tagged_here, no_language],
        ),
        (
            "into one that is not tagged",
            untagged("/Lang (en)"),
            with(200, MARKED),
            &[],
            Some("en"),
            &["en", "de"],
            &[tagged_there, titled_there],
        ),
        (
            "into none",
            bare("/Lang (en)"),
            with(200, french),
            &every,
            Some("fr"),
            &["fr", "de"],
            &[titled_there],
        ),
        (
            "into none, with none",
            bare(MARKED),
            with(200, "/MarkInfo << /Marked false >>"),
            &[("Marked", false)],
            Some("en"),
            &["en", "de"],
            &[titled_there],
        ),
    ];
    for (label, first, second, marks, lang, langs, warnings) in cases {
        let at = opened(&first).page_count();
        let ((_, told), doc) = tagged(label, &first, &[(&opened(&second), "", at)]);
        assert_eq!(told, warnings, "{label}");
        let marks: Vec<(String, String)> = marks
            .iter()
            .map(|(mark, says)| (mark.to_string(), format!("{:?}", Object::Bool(*says))))
            .collect();
        let editor = doc.editor();
        let said = match editor.object_at("/Root/MarkInfo") {
            Ok(_) => entries(&doc, "/Root/MarkInfo"),
            Err(_) => Vec::new(),
        };
        assert_eq!(said, marks, "{label}");
        let said = editor.object_at("/Root/Lang").ok();
        let said = said.as_ref().and_then(Object::as_string);
        assert_eq!(
            said.map(|lang| &lang.bytes[..]),
            lang.map(str::as_bytes),
            "{label}"
        );
        let tags = match shape(&doc).is_empty() {
            true => Vec::new(),
            false => tags(&doc),
        };
        let theirs = tags.into_iter().filter(|tag| tag.line.starts_with('B'));
        let said: Vec<String> = theirs.map(|tag| tag.lang).collect();
        assert_eq!(said, langs, "{label}");
    }
}

/// **A source's elements go where its pages do**: before what is all of later
/// pages, into a `Document` that is of pages on both sides of them, and past
/// what would come after a heading more than one level above it.
#[test]
fn a_source_s_elements_go_where_its_pages_do() {
    fn of(width: usize, elements: &[Element<'_>]) -> Vec<u8> {
        let of = Tagged {
            width,
            catalog: MARKED,
            elements,
            ..Tagged::default()
        };
        of.file()
    }
    let section = of(200, &[(0, "/S /Sect", None), (1, "/S /P", Some(0))]);
    let is = "Sect(P(BB))";
    let flat = of(
        100,
        &[
            (0, "/S /P", Some(0)),
            (0, "/S /P", Some(1)),
            (0, "/S /P", Some(2)),
        ],
    );
    let nested = of(
        100,
        &[
            (0, "/S /Document", None),
            (1, "/S /Document", None),
            (2, "/S /P", Some(0)),
            (1, "/S /Document", None),
            (2, "/S /P", Some(1)),
            (2, "/S /P", Some(2)),
        ],
    );
    let spanning = of(
        100,
        &[
            (0, "/S /Div", None),
            (0, "/S /Sect", None),
            (1, "/S /P", Some(0)),
            (1, "/S /P", Some(1)),
            (0, "/S /P", Some(2)),
        ],
    );
    let headed = |last| of(200, &[(0, "/S /H1", Some(0)), (0, last, Some(1))]);
    let sections = of(
        100,
        &[
            (0, "/S /Document", None),
            (1, "/S /H1", Some(0)),
            (1, "/S /H2", Some(0)),
            (1, "/S /P", Some(1)),
            (1, "/S /Sect", None),
            (2, "/S /H3", Some(1)),
            (2, "/S /H4", Some(2)),
            (1, "/S /P", Some(2)),
            (1, "/S /H2", Some(2)),
        ],
    );
    let [level_one, level_two] = ["/S /H1", "/S /H2"].map(headed);
    let before = "H1(AB) H2(AC)";
    let (after, last) = ("P(AD) Sect(H3(AF) H4(AG))", "P(AH) H2(AI)");
    let cases = [
        (&flat, &section, 0, format!("{is} P(AA) P(AB) P(AC)")),
        (&flat, &section, 1, format!("P(AA) {is} P(AB) P(AC)")),
        (&flat, &section, 3, format!("P(AA) P(AB) P(AC) {is}")),
        (
            &nested,
            &section,
            1,
            format!("Document(Document(P(AC)) {is} Document(P(AE) P(AF)))"),
        ),
        (
            &nested,
            &section,
            2,
            format!("Document(Document(P(AC)) Document(P(AE) {is} P(AF)))"),
        ),
        (
            &nested,
            &section,
            3,
            format!("Document(Document(P(AC)) Document(P(AE) P(AF))) {is}"),
        ),
        // What is of pages on both sides and no `Document` is not come between,
        // and what is of none is passed by.
        (
            &spanning,
            &section,
            1,
            format!("Div() Sect(P(AC) P(AD)) {is} P(AE)"),
        ),
        // Nothing goes down more than a level: after `H1`, what is under the `H2`
        // before is not come before.
        (
            &sections,
            &level_two,
            1,
            format!("Document({before} H1(BA) H2(BB) {after} {last})"),
        ),
        (
            &sections,
            &level_one,
            1,
            format!("Document({before} {after} H1(BA) H1(BB) {last})"),
        ),
        (
            &sections,
            &section,
            1,
            format!("Document({before} {is} {after} {last})"),
        ),
    ];
    for (nth, (first, source, at, expected)) in cases.iter().enumerate() {
        let what = format!("place {nth}");
        let source = opened(source);
        let (told, doc) = tagged(&what, first, &[(&source, "", *at)]);
        assert_eq!(told, (Vec::new(), Vec::new()), "{what}");
        assert_eq!(&shape(&doc), expected, "{what}");
        same_tags(&doc, &[&opened(first), &source], false, &what);
    }

    // One source in another, and one after both.
    let sources = [&nested, &section, &flat].map(|bytes| opened(bytes));
    let [nested, section, flat] = &sources;
    let one = of(400, &[(0, "/S /P", Some(0)), (0, "/S /P", Some(2))]);
    let sources = [(nested, "", 1), (section, "", 3), (flat, "", 9)];
    let (_, doc) = tagged("one in another", &one, &sources);
    let nested = format!("Document(Document(P(AC)) Document(P(AE) {is} P(AF)))");
    assert_eq!(
        shape(&doc),
        format!("P(DA) {nested} P(DB) P(AA) P(AB) P(AC)")
    );
}

/// The namespace of PDF 2.0.
const PDF_2: &str = "http://iso.org/pdf2/ssn";

/// **A tree of PDF 2.0 holds one `Document`, and a joined one holds one**: the
/// documents are in it, each `Document` as it was, and one that is no `Document`
/// in one of its own. A namespace that both have alike is one, and one they say
/// different things of is two.
#[test]
fn a_tree_of_pdf_2_holds_one_document() {
    let [first, second] = in_namespaces(ACCESSIBLE_2).map(|tagged| tagged.file());
    let docs = [&first, &second].map(|bytes| opened(bytes));
    let older = Tagged {
        width: 200,
        catalog: MARKED,
        elements: &[(0, "/S /H1", Some(0)), (0, "/S /P", Some(1))],
        ..Tagged::default()
    };
    let older = opened(&older.file());
    let passes = |doc: &Document, what: &str| {
        let verdict = doc.validate_pdfua();
        assert_eq!(verdict.part, Some(PdfUaPart::Two), "{what}");
        assert!(
            verdict.findings.is_empty(),
            "{what}: {:#?}",
            verdict.findings
        );
        let editor = doc.editor();
        let kids = editor
            .object_at("/Root/StructTreeRoot/K")
            .expect("its kids");
        assert_eq!(kids.as_array().map(<[Object]>::len), Some(1), "{what}");
        let said = editor.object_at("/Root/StructTreeRoot/K/0/NS/NS");
        let said = said.expect("its namespace");
        assert_eq!(
            said.as_string().map(|uri| &uri.bytes[..]),
            Some(PDF_2.as_bytes()),
            "{what}"
        );
    };
    let is_first = shape(&docs[0]);
    let is_second = "Document(H1(GB) P(GC) Sect(H2(GE) P(GF)) P(GG))";
    let is_older = "Document(H1(BA) P(BB))";
    passes(&docs[0], "the first");
    let (_, doc) = tagged("two", &first, &[(&docs[1], "", 3)]);
    passes(&doc, "two");
    assert_eq!(shape(&doc), format!("Document({is_first} {is_second})"));
    let spaces = |doc: &Document| doc.structure().expect("a tree").namespaces;
    assert_eq!(spaces(&doc), [PDF_2, "urn:own", "urn:own"]);

    let sources = [(&docs[1], "", 3), (&older, "", 3), (&docs[0], "", 0)];
    let (_, doc) = tagged("four", &first, &sources);
    passes(&doc, "four");
    let expected = format!("Document({is_first} {is_first} {is_older} {is_second})");
    assert_eq!(shape(&doc), expected);
    assert_eq!(spaces(&doc), [PDF_2, "urn:own", "urn:own"]);

    // In the middle of the one, they are in that, and need none of their own.
    let (_, doc) = tagged("within", &first, &[(&docs[1], "", 1), (&older, "", 1)]);
    let (before, after) = is_first.split_once(" Sect").expect("a section");
    let expected = format!("{before} H1(BA) P(BB) {is_second} Sect{after}");
    assert_eq!(shape(&doc), expected);
    passes(&doc, "within");
}

/// An element can be written in what holds it, what one holds can be a list
/// that is an object, and a tree can lead back into itself or be as deep as it
/// has elements: each element is read once, wherever it stands, and says by the
/// new names what it said by the old ones.
#[test]
fn a_tree_is_read_however_it_is_written() {
    let line = |page: usize, mark: usize| {
        let page = 9 + page;
        format!("<< /Type /MCR /Pg {page} 0 R /MCID {mark} >>")
    };
    let listed = format!(
        "[15 0 R 16 0 R << /S /Sect /K [<< /S /Under /K {} >> \
         << /S /Body /ID (cell) /C [/wide 0] /K [{}] >>] >>]",
        line(1, 0),
        line(2, 0)
    );
    let wild = Tagged {
        width: 200,
        catalog: MARKED,
        root: "/RoleMap << /Body /H /Under /P >> /K << /S /Document /K 40 0 R >> \
               /ClassMap << /wide 42 0 R >>",
        elements: &[
            (0, "/S /Body", Some(0)),
            (0, "/S /Sect /K [17 0 R 17 0 R 16 0 R 15 0 R]", None),
            (0, "/S /Body /K 41 0 R", Some(0)),
            // Filed, and in no tree.
            (0, "/S /Under", Some(1)),
            (0, "/S /Under", Some(2)),
        ],
        more: &[&listed, "[1 17 0 R]", "<< /O /Layout /SpaceBefore 2 >>"],
        ..Tagged::default()
    };
    let wild = wild.file();
    let numbered = Tagged {
        width: 100,
        catalog: MARKED,
        root: "/RoleMap << /Body /P /Under /H1 >> /IDTree << /Names [(cell) 16 0 R] >> \
               /ClassMap << /wide << /O /Layout /SpaceBefore 1 >> >>",
        elements: &[
            (0, "/S /Under", Some(0)),
            (0, "/S /Body /ID (cell) /C /wide", Some(1)),
        ],
        ..Tagged::default()
    };
    let numbered = numbered.file();
    let is_wild = |levels: [&str; 3]| {
        let [one, two, three] = levels;
        let twice = format!("{two}(BC) {two}(BC) {one}(BA)");
        format!("Document({one}(BA) Sect({twice}) Sect(P(BD) {three}(BE)))")
    };
    assert_eq!(shape(&opened(&wild)), is_wild(["H", "H", "H"]));
    let is_numbered = shape(&opened(&numbered));

    let numbers = "3 of its headings had no level, and are given one";
    let (told, doc) = tagged("into", &numbered, &[(&opened(&wild), "", 3)]);
    let renamed = [
        "structure type \"Body\" is \"Body_2\"",
        "structure type \"Under\" is \"Under_2\"",
        "attribute class \"wide\" is \"wide_2\"",
        "structure element \"cell\" is \"cell_2\"",
    ];
    assert_eq!(told.0, renamed);
    assert_eq!(told.1, [format!("1: {numbers}")]);
    let levels = is_wild(["H1", "H2", "H2"]);
    assert_eq!(shape(&doc), format!("{is_numbered} {levels}"));

    let (told, doc) = tagged("and others into it", &wild, &[(&opened(&numbered), "", 3)]);
    assert_eq!(told.1, [format!("0: {numbers}")]);
    assert_eq!(shape(&doc), format!("{levels} {is_numbered}"));
}

/// A tree as deep as it has elements is read to its end, which is a heading of
/// the first level, and says what it is called here.
#[test]
fn a_tree_is_read_however_deep_it_is() {
    const DEPTH: usize = 50_000;
    let mut chain: Vec<String> = (1..DEPTH)
        .map(|at| format!("<< /S /Sect /P {} 0 R /K {} 0 R >>", 3 + at, 5 + at))
        .collect();
    let last = 4 + DEPTH;
    chain.push(format!(
        "<< /S /H /ID (last) /P {} 0 R /Pg 3 0 R /K 0 >>",
        last - 1
    ));
    chain[0] = chain[0].replace("/P 4 0 R", "/P 4 0 R /ID (first)");
    let page = "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 50 50] /StructParents 0 >>";
    let root = format!("<< /K 5 0 R /ParentTree << /Nums [0 [{last} 0 R]] >> >>");
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 4 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        page,
        &root,
    ];
    objects.extend(chain.iter().map(String::as_str));
    let deep = opened(&file(&objects));
    let first = Tagged {
        width: 100,
        elements: &[
            (0, "/S /H1 /ID (first)", Some(0)),
            (0, "/S /P /ID (last)", Some(1)),
        ],
        ..Tagged::default()
    };
    let first = opened(&first.file());
    let mut editor = first.editor();
    let mut merge = Merge::new(&mut editor, MergeOptions::default());
    merge.append(&deep, "").expect("it is put in");
    let (renamed, warnings) = told(&merge.finish());
    let renamed_to = |id: &str| format!("structure element {id:?} is \"{id}_2\"");
    assert_eq!(renamed, ["first", "last"].map(renamed_to));
    assert_eq!(
        warnings,
        ["1: 1 of its headings had no level, and are given one"]
    );
    let filed = trees::number_tree_of(
        &editor,
        &editor
            .entry_at("/Root/StructTreeRoot/ParentTree")
            .expect("a parent tree"),
    );
    let filed = &filed.last().expect("the last").1;
    let last = editor
        .resolve(filed)
        .as_array()
        .and_then(|filed| filed.first()?.as_objref());
    let last = last.expect("the last element");
    let said = |key: &str| editor.object_at(&format!("{} 0 R/{key}", last.num));
    assert_eq!(said("S"), Ok(Object::Name(editor.intern(b"H1"))));
    let id = said("ID").expect("its identifier");
    assert_eq!(id.as_string().map(|id| &id.bytes[..]), Some(&b"last_2"[..]));
}

/// What a table's attributes and an action call an element it is still called:
/// an action whose way comes back to its own document says an element of it by
/// its identifier, and one that never leaves it, by reference, as an item of an
/// outline does.
#[test]
fn what_says_an_element_says_it_still() {
    let of = |width, annots: &'static [&'static str]| {
        let of = Tagged {
            width,
            catalog: "/MarkInfo << /Marked true >> /Lang (en) /Outlines 43 0 R",
            root: "/IDTree << /Names [(cell) 15 0 R] >>",
            elements: &[(0, "/S /P /ID (cell)", Some(0))],
            page: "/Annots [40 0 R 41 0 R 42 0 R]",
            more: annots,
            ..Tagged::default()
        };
        of.file()
    };
    let annots = &[
        "<< /Type /Annot /Subtype /Link /Rect [9 9 99 99] /A << /S /GoTo /D [9 0 R /Fit] \
         /SD [15 0 R /Fit] >> >>",
        "<< /Type /Annot /Subtype /Link /Rect [9 9 99 99] /A << /S /GoToE /D [0 /Fit] \
         /SD [(cell) /Fit] /T << /R /C /N (x) /T << /R /P >> >> >> >>",
        "<< /Type /Annot /Subtype /Link /Rect [9 9 99 99] /A << /S /GoToE /D [0 /Fit] \
         /SD [(cell) /Fit] /T << /R /C /N (x) >> >> >>",
        "<< /Type /Outlines /First 44 0 R /Last 44 0 R /Count 1 >>",
        "<< /Title (Cell) /Parent 43 0 R /Dest [9 0 R /Fit] /SE 15 0 R >>",
    ];
    let (first, second) = (of(100, annots), opened(&of(200, annots)));
    let (_, doc) = tagged("said", &first, &[(&second, "", 3)]);
    let editor = doc.editor();
    for (page, element, id, item) in [(0, 0, "cell", "First"), (3, 1, "cell_2", "Last")] {
        let annots = format!("/Root/Pages/Kids/{page}/Annots");
        let element = editor.entry_at(&format!("/Root/StructTreeRoot/K/{element}"));
        let of_item = editor.entry_at(&format!("/Root/Outlines/{item}/SE"));
        assert_eq!(of_item, element, "{page}");
        let said = |nth: u32| editor.entry_at(&format!("{annots}/{nth}/A/SD/0"));
        assert_eq!(said(0), element, "{page}");
        let said = |nth| {
            said(nth)
                .ok()
                .and_then(|id| Some(id.as_string()?.bytes.clone()))
        };
        assert_eq!(said(1).as_deref(), Some(id.as_bytes()), "{page}");
        assert_eq!(said(2).as_deref(), Some(&b"cell"[..]), "{page}: another's");
    }
}

/// The files of a structure tree and its lexicons are both documents', and any
/// other entry of its root is the document's where it has one.
#[test]
fn what_else_the_root_of_a_tree_has_is_joined() {
    let of = |width, root| {
        let of = Tagged {
            width,
            catalog: MARKED,
            root,
            elements: &[(0, "/S /P", Some(0))],
            more: &[
                "<< /Type /Filespec /F (one) >>",
                "<< /Type /Filespec /F (two) >>",
                "[41 0 R]",
            ],
            ..Tagged::default()
        };
        of.file()
    };
    let first = of(
        100,
        "/AF [40 0 R] /PronunciationLexicon 42 0 R /Own 1 /Same [2]",
    );
    let second = of(200, "/AF [41 0 R 40 0 R] /Own 2 /Same [2] /Other (3)");
    let bare = of(300, "");
    let sources = [&second, &bare].map(|bytes| opened(bytes));
    let (told, doc) = tagged(
        "the root",
        &first,
        &[(&sources[0], "", 3), (&sources[1], "", 6)],
    );
    let own = "1: /StructTreeRoot/Own is not the same in both, and was left out";
    assert_eq!(told, (Vec::new(), vec![own.to_string()]));
    let editor = doc.editor();
    let at = |path: &str| {
        editor
            .object_at(&format!("/Root/StructTreeRoot/{path}"))
            .ok()
    };
    let named = |path: &str| {
        let files = at(path).expect("files");
        let files = files.as_array().expect("a list").iter().map(|file| {
            let file = editor.resolve(file);
            let name = file
                .as_dict()
                .and_then(|file| file.get(editor.intern(b"F")));
            let name = name.and_then(Object::as_string).expect("its name");
            String::from_utf8(name.bytes.clone()).expect("ASCII")
        });
        files.collect::<Vec<_>>()
    };
    assert_eq!(named("AF"), ["one", "two", "one"]);
    assert_eq!(named("PronunciationLexicon"), ["two"]);
    assert_eq!(at("Own"), Some(Object::Int(1)));
    assert_eq!(at("Same/0"), Some(Object::Int(2)));
    let other = at("Other").expect("the second's");
    assert_eq!(
        other.as_string().map(|text| &text.bytes[..]),
        Some(&b"3"[..])
    );

    let (_, doc) = tagged("into none", &bare, &[(&sources[0], "", 3)]);
    let editor = doc.editor();
    let own = editor.object_at("/Root/StructTreeRoot/Own");
    assert_eq!(own, Ok(Object::Int(2)));
}

/// What a tree, a map or a list has no room for is left out and told of, and what
/// says it says nothing; where a list is as long as is read, what it has goes in
/// two `Document`s, with what is put in between them.
#[test]
fn what_the_structure_has_no_room_for_is_told_of() {
    let into = |first: &Tagged<'_>, second: &Tagged<'_>, at: u32| {
        let mut editor = opened(&first.file()).editor();
        let mut merge = Merge::new(&mut editor, MergeOptions::default());
        merge
            .insert(&opened(&second.file()), "", at)
            .expect("it is put in");
        let warnings = told(&merge.finish()).1;
        (warnings, opened(&saved(&editor, WriteMode::Rewrite)))
    };
    let second = Tagged {
        width: 200,
        catalog: MARKED,
        root: "/RoleMap << /One /P /Two /P >> /ClassMap << /one << >> /two << >> >>",
        elements: &[
            (0, "/S /One /C /one", Some(0)),
            (0, "/S /Two /C /two", Some(1)),
        ],
        ..Tagged::default()
    };
    let numbered = |count: usize| {
        let entry = |number| format!("{number} 15 0 R ");
        (3..count).map(entry).collect::<String>()
    };
    let named = |count: usize, value: &str| {
        let entry = |name| format!("/n{name} {value} ");
        (0..count).map(entry).collect::<String>()
    };
    let first = Tagged {
        width: 100,
        catalog: MARKED,
        elements: &[(0, "/S /P", Some(0)), (0, "/S /P", Some(1))],
        ..Tagged::default()
    };

    // One place in each, and then none in a tree that has more than is read.
    let filed = numbered(limits::MAX_TREE_ENTRIES - 1);
    let maps = format!(
        "/RoleMap << {} >> /ClassMap << {} >>",
        named(limits::MAX_DICT_ENTRIES - 1, "/P"),
        named(limits::MAX_DICT_ENTRIES - 1, "<< >>")
    );
    let one_left = Tagged {
        filed: &filed,
        root: &maps,
        ..first
    };
    let (warnings, doc) = into(&one_left, &second, 3);
    let left_out = |count: u32, names: &str| {
        format!("1: {count} {names} names past the most that are read, left out")
    };
    let expected = [
        left_out(1, "structure type"),
        left_out(2, "/ParentTree entry"),
        left_out(1, "attribute class"),
    ];
    assert_eq!(warnings, expected);
    let editor = doc.editor();
    let says = |page: u32| editor.object_at(&format!("/Root/Pages/Kids/{page}/StructParents"));
    let last = i64::try_from(limits::MAX_TREE_ENTRIES).expect("a number") - 1;
    assert_eq!(says(3), Ok(Object::Int(last)));
    assert!(says(4).is_err() && says(5).is_err());
    let filed = numbered(limits::MAX_TREE_ENTRIES + 1);
    let more = Tagged {
        filed: &filed,
        ..first
    };
    let (warnings, doc) = into(&more, &second, 3);
    assert_eq!(warnings, [left_out(3, "/ParentTree entry")]);
    assert_eq!(shape(&doc), "P(AA) P(AB) P(BA) P(BB)");

    // As many as are read, the rest of them one again.
    let kids = format!("[15 0 R 16 0 R {}]", "15 0 R ".repeat((1 << 16) - 2));
    let long = Tagged {
        root: "/K 40 0 R",
        more: &[&kids],
        ..first
    };
    let (_, doc) = into(&long, &second, 1);
    let editor = doc.editor();
    let holds = |path: &str| {
        let kids = editor.object_at(&format!("/Root/StructTreeRoot/K{path}"));
        kids.ok().and_then(|kids| Some(kids.as_array()?.len()))
    };
    assert_eq!(holds(""), Some(4));
    assert_eq!(
        (holds("/0/K"), holds("/3/K")),
        (Some(1), Some((1 << 16) - 1))
    );
    let all = shape(&doc);
    assert!(
        all.starts_with("Document(P(AA)) P(BA) P(BB) Document(P(AB) P(AA)"),
        "{}",
        &all[..99]
    );
}

// ---- outlines and page labels -------------------------------------------------

/// Four pages, `width` points wide and each a point wider than the one before,
/// with an outline and page labels where they are given.
#[derive(Clone, Copy, Default)]
struct Listed<'t> {
    width: u32,
    /// The items: how many each is in, whether it is open, and what it says
    /// besides how they hang together.
    items: &'t [(usize, bool, &'t str)],
    /// The ranges of the labels: the first page of each, its style, its prefix
    /// and the number it begins at.
    labels: &'t [(u32, char, &'t str, u32)],
}

/// The number of the object that is the first item of a [`Listed`] document.
const ITEMS: usize = 8;

impl Listed<'_> {
    /// The item that `at` is in.
    fn holder(&self, at: usize) -> Option<usize> {
        let depth = self.items[at].0;
        self.items[..at]
            .iter()
            .rposition(|(other, ..)| *other < depth)
    }

    /// Those that are in `holder`, or in none.
    fn within(&self, holder: Option<usize>) -> Vec<usize> {
        let all = 0..self.items.len();
        all.filter(|at| self.holder(*at) == holder).collect()
    }

    /// How many items there are to see in `holder` once it is open.
    fn seen(&self, holder: Option<usize>) -> i64 {
        let within = self.within(holder).into_iter();
        let seen = within.map(|at| match self.items[at].1 {
            true => 1 + self.seen(Some(at)),
            false => 1,
        });
        seen.sum()
    }

    fn file(&self) -> Vec<u8> {
        let r = |at: usize| format!("{} 0 R", ITEMS + at);
        // What `holder` says of those in it, `sign` being whether they are seen.
        let ends = |holder: Option<usize>, sign: i64| {
            let within = self.within(holder);
            let (Some(first), Some(last)) = (within.first(), within.last()) else {
                return String::new();
            };
            let count = sign * self.seen(holder);
            format!("/First {} /Last {} /Count {count}", r(*first), r(*last))
        };
        let ranges = self.labels.iter().map(|(first, style, prefix, start)| {
            let style = match style {
                '-' => String::new(),
                style => format!("/S /{style}"),
            };
            format!("{first} << {style} /P ({prefix}) /St {start} >> ")
        });
        let labels = match self.labels {
            [] => String::new(),
            _ => format!("/PageLabels << /Nums [{}] >>", ranges.collect::<String>()),
        };
        let outline = if self.items.is_empty() {
            ""
        } else {
            "/Outlines 7 0 R"
        };
        let mut objects = vec![
            format!(
                "<< /Type /Catalog /Pages 2 0 R {outline} {labels} /Dests << /old << /D \
                 [5 0 R /FitB] >> >> /Names << /Dests << /Names [(third) [5 0 R /Fit]] >> >> >>"
            ),
            "<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R 6 0 R] /Count 4 >>".to_string(),
        ];
        for page in 0..4 {
            let width = self.width + page;
            objects.push(format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} 50] /Resources << >> >>"
            ));
        }
        objects.push(format!("<< /Type /Outlines {} >>", ends(None, 1)));
        for (at, (_, open, says)) in self.items.iter().enumerate() {
            let holder = self.holder(at);
            let beside = self.within(holder);
            let nth = beside.iter().position(|other| *other == at).expect("it is");
            let next_to = |key: &str, other: Option<&usize>| {
                other.map_or(String::new(), |other| format!("/{key} {}", r(*other)))
            };
            let prev = next_to("Prev", nth.checked_sub(1).and_then(|nth| beside.get(nth)));
            let next = next_to("Next", beside.get(nth + 1));
            let holder = holder.map_or("7 0 R".to_string(), r);
            let ends = ends(Some(at), if *open { 1 } else { -1 });
            objects.push(format!(
                "<< {says} /Parent {holder} {prev} {next} {ends} >>"
            ));
        }
        file(&objects.iter().map(String::as_str).collect::<Vec<_>>())
    }
}

/// An item as it reads: how many it is in, what it is, and the page it leads to
/// by its width.
type Read = (usize, String, Option<f64>);

/// The outline of `doc`, an item after the one it is in.
fn items_of(doc: &Document) -> Vec<Read> {
    let widths = widths(doc);
    let resolver = Resolver::new(doc.cos());
    let items = doc.outline();
    let items = OutlineItem::flatten(&items).into_iter();
    let items = items.map(|(depth, item)| {
        let there = match &item.destination {
            Some(Destination::Named(name)) => resolver.resolve_named(name),
            there => there.clone(),
        };
        let (says, page) = match there {
            Some(Destination::Explicit {
                page_index, kind, ..
            }) => {
                let page = page_index.and_then(|at| widths.get(at as usize).copied());
                (format!("{kind:?}"), page)
            }
            there => (format!("{there:?}"), None),
        };
        // One that holds nothing is not open, whatever it says.
        let is_open = item.open && !item.children.is_empty();
        let open = if is_open { "open" } else { "closed" };
        (
            depth as usize,
            format!("{} {open} {says}", item.title),
            page,
        )
    });
    items.collect()
}

/// What a page is labelled: with which style and prefix, and the number that has
/// come to there.
#[derive(Clone, Copy)]
struct Label<'t> {
    style: char,
    prefix: &'t str,
    number: u32,
}

impl Label<'_> {
    fn text(&self) -> String {
        let roman = |n: u32| {
            let ones = ["", "i", "ii", "iii", "iv", "v", "vi", "vii", "viii", "ix"];
            format!("{}{}", "x".repeat(n as usize / 10), ones[n as usize % 10])
        };
        let number = match self.style {
            'D' => self.number.to_string(),
            'r' => roman(self.number),
            'R' => roman(self.number).to_uppercase(),
            'a' => char::from(b'a' + self.number as u8 - 1).to_string(),
            _ => String::new(),
        };
        format!("{}{number}", self.prefix)
    }
}

/// A document as a merge is to have it, worked out from what each of those it is
/// of says.
struct Expected<'t> {
    pages: Vec<(f64, Label<'t>)>,
    is_labelled: bool,
    /// The items that are in none, each with all that are in it.
    items: Vec<Vec<Read>>,
}

impl<'t> Expected<'t> {
    /// Of `doc` alone, which labels no page, and whose outline is in an item called
    /// `name` where that is given.
    fn read(doc: &Document, name: Option<&str>) -> Expected<'t> {
        let widths = widths(doc);
        let mut items: Vec<Vec<Read>> = Vec::new();
        for item in items_of(doc) {
            match items.last_mut().filter(|_| item.0 > 0) {
                Some(last) => last.push(item),
                None => items.push(vec![item]),
            }
        }
        if let Some(name) = name {
            let mut all = vec![(0, format!("{name} closed Fit"), widths.first().copied())];
            let within = items.into_iter().flatten();
            all.extend(within.map(|(depth, says, page)| (depth + 1, says, page)));
            items = vec![all];
        }
        let label = |number| Label {
            style: 'D',
            prefix: "",
            number,
        };
        let pages = widths.into_iter().zip(1..);
        Expected {
            pages: pages.map(|(page, number)| (page, label(number))).collect(),
            is_labelled: false,
            items,
        }
    }

    /// Of `listed` alone.
    fn of(listed: &Listed<'t>, name: Option<&str>) -> Expected<'t> {
        let mut expected = Expected::read(&opened(&listed.file()), name);
        for ((_, label), page) in expected.pages.iter_mut().zip(0..) {
            let mut ranges = listed.labels.iter().rev();
            if let Some((first, style, prefix, start)) = ranges.find(|(first, ..)| *first <= page) {
                *label = Label {
                    style: *style,
                    prefix,
                    number: start + page - first,
                };
            }
        }
        expected.is_labelled = !listed.labels.is_empty();
        expected
    }

    /// With `theirs` put in at `at`.
    fn insert(&mut self, at: usize, theirs: Expected<'t>) {
        // Before the first item that leads to a page after them, or has one in it
        // that does and none that leads to another before.
        let after: Vec<f64> = self.pages[at..].iter().map(|(page, _)| *page).collect();
        let leads = |item: &Vec<Read>| item.iter().find_map(|(.., page)| *page);
        let place = self.items.iter();
        let place = place
            .map(leads)
            .position(|page| page.is_some_and(|page| after.contains(&page)));
        let place = place.unwrap_or(self.items.len());
        self.items.splice(place..place, theirs.items);

        let last = self.pages.last().map(|(_, label)| *label);
        let last = last.filter(|_| at == self.pages.len() && !theirs.is_labelled);
        let pages = theirs
            .pages
            .into_iter()
            .zip(1..)
            .map(|((page, label), nth)| {
                let goes_on = last.map(|last| Label {
                    number: last.number + nth,
                    ..last
                });
                (page, goes_on.unwrap_or(label))
            });
        self.pages.splice(at..at, pages.collect::<Vec<_>>());
        self.is_labelled |= theirs.is_labelled;
    }

    /// Holds `doc` to it.
    fn is(&self, doc: &Document, what: &str) {
        let pages: Vec<f64> = self.pages.iter().map(|(page, _)| *page).collect();
        assert_eq!(widths(doc), pages, "{what}");
        assert_eq!(items_of(doc), self.items.concat(), "{what}");
        let labels = self.pages.iter().filter(|_| self.is_labelled);
        let labels: Vec<String> = labels.map(|(_, label)| label.text()).collect();
        assert_eq!(doc.page_labels(), labels, "{what}");
    }
}

/// Five documents that have an outline or not, and labels or not.
const LISTED: [Listed<'static>; 5] = [
    Listed {
        width: 100,
        items: &[
            (0, true, "/Title (Cover) /Dest [3 0 R /Fit]"),
            (0, true, "/Title (Part) /C [1 0 0] /F 2"),
            (1, false, "/Title (By name) /Dest (third)"),
            (2, false, "/Title (By number) /Dest [1 /FitH 9]"),
            (1, true, "/Title (By action) /A << /S /GoTo /D /old >>"),
            (
                0,
                false,
                "/Title (Away) /A << /S /URI /URI (http://example.com/) >>",
            ),
            (
                0,
                false,
                "/Title (End) /Dest [6 0 R /XYZ 0.123456789 10 null]",
            ),
        ],
        labels: &[(0, 'r', "", 1), (2, 'D', "A-", 5)],
    },
    Listed {
        width: 200,
        items: &[
            (0, true, "/Title (Shut)"),
            (1, false, "/Title (Within) /Dest /old"),
            (0, false, "/Title (Back) /Dest [0 /Fit]"),
        ],
        labels: &[(0, 'a', "", 1)],
    },
    Listed {
        width: 300,
        items: &[],
        labels: &[],
    },
    Listed {
        width: 400,
        items: &[],
        labels: &[(0, 'D', "", 1), (1, 'R', "x", 9), (3, '-', "Index", 1)],
    },
    Listed {
        width: 500,
        items: &[(0, false, "/Title (Only) /Dest [4 0 R /FitB]")],
        labels: &[],
    },
];

/// **Outlines and page labels are joined**: each item reads as it did and leads
/// where it did, among the others in the order of the pages or in an item of its
/// document, and each page has the label its own document has for it, wherever
/// the pages went.
#[test]
fn outlines_and_labels_merge() {
    let names = ["first", "second", "third", "fourth", "fifth"];
    let docs = LISTED.map(|listed| opened(&listed.file()));
    let per_document = OutlineMode::PerDocument {
        first: "The first".to_string(),
    };
    for outline in [OutlineMode::Joined, per_document] {
        let called = |name: &'static str| (outline != OutlineMode::Joined).then_some(name);
        let options = MergeOptions {
            outline: outline.clone(),
            ..MergeOptions::default()
        };
        let pairs = (0..5).flat_map(|one| (0..5).map(move |two| (one, two)));
        let mut ways: Vec<(usize, Vec<(usize, u32)>)> = Vec::new();
        for (one, two) in pairs.filter(|(one, two)| one != two) {
            ways.extend((0..=4).map(|at| (one, vec![(two, at)])));
        }
        // All of them, one after another, and each inside the last.
        for first in 0..5 {
            let others: Vec<usize> = (0..5).filter(|other| *other != first).collect();
            let after = others.iter().zip(1..).map(|(other, nth)| (*other, 4 * nth));
            ways.push((first, after.collect()));
            let inside = others.iter().zip(1..).map(|(other, nth)| (*other, 2 * nth));
            ways.push((first, inside.collect()));
        }
        for (first, others) in ways {
            let what = format!("{outline:?}, {first}: {others:?}");
            let mut expected = Expected::of(&LISTED[first], called("The first"));
            for (other, at) in &others {
                let theirs = Expected::of(&LISTED[*other], called(names[*other]));
                expected.insert(*at as usize, theirs);
            }
            let sources: Vec<(&Document, &str, u32)> = others
                .iter()
                .map(|(other, at)| (&docs[*other], names[*other], *at))
                .collect();
            let bytes = LISTED[first].file();
            let (merged, docs) = merged_as(&what, &bytes, &sources, options.clone());
            assert_eq!(merged.warnings, [], "{what}");
            for (mode, doc) in docs {
                let what = format!("{what}, {mode:?}");
                expected.is(&doc, &what);
                assert_eq!(outline_defects(&doc), Vec::<String>::new(), "{what}");
            }
        }
    }
}

/// What the strict validator says of the outline of `doc`.
fn outline_defects(doc: &Document) -> Vec<String> {
    let defects = doc.validate();
    let kinds = defects.iter().map(|defect| defect.kind.as_str());
    let kinds = kinds.filter(|kind| kind.starts_with("outline"));
    kinds.map(ToString::to_string).collect()
}

/// What a document says of how its outline hangs together that does not hold:
/// what its catalog has, what its first page does besides, and the objects from
/// 7 on.
const TANGLED: [(&str, &str, &str, &[&str]); 11] = [
    (
        "a list that comes back",
        "/Outlines 7 0 R",
        "",
        &[
            "<< /Type /Outlines /First 8 0 R /Last 9 0 R /Count 2 >>",
            "<< /Title (One) /Parent 7 0 R /Next 9 0 R /Dest [5 0 R /Fit] >>",
            "<< /Title (Two) /Parent 7 0 R /Prev 8 0 R /Next 8 0 R /First 8 0 R /Last 9 0 R \
             /Count 7 >>",
        ],
    ),
    (
        "an item in two others",
        "/Outlines 7 0 R",
        "",
        &[
            "<< /First 8 0 R /Last 9 0 R /Count 4 >>",
            "<< /Title (One) /Parent 7 0 R /Next 9 0 R /First 10 0 R /Last 10 0 R /Count 1 >>",
            "<< /Title (Two) /Parent 7 0 R /Prev 8 0 R /First 10 0 R /Last 10 0 R /Count 1 >>",
            "<< /Title (Both) /Parent 9 0 R /Dest [4 0 R /Fit] >>",
        ],
    ),
    (
        "an item that is a page",
        "/Outlines 7 0 R",
        "/Title (Page) /Next 8 0 R /Dest [4 0 R /Fit]",
        &[
            "<< /First 3 0 R /Last 8 0 R /Count 2 >>",
            "<< /Title (Next) /Parent 7 0 R /Prev 3 0 R /First 4 0 R /Last 4 0 R /Count -1 >>",
        ],
    ),
    (
        "neighbours that are not said",
        "/Outlines 7 0 R",
        "",
        &[
            "<< /First 8 0 R >>",
            "<< /Title (One) /Next 9 0 R /Dest [3 0 R /Fit] >>",
            "<< /Title (Two) /Next 10 0 R /First 11 0 R >>",
            "<< /Title (Three) /Next 12 0 R /First 13 0 R /Count 40 >>",
            "<< /Title (In two) /Dest [6 0 R /Fit] /Count 0 >>",
            "<< /Title (Four) /Prev 8 0 R /Count -3 >>",
            "<< /Title (In three) /Parent 8 0 R >>",
        ],
    ),
    (
        "written in the catalog",
        "/Outlines << /First 8 0 R /Last 8 0 R /Count 1 >>",
        "",
        &["null", "<< /Title (One) /Dest [4 0 R /Fit] >>"],
    ),
    (
        "in the catalog itself",
        "/Outlines 1 0 R /First 8 0 R /Last 8 0 R /Count 1",
        "",
        &[
            "null",
            "<< /Title (One) /Parent 1 0 R /Dest [4 0 R /Fit] >>",
        ],
    ),
    (
        "in a page",
        "/Outlines 3 0 R",
        "/First 8 0 R /Last 8 0 R /Count 1",
        &[
            "null",
            "<< /Title (One) /Parent 3 0 R /Dest [3 0 R /Fit] >>",
        ],
    ),
    (
        "an item that is a stream",
        "/Outlines 7 0 R",
        "",
        &[
            "<< /First 8 0 R /Last 9 0 R /Count 2 >>",
            "<< /Title (One) /Next 9 0 R /Dest [4 0 R /Fit] /First 10 0 R /Count 1 /Length 2 >>\n\
             stream\nBT\nendstream",
            "<< /Title (Two) /Prev 8 0 R >>",
            "<< /Title (In one) /Parent 8 0 R >>",
        ],
    ),
    (
        "items that are not there",
        "/Outlines 7 0 R",
        "",
        &[
            "<< /First 8 0 R /Last 30 0 R /Count 9 >>",
            "<< /Title (One) /Parent 7 0 R /Next 30 0 R /First 9 0 R /Last 9 0 R /Count 1 >>",
            "[(no item)]",
        ],
    ),
    (
        "kinds that none has",
        "/Outlines 7 0 R",
        "",
        &[
            "8 0 R",
            "<< /Type /Outline /First 9 0 R /Last 10 0 R /Count 2 >>",
            "<< /Type /OutlineItem /Title (One) /Parent 8 0 R /Next 10 0 R /Dest [5 0 R /Fit] >>",
            "<< /Type /Annot /Title (Two) /Parent 8 0 R /Prev 9 0 R /Dest [6 0 R /Fit] >>",
        ],
    ),
    (
        "nothing in it",
        "/Outlines 7 0 R",
        "",
        &["<< /Type /Outlines /Count 0 >>"],
    ),
];

/// The document of one of [`TANGLED`], its pages from `width` points on.
fn tangled(width: u32, (_, catalog, page, objects): (&str, &str, &str, &[&str])) -> Vec<u8> {
    let mut all = vec![
        format!("<< /Type /Catalog /Pages 2 0 R {catalog} >>"),
        "<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R 6 0 R] /Count 4 >>".to_string(),
    ];
    for nth in 0..4 {
        let (width, says) = (width + nth, if nth == 0 { page } else { "" });
        all.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} 50] /Resources << >> {says} >>"
        ));
    }
    all.extend(objects.iter().map(ToString::to_string));
    file(&all.iter().map(String::as_str).collect::<Vec<_>>())
}

/// **The joined outline is what a reader meets of each document's**, however the
/// one or the other hangs together, and each of its links holds. What its links
/// led to that is something else as well, a page or the catalog, stays that.
#[test]
fn an_outline_is_read_however_it_is_written() {
    let plain = LISTED[4].file();
    let per_document = OutlineMode::PerDocument {
        first: "first".to_string(),
    };
    for wild in TANGLED {
        let bytes = tangled(600, wild);
        let (other, sane) = (opened(&bytes), opened(&plain));
        let is_empty = items_of(&other).is_empty();
        assert_eq!(is_empty, wild.0 == "nothing in it", "{}", wild.0);
        for outline in [OutlineMode::Joined, per_document.clone()] {
            let is_joined = outline == OutlineMode::Joined;
            for (first, source, second) in [(&bytes, &sane, &other), (&plain, &other, &sane)] {
                for at in [0, 2, 4] {
                    let what = format!("{}, {outline:?}, at {at}", wild.0);
                    let called = |name| (!is_joined).then_some(name);
                    let mut expected = Expected::read(second, called("first"));
                    expected.insert(at as usize, Expected::read(source, called("source")));
                    let options = MergeOptions {
                        outline: outline.clone(),
                        ..MergeOptions::default()
                    };
                    let sources = [(source, "source", at)];
                    let (merged, docs) = merged_as(&what, first, &sources, options);
                    assert_eq!(merged, Merged::default(), "{what}");
                    for (mode, doc) in docs {
                        expected.is(&doc, &format!("{what}, {mode:?}"));
                        assert_eq!(outline_defects(&doc), Vec::<String>::new(), "{what}");
                    }
                }
            }
        }
    }
}

/// An outline as deep as it has items is joined whole, and costs no stack.
#[test]
fn an_outline_is_joined_however_deep_it_is() {
    let deep = 20_000;
    let mut objects = vec!["<< /First 8 0 R /Last 8 0 R /Count 1 >>".to_string()];
    for nth in 0..deep {
        let (above, below) = (7 + nth, 9 + nth);
        let within = match nth + 1 < deep {
            true => format!("/First {below} 0 R /Last {below} 0 R /Count 1"),
            false => "/Dest [6 0 R /Fit]".to_string(),
        };
        objects.push(format!("<< /Title ({nth}) /Parent {above} 0 R {within} >>"));
    }
    let objects: Vec<&str> = objects.iter().map(String::as_str).collect();
    let bytes = tangled(600, ("", "/Outlines 7 0 R", "", &objects));
    let plain = LISTED[4].file();
    // What is at the bottom leads to the last page, and so all above it do.
    for (first, source, at, nth) in [(&bytes, &plain, 3, 1), (&plain, &bytes, 4, 1)] {
        let first = opened(first);
        let mut editor = first.editor();
        let mut merge = Merge::new(&mut editor, MergeOptions::default());
        merge.insert(&opened(source), "", at).expect("it is put in");
        merge.finish();
        let doc = opened(&saved(&editor, WriteMode::Rewrite));
        let cos = doc.cos();
        let [below, next, above] = [&b"First"[..], b"Next", b"Parent"].map(|key| cos.intern(key));
        let entry = |at: ObjRef, key| {
            let item = cos.get(at).expect("an item");
            item.as_dict().expect("a dictionary").get_ref(key)
        };
        let root = cos.catalog().expect("a catalog");
        let mut holder = root.get_ref(cos.intern(b"Outlines")).expect("an outline");
        let mut item = entry(holder, below).expect("an item");
        for _ in 0..nth {
            item = entry(item, next).expect("another");
        }
        for depth in 0..deep {
            assert_eq!(entry(item, above), Some(holder), "{depth}");
            let dict = cos.get(item).expect("an item");
            let count = dict.as_dict().and_then(|item| item.get_int(Name::COUNT));
            let within = i64::from(deep - depth - 1);
            assert_eq!(count, Some(within).filter(|within| *within > 0), "{depth}");
            holder = item;
            item = entry(item, below).unwrap_or(item);
        }
        assert_eq!(holder, item, "the last holds none");
    }
}

/// What else the root of an outline has is joined, one entry at a time, and what
/// names the outline of its document names the one there is.
#[test]
fn what_else_the_root_of_an_outline_has_is_joined() {
    let of = |width, root: &str| {
        let root = format!("<< /Type /Outlines /First 8 0 R /Last 8 0 R /Count 1 {root} >>");
        let item = "<< /Title (One) /Parent 7 0 R /Dest [3 0 R /Fit] >>";
        let objects = [&root[..], item];
        tangled(width, ("", "/Outlines 7 0 R", "/Vendor 7 0 R", &objects))
    };
    let first = of(100, "/Own (a) /Both (a) /Alike 0.50");
    let second = opened(&of(200, "/Its 0.123456789 /Both (b) /Alike 0.5"));
    let (told, docs) = joined("the root", &first, &[(&second, "")], Renaming::Numbered);
    let kind = MergeWarningKind::NotCarried {
        entry: "Outlines/Both".to_string(),
    };
    assert_eq!(told.warnings, [MergeWarning { document: 1, kind }]);
    for (mode, doc) in docs {
        let editor = doc.editor();
        let at = |key: &str| editor.object_at(&format!("/Root/Outlines/{key}"));
        let text = |of: &[u8]| Ok(Object::String(PdfString::literal(of.to_vec())));
        assert_eq!(at("Own"), text(b"a"), "{mode:?}");
        assert_eq!(at("Both"), text(b"a"), "{mode:?}");
        assert_eq!(at("Alike"), Ok(Object::Real(0.5)), "{mode:?}");
        assert_eq!(at("Its"), Ok(Object::Real(0.123_456_789)), "{mode:?}");
        assert_eq!(at("Count"), Ok(Object::Int(2)), "{mode:?}");
        for page in [0, 4] {
            let named = editor.entry_at(&format!("/Root/Pages/Kids/{page}/Vendor"));
            assert_eq!(named, editor.entry_at("/Root/Outlines"), "{mode:?}");
        }
    }
}

/// **The item of a document is called what the document was put in as**, or what
/// it calls itself. One that has no outline has one all the same, one without a
/// page leads nowhere, and one with neither has none.
#[test]
fn a_document_is_called_what_it_was_put_in_as() {
    let called = |listed: &Listed<'_>, title: &str| {
        let mut editor = opened(&listed.file()).editor();
        editor.set_info(b"Title", title);
        saved(&editor, WriteMode::Rewrite)
    };
    // A title with letters its document's encoding of text has none of.
    let first = called(&LISTED[4], "Erste \u{4e00}");
    let titled = opened(&called(&LISTED[2], "Zweite"));
    let untitled = opened(&LISTED[2].file());
    let bare = |outline: &[&str]| {
        let mut objects = vec![
            "<< /Type /Catalog /Pages 2 0 R /Outlines 3 0 R >>",
            "<< /Type /Pages /Kids [] /Count 0 >>",
        ];
        objects.extend(outline);
        opened(&file(&objects))
    };
    let headed = bare(&[
        "<< /First 4 0 R /Last 4 0 R /Count 1 >>",
        "<< /Title (Heading) /Parent 3 0 R >>",
    ]);
    let empty = bare(&["<< /Count 0 >>"]);
    let sources = [
        (&titled, "", 4),
        (&titled, "Second", 8),
        (&untitled, "", 12),
        (&headed, "Pageless", 16),
        (&empty, "Empty", 16),
    ];
    let options = |first: &str| MergeOptions {
        outline: OutlineMode::PerDocument {
            first: first.to_string(),
        },
        ..MergeOptions::default()
    };
    for (first_is, name) in [("", "Erste \u{4e00}"), ("Given", "Given")] {
        let (told, docs) = merged_as(name, &first, &sources, options(first_is));
        assert_eq!(told.warnings, []);
        for (mode, doc) in docs {
            let item = |depth, says: &str, page| (depth, says.to_string(), page);
            let expected = [
                item(0, &format!("{name} closed Fit"), Some(500.0)),
                item(1, "Only closed FitB", Some(501.0)),
                item(0, "Zweite closed Fit", Some(300.0)),
                item(0, "Second closed Fit", Some(300.0)),
                item(0, " closed Fit", Some(300.0)),
                item(0, "Pageless closed None", None),
                item(1, "Heading closed None", None),
            ];
            assert_eq!(items_of(&doc), expected, "{mode:?}");
        }
    }

    // Into one without a page, which has an item where it has an outline.
    for (first, own) in [
        (
            &headed,
            vec![(0, "Own closed None"), (1, "Heading closed None")],
        ),
        (&empty, vec![]),
    ] {
        let bytes = saved(&first.editor(), WriteMode::Rewrite);
        let (_, docs) = merged_as("pageless", &bytes, &[(&titled, "T", 0)], options("Own"));
        for (mode, doc) in docs {
            let own = own
                .iter()
                .map(|(depth, says)| (*depth, says.to_string(), None));
            let theirs = (0, "T closed Fit".to_string(), Some(300.0));
            let expected: Vec<Read> = own.chain([theirs]).collect();
            assert_eq!(items_of(&doc), expected, "{mode:?}");
        }
    }
}

/// Every page has the label its own document has for it, however that says it: in
/// one tree or parts of it, in place or in objects that ranges share, with nothing
/// for some, and for pages there are none of.
#[test]
fn labels_are_joined_however_they_are_written() {
    // What the catalog has, and the objects from 7 on.
    let trees: [(&str, &[&str]); 6] = [
        ("<< /Nums [1 << /S /D /St 7 >>] >>", &[]),
        (
            "<< /Nums [0 7 0 R 2 7 0 R 5 << /S /R /P (past) >>] >>",
            &["<< /S 8 0 R /P 9 0 R /St 10 0 R >>", "/a", "(x-)", "25"],
        ),
        (
            "7 0 R",
            &[
                "<< /Kids [8 0 R 9 0 R] >>",
                "<< /Limits [0 1] /Nums [0 << /P (Cover) >> 1 << /S /R /P (i) >>] >>",
                "<< /Limits [3 3] /Nums [3 << >>] >>",
            ],
        ),
        ("<< /Nums [0 << /S /D /St 9223372036854775806 >>] >>", &[]),
        (
            "<< /Nums [0 null 1 (no label) 2 << /S /r /St 0 >> 3 7 0 R] >>",
            &["null"],
        ),
        ("<< /Nums [0 << /S /D >>] >>", &[]),
    ];
    let of = |width, (tree, objects): (&str, &[&str])| {
        tangled(width, ("", &format!("/PageLabels {tree}"), "", objects))
    };
    let docs = trees.map(|tree| opened(&of(200, tree)));
    for (nth, tree) in trees.into_iter().enumerate() {
        let first = of(100, tree);
        let own = opened(&first).page_labels();
        assert_eq!(own.len(), 4, "{nth}");
        for (other, source) in docs.iter().enumerate() {
            for at in 0..=4 {
                let what = format!("{other} into {nth} at {at}");
                let mut expected = own.clone();
                expected.splice(at..at, source.page_labels());
                let sources = [(source, "", u32::try_from(at).expect("an index"))];
                let (told, docs) = merged(&what, &first, &sources, Renaming::Numbered);
                assert_eq!(told, Merged::default(), "{what}");
                for (mode, doc) in docs {
                    assert_eq!(doc.page_labels(), expected, "{what}, {mode:?}");
                }
            }
        }
    }
}

/// As many ranges are labelled as a tree is read to have entries, and those past
/// them are told of. A document's own tree that may go on past what is read of it
/// stays as it is.
#[test]
fn ranges_past_what_is_read_are_dropped_and_told_of() {
    let most = limits::MAX_TREE_ENTRIES;
    // One page in every place, which is what a page tree may say.
    let of = |pages: usize, ranges: usize| {
        let ranges: String = (0..ranges).map(|at| format!("{at} 4 0 R ")).collect();
        file(&[
            &format!("<< /Type /Catalog /Pages 2 0 R /PageLabels << /Nums [{ranges}] >> >>"),
            &format!(
                "<< /Type /Pages /Kids [{}] /Count {pages} >>",
                "3 0 R ".repeat(pages)
            ),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] /Resources << >> >>",
            "<< /S /D >>",
        ])
    };
    let source = opened(&of(3, 3));
    for (ranges, dropped) in [(most - 1, 2), (most, 3)] {
        let first = opened(&of(most - 1, ranges));
        let mut editor = first.editor();
        let mut merge = Merge::new(&mut editor, MergeOptions::default());
        merge.append(&source, "").expect("it is put in");
        let kind = MergeWarningKind::EntriesDropped {
            names: NameKind::Other("PageLabels".to_string()),
            count: dropped,
        };
        assert_eq!(
            merge.finish().warnings,
            [MergeWarning { document: 1, kind }]
        );
        let doc = opened(&saved(&editor, WriteMode::Rewrite));
        let labels = doc.page_labels();
        assert_eq!(labels[most - 2..], ["1", "1", "2", "3"], "{ranges}");
    }
}

// ---- layers ------------------------------------------------------------------

/// Numbers in no order, and the same ones each time.
struct Dice(u64);

impl Dice {
    /// One of the numbers below `sides`.
    fn roll(&mut self, sides: usize) -> usize {
        let next = self.0.wrapping_mul(6_364_136_223_846_793_005);
        self.0 = next.wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as usize % sides
    }

    /// True `chances` times in a hundred.
    fn is(&mut self, chances: usize) -> bool {
        self.roll(100) < chances
    }

    fn one_of<'t>(&mut self, all: &[&'t str]) -> &'t str {
        all[self.roll(all.len())]
    }
}

/// A document of one page, `width` points wide, that has up to four layers and
/// says of them what the dice say: which it lists, what they are for, what each
/// is under its default configuration and up to two others, in what order they are
/// shown, which exclude each other and which are locked, any of it in place or in
/// an object of its own. The page draws one square for each layer, and one for
/// each of three membership dictionaries where every layer has an effect.
fn layered(dice: &mut Dice, width: u32, letter: char) -> Vec<u8> {
    const MARKS: usize = 3;
    let count = 1 + dice.roll(4);
    let is_plain = dice.is(50);
    let first = 5 + usize::from(is_plain) * MARKS;
    let group = |at: usize| format!("{} 0 R ", first + 1 + at);
    let intent = |dice: &mut Dice| match is_plain {
        true => "",
        false => dice.one_of(&[
            "",
            "",
            "/Intent /View",
            "/Intent /Design",
            "/Intent [/View /Design]",
            "/Intent [/Design /Other]",
            "/Intent /All",
            "/Intent []",
        ]),
    };
    let state = |dice: &mut Dice| dice.one_of(&["ON", "OFF"]);
    let mut groups = Vec::new();
    for at in 1..=count {
        let intent = intent(dice);
        let [view, print, export] = [state(dice), state(dice), state(dice)];
        groups.push(format!(
            "<< /Type /OCG /Name ({letter}{at}) {intent} /Usage << /View << /ViewState /{view} >> \
             /Print << /PrintState /{print} >> /Export << /ExportState /{export} >> >> >>"
        ));
    }

    let mut others: Vec<String> = Vec::new();
    let next = first + 1 + count;
    let mut place = |dice: &mut Dice, value: String| {
        if dice.is(70) {
            return value;
        }
        others.push(value);
        format!("{} 0 R", next + others.len() - 1)
    };
    let some = |dice: &mut Dice, chances: usize| -> String {
        let some = (0..count).filter(|_| dice.is(chances)).map(group);
        some.collect()
    };
    let mut configuration = |dice: &mut Dice, chances: usize| {
        let mut says = Vec::new();
        let base = ["", "/ON", "/OFF", "/Unchanged"];
        let base = base[dice.roll(base.len())];
        if !base.is_empty() {
            says.push(format!("/BaseState {base}"));
        }
        says.push(intent(dice).to_string());
        for (key, chances) in [("ON", 25), ("OFF", 40), ("Locked", 20)] {
            if dice.is(60) {
                let some = some(dice, chances);
                says.push(format!("/{key} {}", place(dice, format!("[{some}]"))));
            }
        }
        if dice.is(chances) {
            let mut order = String::new();
            for _ in 0..1 + dice.roll(4) {
                let [one, other] = [group(dice.roll(count)), group(dice.roll(count))];
                order.push_str(&match dice.roll(6) {
                    0 => format!("({letter} label) "),
                    1 => format!("[{one}{other}] "),
                    2 => format!("[({letter} of) {one}{other}] "),
                    3 => format!("{one}[{other}] "),
                    _ => one,
                });
            }
            says.push(format!("/Order {}", place(dice, format!("[{order}]"))));
        }
        if dice.is(30) {
            let radio = format!("[{}]", some(dice, 70));
            says.push(format!("/RBGroups [{}]", place(dice, radio)));
        }
        if dice.is(50) {
            let uses = ["View", "Print", "Export"].map(|event| {
                let some = some(dice, 50);
                place(
                    dice,
                    format!("<< /Event /{event} /Category [/{event}] /OCGs [{some}] >> "),
                )
            });
            says.push(format!("/AS [{}]", uses.join(" ")));
        }
        if dice.is(60) {
            let name = dice.one_of(&["Print", "Screen", "Everything"]);
            says.push(format!("/Name ({name})"));
        }
        place(dice, format!("<< {} >>", says.join(" ")))
    };
    let default = configuration(dice, 60);
    let alternates = (0..dice.roll(3)).map(|_| configuration(dice, 30));
    let alternates: Vec<String> = alternates.collect();
    let listed = some(dice, 90);
    let properties = format!(
        "<< /OCGs [{listed}] /D {default} /Configs [{}] >>",
        alternates.join(" ")
    );
    let properties = match dice.is(90) {
        true => format!("/OCProperties {}", place(dice, properties)),
        false => String::new(),
    };

    let mut resources = String::new();
    let mut drawn = String::new();
    let mut draw = |name: &str, object: usize, x: usize, y: usize| {
        resources.push_str(&format!("/{name} {object} 0 R "));
        drawn.push_str(&format!("/OC /{name} BDC {x} {y} 4 4 re f EMC "));
    };
    for at in 0..count {
        draw(&format!("G{at}"), first + 1 + at, 5 * at, 0);
    }
    let mut memberships = Vec::new();
    if is_plain {
        for at in 0..MARKS {
            draw(&format!("M{at}"), 6 + at, 5 * at, 5);
            let [one, other] = [group(dice.roll(count)), group(dice.roll(count))];
            memberships.push(match dice.roll(5) {
                0 => format!("<< /Type /OCMD /VE [/Not [/And {one}{other}]] >>"),
                at => {
                    let policy = ["AnyOn", "AllOn", "AnyOff", "AllOff"][at - 1];
                    format!("<< /Type /OCMD /P /{policy} /OCGs [{one}{other}] >>")
                }
            });
        }
    }
    let mut objects = vec![
        format!("<< /Type /Catalog /Pages 2 0 R {properties} >>"),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} 10] /Contents 4 0 R \
             /Resources << /Properties 5 0 R >> >>"
        ),
        format!("<< /Length {} >>\nstream\n{drawn}\nendstream", drawn.len()),
        format!("<< {resources} >>"),
    ];
    objects.extend(memberships);
    objects.extend(groups);
    objects.extend(others);
    file(&objects.iter().map(String::as_str).collect::<Vec<_>>())
}

/// What the page at `index` shows under a configuration, to a use, with one layer
/// turned on or off besides.
type Shown = (Option<usize>, Option<Usage>, Option<(ObjRef, bool)>);

fn picture(doc: &Document, index: u32, (configuration, usage, change): Shown) -> Vec<u8> {
    let options = RenderOptions {
        usage,
        layers: LayerOptions {
            configuration,
            overrides: change.into_iter().collect(),
            ..LayerOptions::default()
        },
        ..RenderOptions::default()
    };
    let page = doc.page(index).expect("a page");
    page.render(&options).data.to_vec()
}

/// The nodes of a tree of layers, one below another, each with whether what it is
/// is shown.
fn layer_lines(nodes: &[LayerNode], depth: usize) -> Vec<String> {
    let mut lines = Vec::new();
    for node in nodes {
        let (says, children) = match node {
            LayerNode::Group {
                name,
                visible,
                children,
                ..
            } => (format!("{name} {visible}"), children),
            LayerNode::Label { text, children } => (format!("({text})"), children),
            LayerNode::Nested { children } => ("-".to_string(), children),
        };
        lines.push(format!("{}{says}", "  ".repeat(depth)));
        lines.extend(layer_lines(children, depth + 1));
    }
    lines
}

/// Whether a layer has an effect under a configuration of its document, which is
/// for some uses of what is in it (8.11.2.3).
fn has_effect(doc: &Document, configuration: Option<usize>, layer: ObjRef) -> bool {
    let cos = doc.cos();
    let at = |dict: &Dict, key: &str| cos.resolve_key(dict, cos.intern(key.as_bytes()));
    let intents = |dict: &Dict| {
        let said = at(dict, "Intent");
        let said = match &*said {
            Object::Null => return vec![b"View".to_vec()],
            Object::Array(names) => names.clone(),
            name => vec![name.clone()],
        };
        let names = said.iter().filter_map(Object::as_name);
        names
            .map(|name| cos.name_bytes(name).expect("a name").to_vec())
            .collect()
    };
    let catalog = cos.catalog().expect("a catalog");
    let properties = at(&catalog, "OCProperties");
    let properties = properties.as_dict().expect("it has layers");
    let configuration = match configuration {
        None => at(properties, "D"),
        Some(index) => {
            let configs = at(properties, "Configs");
            cos.resolve(&configs.as_array().expect("they are listed")[index])
        }
    };
    let used: Vec<Vec<u8>> = intents(configuration.as_dict().expect("a configuration"));
    let layer = cos.get(layer).expect("a layer");
    let layer: Vec<Vec<u8>> = intents(layer.as_dict().expect("a layer"));
    used.contains(&b"All".to_vec()) || layer.iter().any(|intent| used.contains(intent))
}

/// Holds the layers of `doc`, which `sources` were put into one after another, the
/// page of each at the index beside it, to what each says of its own.
fn same_layers(doc: &Document, sources: &[(&Document, u32)], what: &str) {
    let mut configurations = vec![(None, 0)];
    for (nth, (source, _)) in sources.iter().enumerate() {
        let count = source.layer_configurations().len();
        configurations.extend((0..count).map(|at| (Some(at), nth)));
    }
    assert_eq!(
        doc.layer_configurations().len(),
        configurations.len() - 1,
        "{what}: the configurations"
    );

    let layers = doc.layers();
    let own = sources.iter().flat_map(|(source, _)| source.layers());
    let own: Vec<(String, bool)> = own.map(|layer| (layer.name, layer.visible)).collect();
    let here = layers.iter().map(|layer| (&layer.name, layer.visible));
    let here: Vec<(String, bool)> = here.map(|(name, on)| (name.clone(), on)).collect();
    assert_eq!(here, own, "{what}: the layers");

    let mut drawn: HashMap<(usize, Shown), Vec<u8>> = HashMap::new();
    for (at, (theirs, of)) in configurations.into_iter().enumerate() {
        let here = at.checked_sub(1);
        let own = |nth: usize| theirs.filter(|_| nth == of);
        let tree = |(nth, (source, _)): (usize, &(&Document, u32))| {
            layer_lines(&source.layer_tree(own(nth)).nodes, 0)
        };
        let trees: Vec<String> = sources.iter().enumerate().flat_map(tree).collect();
        let what = format!("{what}, configuration {here:?}");
        assert_eq!(layer_lines(&doc.layer_tree(here).nodes, 0), trees, "{what}");

        let mut before = 0;
        for (nth, (source, page)) in sources.iter().enumerate() {
            let own_layers = source.layers();
            let uses = [
                None,
                Some(Usage::View),
                Some(Usage::Print),
                Some(Usage::Export),
            ];
            let mut asked: Vec<(Shown, Shown)> = uses
                .into_iter()
                .map(|usage| ((here, usage, None), (own(nth), usage, None)))
                .collect();
            for (layer, there) in own_layers.iter().zip(&layers[before..]) {
                // One that has none in its own document cannot be turned off here,
                // and so is not there to be turned on.
                let is_idle = !has_effect(source, own(nth), layer.reference);
                for on in [true, false] {
                    if is_idle && on {
                        continue;
                    }
                    asked.push((
                        (here, None, Some((there.reference, on))),
                        (own(nth), None, Some((layer.reference, on))),
                    ));
                }
            }
            before += own_layers.len();
            for (here, theirs) in asked {
                let own = drawn.entry((nth, theirs));
                let own = own.or_insert_with(|| picture(source, 0, theirs));
                let same = picture(doc, *page, here) == *own;
                assert!(same, "{what}: page {page} as {here:?}");
            }
        }
    }
}

/// **A layer shows what it showed in its own document**, whatever that says of it
/// and whatever the other documents say of theirs: as the document opens, for each
/// use, with each layer turned on and off, and in each other configuration, where
/// the pages of the others are as they open. The layers are listed one document
/// after the other.
#[test]
fn a_layer_shows_what_it_showed_in_its_own_document() {
    let mut dice = Dice(7);
    for nth in 0..40 {
        let bytes = [(100, 'A'), (110, 'B'), (120, 'C')];
        let bytes = bytes.map(|(width, letter)| layered(&mut dice, width, letter));
        let [first, second, third] = bytes.each_ref().map(|bytes| opened(bytes));
        let what = format!("documents {nth}");
        let (at, on) = [(1, [0, 1, 2]), (0, [1, 0, 2])][nth % 2];
        let sources = [(&second, "second", at), (&third, "third", 2)];
        let (told, docs) = merged(&what, &bytes[0], &sources, Renaming::Numbered);
        assert_eq!(told.warnings, [], "{what}");
        let sources = [(&first, on[0]), (&second, on[1]), (&third, on[2])];
        for (mode, doc) in docs {
            same_layers(&doc, &sources, &format!("{what}, {mode:?}"));
        }
    }
}

/// The names of the configurations of `doc` but the default.
fn configurations(doc: &Document) -> Vec<String> {
    let all = doc.layer_configurations().into_iter().flatten();
    all.map(|one| one.name.unwrap_or_default()).collect()
}

/// **Each of these reads back as the design has it** (`docs/design/merge.md`): a
/// layer under every configuration as its own document has it there, or in
/// another document's as it opens; an output intent that both have once, and of
/// two for one use the document's, which is told of; and the document's
/// preferences, about the pages they were about.
#[test]
fn layers_intents_and_preferences_merge() {
    for (version, on_pages) in [("", false), ("/Version /2.0", true)] {
        let catalog = format!(
            "{version} /OCProperties << /OCGs [7 0 R 8 0 R] \
             /D << /Name (Screen) /OFF [8 0 R] /Order [7 0 R 8 0 R] >> \
             /Configs [<< /Name (Print) /BaseState /OFF /ON [8 0 R] >>] >> \
             /OutputIntents [9 0 R 10 0 R] \
             /ViewerPreferences << /HideToolbar true /NumCopies 2 /PrintPageRange [1 4] >>"
        );
        let first = tangled(
            100,
            (
                "",
                &catalog,
                "",
                &[
                    "<< /Type /OCG /Name (Plan) >>",
                    "<< /Type /OCG /Name (Notes) >>",
                    "<< /Type /OutputIntent /S /GTS_PDFX /OutputConditionIdentifier (Coated) >>",
                    "<< /Type /OutputIntent /S /ISO_PDFE1 /OutputConditionIdentifier (Screen) >>",
                ],
            ),
        );
        let second = tangled(
            200,
            (
                "",
                "/OCProperties << /OCGs [7 0 R 8 0 R] \
                 /D << /BaseState /OFF /ON [8 0 R] /Order [[(Second) 7 0 R 8 0 R]] >> \
                 /Configs [<< /Name (Print) /BaseState /ON >> << /Name (Blank) /BaseState /OFF >>] \
                 >> /OutputIntents [9 0 R 10 0 R 11 0 R] \
                 /ViewerPreferences << /HideToolbar false /PrintPageRange [1 1] >>",
                "",
                &[
                    "<< /Type /OCG /Name (Wiring) >>",
                    "<< /Type /OCG /Name (Pipes) >>",
                    "<< /S /GTS_PDFX /Type /OutputIntent /OutputConditionIdentifier (Coated) >>",
                    "<< /Type /OutputIntent /S /ISO_PDFE1 /OutputConditionIdentifier (Plotter) >>",
                    "<< /Type /OutputIntent /S /Vendor /OutputConditionIdentifier (Own) >>",
                ],
            ),
        );
        let second = opened(&second);
        let what = format!("pages say what they are for: {on_pages}");
        let (merged, docs) = merged(&what, &first, &[(&second, "", 2)], Renaming::Numbered);

        let called = |name: &Renamed| (name.kind.clone(), name.old_text(), name.new_text());
        let renamed: Vec<_> = merged.renamed.iter().map(called).collect();
        let kind = NameKind::LayerConfiguration;
        let print = (kind, "Print".to_string(), "Print_2".to_string());
        assert_eq!(renamed, [print], "{what}");
        let kinds = [
            MergeWarningKind::OutputIntentDiffers {
                subtype: "ISO_PDFE1".to_string(),
                condition: Some("Plotter".to_string()),
                on_pages,
            },
            MergeWarningKind::NotCarried {
                entry: "ViewerPreferences".to_string(),
            },
        ];
        let warnings = kinds.map(|kind| MergeWarning { document: 1, kind });
        assert_eq!(merged.warnings, warnings, "{what}");

        for (mode, doc) in docs {
            let what = format!("{what}, {mode:?}");
            assert_eq!(configurations(&doc), ["Print", "Print_2", "Blank"]);
            let shown = [
                (None, [true, false, false, true]),
                (Some(0), [false, true, false, true]),
                (Some(1), [true, false, true, true]),
                (Some(2), [true, false, false, false]),
            ];
            for (configuration, [plan, notes, wiring, pipes]) in shown {
                let expected = [
                    format!("Plan {plan}"),
                    format!("Notes {notes}"),
                    "(Second)".to_string(),
                    format!("  Wiring {wiring}"),
                    format!("  Pipes {pipes}"),
                ];
                let tree = doc.layer_tree(configuration);
                let lines = layer_lines(&tree.nodes, 0);
                assert_eq!(lines, expected, "{what}, {configuration:?}");
            }

            let conditions = |intents: Vec<OutputIntent>| -> Vec<String> {
                let intents = intents.into_iter();
                let conditions = intents.filter_map(|intent| intent.output_condition_identifier);
                conditions.collect()
            };
            let meant = conditions(doc.output_intents());
            assert_eq!(meant, ["Coated", "Screen", "Own"], "{what}");
            for index in 0..8 {
                let page = doc.page(index).expect("a page");
                let meant = conditions(page.output_intents());
                let is_theirs = (2..6).contains(&index) && on_pages;
                let expected: &[&str] = if is_theirs { &["Plotter"] } else { &[] };
                assert_eq!(meant, expected, "{what}, page {index}");
            }

            let preferences = doc.viewer_preferences();
            assert_eq!(preferences.hide_toolbar, Some(true), "{what}");
            assert_eq!(preferences.num_copies, Some(2), "{what}");
            let printed = Some(vec![(1, 2), (7, 8)]);
            assert_eq!(preferences.print_page_range, printed, "{what}");
        }
    }
}

/// A document of four pages with two layers, `letter`1 and `letter`2, of which the
/// default configuration says `default`, and `others` what else is said of them.
fn with_layers(width: u32, letter: char, default: &str, others: &str) -> Vec<u8> {
    let layers = format!("/OCProperties << /OCGs [7 0 R 8 0 R] /D << {default} >> {others} >>");
    let groups = ['1', '2'].map(|at| format!("<< /Type /OCG /Name ({letter}{at}) >>"));
    let groups = groups.each_ref().map(String::as_str);
    tangled(width, ("", &layers, "", &groups))
}

/// **A document without layers has those of the first put in it that has any**, all
/// that is said of them with them, and the next one's are joined to those. What
/// only one document can say of them all is what the document says, or the first.
#[test]
fn layers_come_whole_to_a_document_that_has_none() {
    let none = tangled(100, ("", "", "", &[]));
    let bare = opened(&none);
    let first = opened(&with_layers(
        200,
        'B',
        "/Name (Own) /Creator (Its) /ListMode /VisiblePages /Order [8 0 R 7 0 R] /Pick 7 0 R",
        "/Vendor 0.123456789 /Alike 0.5",
    ));
    let second = opened(&with_layers(
        300,
        'C',
        "/Name (Another) /Creator (Theirs) /Order [7 0 R 8 0 R] /Pick 8 0 R /More (more)",
        "/Vendor 1 /Alike 0.50 /Another (also)",
    ));
    let sources = [(&bare, ""), (&first, ""), (&second, "")];
    let (told, docs) = joined("whole", &none, &sources, Renaming::Numbered);
    let entries = ["D/ListMode", "Vendor", "D/Pick"];
    let warnings = entries.map(|entry| MergeWarning {
        document: 3,
        kind: MergeWarningKind::NotCarried {
            entry: format!("OCProperties/{entry}"),
        },
    });
    assert_eq!((told.renamed, &told.warnings[..]), (vec![], &warnings[..]));
    for (mode, doc) in docs {
        let editor = doc.editor();
        let at = |path: &str| editor.object_at(&format!("/Root/OCProperties/{path}"));
        let text = |of: &[u8]| Ok(Object::String(PdfString::literal(of.to_vec())));
        assert_eq!(at("Vendor"), Ok(Object::Real(0.123_456_789)), "{mode:?}");
        assert_eq!(at("Another"), text(b"also"), "{mode:?}");
        assert_eq!(at("D/Name"), text(b"Own"), "{mode:?}");
        assert_eq!(at("D/Creator"), text(b"Its"), "{mode:?}");
        assert_eq!(at("D/More"), text(b"more"), "{mode:?}");
        assert_eq!(at("D/Pick/Name"), text(b"B1"), "{mode:?}");
        let lines = layer_lines(&doc.layer_tree(None).nodes, 0);
        let expected = ["B2 true", "B1 true", "C1 true", "C2 true"];
        assert_eq!(lines, expected, "{mode:?}");
    }
}

/// **No two configurations are called alike that their documents tell apart**, and
/// those one document calls alike still are. A default configuration that is called
/// nothing is called what a source's is.
#[test]
fn configurations_are_called_apart() {
    let configs = |names: &[&str]| {
        let configs = names.iter().map(|name| match name.is_empty() {
            true => "<< /ON [7 0 R] >> ".to_string(),
            false => format!("<< /Name {name} >> "),
        });
        format!("/Configs [{}]", configs.collect::<String>())
    };
    // Two of the names are in UTF-16.
    let theirs = ["(Print)", "(Print)", "<FEFF004E00650075>", "(Screen)", ""];
    let second = opened(&with_layers(200, 'B', "/Name (Print)", &configs(&theirs)));
    let named = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    let own = configs(&["(Print)", "<FEFF004E00650075>", "(Print_2)"]);
    for (renaming, default, expected, renamed) in [
        (
            Renaming::Numbered,
            "/Name (Screen)",
            ["Print_3", "Print_3", "Neu_2", "Screen_2", ""],
            vec![
                ("Print", "Print_3"),
                ("Neu", "Neu_2"),
                ("Screen", "Screen_2"),
            ],
        ),
        (
            Renaming::Named,
            "",
            ["b.v2_Print", "b.v2_Print", "b.v2_Neu", "Screen", ""],
            vec![("Print", "b.v2_Print"), ("Neu", "b.v2_Neu")],
        ),
    ] {
        let first = with_layers(100, 'A', default, &own);
        let what = format!("{renaming:?}");
        let (told, docs) = joined(&what, &first, &[(&second, "b.v2")], renaming);
        assert_eq!(told.warnings, [], "{what}");
        let is_configuration = |name: &Renamed| name.kind == NameKind::LayerConfiguration;
        assert!(told.renamed.iter().all(is_configuration), "{what}");
        let names = told.renamed.iter();
        let names: Vec<_> = names.map(|n| (named(&n.old), named(&n.new))).collect();
        let renamed: Vec<_> = renamed
            .iter()
            .map(|(old, new)| (old.to_string(), new.to_string()))
            .collect();
        assert_eq!(names, renamed, "{what}");
        for (mode, doc) in docs {
            let own = ["Print", "Neu", "Print_2"];
            let expected: Vec<&str> = own.into_iter().chain(expected).collect();
            assert_eq!(configurations(&doc), expected, "{what}, {mode:?}");
            let default = doc.editor().object_at("/Root/OCProperties/D/Name");
            let default = default.expect("it is called something");
            let default = default.as_string().expect("a string").bytes.clone();
            let is_theirs = renaming == Renaming::Named;
            let expected = if is_theirs { "b.v2_Print" } else { "Screen" };
            assert_eq!(named(&default), expected, "{what}, {mode:?}");
        }
    }
}

/// **An order in a document that says it is PDF/A of a part that has layers is of
/// them all** (ISO 19005-2 6.9): of its own that it says none for, and of a
/// source's. Elsewhere it is of the layers of each document that has one, and
/// there is none where none has. What two documents that are accessible say of
/// their layers is as PDF/UA has it still.
#[test]
fn an_order_is_of_every_layer_where_the_document_says_it_is() {
    let of = |width, claims, layers: &str| {
        let catalog = format!("{MARKED} {layers}");
        let group = [
            "<< /Type /OCG /Name (One) >>",
            "<< /Type /OCG /Name (Two) >>",
        ];
        let elements = &[(0, "/S /P", Some(0)), (0, "/S /P", Some(1))];
        let tagged = Tagged {
            width,
            claims,
            elements,
            catalog: &catalog,
            more: &group,
            ..Tagged::default()
        };
        tagged.file()
    };
    let ordered = "/OCProperties << /OCGs [40 0 R 41 0 R] \
                   /D << /Name (Default) /Order [[(Both) 40 0 R 41 0 R]] >> \
                   /Configs [<< /Name (Other) /OFF [40 0 R] >>] >>";
    let plain = "/OCProperties << /OCGs [40 0 R 41 0 R] /D << /Name (Default) >> \
                 /Configs [<< /Name (Other) /BaseState /OFF >>] >>";
    let flat = ["One true", "Two true"];
    let nested = ["(Both)", "  One true", "  Two true"];
    let part_4 = "pdfaid:part=\"4\" pdfaid:rev=\"2020\"";
    let none: &[&str] = &[];
    for (claims, first, second, expected) in [
        (ACCESSIBLE, ordered, plain, [&nested[..], &flat]),
        (ACCESSIBLE, plain, ordered, [&flat, &nested]),
        (ACCESSIBLE, plain, plain, [none, none]),
        (ACCESSIBLE, "", plain, [none, none]),
        (ACCESSIBLE, "", ordered, [none, &nested]),
        (part_4, ordered, plain, [&nested, &flat]),
        ("", ordered, plain, [&nested, none]),
        ("", plain, plain, [none, none]),
    ] {
        let what = format!("{claims:?} {first:?} {second:?}");
        let source = opened(&of(200, claims, second));
        let first = of(100, claims, first);
        let (_, docs) = joined(&what, &first, &[(&source, "")], Renaming::Numbered);
        for (mode, doc) in docs {
            let lines = layer_lines(&doc.layer_tree(None).nodes, 0);
            assert_eq!(lines, expected.concat(), "{what}, {mode:?}");
            if claims == ACCESSIBLE {
                assert_eq!(doc.validate_pdfua().findings, [], "{what}, {mode:?}");
            }
        }
    }
}

/// **What layers there is no room for is told of**: configurations past those a
/// reader reads, what they list in all, and layers past those a list has.
#[test]
fn what_layers_there_is_no_room_for_is_told_of() {
    let dropped = |document, names, count| MergeWarning {
        document,
        kind: MergeWarningKind::EntriesDropped { names, count },
    };
    let configs = |count: usize| format!("/Configs [{}]", "<< /BaseState /OFF >> ".repeat(count));
    let first = with_layers(100, 'A', "", &configs(200));
    let second = opened(&with_layers(200, 'B', "/OFF [7 0 R]", &configs(100)));
    let (told, docs) = joined(
        "configurations",
        &first,
        &[(&second, "")],
        Renaming::Numbered,
    );
    assert_eq!(
        told.warnings,
        [dropped(1, NameKind::LayerConfiguration, 44)]
    );
    for (mode, doc) in docs {
        assert_eq!(doc.layer_configurations().len(), 256, "{mode:?}");
        for (at, of) in [(199, 'A'), (255, 'B')] {
            let shown = doc.layer_tree(Some(at));
            assert_eq!(shown.nodes, [], "{mode:?}, no order is said");
            let editor = doc.editor();
            let path = format!("/Root/OCProperties/Configs/{at}/OFF/0/Name");
            let name = editor.object_at(&path).expect("it lists its own");
            let name = name.as_string().expect("a name").bytes.clone();
            assert_eq!(name, format!("{of}1").as_bytes(), "{mode:?}");
        }
    }

    // As many layers, and configurations that decide each of them.
    let of = |width, count: usize, configs: usize| {
        let layers = (100..).take(count).map(|at| format!("{at} 0 R "));
        let layers = layers.collect::<String>();
        let configs = "<< /BaseState /Unchanged >> ".repeat(configs);
        let layers = format!("/OCProperties << /OCGs [{layers}] /D << >> /Configs [{configs}] >>");
        opened(&tangled(width, ("", &layers, "", &[])))
    };
    let all = limits::MAX_ARRAY_LEN;
    let layers = NameKind::Other("OCGs".to_string());
    let configuration = |document| dropped(document, NameKind::LayerConfiguration, 1);
    for ((count, configs), expected, configurations, listed) in [
        (
            (4_100, 256),
            vec![configuration(0), configuration(1)],
            [vec![true; 255], vec![false]].concat(),
            4_102,
        ),
        ((all - 1, 0), vec![dropped(1, layers, 1)], vec![true], all),
    ] {
        let first = of(100, count, configs);
        let source = of(200, 2, 1);
        let mut editor = first.editor();
        let mut merge = Merge::new(&mut editor, MergeOptions::default());
        assert_eq!(merge.append(&source, ""), Ok(4..8));
        assert_eq!(merge.finish().warnings, expected);
        let doc = opened(&saved(&editor, WriteMode::Rewrite));
        let said = doc.layer_configurations();
        let said: Vec<bool> = said.iter().map(Option::is_some).collect();
        assert_eq!(said, configurations);
        let layers = doc.editor().object_at("/Root/OCProperties/OCGs");
        let layers = layers.expect("a list");
        assert_eq!(layers.as_array().map(<[Object]>::len), Some(listed));
    }
}

// ---- output intents, and what else a catalog has --------------------------------

/// A profile for the colours `space` has the components of, which says `of`: the
/// header of one, which is all of it that is looked at.
fn profile(space: &str, of: u8) -> String {
    let mut bytes = vec![0; 128];
    bytes[8] = 2;
    bytes[12..20].copy_from_slice(format!("prtr{space}").as_bytes());
    bytes.push(of);
    let hex: String = bytes.iter().map(|byte| format!("{byte:02X}")).collect();
    let length = hex.len() + 1;
    format!("<< /N 4 /Filter /ASCIIHexDecode /Length {length} >>\nstream\n{hex}>\nendstream")
}

/// An output intent for `subtype` by the profile that is the object `profile`.
fn intent(subtype: &str, profile: usize, says: &str) -> String {
    format!(
        "<< /Type /OutputIntent /S /{subtype} /OutputConditionIdentifier (Custom) \
         /Info ({says}) /DestOutputProfile {profile} 0 R >>"
    )
}

/// What an output intent is for, what it says, and which profile it goes by.
type Meant = (String, String, usize);

/// What each of `intents` is, a profile being the first that one of them names, or
/// the second.
fn meant(intents: Vec<OutputIntent>) -> Vec<Meant> {
    let mut profiles = Vec::new();
    let intents = intents.into_iter().map(|intent| {
        let profile = intent.destination_profile.expect("it has a profile");
        let known = profiles.iter().position(|known| *known == profile);
        let at = known.unwrap_or_else(|| {
            profiles.push(profile);
            profiles.len() - 1
        });
        let says = [intent.subtype, intent.info];
        let [subtype, info] = says.map(Option::unwrap_or_default);
        (subtype, info, at)
    });
    intents.collect()
}

/// The same, as a test writes it.
fn means(intents: &[(&str, &str, usize)]) -> Vec<Meant> {
    let intents = intents.iter();
    let intents = intents.map(|(of, says, at)| (of.to_string(), says.to_string(), *at));
    intents.collect()
}

fn differs(document: usize, subtype: &str, on_pages: bool) -> MergeWarning {
    let kind = MergeWarningKind::OutputIntentDiffers {
        subtype: subtype.to_string(),
        condition: Some("Custom".to_string()),
        on_pages,
    };
    MergeWarning { document, kind }
}

fn not_carried(document: usize, entry: &str) -> MergeWarning {
    let kind = MergeWarningKind::NotCarried {
        entry: entry.to_string(),
    };
    MergeWarning { document, kind }
}

/// **An output intent that the documents share is there once**, and so is a
/// profile, whatever of a document names it. One for a use that the document has
/// none for is added, and of two for one use the document's stands.
#[test]
fn an_output_intent_the_documents_share_is_there_once() {
    let group =
        |profile: usize| format!("/Group << /S /Transparency /CS [/ICCBased {profile} 0 R] >>");
    let [coated, screen] = [profile("CMYK", 1), profile("CMYK", 2)];
    let first = [&intent("GTS_PDFX", 8, "coated")[..], &coated];
    let listed = "/OutputIntents [7 0 R]";
    let first = tangled(100, ("", listed, &group(8), &first));
    let second = [
        &intent("GTS_PDFX", 12, "coated")[..],
        &intent("GTS_PDFX", 12, "another"),
        &intent("GTS_PDFA1", 12, "the same profile"),
        &intent("ISO_PDFE1", 13, "a screen"),
        &intent("ISO_PDFE1", 13, "a screen as well"),
        &coated,
        &screen,
    ];
    let listed = "/OutputIntents [7 0 R 8 0 R (no intent) 9 0 R 10 0 R 11 0 R]";
    let second = opened(&tangled(200, ("", listed, &group(12), &second)));
    let sources = [(&second, ""), (&second, "")];
    let (told, docs) = joined("shared", &first, &sources, Renaming::Numbered);
    let expected = [1, 2].map(|document| differs(document, "GTS_PDFX", false));
    assert_eq!(told.warnings, expected);
    for (mode, doc) in docs {
        let expected = means(&[
            ("GTS_PDFX", "coated", 0),
            ("GTS_PDFA1", "the same profile", 0),
            ("ISO_PDFE1", "a screen", 1),
            ("ISO_PDFE1", "a screen as well", 1),
        ]);
        assert_eq!(meant(doc.output_intents()), expected, "{mode:?}");
        let editor = doc.editor();
        let named = |path: &str| editor.entry_at(path).expect("it is there");
        let own = named("/Root/OutputIntents/0/DestOutputProfile");
        for page in [0, 4, 8] {
            let group = named(&format!("/Root/Pages/Kids/{page}/Group/CS/1"));
            assert_eq!(group, own, "{mode:?}, page {page}");
        }
    }
}

/// **A document that says it is PDF/A goes by one profile** (ISO 19005-1 6.2.2): an
/// intent by another is left out though it is for a use there is none for.
#[test]
fn a_document_of_pdf_a_goes_by_one_profile() {
    type Has<'c> = &'c [(&'c str, &'c str, usize)];
    let of = |width, intents: Has<'_>| {
        let listed = (42..).take(intents.len()).map(|at| format!("{at} 0 R "));
        let listed: String = listed.collect();
        let catalog = match intents.is_empty() {
            true => MARKED.to_string(),
            false => format!("{MARKED} /OutputIntents [{listed}]"),
        };
        let mut more = vec![profile("CMYK", 1), profile("CMYK", 2)];
        let intents = intents.iter();
        more.extend(intents.map(|(of, says, at)| intent(of, MORE + at, says)));
        let more: Vec<&str> = more.iter().map(String::as_str).collect();
        let tagged = Tagged {
            width,
            claims: ACCESSIBLE,
            elements: &[(0, "/S /P", Some(0))],
            catalog: &catalog,
            more: &more,
            ..Tagged::default()
        };
        tagged.file()
    };
    const ARCHIVAL: &str = "GTS_PDFA1";
    const PRINT: &str = "GTS_PDFX";
    // What the document has, what each of two sources has, and what there is of
    // them then.
    let cases: [(Has<'_>, [Has<'_>; 2], Has<'_>, &[MergeWarning]); 4] = [
        (
            &[(ARCHIVAL, "own", 0)],
            [
                &[(ARCHIVAL, "own", 0)],
                &[(ARCHIVAL, "its", 0), (PRINT, "its", 0)],
            ],
            &[(ARCHIVAL, "own", 0), (PRINT, "its", 0)],
            &[differs(2, ARCHIVAL, false)],
        ),
        (
            &[(ARCHIVAL, "own", 0)],
            [&[(ARCHIVAL, "own", 1)], &[(PRINT, "its", 1)]],
            &[(ARCHIVAL, "own", 0)],
            &[differs(1, ARCHIVAL, false), differs(2, PRINT, false)],
        ),
        (
            &[],
            [&[], &[(ARCHIVAL, "its", 1), (PRINT, "its", 1)]],
            &[(ARCHIVAL, "its", 0), (PRINT, "its", 0)],
            &[],
        ),
        (
            &[],
            [
                &[(ARCHIVAL, "its", 1), (PRINT, "its", 0)],
                &[(PRINT, "also", 1)],
            ],
            &[(ARCHIVAL, "its", 0), (PRINT, "also", 0)],
            &[differs(1, PRINT, false)],
        ),
    ];
    for (nth, (first, sources, expected, warnings)) in cases.into_iter().enumerate() {
        let first = of(100, first);
        let [one, two] = [(200, sources[0]), (300, sources[1])].map(|(w, s)| opened(&of(w, s)));
        let sources = [(&one, ""), (&two, "")];
        let (told, docs) = joined(&nth.to_string(), &first, &sources, Renaming::Numbered);
        assert_eq!(told.warnings, warnings, "{nth}");
        for (mode, doc) in docs {
            assert_eq!(
                meant(doc.output_intents()),
                means(expected),
                "{nth}, {mode:?}"
            );
        }
    }
}

/// **Pages say what they are for where the document says something else**, in PDF
/// 2.0: all of one document by one object, but a page that says so itself; and what
/// a page says for another use it goes on saying.
#[test]
fn pages_say_what_they_are_for_where_the_document_cannot() {
    let listed = "/Version /2.0 /OutputIntents [7 0 R]";
    let first = [&intent("GTS_PDFX", 8, "own")[..], &profile("CMYK", 1)];
    let first = tangled(100, ("", listed, "", &first));
    let direct = intent("GTS_PDFX", 8, "theirs");
    let sources = [("7 0 R", "GTS_PDFX"), (&direct[..], "Vendor")];
    let sources = sources.map(|(listed, subtype)| {
        let objects = [
            &direct[..],
            &profile("CMYK", 2),
            &intent(subtype, 10, "the page's"),
            &profile("CMYK", 3),
            "[9 0 R]",
        ];
        let catalog = format!("/Version /2.0 /OutputIntents [{listed}]");
        let page = "/OutputIntents 11 0 R /Shared 11 0 R";
        opened(&tangled(200, ("", &catalog, page, &objects)))
    });
    let put_in = [(&sources[0], ""), (&sources[1], "")];
    let (told, docs) = joined("on pages", &first, &put_in, Renaming::Numbered);
    let expected = [1, 2].map(|document| differs(document, "GTS_PDFX", true));
    assert_eq!(told.warnings, expected);
    for (mode, doc) in docs {
        let own = means(&[("GTS_PDFX", "own", 0)]);
        assert_eq!(meant(doc.output_intents()), own, "{mode:?}");
        let theirs = means(&[("GTS_PDFX", "theirs", 0)]);
        let itself = means(&[("GTS_PDFX", "the page's", 0)]);
        let both = means(&[("Vendor", "the page's", 0), ("GTS_PDFX", "theirs", 1)]);
        let editor = doc.editor();
        for index in 0..12 {
            let page = doc.page(index).expect("a page");
            let expected = match index {
                0..=3 => &Vec::new(),
                4 => &itself,
                8 => &both,
                _ => &theirs,
            };
            assert_eq!(meant(page.output_intents()), *expected, "{mode:?}, {index}");
            let named = |entry: &str| editor.entry_at(&format!("/Root/Pages/Kids/{index}/{entry}"));
            if index == 9 {
                // One object, though the document has it in its list.
                let there = named("OutputIntents/0");
                assert!(matches!(there, Ok(Object::Ref(_))), "{mode:?}: {there:?}");
                let after = editor.entry_at("/Root/Pages/Kids/10/OutputIntents/0");
                assert_eq!(there, after, "{mode:?}");
            }
            if index == 8 {
                let shared = editor.object_at(&format!("/Root/Pages/Kids/{index}/Shared"));
                let shared = shared.expect("it is there");
                assert_eq!(shared.as_array().map(<[Object]>::len), Some(1), "{mode:?}");
            }
        }
    }
}

/// **What the document says that it is and a source does not say of itself is told
/// of**, and what the source says besides is not.
#[test]
fn a_claim_that_a_source_does_not_make_is_told_of() {
    let of = |width, claims, printed: &str| {
        let tagged = Tagged {
            width,
            claims,
            elements: &[(0, "/S /P", Some(0))],
            catalog: MARKED,
            ..Tagged::default()
        };
        let bytes = tagged.file();
        if printed.is_empty() {
            return bytes;
        }
        let mut editor = opened(&bytes).editor();
        editor.set_info(b"GTS_PDFXVersion", printed);
        saved(&editor, WriteMode::Rewrite)
    };
    let part_2b = "pdfaid:part=\"2\" pdfaid:conformance=\"B\"";
    let part_3a = "pdfaid:part=\"3\" pdfaid:conformance=\"A\"";
    // What a document says in its metadata, and what its information does.
    type Says<'s> = (&'s str, &'s str);
    let cases: [(Says<'_>, Says<'_>, &[&str]); 9] = [
        ((ACCESSIBLE, ""), (ACCESSIBLE, ""), &[]),
        ((ACCESSIBLE, ""), ("", ""), &["PDF/A-2A", "PDF/UA-1"]),
        ((ACCESSIBLE, ""), (part_2b, ""), &["PDF/A-2A", "PDF/UA-1"]),
        ((part_2b, ""), (ACCESSIBLE, "PDF/X-4"), &[]),
        ((part_3a, ""), (ACCESSIBLE, ""), &[]),
        ((ACCESSIBLE_2, ""), (ACCESSIBLE, ""), &["PDF/UA-2"]),
        (("", ""), (ACCESSIBLE, "PDF/X-3:2003"), &[]),
        (("", "PDF/X-3:2003"), ("", "PDF/X-3:2003"), &[]),
        (("", "PDF/X-3:2003"), ("", ""), &["PDF/X-3:2003"]),
    ];
    for (ours, theirs, expected) in cases {
        let what = format!("{theirs:?} into {ours:?}");
        let first = of(100, ours.0, ours.1);
        let source = opened(&of(200, theirs.0, theirs.1));
        let mut editor = opened(&first).editor();
        let mut merge = Merge::new(&mut editor, MergeOptions::default());
        assert_eq!(merge.append(&source, ""), Ok(3..6), "{what}");
        let told = merge.finish();
        let expected = expected.iter().map(|claim| {
            let claim = claim.to_string();
            let kind = MergeWarningKind::ClaimNotShared { claim };
            MergeWarning { document: 1, kind }
        });
        assert_eq!(told.warnings, expected.collect::<Vec<_>>(), "{what}");
    }
}

/// **An action goes to the article thread that it went to** (12.6.4.6), whatever it
/// says it by: a reference, a number or a title, which the threads of every
/// document have alike. One that went to none goes to none.
#[test]
fn an_action_goes_to_the_thread_of_its_own_document() {
    let of = |width| {
        let goes = ["0", "1", "2", "(Second)", "8 0 R", "(Third)", "3", "(No)"];
        let goes = goes.iter().map(|to| format!("<< /S /Thread /D {to} >>"));
        let goes = goes.chain(["<< /S /Thread /F (other.pdf) /D 1 >>".to_string()]);
        let annots: String = goes
            .map(|action| format!("<< /Type /Annot /Subtype /Link /Rect [0 0 9 9] /A {action} >> "))
            .collect();
        // The last is no object of its own.
        let last = "<< /Type /Thread /F 11 0 R /I << /Title (Third) >> >>";
        let bead = |thread: &str, at: usize| {
            let page = at - 6;
            format!("<< /Type /Bead {thread} /N {at} 0 R /V {at} 0 R /P {page} 0 R /R [0 0 9 9] >>")
        };
        tangled(
            width,
            (
                "",
                &format!("/Threads [7 0 R 8 0 R {last}]"),
                &format!("/Annots [{annots}]"),
                &[
                    "<< /Type /Thread /F 9 0 R /I << /Title (First) >> >>",
                    "<< /Type /Thread /F 10 0 R /I << /Title (Second) >> >>",
                    &bead("/T 7 0 R", 9),
                    &bead("/T 8 0 R", 10),
                    &bead("", 11),
                ],
            ),
        )
    };
    // The title and the page of the thread each action of a page goes to.
    let goes = |doc: &Document, index: usize| -> Vec<String> {
        let editor = doc.editor();
        let at = |path: &str| editor.object_at(path);
        let thread = |path: &str| {
            let title = at(&format!("{path}/I/Title")).expect("a title");
            let page = editor.entry_at(&format!("{path}/F/P"));
            let page = page.expect("a page").as_objref();
            let pages = tinker_pdf_cos::pages::collect(doc.cos());
            let page = pages.iter().find(|known| Some(known.reference) == page);
            let width = page.expect("one of them").media_box.width();
            let title = title.as_string().expect("a string").bytes.clone();
            format!("{} on {width}", String::from_utf8_lossy(&title))
        };
        let titled = |title: &[u8]| {
            let count = at("/Root/Threads").expect("threads");
            let count = count.as_array().map_or(0, <[Object]>::len);
            let mut threads = (0..count).map(|nth| format!("/Root/Threads/{nth}"));
            threads.find(|path| {
                let known = at(&format!("{path}/I/Title")).expect("a title");
                known.as_string().is_some_and(|known| known.bytes == title)
            })
        };
        let actions = (0..9).map(|nth| {
            let action = format!("/Root/Pages/Kids/{index}/Annots/{nth}/A");
            if at(&format!("{action}/F")).is_ok() {
                let number = at(&format!("{action}/D")).expect("a number");
                return format!("elsewhere {:?}", number.as_int());
            }
            let path = match editor.entry_at(&format!("{action}/D")) {
                Ok(Object::Ref(thread)) => Some(format!("{} 0 R", thread.num)),
                Ok(Object::Int(number)) => Some(format!("/Root/Threads/{number}")),
                Ok(Object::String(title)) => titled(&title.bytes),
                _ => None,
            };
            let path = path.filter(|path| at(path).is_ok());
            path.map_or("nowhere".to_string(), |path| thread(&path))
        });
        actions.collect()
    };
    let own = |width: u32| {
        let on = |title: &str, page| format!("{title} on {}", width + page);
        let [first, second, third] = [on("First", 0), on("Second", 1), on("Third", 2)];
        let nowhere = "nowhere".to_string();
        let elsewhere = "elsewhere Some(1)".to_string();
        let to = [
            &first, &second, &third, &second, &second, &third, &nowhere, &nowhere,
        ];
        let to: Vec<String> = to.into_iter().cloned().collect();
        [to, vec![elsewhere]].concat()
    };
    let bytes = [100, 200, 300].map(of);
    let docs = bytes.each_ref().map(|bytes| opened(bytes));
    for (doc, width) in docs.iter().zip([100, 200, 300]) {
        assert_eq!(goes(doc, 0), own(width));
    }
    let sources = [(&docs[1], "", 0), (&docs[2], "", 8)];
    let (told, saved) = merged("threads", &bytes[0], &sources, Renaming::Numbered);
    assert_eq!(told, Merged::default());
    for (mode, doc) in saved {
        for (index, width) in [(4, 100), (0, 200), (8, 300)] {
            assert_eq!(goes(&doc, index), own(width), "{mode:?}, {width}");
        }
    }
}

/// What `doc` does at `event`, each script and each name of what it does, in the
/// order they are done.
fn done(doc: &Document, action: &str) -> Vec<String> {
    let editor = doc.editor();
    let mut said = Vec::new();
    let mut open = vec![action.to_string()];
    while let Some(path) = open.pop() {
        let at = |key: &str| editor.object_at(&format!("{path}{key}"));
        let says = [at("/JS"), at("/N")].into_iter().flatten().next();
        match says {
            Some(Object::String(script)) => {
                said.push(String::from_utf8_lossy(&script.bytes).into_owned());
            }
            Some(Object::Name(name)) => {
                let name = editor.name_bytes(name).expect("a name");
                said.push(String::from_utf8_lossy(&name).into_owned());
            }
            _ => {}
        }
        match at("/Next") {
            Ok(Object::Array(all)) => {
                let all = (0..all.len()).rev();
                open.extend(all.map(|nth| format!("{path}/Next/{nth}")));
            }
            Ok(Object::Dict(_)) => open.push(format!("{path}/Next")),
            _ => {}
        }
    }
    said
}

/// **What is done at an event is done for each document**, one after the other, a
/// script that is the same once. What else does what the document does then goes on
/// doing that alone.
#[test]
fn what_is_done_at_an_event_is_done_for_each_document() {
    let of = |width, events: &str, page: &str| {
        let catalog = format!("/AcroForm << /Fields [8 0 R] >> /AA << {events} >>");
        let field = "<< /FT /Tx /T (total) /V (1) >>";
        let closing = "<< /S /JavaScript /JS (closing \\(\"total\"\\)) >>";
        tangled(width, ("", &catalog, page, &[closing, field]))
    };
    let script = |says: &str| format!("<< /S /JavaScript /JS ({says}) >>");
    let first = of(
        100,
        &format!(
            "/WC 7 0 R /DP << /S /JavaScript /JS (before) /Next << /S /Named /N /Print >> >> \
             /Vendor {}",
            script("own")
        ),
        "/Annots [<< /Type /Annot /Subtype /Link /Rect [0 0 9 9] /A 7 0 R >>]",
    );
    let second = opened(&of(
        200,
        &format!(
            "/WC 7 0 R /DP {} /WS {} /DS (no action)",
            script("its"),
            script("saving")
        ),
        "",
    ));
    let third = opened(&of(
        300,
        &format!(
            "/WC {} /DP {} /WS {} /DS null",
            script("third"),
            script("before"),
            script("saving")
        ),
        "",
    ));
    let sources = [(&second, ""), (&third, "")];
    let (told, docs) = joined("events", &first, &sources, Renaming::Numbered);
    // The second's own script says its field, though the document's is run for it.
    let kind = MergeWarningKind::ScriptNames {
        kind: NameKind::Field,
        name: "total".to_string(),
        scripts: 1,
    };
    assert_eq!(told.warnings, [MergeWarning { document: 1, kind }]);
    for (mode, doc) in docs {
        let events = entries(&doc, "/Root/AA").into_iter();
        let events: Vec<String> = events.map(|(event, _)| event).collect();
        assert_eq!(events, ["WC", "DP", "Vendor", "WS"], "{mode:?}");
        let closing = "closing (\"total\")";
        assert_eq!(done(&doc, "/Root/AA/WC"), [closing, "third"], "{mode:?}");
        let printed = ["before", "Print", "its", "before"];
        assert_eq!(done(&doc, "/Root/AA/DP"), printed, "{mode:?}");
        assert_eq!(done(&doc, "/Root/AA/WS"), ["saving"], "{mode:?}");
        assert_eq!(done(&doc, "/Root/AA/Vendor"), ["own"], "{mode:?}");
        let link = "/Root/Pages/Kids/0/Annots/0/A";
        assert_eq!(done(&doc, link), [closing], "{mode:?}");
    }
}

/// **What documents need of a reader is said once**, and is handled by the script of
/// each that handles it; the files they are associated with follow one another.
#[test]
fn what_documents_need_and_go_with_follows() {
    let of = |width, checks: &str, name: &str| {
        let catalog = format!(
            "/Requirements [<< /S /EnableJavaScripts >> 7 0 R] /AF [8 0 R] \
             /Names << /JavaScript << /Names [(check) << /S /JavaScript /JS ({checks}) >>] >> >>"
        );
        let handled = "<< /S /EnableJavaScripts /RH [<< /S /NoOp >> 9 0 R] >>";
        let file = format!("<< /Type /Filespec /F ({name}) /UF ({name}) >>");
        let handler = "<< /S /JS /Script (check) >>";
        tangled(width, ("", &catalog, "", &[handled, &file, handler]))
    };
    let first = of(100, "one", "first.txt");
    let sources = [
        ("one", "same.txt"),
        ("two", "other.txt"),
        ("two", "last.txt"),
    ];
    let sources = sources.map(|(checks, name)| opened(&of(200, checks, name)));
    let sources = sources.each_ref().map(|source| (source, ""));
    let (told, docs) = joined("needs", &first, &sources, Renaming::Numbered);
    assert_eq!(told.warnings, []);
    for (mode, doc) in docs {
        let editor = doc.editor();
        let text = |path: String| {
            let at = editor.object_at(&path).expect("it is there");
            let bytes = at.as_string().expect("a string").bytes.clone();
            String::from_utf8(bytes).expect("ASCII")
        };
        let count = |path: &str| {
            let list = editor.object_at(path).expect("it is there");
            list.as_array().map(<[Object]>::len)
        };
        assert_eq!(count("/Root/Requirements"), Some(3), "{mode:?}");
        for (at, script) in [(1, "check"), (2, "check_2")] {
            let handler = format!("/Root/Requirements/{at}/RH/1/Script");
            assert_eq!(text(handler), script, "{mode:?}");
        }
        let files = (0..4).map(|at| text(format!("/Root/AF/{at}/F")));
        let files: Vec<String> = files.collect();
        let expected = ["first.txt", "same.txt", "other.txt", "last.txt"];
        assert_eq!(files, expected, "{mode:?}");
        assert_eq!(count("/Root/AF"), Some(4), "{mode:?}");
    }
}

/// **The document says every extension that its pages use, and a version that has
/// room for them**: 2.0 where a source is, and that of an extension where it is of
/// a later one. Before 2.0 a developer has one extension, the first said.
#[test]
fn every_extension_is_declared_by_a_version_that_has_it() {
    let extension = |level| format!("<< /BaseVersion /1.7 /ExtensionLevel {level} >>");
    let of = |width, says: &str| tangled(width, ("", says, "", &[]));
    let first = of(100, &format!("/Extensions << /ADBE {} >>", extension(3)));
    let second = format!(
        "/Extensions << /ADBE {} /ESIC {} >>",
        extension(5),
        extension(1)
    );
    let second = opened(&of(200, &second));
    let later = "<< /BaseVersion /2.0 /ExtensionLevel 32001 >>";
    let third = [
        "/Version /2.0".to_string(),
        format!("/Extensions << /ISO_ {later} /ADBE {} >>", extension(3)),
    ];
    let third = third.map(|says| opened(&of(300, &says)));
    let adobe = |level| DeveloperExtension::new("ADBE", (1, 7), level);
    let one = DeveloperExtension::new("ESIC", (1, 7), 1);
    let iso = DeveloperExtension::new("ISO_", (2, 0), 32001);
    let all = |level_5: &[DeveloperExtension], rest: &[DeveloperExtension]| {
        [&[adobe(3)], level_5, std::slice::from_ref(&one), rest].concat()
    };
    for (nth, (sources, version, expected, warnings)) in [
        (
            vec![&second],
            None,
            all(&[], &[]),
            vec![not_carried(1, "Extensions/ADBE")],
        ),
        (
            vec![&second, &third[0]],
            Some("2.0"),
            all(&[adobe(5)], &[]),
            vec![],
        ),
        (
            vec![&second, &third[1]],
            Some("2.0"),
            all(&[adobe(5)], &[iso]),
            vec![],
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let sources: Vec<(&Document, &str)> = sources.into_iter().map(|s| (s, "")).collect();
        let (told, docs) = joined(&nth.to_string(), &first, &sources, Renaming::Numbered);
        assert_eq!(told.warnings, warnings, "{nth}");
        for (mode, doc) in docs {
            assert_eq!(doc.extensions(), expected, "{nth}, {mode:?}");
            let said = doc.editor().object_at("/Root/Version").ok();
            let said = said.map(|_| entries(&doc, "/Root"));
            let said = said.and_then(|all| all.into_iter().find(|(key, _)| key == "Version"));
            let said = said.map(|(_, version)| version);
            assert_eq!(said.as_deref(), version, "{nth}, {mode:?}");
        }
    }
}

/// **What only one document can say for all is what the document says**, nothing
/// included, and what of a source's is not that is told of: of the way that a
/// document opens and is shown only where it does more than go to a place.
#[test]
fn what_one_document_says_for_all_is_told_of() {
    const KEYS: [(&str, &str, &str); 10] = [
        (
            "ViewerPreferences",
            "<< /HideMenubar true >>",
            "<< /HideMenubar false >>",
        ),
        ("URI", "<< /Base (one) >>", "<< /Base (two) >>"),
        ("SpiderInfo", "<< /V 1.0 >>", "<< /V 1.1 >>"),
        (
            "PieceInfo",
            "<< /Vendor << /Private 0.50 >> >>",
            "<< /Vendor << /Private 1 >> >>",
        ),
        (
            "Legal",
            "<< /JavaScriptActions 0 >>",
            "<< /JavaScriptActions 1 >>",
        ),
        ("Perms", "<< /Vendor 1 >>", "<< /Vendor 2 >>"),
        ("DSS", "<< /VRI << >> >>", "<< /VRI << >> /Vendor 1 >>"),
        ("Collection", "<< /View /D >>", "<< /View /T >>"),
        ("DPartRoot", "<< /RecordLevel 0 >>", "<< /RecordLevel 1 >>"),
        ("Vendor", "[1 2]", "[1 2 3]"),
    ];
    let all = |value: fn(&(&str, &str, &str)) -> String| -> String {
        let all = KEYS.iter().map(|key| format!("/{} {} ", key.0, value(key)));
        all.collect()
    };
    let one = all(|key| key.1.to_string());
    let same = all(|key| key.1.replace("0.50", "0.5").replace("1.0", "1"));
    let two = all(|key| key.2.to_string());
    let metadata = "<< /Type /Metadata /Subtype /XML /Length 0 >>\nstream\n\nendstream";
    let shown = "/PageLayout /TwoColumnLeft /PageMode /UseThumbs /NeedsRendering true \
                 /Metadata 7 0 R /OpenAction [4 0 R /Fit]";
    let of = |width, says: &str| tangled(width, ("", says, "", &[metadata]));
    let told_of = |document| -> Vec<MergeWarning> {
        let keys = KEYS.iter().map(|(key, ..)| not_carried(document, key));
        keys.collect()
    };
    let sources = [&one, &same, &two, &two];
    let shown_too = |says: &&String| opened(&of(200, &format!("{shown} {says}")));
    let sources = sources.each_ref().map(shown_too);
    let sources = sources.each_ref().map(|source| (source, ""));
    for (first, expected) in [
        (&one, [told_of(3), told_of(4)].concat()),
        (&String::new(), (1..=4).flat_map(told_of).collect()),
    ] {
        let bytes = of(100, first);
        let (told, docs) = joined("one says", &bytes, &sources, Renaming::Numbered);
        assert_eq!(told.warnings, expected);
        let own = entries(&opened(&bytes), "/Root");
        for (mode, doc) in docs {
            assert_eq!(entries(&doc, "/Root"), own, "{mode:?}");
        }
    }

    // What the document does as it opens, what a source does, and whether that is
    // told of.
    let script = "<< /S /JavaScript /JS (one) >>";
    let web = "<< /S /URI /URI (http://example.com/) >>";
    let hides = "<< /S /Hide /T (total) >>";
    for (ours, theirs, is_told) in [
        ("", "[3 0 R /Fit]", false),
        ("", "(a place)", false),
        ("", "<< /D [3 0 R /Fit] /S /GoTo >>", false),
        (
            "",
            "<< /S /GoTo /D [3 0 R /Fit] /Next << /S /Named /N /Print >> >>",
            true,
        ),
        ("", script, true),
        (script, script, false),
        ("<< /S /JavaScript /JS (two) >>", script, true),
        ("[3 0 R /Fit]", script, true),
        (
            "<< /S /Named /N /Print >>",
            "<< /S /Named /N /Print >>",
            false,
        ),
        (web, web, false),
        // A field of one document is not the other's.
        (hides, hides, true),
    ] {
        let of = |width, action: &str| match action.is_empty() {
            true => of(width, ""),
            false => of(width, &format!("/OpenAction {action}")),
        };
        let what = format!("{theirs} and {ours}");
        let source = opened(&of(200, theirs));
        let (told, _) = joined(&what, &of(100, ours), &[(&source, "")], Renaming::Numbered);
        let expected = is_told.then(|| not_carried(1, "OpenAction"));
        assert_eq!(told.warnings, Vec::from_iter(expected), "{what}");
    }
}

/// What of a catalog there is no room for is told of: output intents past those
/// that are looked at, extensions, and files past those a list has.
#[test]
fn what_a_catalog_has_no_room_for_is_told_of() {
    let dropped = |names: &str, count| {
        let names = NameKind::Other(names.to_string());
        let kind = MergeWarningKind::EntriesDropped { names, count };
        MergeWarning { document: 1, kind }
    };
    let intents = (0..300).map(|nth| format!("<< /S /Vendor /Info ({nth}) >> "));
    let intents = format!("/OutputIntents [{}]", intents.collect::<String>());
    let extensions = (0..1030).map(|nth| {
        let extension = "<< /BaseVersion /1.7 /ExtensionLevel 1 >>";
        format!("/P{nth} {extension} ")
    });
    let extensions = format!("/Extensions << {} >>", extensions.collect::<String>());
    let files = format!("/AF [{}]", "0 ".repeat(limits::MAX_ARRAY_LEN - 1));
    for (first, source, expected) in [
        ("", &intents, dropped("OutputIntents", 44)),
        ("", &extensions, dropped("Extensions", 6)),
        (&files[..], &"/AF [1 2 3]".to_string(), dropped("AF", 2)),
    ] {
        let first = opened(&tangled(100, ("", first, "", &[])));
        let source = opened(&tangled(200, ("", source, "", &[])));
        let mut editor = first.editor();
        let mut merge = Merge::new(&mut editor, MergeOptions::default());
        merge.append(&source, "").expect("it is put in");
        assert_eq!(merge.finish().warnings, [expected]);
        let doc = opened(&saved(&editor, WriteMode::Rewrite));
        let editor = doc.editor();
        let files = editor.object_at("/Root/AF").ok();
        let files = files.as_ref().and_then(Object::as_array);
        assert!(files.is_none_or(|files| files.len() == limits::MAX_ARRAY_LEN));
        let (intents, extensions) = (doc.output_intents(), doc.extensions());
        assert!([0, 256].contains(&intents.len()), "{}", intents.len());
        assert!(
            [0, 1024].contains(&extensions.len()),
            "{}",
            extensions.len()
        );
    }
}
