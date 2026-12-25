//! The object graph on an editor: objects by path, copied from one document to
//! another, and compared.

mod removed_support;
mod written_support;

use std::sync::{Arc, Mutex};

use tinker_pdf_cos::{
    pages, CosDocument, Dict, Difference, DifferenceKind, DocumentBuilder, DocumentEditor,
    EntryHolder, GraftMap, ObjRef, Object, ObjectPath, ObjectPathError, PathStep, PdfString,
    StreamData, WriteMode, WriteOptions,
};

/// `objects` as a file of its own, numbered from one, the first the catalog,
/// with `trailer` beside the trailer's own entries.
fn file(objects: &[&str], trailer: &str) -> Vec<u8> {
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
    out.extend_from_slice(
        format!("trailer\n<< /Size {size} /Root 1 0 R {trailer} >>\nstartxref\n{xref}\n%%EOF\n")
            .as_bytes(),
    );
    out
}

/// A document of two pages whose graph has every shape a path meets: direct
/// and indirect dictionaries and arrays, a reference to a reference, one to
/// itself and one to nothing, a null, a stream, and keys that are digits, hold
/// a space, a `#` or nothing at all.
fn shapes() -> Vec<u8> {
    file(
        &[
            "<< /Type /Catalog /Pages 2 0 R /AcroForm 5 0 R /Names << /Dests << /Names [(a) 3 0 R (b) null] >> >> \
             /Far 8 0 R /Round 9 0 R /Gone 77 0 R /None null /Extra << /0 (digit) /01 (padded) \
             /a#20b (space) /c#23d (sign) / (empty) >> >>",
            "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200.123456789 100] /Contents 6 0 R /Resources << >> >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 100] /Resources << >> >>",
            "<< /Fields [] /NeedAppearances true /DA (/F1 0 Tf) >>",
            "<< /Length 7 /Made << /By [1 2.5 (x)] >> >>\nstream\n0 0 m n\nendstream",
            "[10 20 30]",
            "7 0 R",
            "9 0 R",
        ],
        "/Info << /Title (Told) >> /Extra 7 0 R",
    )
}

fn opened(bytes: &[u8]) -> Arc<CosDocument> {
    Arc::new(CosDocument::open(bytes).expect("the fixture opens"))
}

/// `object` in PDF's own syntax, as `editor`'s document names its names.
fn shown(editor: &DocumentEditor, object: &Object) -> String {
    let name = |name| {
        let bytes = editor.document().name_bytes(name).expect("a name of its");
        format!("/{}", String::from_utf8_lossy(&bytes))
    };
    let dict = |dict: &Dict| {
        let entries: Vec<String> = dict
            .iter()
            .map(|(key, value)| format!("{} {}", name(*key), shown(editor, value)))
            .collect();
        format!("<<{}>>", entries.join(" "))
    };
    match object {
        Object::Null => "null".to_string(),
        Object::Bool(value) => value.to_string(),
        Object::Int(value) => value.to_string(),
        Object::Real(value) => format!("{value:?}"),
        Object::String(value) => format!("({})", String::from_utf8_lossy(&value.bytes)),
        Object::Name(value) => name(*value),
        Object::Array(items) => {
            let items: Vec<String> = items.iter().map(|item| shown(editor, item)).collect();
            format!("[{}]", items.join(" "))
        }
        Object::Dict(value) => dict(value),
        Object::Stream(stream) => format!("stream {}", dict(&stream.dict)),
        Object::Ref(r) => r.to_string(),
    }
}

/// `editor` saved both ways over `input`, each save held and reopened.
fn saves(label: &str, input: &[u8], editor: &DocumentEditor) -> Vec<(WriteMode, DocumentEditor)> {
    [WriteMode::Incremental, WriteMode::Rewrite]
        .into_iter()
        .map(|mode| {
            let bytes = editor.save(&WriteOptions {
                mode,
                ..WriteOptions::default()
            });
            written_support::rewritten(&format!("{label}, {mode:?}"), input, &bytes);
            (mode, DocumentEditor::new(opened(&bytes)))
        })
        .collect()
}

fn text(value: &str) -> Object {
    Object::String(PdfString::literal(value.as_bytes().to_vec()))
}

/// What a path finds, and what it says where it finds nothing.
#[test]
fn a_path_reads_what_stands_there_or_names_the_step_that_failed() {
    let editor = DocumentEditor::new(opened(&shapes()));
    for (path, object, entry) in [
        ("/Root/AcroForm/NeedAppearances", "true", "true"),
        ("/Root/Pages/Count", "2", "2"),
        // A reference that stands there is followed, or read as it is.
        ("/Root/AcroForm/DA", "(/F1 0 Tf)", "(/F1 0 Tf)"),
        ("/Root/Pages/Kids", "[3 0 R 4 0 R]", "[3 0 R 4 0 R]"),
        (
            "/Root/Pages/Kids/1/MediaBox",
            "[0 0 300 100]",
            "[0 0 300 100]",
        ),
        (
            "/Root/Pages/Kids/0/MediaBox/2",
            "200.123456789",
            "200.123456789",
        ),
        ("/Root/Pages/Kids/1/Parent/Kids/0", "", "3 0 R"),
        // Through a reference to a reference, from the catalog and the trailer.
        ("/Root/Far", "[10 20 30]", "8 0 R"),
        ("/Root/Far/2", "30", "30"),
        ("/Extra/0", "10", "10"),
        ("trailer/Extra/0", "10", "10"),
        // Straight from an object.
        ("7 0 R", "[10 20 30]", "[10 20 30]"),
        ("7 0 R/1", "20", "20"),
        ("8 0 R/1", "20", "20"),
        // Into a stream's dictionary, and below.
        ("/Root/Pages/Kids/0/Contents/Made/By/2", "(x)", "(x)"),
        // Keys of every spelling: digits are the key where a dictionary
        // stands, and a key that reads as digits can be spelled as none.
        ("/Root/Extra/0", "(digit)", "(digit)"),
        ("/Root/Extra/#30", "(digit)", "(digit)"),
        ("/Root/Extra/01", "(padded)", "(padded)"),
        ("/Root/Extra/a#20b", "(space)", "(space)"),
        ("/Root/Extra/a b", "(space)", "(space)"),
        ("/Root/Extra/c#23d", "(sign)", "(sign)"),
        ("/Root/Extra/", "(empty)", "(empty)"),
        // The trailer's own dictionary.
        ("/Info/Title", "(Told)", "(Told)"),
        ("/Size", "10", "10"),
        // A null in an array is a value; in a dictionary it is no entry.
        ("/Root/Names/Dests/Names/3", "null", "null"),
    ] {
        let read = |result: Result<Object, ObjectPathError>| match result {
            Ok(object) => shown(&editor, &object),
            Err(error) => panic!("{path}: {error}"),
        };
        if !object.is_empty() {
            assert_eq!(read(editor.object_at(path)), object, "{path}");
        }
        assert_eq!(read(editor.entry_at(path)), entry, "{path}, as written");
    }
    let Ok(Object::Dict(trailer)) = editor.object_at("trailer") else {
        panic!("the trailer is a dictionary");
    };
    assert_eq!(&trailer, editor.document().trailer());

    let missing = |path: &str, at: &str| {
        let at: ObjectPath = at.parse().expect("a path");
        (path.to_string(), ObjectPathError::Missing { at })
    };
    let nothing_inside = |path: &str, at: &str| {
        let at: ObjectPath = at.parse().expect("a path");
        (path.to_string(), ObjectPathError::NothingInside { at })
    };
    for (path, error) in [
        missing("/Root/AcroForm/XFA", "/Root/AcroForm/XFA"),
        missing("/Root/AcroFrom/Fields", "/Root/AcroFrom"),
        missing("/Root/Pages/Kids/2", "/Root/Pages/Kids/2"),
        missing("/Root/Pages/Kids/2/Rotate", "/Root/Pages/Kids/2"),
        missing("/Root/None", "/Root/None"),
        missing("/Root/None/Kids", "/Root/None"),
        // A reference to no object, and one that only leads to itself, are
        // null (7.3.10), and a key whose value is null is no entry.
        missing("/Root/Gone", "/Root/Gone"),
        missing("/Root/Gone/Kids", "/Root/Gone"),
        missing("/Root/Round", "/Root/Round"),
        missing("77 0 R", "77 0 R"),
        missing("77 0 R/Kids", "77 0 R"),
        nothing_inside("/Root/Pages/Count/0", "/Root/Pages/Count"),
        nothing_inside("/Root/Pages/Kids/Count", "/Root/Pages/Kids"),
        nothing_inside("/Root/Names/Dests/Names/3/D", "/Root/Names/Dests/Names/3"),
        nothing_inside("/Root/Type/Type", "/Root/Type"),
        ("Root".to_string(), ObjectPathError::Malformed { at: 0 }),
        ("7 R/0".to_string(), ObjectPathError::Malformed { at: 0 }),
        (
            "7 0 R 1/0".to_string(),
            ObjectPathError::Malformed { at: 0 },
        ),
        (
            "7 70000 R".to_string(),
            ObjectPathError::Malformed { at: 0 },
        ),
        (
            "/Root/Extra/a#2".to_string(),
            ObjectPathError::Malformed { at: 13 },
        ),
        (
            "/Root/A#ZZ/B".to_string(),
            ObjectPathError::Malformed { at: 7 },
        ),
    ] {
        assert_eq!(editor.object_at(&path), Err(error.clone()), "{path}");
        assert!(!error.to_string().is_empty());
        // What names nothing is not there to be taken out either; a null or a
        // reference to nothing is an entry the file writes all the same.
        let written = ["/Root/None", "/Root/Gone", "/Root/Round"].contains(&path.as_str());
        let mut editor = DocumentEditor::new(opened(&shapes()));
        if written {
            assert!(editor.remove_entry(&path).is_ok(), "{path}");
        } else {
            assert_eq!(editor.remove_entry(&path), Err(error), "{path}, removed");
            assert!(!editor.is_dirty(), "{path}: a refusal changes nothing");
        }
    }
    assert_eq!(
        editor.entry_at("/Root/Gone"),
        Ok(Object::Ref(ObjRef::new(77, 0))),
        "a reference to nothing is an entry as written"
    );
}

