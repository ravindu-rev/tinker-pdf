//! Objects by path: read, set and removed, and what is refused.

mod written_support;

use std::sync::Arc;

use tinker_pdf_cos::{
    pages, CosDocument, Dict, DocumentBuilder, DocumentEditor, EntryHolder, ObjRef, Object,
    ObjectPath, ObjectPathError, PathStep, PdfString, StreamData, WriteMode, WriteOptions,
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
    for (what, edit, expected) in edits {
        let mut editor = DocumentEditor::new(opened(&input));
        edit(&mut editor);
        assert_eq!(editor.page_count() as usize, expected.len(), "{what}");
        assert_eq!(kid(&editor, 0), Object::Ref(editor.page_refs()[0]));
        for (mode, saved) in saves(what, &input, &editor) {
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