/// **A table of paths gets, sets and removes as expected**: each edit is of
/// the one entry its path names, in whichever object holds it, and reads back
/// so from the editor and from a save of either kind.
#[test]
fn path_operations_hold_to_fixtures() {
    /// An edit: the value set, or none to take the entry out; what stood there,
    /// and the objects the save writes.
    struct Edit {
        path: &'static str,
        value: Option<Object>,
        was: Option<&'static str>,
        writes: &'static [u32],
    }
    let set = |path, value, was, writes| Edit {
        path,
        value: Some(value),
        was,
        writes,
    };
    let taken = |path, was, writes| Edit {
        path,
        value: None,
        was: Some(was),
        writes,
    };
    let input = shapes();
    let edits = vec![
        set(
            "/Root/AcroForm/NeedAppearances",
            Object::Bool(false),
            Some("true"),
            &[5][..],
        ),
        taken("/Root/AcroForm/NeedAppearances", "true", &[5]),
        // A new key, in an indirect dictionary and in a direct one two deep.
        set("/Root/AcroForm/SigFlags", Object::Int(3), None, &[5]),
        set(
            "/Root/Names/Dests/Limits",
            Object::Array(vec![]),
            None,
            &[1],
        ),
        // An array's position replaced, added past the last and taken out.
        set(
            "/Root/Pages/Kids/0/MediaBox/3",
            Object::Real(99.5),
            Some("100"),
            &[3],
        ),
        set("/Root/Far/1", Object::Int(-2), Some("20"), &[7]),
        set("/Root/Far/3", Object::Int(40), None, &[7]),
        taken("/Root/Far/0", "10", &[7]),
        // A reference standing there is what is replaced or taken, not the
        // object it names.
        set("/Root/Far", Object::Int(1), Some("8 0 R"), &[1]),
        taken("/Root/Far", "8 0 R", &[1]),
        taken("/Root/Pages/Kids/0/Contents", "6 0 R", &[3]),
        // A key spelled every way a key is.
        set("/Root/Extra/0", Object::Int(5), Some("(digit)"), &[1]),
        set("/Root/Extra/1", Object::Int(5), None, &[1]),
        set("/Root/Extra/e#2Ff", Object::Int(5), None, &[1]),
        taken("/Root/Extra/", "(empty)", &[1]),
        // An object by its number.
        set("9 0 R", Object::Int(9), Some("9 0 R"), &[9]),
        set("7 0 R/2", Object::Null, Some("30"), &[7]),
        taken("7 0 R", "[10 20 30]", &[7]),
        // In the dictionary of a stream, whose data stays.
        set("6 0 R/Made/By/0", text("one"), Some("1"), &[6]),
        // The trailer's own entries.
        set("/Info/Author", text("Someone"), None, &[]),
        set(
            "/Info",
            Object::Ref(ObjRef::new(5, 0)),
            Some("<</Title (Told)>>"),
            &[],
        ),
        taken("/Info/Title", "(Told)", &[]),
        taken("/Extra", "7 0 R", &[]),
    ];
    for Edit {
        path,
        value,
        was,
        writes,
    } in edits
    {
        let mut editor = DocumentEditor::new(opened(&input));
        let untouched = editor.checkpoint();
        let before = match &value {
            Some(value) => editor.set_entry(path, value.clone()),
            None => editor.remove_entry(path).map(Some),
        }
        .unwrap_or_else(|error| panic!("{path}: {error}"));
        assert_eq!(
            before.map(|object| shown(&editor, &object)).as_deref(),
            was,
            "{path}: what stood there"
        );
        assert_eq!(editor.changed_numbers(), writes, "{path}: what is written");

        // What the path says now, in the editor and in each save of it: the
        // value, or, where an array's position was taken out, what moved down.
        let moved = path == "/Root/Far/0" && value.is_none();
        let deleted = path == "7 0 R" && value.is_none();
        let expected = match &value {
            Some(value) => Ok(shown(&editor, value)),
            None if moved => Ok("20".to_string()),
            None => Err(ObjectPathError::Missing {
                at: path.parse().expect("a path"),
            }),
        };
        let reads = |editor: &DocumentEditor| {
            let read = editor.entry_at(path);
            read.map(|object| shown(editor, &object))
        };
        assert_eq!(reads(&editor), expected, "{path}");
        for (mode, saved) in saves(path, &input, &editor) {
            assert_eq!(reads(&saved), expected, "{path}, {mode:?}");
            // Everything else is as it was: the objects not written, and the
            // stream's data where its dictionary was.
            for num in 1..=9 {
                let r = ObjRef::new(num, 0);
                if !writes.contains(&num) {
                    assert_eq!(
                        saved.get(r).map(|object| shown(&saved, &object)),
                        editor
                            .document()
                            .get(r)
                            .ok()
                            .map(|object| shown(&editor, &object)),
                        "{path}, {mode:?}: object {num}"
                    );
                }
            }
            let contents = saved.stream_bytes(ObjRef::new(6, 0));
            assert_eq!(
                contents.as_deref(),
                Some(&b"0 0 m n"[..]),
                "{path}, {mode:?}"
            );
            assert_eq!(
                deleted,
                saved.object_at("7 0 R").is_err(),
                "{path}, {mode:?}"
            );
        }

        editor.restore(&untouched);
        assert!(!editor.is_dirty(), "{path}: a rollback takes it back");
    }
}

/// What a set or a removal refuses, the editor as it was after each.
#[test]
fn a_refused_path_edit_changes_nothing() {
    let mut editor = DocumentEditor::new(opened(&shapes()));
    let at = |path: &str| path.parse::<ObjectPath>().expect("a path");
    let owned = |path: &str| ObjectPathError::WriterOwned { at: at(path) };
    for (path, error) in [
        ("trailer", owned("trailer")),
        ("/Size", owned("/Size")),
        ("/Prev", owned("/Prev")),
        ("/ID/0", ObjectPathError::Missing { at: at("/ID") }),
        ("/Encrypt", owned("/Encrypt")),
        (
            "/Root/Far/4",
            ObjectPathError::Missing {
                at: at("/Root/Far/4"),
            },
        ),
        (
            "/Root/Far/Key",
            ObjectPathError::NothingInside {
                at: at("/Root/Far"),
            },
        ),
        (
            "/Root/Lang/Key",
            ObjectPathError::Missing {
                at: at("/Root/Lang"),
            },
        ),
        (
            "/Root/Type/Key",
            ObjectPathError::NothingInside {
                at: at("/Root/Type"),
            },
        ),
        // An object number nothing has taken, and the one nothing can.
        ("12 0 R", ObjectPathError::Missing { at: at("12 0 R") }),
        ("0 0 R", ObjectPathError::Missing { at: at("0 0 R") }),
        ("Root", ObjectPathError::Malformed { at: 0 }),
    ] {
        assert_eq!(editor.set_entry(path, Object::Int(1)), Err(error), "{path}");
        assert!(!editor.is_dirty(), "{path}");
    }
    let Ok(stream) = editor.object_at("6 0 R") else {
        panic!("a stream");
    };
    assert!(matches!(stream, Object::Stream(_)), "the premise");
    let mut around = Dict::new();
    around.insert(
        editor.intern(b"Inside"),
        Object::Array(vec![stream.clone()]),
    );
    for value in [stream, Object::Dict(around)] {
        assert_eq!(
            editor.set_entry("/Root/Here", value),
            Err(ObjectPathError::StreamInside)
        );
        assert!(!editor.is_dirty());
    }
}

/// A number stated where an edit changes something else keeps every digit, and
/// so does one a caller gives.
#[test]
fn a_path_edit_keeps_the_numbers_as_they_are_stated() {
    let input = shapes();
    let mut editor = DocumentEditor::new(opened(&input));
    let fine = Object::Real(0.123456789012);
    assert_eq!(
        editor.set_entry("/Root/Pages/Kids/0/MediaBox/0", fine.clone()),
        Ok(Some(Object::Int(0)))
    );
    for (mode, saved) in saves("a page's box", &input, &editor) {
        let read = |path| saved.object_at(path).expect("it is there");
        assert_eq!(read("/Root/Pages/Kids/0/MediaBox/0"), fine, "{mode:?}");
        assert_eq!(
            read("/Root/Pages/Kids/0/MediaBox/2"),
            Object::Real(200.123456789),
            "{mode:?}"
        );
    }
}

/// An object is made where a number was allocated for it, and put where a
/// path names it.
#[test]
fn a_path_writes_an_object_a_number_was_allocated_for() {
    let input = shapes();
    let mut editor = DocumentEditor::new(opened(&input));
    let r = editor.allocate();
    let object = Object::Array(vec![Object::Int(4), text("new")]);
    assert_eq!(editor.set_entry(&r.to_string(), object.clone()), Ok(None));
    assert_eq!(editor.set_entry("/Root/Made", Object::Ref(r)), Ok(None));
    for (mode, saved) in saves("an object of its own", &input, &editor) {
        assert_eq!(
            saved.object_at("/Root/Made"),
            Ok(object.clone()),
            "{mode:?}"
        );
        assert!(matches!(saved.entry_at("/Root/Made"), Ok(Object::Ref(_))));
    }
}

/// A stream the editor itself wrote is reached and changed as the file's own
/// is, its data as it stands.
#[test]
fn a_path_reaches_a_stream_the_editor_wrote() {
    let input = shapes();
    let mut editor = DocumentEditor::new(opened(&input));
    let r = editor.allocate();
    let mut dict = Dict::new();
    dict.insert(editor.intern(b"Kept"), Object::Bool(true));
    editor.put_stream(
        r,
        StreamData {
            dict,
            data: b"written here".to_vec(),
        },
    );
    editor
        .set_entry("/Root/PieceInfo", Object::Ref(r))
        .expect("it is set");
    editor
        .set_entry("/Root/PieceInfo/Added", Object::Int(1))
        .expect("and entered");
    for (mode, saved) in saves("a stream of its own", &input, &editor) {
        let Ok(Object::Ref(r)) = saved.entry_at("/Root/PieceInfo") else {
            panic!("{mode:?}: a reference");
        };
        assert_eq!(saved.stream_bytes(r).as_deref(), Some(&b"written here"[..]));
        for (path, value) in [
            ("/Root/PieceInfo/Kept", Object::Bool(true)),
            ("/Root/PieceInfo/Added", Object::Int(1)),
        ] {
            assert_eq!(saved.object_at(path), Ok(value), "{mode:?}: {path}");
        }
    }
}

/// `pages` pages, each as wide as its place from one, in hundreds.
fn numbered(pages: usize) -> Vec<u8> {
    let mut builder = DocumentBuilder::new();
    for page in 0..pages {
        builder.add_page(100.0 * (page + 1) as f64, 50.0, |_| {});
    }
    let bytes = builder.finish();
    written_support::authored("numbered pages", &bytes);
    bytes
}

/// The widths of a document's pages, in hundreds: which pages it has.
fn widths(doc: &CosDocument) -> Vec<u32> {
    pages::collect(doc)
        .iter()
        .map(|page| (page.media_box.width() / 100.0) as u32)
        .collect()
}

/// While a page operation's order waits for a save, a path reads the tree the
/// save writes, and an edit by path lands in it.
#[test]
fn a_path_sees_the_page_order_a_save_would_write() {
    let input = numbered(4);
    let mut editor = DocumentEditor::new(opened(&input));
    assert!(editor.delete_page(0));
    assert!(editor.move_page(2, 0));
    let new = editor.insert_page(3, 900.0, 50.0).expect("a page");
    let width = |editor: &DocumentEditor, page: usize| {
        editor.object_at(&format!("/Root/Pages/Kids/{page}/MediaBox/2"))
    };
    assert_eq!(editor.object_at("/Root/Pages/Count"), Ok(Object::Int(4)));
    for (page, expected) in [400.0, 200.0, 300.0, 900.0].into_iter().enumerate() {
        let read = width(&editor, page).ok().and_then(|w| w.as_number());
        assert_eq!(read, Some(expected), "page {page}");
        assert_eq!(
            editor.entry_at(&format!("/Root/Pages/Kids/{page}/Parent")),
            editor.entry_at("/Root/Pages"),
            "page {page} under the one node"
        );
    }
    assert_eq!(
        editor.entry_at("/Root/Pages/Kids/3"),
        Ok(Object::Ref(new)),
        "the new page"
    );
    assert_eq!(
        editor.set_entry("/Root/Pages/Kids/3/Rotate", Object::Int(90)),
        Ok(None)
    );
    for (mode, saved) in saves("pages in a new order", &input, &editor) {
        assert_eq!(widths(saved.document()), [4, 2, 3, 9], "{mode:?}");
        removed_support::none_is_left("pages in a new order", saved.document());
        let turned = saved.object_at("/Root/Pages/Kids/3/Rotate");
        assert_eq!(turned, Ok(Object::Int(90)), "{mode:?}");
    }
}

/// Changing by path which pages the tree reaches is a page operation: the page
/// order is what the tree then says, later operations start from it, and a
/// save writes one tree over it with its count.
#[test]
fn a_path_edit_of_the_page_tree_is_a_page_order() {
    type Edit = fn(&mut DocumentEditor);
    let kid = |editor: &DocumentEditor, at: usize| {
        editor
            .entry_at(&format!("/Root/Pages/Kids/{at}"))
            .expect("a page")
    };
    let edits: [(&str, Edit, &[u32]); 7] = [
        (
            "a page taken out",
            |editor| {
                editor.remove_entry("/Root/Pages/Kids/1").expect("taken");
                assert_eq!(editor.page_count(), 3);
            },
            &[1, 3, 4],
        ),
        (
            "a page taken out, and then an operation",
            |editor| {
                editor.remove_entry("/Root/Pages/Kids/1").expect("taken");
                assert!(editor.move_page(2, 0));
            },
            &[4, 1, 3],
        ),
        (
            "an operation, and then a page taken out",
            |editor| {
                assert!(editor.move_page(3, 0));
                editor.remove_entry("/Root/Pages/Kids/1").expect("taken");
            },
            &[4, 2, 3],
        ),
        (
            "two pages put the other way round",
            |editor| {
                let first = editor.entry_at("/Root/Pages/Kids/0").expect("a page");
                let second = editor.entry_at("/Root/Pages/Kids/1").expect("a page");
                editor.set_entry("/Root/Pages/Kids/0", second).expect("set");
                editor.set_entry("/Root/Pages/Kids/1", first).expect("set");
            },
            &[2, 1, 3, 4],
        ),
        (
            "a page made by hand and added",
            |editor| {
                let page = editor.allocate();
                let mut dict = Dict::new();
                dict.insert(editor.intern(b"Type"), Object::Name(editor.intern(b"Page")));
                let sides = [0, 0, 700, 50].map(Object::Int).to_vec();
                dict.insert(editor.intern(b"MediaBox"), Object::Array(sides));
                dict.insert(editor.intern(b"Resources"), Object::Dict(Dict::new()));
                editor.put(page, Object::Dict(dict));
                editor
                    .set_entry("/Root/Pages/Kids/4", Object::Ref(page))
                    .expect("added");
                assert_eq!(editor.page_count(), 5);
            },
            &[1, 2, 3, 4, 7],
        ),
        (
            "the whole list replaced",
            |editor| {
                let kids = [3, 0].map(|at| {
                    let path = format!("/Root/Pages/Kids/{at}");
                    editor.entry_at(&path).expect("a page")
                });
                editor
                    .set_entry("/Root/Pages/Kids", Object::Array(kids.to_vec()))
                    .expect("set");
            },
            &[4, 1],
        ),
        (
            "a page deleted by its number",
            |editor| {
                let Ok(Object::Ref(page)) = editor.entry_at("/Root/Pages/Kids/2") else {
                    panic!("a reference");
                };
                editor.remove_entry(&page.to_string()).expect("deleted");
            },
            &[1, 2, 4],
        ),
    ];
    let input = numbered(4);
    // The same four pages in a list that is an object of its own (7.3.10).
    let mut editor = DocumentEditor::new(opened(&input));
    let list = editor.allocate();
    editor.put(list, editor.object_at("/Root/Pages/Kids").expect("a list"));
    editor
        .set_entry("/Root/Pages/Kids", Object::Ref(list))
        .expect("set");
    assert_eq!(editor.page_count(), 4, "the pages it had");
    let apart = editor.save(&WriteOptions::default());
    written_support::authored("pages in a list of its own", &apart);
    for ((what, edit, expected), input) in edits
        .into_iter()
        .flat_map(|edit| [(edit, &input), (edit, &apart)])
    {
        let mut editor = DocumentEditor::new(opened(input));
        edit(&mut editor);
        assert_eq!(editor.page_count() as usize, expected.len(), "{what}");
        assert_eq!(kid(&editor, 0), Object::Ref(editor.page_refs()[0]));
        for (mode, saved) in saves(what, input, &editor) {
            assert_eq!(widths(saved.document()), expected, "{what}, {mode:?}");
            assert_eq!(
                saved.object_at("/Root/Pages/Count"),
                Ok(Object::Int(expected.len() as i64)),
                "{what}, {mode:?}"
            );
        }
    }

    // One that leaves the pages as they were disturbs nothing: no page is
    // written for it.
    let mut editor = DocumentEditor::new(opened(&input));
    let pages = editor.entry_at("/Root/Pages").expect("the tree");
    editor
        .set_entry("/Root/Pages", pages)
        .expect("set as it was");
    assert_eq!(editor.changed_numbers().len(), 1, "the catalog alone");
    editor
        .set_entry("/Root/Lang", text("en-GB"))
        .expect("no part of the tree");
    assert_eq!(editor.changed_numbers().len(), 1);
}

/// Pages that share the resources a node over them holds itself go on sharing them where
/// a path has taken one of them out of the tree, and the node goes with the save.
#[test]
fn a_path_edit_of_the_page_tree_keeps_what_its_pages_share() {
    let page = "<< /Type /Page /Parent 3 0 R >>";
    let input = file(
        &[
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 3 >>",
            "<< /Type /Pages /Parent 2 0 R /Kids [4 0 R 5 0 R 6 0 R] /Count 3 \
             /MediaBox [0 0 100 50] /Resources << /ProcSet [/PDF] >> >>",
            page,
            page,
            page,
        ],
        "",
    );
    let mut editor = DocumentEditor::new(opened(&input));
    editor
        .remove_entry("/Root/Pages/Kids/0/Kids/1")
        .expect("taken");
    for (mode, saved) in saves("a page taken from under a node", &input, &editor) {
        let held = |page: usize| saved.entry_at(&format!("/Root/Pages/Kids/{page}/Resources"));
        let Ok(Object::Ref(shared)) = held(0) else {
            panic!("{mode:?}: an object of its own, not {:?}", held(0));
        };
        assert_eq!(held(1), Ok(Object::Ref(shared)), "{mode:?}");
        let names = saved.object_at(&format!("{shared}/ProcSet"));
        assert_eq!(
            names.map(|names| shown(&saved, &names)),
            Ok("[/PDF]".into())
        );
    }
}

/// A path's text reads back to the same path, whatever bytes its keys hold.
#[test]
fn a_path_is_its_text() {
    for (path, text) in [
        (ObjectPath::trailer(), "trailer"),
        (ObjectPath::trailer().key(b"Root"), "/Root"),
        (
            ObjectPath::object(ObjRef::new(12, 3)).key(b"Kids").index(0),
            "12 3 R/Kids/0",
        ),
        (ObjectPath::trailer().key(b"0").index(0), "/#30/0"),
        (ObjectPath::trailer().key(b"00").key(b"12a"), "/00/12a"),
        (ObjectPath::trailer().key(b""), "/"),
        (ObjectPath::trailer().key(b"").key(b""), "//"),
        (
            ObjectPath::trailer().key(b"a b/c#(\xE9)"),
            "/a#20b#2Fc#23#28#E9#29",
        ),
    ] {
        assert_eq!(path.to_string(), text);
        assert_eq!(text.parse(), Ok(path));
    }
    for byte in 0..=u8::MAX {
        for name in [vec![byte], vec![b'1', byte], vec![byte, b'1']] {
            let path = ObjectPath::object(ObjRef::new(1, 0)).key(&name).index(7);
            let text = path.to_string();
            assert!(text.is_ascii(), "{text}");
            assert_eq!(text.parse(), Ok(path), "{text}");
        }
    }
    assert_eq!(
        "trailer/Info".parse(),
        Ok(ObjectPath {
            holder: EntryHolder::Trailer,
            steps: vec![PathStep::Key(b"Info".to_vec())],
        })
    );
    // A position is one no target counts past, so a path is the same on each.
    assert_eq!(
        "/4294967295/4294967296".parse(),
        Ok(ObjectPath::trailer()
            .index(u32::MAX as usize)
            .key(b"4294967296"))
    );
}

// ---- copying a graph ---------------------------------------------------------

/// Two pages that draw with one font and one form, each linking to the other,
/// the second page's font reached through resources both share. The first has
/// two links, the second a note; every annotation names its page. The third
/// page, which the first links to, names nothing.
fn linked_pages() -> Vec<u8> {
    file(
        &[
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R] /Count 3 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 50] /Contents 6 0 R \
             /Resources << /Font << /F1 8 0 R >> /XObject << /Fm 9 0 R >> >> \
             /Annots [11 0 R 12 0 R] >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 50] /Contents 7 0 R \
             /Resources 10 0 R /Annots 14 0 R >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 50] /Resources << >> >>",
            "<< /Length 32 >>\nstream\nBT /F1 9 Tf 9 9 Td (One) Tj ET  \nendstream",
            "<< /Length 32 >>\nstream\nBT /F1 9 Tf 9 9 Td (Two) Tj ET  \nendstream",
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
            "<< /Type /XObject /Subtype /Form /BBox [0 0 9 9] /Length 7 \
             /Resources << /Font << /F1 8 0 R >> >> >>\nstream\n0 0 m n\nendstream",
            "<< /Font << /F1 8 0 R >> /XObject << /Fm 9 0 R >> >>",
            "<< /Type /Annot /Subtype /Link /Rect [0 0 9 9] /P 3 0 R /Dest [4 0 R /Fit] >>",
            "<< /Type /Annot /Subtype /Link /Rect [9 9 18 18] /P 3 0 R /Dest [5 0 R /Fit] >>",
            "<< /Type /Annot /Subtype /Link /Rect [0 0 9 9] /P 4 0 R \
             /A << /S /GoTo /D [3 0 R /Fit] >> >>",
            "[13 0 R]",
        ],
        "",
    )
}

/// How many objects of `editor`'s are a dictionary, a stream's among them,
/// whose `key` is the name `value`.
fn count_of(editor: &DocumentEditor, key: &str, value: &str) -> usize {
    let last = editor.upcoming().num;
    let name = |object: &Object| {
        let found = object.as_dict()?.get_name(editor.intern(key.as_bytes()))?;
        Some(*editor.document().name_bytes(found)? == *value.as_bytes())
    };
    (1..last)
        .filter_map(|num| editor.get(ObjRef::new(num, 0)))
        .filter(|object| name(object) == Some(true))
        .count()
}

/// **Two pages sharing a font, grafted through one map, copy it once**, and
/// the form and the links between them with it: each link lands on the page its
/// source meant, and each annotation names the page it is on.
#[test]
fn grafting_two_pages_copies_their_font_once() {
    let bytes = linked_pages();
    let source = opened(&bytes);
    let input = numbered(1);
    for order in [[0, 1], [1, 0]] {
        let mut editor = DocumentEditor::new(opened(&input));
        let fonts = count_of(&editor, "Type", "Font");
        let mut map = GraftMap::new(Arc::clone(&source));
        let made = order.map(|page| {
            let end = editor.page_count();
            let made = editor.graft_page(&mut map, page, end);
            (page, made.expect("the source has it"))
        });
        assert_eq!(editor.page_count(), 3);
        for (mode, saved) in saves("two pages of one document", &input, &editor) {
            let what = format!("{order:?}, {mode:?}");
            assert_eq!(count_of(&saved, "Type", "Font"), fonts + 1, "{what}");
            assert_eq!(count_of(&saved, "Subtype", "Form"), 1, "{what}");
            assert_eq!(
                count_of(&saved, "Type", "Page"),
                3,
                "{what}: no page beside"
            );
            assert_eq!(count_of(&saved, "Type", "Pages"), 1, "{what}: and no tree");
            for (at, (page, _)) in made.iter().enumerate() {
                let at = at + 1;
                let here = saved.entry_at(&format!("/Root/Pages/Kids/{at}"));
                let other = saved.entry_at(&format!("/Root/Pages/Kids/{}", 3 - at));
                let annot = format!("/Root/Pages/Kids/{at}/Annots/0");
                let to = match page {
                    0 => format!("{annot}/Dest/0"),
                    _ => format!("{annot}/A/D/0"),
                };
                assert_eq!(saved.entry_at(&to), other, "{what}: page {page}'s link");
                assert_eq!(saved.entry_at(&format!("{annot}/P")), here, "{what}");
                // What the page draws, compared with what it drew.
                for key in ["Contents", "Resources", "MediaBox"] {
                    let theirs = DocumentEditor::new(Arc::clone(&source))
                        .object_at(&format!("/Root/Pages/Kids/{page}/{key}"));
                    let ours = saved.entry_at(&format!("/Root/Pages/Kids/{at}/{key}"));
                    let theirs = match key {
                        "Contents" => Object::Ref(ObjRef::new(6 + page, 0)),
                        _ => theirs.expect("it is there"),
                    };
                    let found = saved.difference(&ours.expect("copied"), &source, &theirs);
                    assert_eq!(found, None, "{what}: page {page}'s {key}");
                }
            }
            // The page no one imported is null where it was named.
            let first = order
                .iter()
                .position(|page| *page == 0)
                .expect("it is there")
                + 1;
            let gone = format!("/Root/Pages/Kids/{first}/Annots/1/Dest/0");
            assert_eq!(saved.object_at(&gone), Ok(Object::Null), "{what}");
        }
    }
}

/// A page brings no other with it: imported on its own, a link to another page
/// of its document has none to lead to, and nothing of that page is written.
#[test]
fn a_page_imported_alone_brings_no_other_page() {
    let bytes = linked_pages();
    let source = opened(&bytes);
    let input = numbered(1);
    let mut editor = DocumentEditor::new(opened(&input));
    let made = editor.import_page(&source, 0, 1).expect("the page");
    for (mode, saved) in saves("one page of three", &input, &editor) {
        assert_eq!(count_of(&saved, "Type", "Page"), 2, "{mode:?}");
        assert_eq!(count_of(&saved, "Type", "Pages"), 1, "{mode:?}");
        let page = "/Root/Pages/Kids/1";
        let named = |path: &str| saved.entry_at(&format!("{page}/Annots/{path}"));
        assert_eq!(named("0/P"), saved.entry_at(page), "{mode:?}");
        assert_eq!(named("1/P"), saved.entry_at(page), "{mode:?}");
        for link in ["0/Dest/0", "1/Dest/0"] {
            let to = saved.object_at(&format!("{page}/Annots/{link}"));
            assert_eq!(to, Ok(Object::Null), "{mode:?}");
        }
    }
    assert_eq!(editor.page_ref(1), Some(made));
}

/// Pages imported together know each other: a link from one to another leads
/// there, whichever comes first, and a page asked for twice is two, each with
/// annotations of its own.
#[test]
fn pages_imported_together_link_to_each_other() {
    let bytes = linked_pages();
    let source = opened(&bytes);
    let input = numbered(1);
    let mut editor = DocumentEditor::new(opened(&input));
    let made = editor.import_pages(&source, &[1, 0, 0], 1);
    assert_eq!(Some(editor.page_refs().split_off(1)), made);
    for (mode, saved) in saves("three pages of one document", &input, &editor) {
        assert_eq!(count_of(&saved, "Type", "Page"), 4, "{mode:?}");
        let page = |at: usize| saved.entry_at(&format!("/Root/Pages/Kids/{at}"));
        let named =
            |at: usize, path: &str| saved.entry_at(&format!("/Root/Pages/Kids/{at}/Annots/{path}"));
        assert_eq!(named(1, "0/A/D/0"), page(2), "{mode:?}");
        for at in [2, 3] {
            assert_eq!(named(at, "0/P"), page(at), "{mode:?}");
            assert_eq!(named(at, "0/Dest/0"), page(1), "{mode:?}");
        }
    }
}

/// A page duplicated in its own document still links to the document's other
/// pages, which are there, and its annotations name the duplicate.
#[test]
fn a_page_duplicated_links_to_the_pages_that_are_there() {
    let bytes = linked_pages();
    let doc = opened(&bytes);
    let mut editor = DocumentEditor::new(Arc::clone(&doc));
    editor.import_page(&doc, 0, 3).expect("the page");
    let named = |path: &str| editor.entry_at(&format!("/Root/Pages/Kids/3/Annots/{path}"));
    let kid = |at: usize| editor.entry_at(&format!("/Root/Pages/Kids/{at}"));
    assert_eq!(named("0/P"), kid(3));
    assert_eq!(named("0/Dest/0"), kid(1));
    assert_eq!(named("1/Dest/0"), kid(2));
    for (mode, saved) in saves_with_copies("a page twice", &bytes, &editor) {
        assert_eq!(count_of(&saved, "Type", "Page"), 4, "{mode:?}");
    }
}

/// A page of a tagged document: its parent tree files the page's content under
/// 0, its link under 1 and its form's content under 2, the page's number
/// behind a reference. It is of a document part as well.
fn tagged_page() -> Vec<u8> {
    file(
        &[
            "<< /Type /Catalog /Pages 2 0 R /MarkInfo << /Marked true >> /StructTreeRoot 5 0 R \
             /DPartRoot 11 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 50] /Contents 6 0 R /Annots [7 0 R] \
             /Resources << /XObject << /Fm 8 0 R >> >> /StructParents 9 0 R /DPart 12 0 R >>",
            "<< /Type /StructElem /S /Document /P 5 0 R \
             /K [<< /Type /MCR /Pg 3 0 R /MCID 0 >> << /Type /OBJR /Pg 3 0 R /Obj 7 0 R >>] >>",
            "<< /Type /StructTreeRoot /K [4 0 R] /ParentTree 10 0 R /ParentTreeNextKey 3 >>",
            "<< /Length 32 >>\nstream\n/P << /MCID 0 >> BDC /Fm Do EMC   \nendstream",
            "<< /Type /Annot /Subtype /Link /Rect [0 0 9 9] /StructParent 1 \
             /A << /S /URI /URI (https://example.com/) >> >>",
            "<< /Type /XObject /Subtype /Form /BBox [0 0 9 9] /StructParents 2 /Length 7 \
             /Resources << >> >>\nstream\n0 0 m n\nendstream",
            "0",
            "<< /Nums [0 [4 0 R] 1 4 0 R 2 [4 0 R]] >>",
            "<< /Type /DPartRoot /DPartRootNode 12 0 R >>",
            "<< /Type /DPart /Parent 11 0 R /Start 3 0 R /End 3 0 R >>",
        ],
        "",
    )
}

/// **What is copied from another document claims no place in this one's
/// structure tree**: the number a page, an annotation or a form files itself
/// under is an entry of its own document's parent tree, and here would be
/// another element's. Nor does it claim one among this one's parts, bringing
/// its own document's along. A page duplicated in its document keeps them,
/// whose entries are there.
#[test]
fn a_copy_from_another_document_claims_no_place_in_the_structure() {
    let bytes = tagged_page();
    let source = opened(&bytes);
    let claims = |editor: &DocumentEditor| {
        let last = editor.upcoming().num;
        let keys = [&b"StructParent"[..], b"StructParents", b"DPart"];
        let keys = keys.map(|key| editor.intern(key));
        let objects = (1..last).filter_map(|num| editor.get(ObjRef::new(num, 0)));
        let claims = |object: Object| {
            let dict = object.as_dict()?;
            Some(keys.iter().filter(|key| dict.contains_key(**key)).count())
        };
        objects.filter_map(claims).sum::<usize>()
    };
    // How many objects each way adds: the page, its content, its link and its
    // form; or the form the page is made into and the one it draws.
    for (way, objects) in [("a page", 4), ("as a form", 2), ("through a map", 4)] {
        // Another document, tagged alike.
        let mut editor = DocumentEditor::new(opened(&bytes));
        let before = editor.upcoming().num;
        assert_eq!(claims(&editor), 4, "{way}: the document's own");
        let made = match way {
            "a page" => editor.import_page(&source, 0, 1),
            "as a form" => editor.import_page_as_form(&source, 0, None),
            _ => {
                let mut map = GraftMap::new(Arc::clone(&source));
                let page = editor.graft_page(&mut map, 0, 1);
                editor.graft(&mut map, &Object::Ref(ObjRef::new(7, 0)));
                page
            }
        };
        assert!(made.is_some(), "{way}");
        assert_eq!(claims(&editor), 4, "{way}: and no more");
        let made = editor.upcoming().num - before;
        assert_eq!(made, objects, "{way}: nor what only a claim names");
        for (mode, saved) in saves(way, &bytes, &editor) {
            assert_eq!(claims(&saved), 4, "{way}, {mode:?}");
        }
    }

    let mut editor = DocumentEditor::new(Arc::clone(&source));
    editor.import_page(&source, 0, 1).expect("the page");
    assert_eq!(claims(&editor), 8, "a duplicate's entries are there");
}

/// **Each object of a document copied whole is copied as its merge has it**,
/// which is asked of each once, the page and a value handed over among them,
/// and before anything it names is copied: what an answer leaves out brings
/// nothing along, a stream keeps its data, and what is not answered for is
/// copied as it is, its place in the structure with it.
#[test]
fn a_document_copied_whole_is_what_its_rewriting_says() {
    let source = opened(&tagged_page());
    let asked = Arc::new(Mutex::new(Vec::new()));
    let rewrite = {
        let asked = Arc::clone(&asked);
        move |source: &CosDocument, r: Option<ObjRef>, object: &Object| {
            let mut asked = asked.lock().expect("no test panics here");
            asked.push(r.map(|r| r.num));
            let dict = object.as_dict()?;
            let annots = source.intern(b"Annots");
            let bbox = source.intern(b"BBox");
            let mut out = Dict::new();
            for (key, value) in dict.iter().filter(|(key, _)| *key != annots) {
                let widened = Object::Array([0, 0, 18, 18].map(Object::Int).to_vec());
                out.insert(*key, if *key == bbox { widened } else { value.clone() });
            }
            (dict.contains_key(annots) || dict.contains_key(bbox)).then_some(Object::Dict(out))
        }
    };
    let input = numbered(1);
    let mut editor = DocumentEditor::new(opened(&input));
    let mut map = GraftMap::of_whole(Arc::clone(&source), Arc::new(rewrite));
    editor.graft_page(&mut map, 0, 1).expect("the page");
    let form = editor.graft(&mut map, &Object::Ref(ObjRef::new(8, 0)));
    editor.graft(&mut map, &Object::Array(vec![Object::Int(1)]));

    let mut asked = std::mem::take(&mut *asked.lock().expect("no test panics here"));
    asked.sort();
    // The form's reference and the array, then the page, its content, its form
    // and the number it files itself under: not the link it no longer names.
    assert_eq!(asked, [None, None, Some(3), Some(6), Some(8), Some(9)]);
    for (mode, saved) in saves("a page as its merge has it", &input, &editor) {
        let page = |path: &str| saved.object_at(&format!("/Root/Pages/Kids/1/{path}"));
        assert!(page("Annots").is_err(), "{mode:?}");
        assert_eq!(page("StructParents"), Ok(Object::Int(0)), "{mode:?}");
        assert!(page("DPart").is_err(), "{mode:?}: its tree stays behind");
        let drawn = saved.entry_at("/Root/Pages/Kids/1/Resources/XObject/Fm");
        let drawn = drawn.ok().and_then(|form| form.as_objref());
        let data = drawn.and_then(|form| saved.stream_bytes(form));
        assert_eq!(data.as_deref(), Some(&b"0 0 m n"[..]), "{mode:?}");
        assert_eq!(page("Resources/XObject/Fm/BBox/2"), Ok(Object::Int(18)));
        assert_eq!(
            page("Resources/XObject/Fm/StructParents"),
            Ok(Object::Int(2))
        );
    }
    let drawn = editor.entry_at("/Root/Pages/Kids/1/Resources/XObject/Fm");
    assert_eq!(drawn, Ok(form), "and one form");
}

/// A document copied whole into itself says of its pages' copies what it says
/// of its pages, where a page duplicated on its own leads to the pages that are
/// there ([`a_page_duplicated_links_to_the_pages_that_are_there`]).
#[test]
fn a_document_copied_whole_into_itself_leads_among_its_copies() {
    let bytes = linked_pages();
    let doc = opened(&bytes);
    let mut editor = DocumentEditor::new(Arc::clone(&doc));
    let mut map = GraftMap::of_whole(Arc::clone(&doc), Arc::new(|_, _, _| None));
    for page in 0..3 {
        editor.graft_page(&mut map, page, 3 + page).expect("it");
    }
    for (mode, saved) in saves_with_copies("a document twice", &bytes, &editor) {
        let kid = |at: usize| saved.entry_at(&format!("/Root/Pages/Kids/{at}"));
        for (page, link, to) in [(0, "0/Dest/0", 1), (0, "1/Dest/0", 2), (1, "0/A/D/0", 0)] {
            for (which, first) in [("the pages", 0), ("their copies", 3)] {
                let at = first + page;
                let named = saved.entry_at(&format!("/Root/Pages/Kids/{at}/Annots/{link}"));
                assert_eq!(
                    named,
                    kid(first + to),
                    "{which}, {mode:?}: {link} on {page}"
                );
            }
        }
    }
}

/// [`saves`], for an editor that copied objects of the document it edits.
fn saves_with_copies(
    label: &str,
    input: &[u8],
    editor: &DocumentEditor,
) -> Vec<(WriteMode, DocumentEditor)> {
    [WriteMode::Incremental, WriteMode::Rewrite]
        .into_iter()
        .map(|mode| {
            let bytes = editor.save(&WriteOptions {
                mode,
                ..WriteOptions::default()
            });
            let input = written_support::Handed::from(input).with_copies(editor.copies());
            written_support::rewritten(&format!("{label}, {mode:?}"), input, &bytes);
            (mode, DocumentEditor::new(opened(&bytes)))
        })
        .collect()
}

/// A page grafted twice through one map is two pages: they draw with one
/// content and one font, and each has annotations of its own that name it.
#[test]
fn a_page_grafted_twice_shares_all_but_its_annotations() {
    let bytes = linked_pages();
    let source = opened(&bytes);
    let input = numbered(1);
    let mut editor = DocumentEditor::new(opened(&input));
    let fonts = count_of(&editor, "Type", "Font");
    let mut map = GraftMap::new(source);
    for at in [1, 2] {
        editor.graft_page(&mut map, 0, at).expect("the page");
    }
    let link = editor.graft_page(&mut map, 1, 3).expect("the page");
    for (mode, saved) in saves("one page twice", &input, &editor) {
        assert_eq!(count_of(&saved, "Type", "Font"), fonts + 1, "{mode:?}");
        let entry = |path: &str| saved.entry_at(&format!("/Root/Pages/Kids/{path}"));
        assert_eq!(entry("1/Contents"), entry("2/Contents"), "{mode:?}");
        assert_ne!(entry("1"), entry("2"), "{mode:?}");
        for annot in [0, 1] {
            let of = |page: usize| entry(&format!("{page}/Annots/{annot}"));
            assert_ne!(of(1), of(2), "{mode:?}");
            for page in [1, 2] {
                let named = entry(&format!("{page}/Annots/{annot}/P"));
                assert_eq!(named, entry(&page.to_string()), "{mode:?}");
            }
        }
        // Both copies' links lead to the one import of the page they mean,
        // and that page's link to the first of the two.
        assert_eq!(entry("1/Annots/0/Dest/0"), entry("3"), "{mode:?}");
        assert_eq!(entry("2/Annots/0/Dest/0"), entry("3"), "{mode:?}");
        assert_eq!(entry("3/Annots/0/A/D/0"), entry("1"), "{mode:?}");
    }
    assert_eq!(editor.page_ref(3), Some(link));
}

/// A map says nothing of a copy a rollback took back, though another object
/// has its number by then, nor of one deleted, nor of one made in another
/// editor; and what an earlier graft made stays shared.
#[test]
fn a_map_is_held_to_what_the_editor_still_has() {
    let bytes = linked_pages();
    let source = opened(&bytes);
    let input = numbered(1);
    let font = Object::Ref(ObjRef::new(8, 0));
    let mut editor = DocumentEditor::new(opened(&input));
    let mut map = GraftMap::new(Arc::clone(&source));
    let undone: Result<(), ()> = editor.transaction(|editor| {
        editor.graft(&mut map, &font);
        editor.graft_page(&mut map, 0, 1);
        Err(())
    });
    assert!(undone.is_err());
    // The number the font had goes to the form's stream, and then to more.
    let form = editor.graft(&mut map, &Object::Ref(ObjRef::new(9, 0)));
    let page = editor.graft_page(&mut map, 1, 1).expect("the page");
    let copied = editor.graft(&mut map, &font);
    for (label, theirs, ours) in [("the form", 9, &form), ("the font", 8, &copied)] {
        let theirs = Object::Ref(ObjRef::new(theirs, 0));
        assert_eq!(editor.difference(ours, &source, &theirs), None, "{label}");
    }
    assert_eq!(editor.entry_at("/Root/Pages/Kids/1"), Ok(Object::Ref(page)));
    let drawn = editor.entry_at("/Root/Pages/Kids/1/Resources/XObject/Fm");
    assert_eq!(
        drawn,
        Ok(form.clone()),
        "one form, before the page and for it"
    );

    let Object::Ref(gone) = form else {
        panic!("a reference");
    };
    editor.delete(gone);
    let again = editor.graft(&mut map, &Object::Ref(ObjRef::new(9, 0)));
    assert_ne!(
        again,
        Object::Ref(gone),
        "another in place of the one deleted"
    );
    let theirs = Object::Ref(ObjRef::new(9, 0));
    assert_eq!(editor.difference(&again, &source, &theirs), None);
    editor
        .set_entry("/Root/Pages/Kids/1/Resources/XObject/Fm", again)
        .expect("the page draws the new one");

    let mut other = DocumentEditor::new(opened(&input));
    let there = other.graft(&mut map, &font);
    assert_eq!(other.difference(&there, &source, &font), None);
    for (label, editor) in [("the first", &editor), ("another", &other)] {
        saves(label, &input, editor);
    }
}

/// An object a caller says is another is named and not copied, and nothing
/// only it reaches is.
#[test]
fn an_object_set_in_a_map_is_named_and_not_copied() {
    let source = opened(&linked_pages());
    let input = numbered(1);
    let mut editor = DocumentEditor::new(opened(&input));
    let own = editor.allocate();
    let mut dict = Dict::new();
    dict.insert(editor.intern(b"Type"), Object::Name(editor.intern(b"Font")));
    dict.insert(
        editor.intern(b"Subtype"),
        Object::Name(editor.intern(b"Type1")),
    );
    dict.insert(
        editor.intern(b"BaseFont"),
        Object::Name(editor.intern(b"Courier")),
    );
    editor.put(own, Object::Dict(dict));
    let fonts = count_of(&editor, "Type", "Font");
    let mut map = GraftMap::new(source);
    map.set(ObjRef::new(8, 0), own);
    editor.graft_page(&mut map, 0, 1).expect("the page");
    for font in ["Font/F1", "XObject/Fm/Resources/Font/F1"] {
        let named = editor.entry_at(&format!("/Root/Pages/Kids/1/Resources/{font}"));
        assert_eq!(named, Ok(Object::Ref(own)), "{font}");
    }
    assert_eq!(count_of(&editor, "Type", "Font"), fonts);
    saves("a font of its own", &input, &editor);
}

/// A chain longer than any nesting a reader follows is copied to its end, and
/// a graph that comes round to itself is copied once round.
#[test]
fn a_long_chain_and_a_ring_are_copied_whole() {
    const LINKS: usize = 5000;
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R /Chain 4 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] /Resources << >> >>".to_string(),
    ];
    for link in 0..LINKS {
        let next = match link + 1 {
            LINKS => 4,
            next => 4 + next,
        };
        objects.push(format!("<< /Link {link} /Next {next} 0 R >>"));
    }
    let objects: Vec<&str> = objects.iter().map(String::as_str).collect();
    let bytes = file(&objects, "");
    let source = opened(&bytes);
    let input = numbered(1);
    let mut editor = DocumentEditor::new(opened(&input));
    let before = editor.upcoming().num;
    let mut map = GraftMap::new(Arc::clone(&source));
    let chain = Object::Ref(ObjRef::new(4, 0));
    let Object::Ref(first) = editor.graft(&mut map, &chain) else {
        panic!("a reference");
    };
    assert_eq!(editor.upcoming().num as usize, before as usize + LINKS);
    let mut at = first;
    for link in 0..LINKS {
        let link = Ok(Object::Int(link as i64));
        assert_eq!(editor.object_at(&format!("{at}/Link")), link);
        let Ok(Object::Ref(next)) = editor.entry_at(&format!("{at}/Next")) else {
            panic!("a reference");
        };
        at = next;
    }
    assert_eq!(at, first, "round to where it began");
    assert_eq!(
        editor.difference(&Object::Ref(first), &source, &chain),
        None
    );

    // The same graph copied within the editor is one more, apart from it.
    let copied = editor.copy_object(&Object::Ref(first));
    assert_eq!(editor.upcoming().num as usize, before as usize + 2 * LINKS);
    assert_ne!(copied, Object::Ref(first));
    assert_eq!(editor.difference(&copied, &source, &chain), None);
    editor
        .set_entry("/Root/Chain", copied)
        .expect("the catalog takes it");
    saves("a ring", &input, &editor);
}

/// A copy within an editor is of what the editor has, a stream it wrote and
/// all, and stands apart from what it copies; a page it names is the same one.
#[test]
fn a_copy_in_the_editor_changes_apart_from_its_original() {
    let bytes = linked_pages();
    let mut editor = DocumentEditor::new(opened(&bytes));
    editor
        .set_entry(
            "9 0 R/Resources/Font/F1/BaseFont",
            Object::Name(editor.intern(b"Courier")),
        )
        .expect("the form's font");
    let form = ObjRef::new(9, 0);
    let mut dict = Dict::new();
    dict.insert(editor.intern(b"Form"), Object::Ref(form));
    dict.insert(editor.intern(b"Page"), Object::Ref(ObjRef::new(3, 0)));
    let copied = editor.copy_object(&Object::Dict(dict));
    let page = copied
        .as_dict()
        .and_then(|dict| dict.get_ref(editor.intern(b"Page")));
    assert_eq!(page, Some(ObjRef::new(3, 0)), "the page is the page");
    let Some(copy) = copied
        .as_dict()
        .and_then(|dict| dict.get_ref(editor.intern(b"Form")))
    else {
        panic!("a reference");
    };
    assert_ne!(copy, form);
    assert_eq!(editor.stream_bytes(copy).as_deref(), Some(&b"0 0 m n"[..]));
    let base = |editor: &DocumentEditor, form: ObjRef| {
        let read = editor.object_at(&format!("{form}/Resources/Font/F1/BaseFont"));
        read.map(|name| shown(editor, &name))
    };
    assert_eq!(base(&editor, copy), Ok("/Courier".to_string()), "as edited");
    let times = Object::Name(editor.intern(b"Times-Roman"));
    editor
        .set_entry(&format!("{copy}/Resources/Font/F1/BaseFont"), times)
        .expect("the copy's font");
    assert_eq!(base(&editor, copy), Ok("/Times-Roman".to_string()));
    assert_eq!(base(&editor, form), Ok("/Courier".to_string()));
    editor
        .set_entry("/Root/PieceInfo", Object::Ref(copy))
        .expect("the catalog takes it");
    for (mode, saved) in saves_with_copies("a copied form", &bytes, &editor) {
        assert_eq!(base(&saved, form), Ok("/Courier".to_string()), "{mode:?}");
    }
}

// ---- comparing two graphs ------------------------------------------------------

/// `objects` from the fourth on, in a document of one page.
fn graph(objects: &[&str]) -> Arc<CosDocument> {
    let mut all = vec![
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] /Resources << >> >>",
    ];
    all.extend(objects);
    opened(&file(&all, ""))
}

/// The first of the objects [`graph`] was given.
const START: Object = Object::Ref(ObjRef::new(4, 0));

/// **Graphs that say the same are alike however each file writes them**,
/// cyclic ones among them.
#[test]
fn a_graph_is_alike_however_it_is_written() {
    let flate = tinker_pdf_filters::zlib_compress(b"0 0 m 9 9 l S");
    let hex: String = flate.iter().map(|byte| format!("{byte:02X}")).collect();
    let encoded = format!(
        "<< /Filter [/ASCIIHexDecode /FlateDecode] /Length 5 0 R >>\nstream\n{hex}>\nendstream"
    );
    let length = (hex.len() + 1).to_string();
    let plain = "<< /Length 13 >>\nstream\n0 0 m 9 9 l S\nendstream";
    let cases: [(&str, &[&str], &[&str]); 9] = [
        (
            "a dictionary in another order, a null in it",
            &["<< /A 1 /B [true null] /C null >>"],
            &["<< /B [true null] /D null /A 1 >>"],
        ),
        (
            "numbers, strings and names spelled otherwise",
            &["[1 -2.50 (ab) /A#42 0.0]"],
            &["[1.0 -2.5 <6162> /AB -0.0]"],
        ),
        (
            "values in place and behind references",
            &["<< /A [1 2] /B << /C (x) >> >>"],
            &[
                "<< /A 5 0 R /B << /C 6 0 R >> >>",
                "[7 0 R 2]",
                "8 0 R",
                "1",
                "(x)",
            ],
        ),
        (
            "a reference to nothing",
            &["<< /A 1 /B 9 0 R /C [8 0 R] >>"],
            &["<< /A 1 /C [null] >>"],
        ),
        (
            "a ring and one twice as long",
            &["<< /Next 4 0 R >>"],
            &["<< /Next 5 0 R >>", "<< /Next 4 0 R >>"],
        ),
        (
            "rings of two and three",
            &["<< /Next 5 0 R >>", "<< /Next 4 0 R >>"],
            &[
                "<< /Next 5 0 R >>",
                "<< /Next 6 0 R >>",
                "<< /Next 4 0 R >>",
            ],
        ),
        (
            "rings whose links stand in place and behind references by turns",
            &["[[4 0 R]]"],
            &["[5 0 R]", "[[[4 0 R]]]"],
        ),
        (
            "a ring in place on one side at every link of the other",
            &["[[4 0 R]]"],
            &["[4 0 R]"],
        ),
        (
            "a stream under other filters",
            &[&encoded, &length],
            &[plain],
        ),
    ];
    for (what, ours, theirs) in cases {
        let (one, other) = (graph(ours), graph(theirs));
        assert_eq!(one.difference(&START, &other, &START), None, "{what}");
        assert_eq!(
            other.difference(&START, &one, &START),
            None,
            "{what}, turned"
        );
        assert_eq!(one.difference(&START, &one, &START), None, "{what}, itself");
        let editor = DocumentEditor::new(Arc::clone(&one));
        assert_eq!(editor.difference(&START, &other, &START), None, "{what}");
        assert!(one.warnings().is_empty(), "{what}: {:?}", one.warnings());
    }
}

/// **Unequal graphs are told apart**, and the nearest place they part is
/// named, by the steps both take to it and the object it is in on each side.
#[test]
fn the_nearest_difference_between_two_graphs_is_named() {
    use DifferenceKind::{Data, OnlyLeft, OnlyRight, Value};
    let plain = "<< /Length 13 >>\nstream\n0 0 m 9 9 l S\nendstream";
    let turned = "<< /Length 13 >>\nstream\n9 9 m 0 0 l S\nendstream";
    let longer = "<< /Length 13 /Type /XObject >>\nstream\n0 0 m 9 9 l S\nendstream";
    type Case<'a> = (
        &'a [&'a str],
        &'a [&'a str],
        &'a str,
        (u32, u32),
        DifferenceKind,
    );
    let cases: [Case<'_>; 14] = [
        (&["1"], &["2"], "", (4, 4), Value),
        (&["1"], &["(1)"], "", (4, 4), Value),
        (
            &["9007199254740993"],
            &["9007199254740992.0"],
            "",
            (4, 4),
            Value,
        ),
        (
            &["<< /A 1 >>"],
            &["<< /A 1 /B 2 >>"],
            "/B",
            (4, 4),
            OnlyRight,
        ),
        (
            &["<< /A 1 /B [2] >>"],
            &["<< /A 1 >>"],
            "/B",
            (4, 4),
            OnlyLeft,
        ),
        (&["[1 2 3]"], &["[1 2]"], "/2", (4, 4), OnlyLeft),
        (&["[1 [2 3]]"], &["[1 [2 4]]"], "/1/1", (4, 4), Value),
        (&["[1 null]"], &["[1 5 0 R]", "0"], "/1", (4, 4), Value),
        (
            &["<< /A 5 0 R >>", "[1]"],
            &["<< /A [2] >>"],
            "/A/0",
            (5, 4),
            Value,
        ),
        // The nearer of two, though the one behind the reference is met first.
        (
            &["[5 0 R 6 0 R]", "[7 0 R]", "/A", "1"],
            &["[5 0 R 6 0 R]", "[7 0 R]", "/B", "2"],
            "/1",
            (6, 6),
            Value,
        ),
        // Alike once round, and not the next time.
        (
            &["<< /Next 4 0 R >>"],
            &["<< /Next 5 0 R >>", "<< /Next 4 0 R /Last true >>"],
            "/Next/Last",
            (4, 5),
            OnlyRight,
        ),
        (&[plain], &[turned], "", (4, 4), Data),
        (&[plain], &[longer], "/Type", (4, 4), OnlyRight),
        (&[plain], &["<< >>"], "", (4, 4), Value),
    ];
    for (ours, theirs, path, (left, right), kind) in cases {
        let (one, other) = (graph(ours), graph(theirs));
        let path: ObjectPath = path.parse().expect("a path");
        let expected = |left, right, kind| {
            Some(Difference {
                path: path.steps.clone(),
                left: Some(ObjRef::new(left, 0)),
                right: Some(ObjRef::new(right, 0)),
                kind,
            })
        };
        let what = format!("{ours:?} and {theirs:?}");
        let found = one.difference(&START, &other, &START);
        assert_eq!(found, expected(left, right, kind), "{what}");
        let found = other.difference(&START, &one, &START);
        let kind = match kind {
            OnlyLeft => OnlyRight,
            OnlyRight => OnlyLeft,
            kind => kind,
        };
        assert_eq!(found, expected(right, left, kind), "{what}, turned");
    }
}

/// Two rings of lengths with no common measure come back to where they began
/// together only after as many links as their product; comparing them costs
/// their sum.
#[test]
fn comparing_two_rings_costs_their_links_and_not_their_product() {
    let ring = |links: usize, last: &str| {
        let objects: Vec<String> = (0..links)
            .map(|link| match link + 1 == links {
                true => format!("<< /Next 4 0 R {last} >>"),
                false => format!("<< /Next {} 0 R >>", 5 + link),
            })
            .collect();
        graph(&objects.iter().map(String::as_str).collect::<Vec<_>>())
    };
    let (one, other) = (ring(9973, ""), ring(9967, ""));
    assert_eq!(one.difference(&START, &other, &START), None);
    let marked = ring(9967, "/Last true");
    let found = one.difference(&START, &marked, &START).expect("one mark");
    assert_eq!(found.path.len(), 9967, "at the link that has it");
    assert_eq!(found.kind, DifferenceKind::OnlyRight);
}

/// What two documents have under one name is asked about by the merge of them:
/// two things are alike as values are, unless they lead to something that is
/// apart — a page, which is its own document's however alike two are — or what
/// the question may cost has run out, which is never an answer that they are.
#[test]
fn what_is_apart_or_not_compared_to_the_end_is_not_alike() {
    let titled = |title: &str| graph(&[&format!("[({title}) 5 0 R]"), "<< /D [3 0 R /Fit] >>"]);
    let (one, other) = (titled("a"), titled("a"));
    let editor = DocumentEditor::new(Arc::clone(&one));
    let alike = |theirs: &CosDocument, apart: &dyn Fn(bool, ObjRef) -> bool, fuel: u64| {
        let mut left = fuel;
        let answer = editor.is_alike(&START, theirs, &START, apart, &mut left);
        (answer, fuel - left)
    };
    let (answer, cost) = alike(&other, &|_, _| false, u64::MAX);
    assert!(answer && cost > 0);
    assert!(!alike(&titled("b"), &|_, _| false, u64::MAX).0);
    // The page of either, and of neither.
    assert!(!alike(&other, &|ours, r| ours && r.num == 3, u64::MAX).0);
    assert!(!alike(&other, &|ours, r| !ours && r.num == 3, u64::MAX).0);
    assert!(alike(&other, &|_, r| r.num == 9, u64::MAX).0);
    // It ends where the fuel does.
    assert_eq!(alike(&other, &|_, _| false, cost + 1), (true, cost));
    for fuel in [0, 1, cost / 2, cost] {
        assert_eq!(alike(&other, &|_, _| false, fuel), (false, fuel), "{fuel}");
    }
}

/// A document is held against a revision of itself, one value after another: what is
/// asked of two places is as it is answered, an object is gone through once however many
/// lead to it, and data that is still where it was is not read.
#[test]
fn a_document_is_held_to_a_revision_of_itself() {
    let data = "0 0 m 9 9 l S ".repeat(1 << 12);
    let length = data.len();
    let look = format!("<< /Length {length} >>\nstream\n{data}\nendstream");
    let document = graph(&["<< /N 5 0 R /Next 6 0 R >>", &look, "[4 0 R 3 0 R (a)]"]);
    let base = document.at_revision(1).expect("as it was written");
    let mut editor = DocumentEditor::new(Arc::clone(&document));
    let ask = |_: Option<ObjRef>, _: Option<ObjRef>| None;
    let once = |editor: &DocumentEditor, fuel| {
        let mut held = editor.held_to(&base, fuel);
        held.are_alike(&START, &START, ask)
    };
    let cost = (0..length as u64).find(|fuel| once(&editor, *fuel).is_some());
    let cost = cost.expect("less than reading the data takes");
    assert_eq!(once(&editor, cost), Some(true));
    let mut held = editor.held_to(&base, cost);
    for _ in 0..3 {
        assert_eq!(held.are_alike(&START, &START, ask), Some(true));
    }
    let given = Object::Array(vec![START]);
    assert_eq!(held.are_alike(&given, &given, ask), None, "it takes more");

    // The page of either, where that is answered for.
    let mut asked = Vec::new();
    let mut held = editor.held_to(&base, u64::MAX);
    let answer = held.are_alike(&START, &START, |one, other| {
        asked.push(one.zip(other).map(|(one, other)| (one.num, other.num)));
        one.is_some_and(|one| one.num == 3).then_some(false)
    });
    assert_eq!(answer, Some(false));
    assert_eq!(
        asked,
        [
            Some((4, 4)),
            Some((5, 5)),
            Some((6, 6)),
            Some((4, 4)),
            Some((3, 3))
        ]
    );
    let is_page = |one: Option<ObjRef>, _: Option<ObjRef>| (one?.num == 3).then_some(true);
    assert_eq!(held.are_alike(&START, &START, is_page), Some(true));

    // And once it is edited, which leaves the revision as it was.
    let other = Object::Array(vec![START, Object::Int(3)]);
    editor.put(ObjRef::new(6, 0), other);
    assert_eq!(once(&editor, u64::MAX), Some(false));
    editor.put(ObjRef::new(6, 0), Object::Null);
    assert_eq!(once(&editor, u64::MAX), Some(false));
    assert_eq!(base.difference(&START, &document, &START), None);

    // Data that is another now is read once too, and what leads there is another as well.
    let look = Object::Ref(ObjRef::new(5, 0));
    let with = |data: Vec<u8>| {
        let mut editor = DocumentEditor::new(Arc::clone(&document));
        let dict = Dict::new();
        editor.put_stream(ObjRef::new(5, 0), StreamData { dict, data });
        editor
    };
    assert_eq!(once(&with(data.into_bytes()), u64::MAX), Some(true));
    let other = with(vec![b' '; length]);
    let is_known = |asked: usize, fuel| {
        let mut held = other.held_to(&base, fuel);
        let mut answers = (0..asked).map(|_| held.are_alike(&START, &START, ask));
        answers.all(|answer| answer == Some(false))
            && held.are_alike(&look, &look, ask) == Some(false)
    };
    let once_read = 3 * length as u64;
    assert!(is_known(20, once_read), "twice the data, and little more");
    assert!(
        !is_known(2, length as u64),
        "nothing is left for the second"
    );
}

/// Where two values part is not where the objects do that these are in, if a value within the
/// one was held against the whole of the other.
#[test]
fn what_parts_within_an_object_is_not_the_object() {
    let document = graph(&[
        "<< /X << /V 1 >> /V 2 >>",
        "<< /V 2 /X << /V 1 >> >>",
        "<< /X 5 0 R /V 2 >>",
    ]);
    let base = document.at_revision(1).expect("as it was written");
    let editor = DocumentEditor::new(Arc::clone(&document));
    let mut held = editor.held_to(&base, u64::MAX);
    let ask = |_: Option<ObjRef>, _: Option<ObjRef>| None;
    let [one, same, other] = [4, 5, 6].map(|num| Object::Ref(ObjRef::new(num, 0)));
    let ours = Object::Array(vec![one.clone(), one.clone()]);
    let theirs = Object::Array(vec![same.clone(), other.clone()]);
    assert_eq!(held.are_alike(&ours, &theirs, ask), Some(false));
    assert_eq!(held.are_alike(&one, &same, ask), Some(true));
    assert_eq!(held.are_alike(&one, &other, ask), Some(false));
}

/// A value of more keys than a dictionary is looked through for is compared by
/// a table of them, to the same end.
#[test]
fn a_dictionary_of_many_keys_is_compared_whole() {
    let keyed = |keys: std::ops::Range<usize>| {
        let entries: Vec<String> = keys.map(|key| format!("/K{key} {key}")).collect();
        graph(&[&format!("<< {} >>", entries.join(" "))])
    };
    let one = keyed(0..400);
    assert_eq!(one.difference(&START, &keyed(0..400), &START), None);
    let found = one.difference(&START, &keyed(0..399), &START);
    let found = found.expect("one key fewer");
    assert_eq!(found.path, [PathStep::Key(b"K399".to_vec())]);
    assert_eq!(found.kind, DifferenceKind::OnlyLeft);
}
