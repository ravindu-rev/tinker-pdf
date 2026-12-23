//! The files a document carries (ISO 32000-1 7.11.4), over the facade: attached, read with
//! their checksum held against them, replaced and detached, and attached to a place on a
//! page by an annotation (12.5.6.15).
//!
//! Every file an edit makes is saved both ways, an incremental update and a rewrite, held
//! to the validate-on-save helper and read again through [`Document::open`].

use std::collections::BTreeMap;

use tinker_pdf::annotate::{self, AnnotateError, Fault};
use tinker_pdf::{
    Annotation, AnnotationPayload, AttachError, CosError, Date, Detached, Dict, Document,
    DocumentBuilder, DocumentEditor, EmbeddedFile, FileChecksum, FileSpec, ObjRef, Object,
    WarningKind, WriteMode, WriteOptions,
};
use tinker_pdf_crypto::md5::md5;

mod look_support;
mod render_support;
mod written_support;
use look_support::{pdf_file, stream_object};
use written_support::{authored, rewritten};

const MODES: [WriteMode; 2] = [WriteMode::Incremental, WriteMode::Rewrite];

fn date(day: u8) -> Date {
    Date {
        year: 2024,
        month: 5,
        day,
        hour: 9,
        minute: 30,
        second: 0,
        utc_offset_minutes: Some(120),
    }
}

fn figures() -> EmbeddedFile {
    EmbeddedFile {
        name: "Übersicht".to_string(),
        filename: "übersicht.csv".to_string(),
        description: Some("The figures behind table 2".to_string()),
        mime_type: Some("text/csv".to_string()),
        created: Some(date(2)),
        modified: Some(date(3)),
        data: b"quarter,revenue\nQ1,12\nQ2,19\n".to_vec(),
    }
}

fn notes() -> EmbeddedFile {
    EmbeddedFile {
        name: "notes".to_string(),
        filename: "notes.txt".to_string(),
        data: b"To be read before the figures.".to_vec(),
        ..EmbeddedFile::default()
    }
}

/// `editor`'s file saved in `mode`, held as a save of its input, with what it opens as.
/// No garbage is collected: what is not in it, the edit itself deleted.
#[track_caller]
fn saved(editor: &DocumentEditor, mode: WriteMode) -> (Vec<u8>, Document) {
    let bytes = editor.save(&WriteOptions {
        mode,
        ..WriteOptions::default()
    });
    let label = format!("attachments, {mode:?}");
    let document = rewritten(&label, editor.document().bytes(), &bytes);
    (bytes, document)
}

/// Every file of the document as an editor of it reads them, by the names in the tree.
#[track_caller]
fn files(document: &Document) -> Vec<EmbeddedFile> {
    let editor = document.editor();
    let files = document.attachments().into_iter();
    files
        .map(|file| editor.attached_file(&file.name).expect("it is read"))
        .collect()
}

/// The annotation at `index` of the first page's, and the file it attaches.
#[track_caller]
fn attached_by(document: &Document, index: usize) -> (Annotation, FileSpec) {
    let annotation = document
        .page(0)
        .expect("a page")
        .annotations()
        .remove(index);
    let file = match &annotation.payload {
        AnnotationPayload::FileAttachment { file, .. } => file.clone(),
        _ => None,
    };
    (annotation, file.expect("it attaches a file"))
}

/// `annotation`, attaching `file` in the place of the file it does.
fn attaching(mut annotation: Annotation, given: FileSpec) -> Annotation {
    if let AnnotationPayload::FileAttachment { file, .. } = &mut annotation.payload {
        *file = Some(given);
    }
    annotation
}

fn warned(document: &Document, kind: WarningKind) -> Vec<Option<ObjRef>> {
    let warnings = document.warnings().into_iter();
    warnings
        .filter(|warning| warning.kind == kind)
        .map(|warning| warning.object)
        .collect()
}

fn holds(bytes: &[u8], text: &[u8]) -> bool {
    bytes.windows(text.len()).any(|window| window == text)
}

/// ED-39.1's exit: a file is attached, updated and deleted, each of them read back out of
/// what is saved, and one whose bytes are not those its checksum is of is handed over with
/// a warning that says so.
#[test]
fn attachments_update_delete_and_verify() {
    let mut builder = DocumentBuilder::new();
    builder.add_page(200.0, 300.0, |_| {});
    let plain = authored("one page", builder.finish());
    let (figures, notes) = (figures(), notes());

    let mut editor = plain.editor();
    editor.attach_file(&figures).expect("attached");
    editor.attach_file(&notes).expect("attached");
    let (_, both) = saved(&editor, WriteMode::Rewrite);
    assert_eq!(files(&both), [notes.clone(), figures.clone()]);

    // Updated: what is changed of it, and nothing of the other.
    let mut newer = both
        .editor()
        .attached_file("Übersicht")
        .expect("it is read");
    assert_eq!(newer, figures);
    newer.filename = "übersicht 2.csv".to_string();
    newer.description = None;
    newer.modified = Some(date(9));
    newer.data = b"quarter,revenue\nQ1,12\nQ2,21\n".to_vec();
    for mode in MODES {
        let mut editor = both.editor();
        let stream = editor.replace_attached_file(&newer).expect("replaced");
        let (bytes, updated) = saved(&editor, mode);
        assert_eq!(files(&updated), [notes.clone(), newer.clone()], "{mode:?}");
        let attached = &updated.attachments()[1];
        assert_eq!(attached.size, Some(newer.data.len() as i64));
        let at = attached.stream.expect("a stream");
        let info = updated.embedded_file_info(at).expect("a stream");
        assert_eq!(info.checksum.as_deref(), Some(&md5(&newer.data)[..]));
        assert_eq!(info.modified, newer.modified);
        let file = updated.embedded_file_data(at).expect("read");
        assert_eq!(file.checksum, FileChecksum::Matches);
        assert_eq!(file.data, newer.data);
        assert!(updated.warnings().is_empty(), "{:?}", updated.warnings());
        match mode {
            WriteMode::Incremental => assert_eq!(at, stream),
            WriteMode::Rewrite => assert!(!holds(&bytes, b"Q2,19"), "the old file is there"),
        }
    }

    // Deleted, one after the other.
    for mode in MODES {
        let mut editor = both.editor();
        assert_eq!(editor.detach_file("notes"), Ok(Detached::Deleted));
        let (bytes, left) = saved(&editor, mode);
        assert_eq!(files(&left), std::slice::from_ref(&figures), "{mode:?}");
        if mode == WriteMode::Rewrite {
            assert!(!holds(&bytes, &notes.data), "the file is there");
        }
        assert_eq!(editor.detach_file("Übersicht"), Ok(Detached::Deleted));
        let (bytes, none) = saved(&editor, mode);
        assert!(none.attachments().is_empty(), "{mode:?}");
        if mode == WriteMode::Rewrite {
            assert!(
                !holds(&bytes, b"EmbeddedFile"),
                "something of them is there"
            );
        }
    }

    // Verified: one digit of the file is another, and nothing else is.
    let (mut bytes, whole) = saved(&editor, WriteMode::Rewrite);
    let at = whole.attachments()[1].stream.expect("a stream");
    let read = whole.embedded_file_data(at).expect("read");
    assert_eq!(read.checksum, FileChecksum::Matches);
    let digit = bytes.windows(5).position(|window| window == b"Q2,19");
    bytes[digit.expect("the file is in the bytes") + 4] = b'8';
    let damaged = Document::open(bytes).expect("it opens");
    assert_eq!(damaged.attachments(), whole.attachments());
    assert!(damaged.warnings().is_empty(), "a listing reads no file");
    for _ in 0..2 {
        let read = damaged.embedded_file_data(at).expect("it is handed over");
        assert_eq!(read.checksum, FileChecksum::Differs);
        assert_eq!(read.data, b"quarter,revenue\nQ1,12\nQ2,18\n");
        assert_eq!(
            warned(&damaged, WarningKind::EmbeddedFileChecksum),
            [Some(at)]
        );
    }
    assert!(warned(&damaged, WarningKind::EmbeddedFileSize).is_empty());
    // An editor hands it over too, and what is replaced has its own checksum.
    let mut editor = damaged.editor();
    let mut file = editor.attached_file("Übersicht").expect("read");
    assert_eq!(file.data, b"quarter,revenue\nQ1,12\nQ2,18\n");
    editor.replace_attached_file(&file).expect("replaced");
    let (_, mended) = saved(&editor, WriteMode::Rewrite);
    let at = mended.attachments()[1].stream.expect("a stream");
    let read = mended.embedded_file_data(at).expect("read");
    assert_eq!(read.checksum, FileChecksum::Matches);
    file.name.clear();
    let refused = editor.replace_attached_file(&file);
    assert_eq!(refused, Err(AttachError::NotAttached(String::new())));
}

/// What a file's own objects say, a specification with more to it than an
/// [`EmbeddedFile`]: held by the tree, the catalog's `/AF` and an annotation.
///
/// The catalog is object 1, the page 3, the specification 4, its stream 5, the annotation
/// 6, a second specification of the same stream 7, the item of a collection 8, the
/// picture 9 and a file that is related to it 10.
fn shared(names: &str, spec: &str) -> Document {
    let params = "/Params << /Size 3 /ModDate (D:20240503) /Mac << /Subtype 1 >> >>";
    let bodies = [
        format!(
            "<< /Type /Catalog /Pages 2 0 R /AF [4 0 R 7 0 R] \
             /Names << /EmbeddedFiles << /Names [{names}] >> >> >>"
        ),
        "<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Annots [6 0 R] >>".to_string(),
        format!("<< /Type /Filespec {spec} >>"),
        String::new(),
        "<< /Type /Annot /Subtype /FileAttachment /Rect [10 10 30 30] /FS 4 0 R >>".to_string(),
        "<< /Type /Filespec /F (twin.txt) /EF << /F 5 0 R >> /AFRelationship /Source >>"
            .to_string(),
        "<< /Type /CollectionItem /Weight 3 >>".to_string(),
        String::new(),
        String::new(),
    ];
    let mut bodies = bodies.map(String::into_bytes);
    let stream = format!("/Type /EmbeddedFile /Subtype /text#2Fplain;#20charset=utf-8 {params}");
    bodies[4] = stream_object(&stream, b"old");
    let image = "/Type /XObject /Subtype /Image /Width 1 /Height 1 /BitsPerComponent 8 \
                 /ColorSpace /DeviceGray";
    bodies[8] = stream_object(image, b"\x80");
    bodies[9] = stream_object("/Type /EmbeddedFile", b"beside it");
    Document::open(pdf_file(&bodies)).expect("it opens")
}

const FULL: &str = "/F (old.txt) /UF (old.txt) /DOS (OLD.TXT) /Desc (as it was) \
     /ID [(one) (two)] /CI 8 0 R /Thumb 9 0 R /AFRelationship /Data \
     /EF << /F 5 0 R /UF 5 0 R /DOS 5 0 R >> /RF << /F [(old.txt) 5 0 R (side.txt) 10 0 R] >>";

/// The dictionary that is object `number`.
#[track_caller]
fn dictionary(document: &Document, number: u32) -> Dict {
    let object = document.cos().get(ObjRef::new(number, 0)).expect("read");
    object.as_dict().expect("a dictionary").clone()
}

/// A file is replaced where its specification is, so whatever else has that has the new
/// file; what the specification says beyond the file stays, but for what is of the bytes.
#[test]
fn a_replaced_file_keeps_what_its_specification_says() {
    let document = shared("(old) 4 0 R", FULL);
    let mut editor = document.editor();
    let mut file = editor.attached_file("old").expect("read");
    assert_eq!(file.filename, "old.txt");
    // A type that could not be written is what the file states, and stays.
    let stated = "text/plain; charset=utf-8".to_string();
    assert_eq!(file.mime_type, Some(stated));

    // Nothing to change is nothing written.
    let stream = editor.replace_attached_file(&file).expect("replaced");
    assert_eq!(stream, ObjRef::new(5, 0));
    assert!(!editor.is_dirty(), "something was written");

    // What is no part of the bytes leaves the stream as it is.
    file.description = Some("as it is".to_string());
    let stream = editor.replace_attached_file(&file).expect("replaced");
    assert_eq!(stream, ObjRef::new(5, 0));
    let was = dictionary(&document, 4);
    let spec = editor.get(ObjRef::new(4, 0)).expect("it is there");
    let spec = spec.as_dict().expect("a dictionary");
    assert_eq!(spec.len(), was.len());
    let desc = document.cos().intern(b"Desc");
    for (name, value) in was.iter().filter(|(name, _)| *name != desc) {
        assert_eq!(spec.get(*name), Some(value));
    }
    let (_, document) = saved(&editor, WriteMode::Incremental);
    assert_eq!(files(&document), std::slice::from_ref(&file));

    file.filename = "neu \u{2013} 1.txt".to_string();
    file.data = b"another".to_vec();
    let mut editor = document.editor();
    let stream = editor.replace_attached_file(&file).expect("replaced");
    for mode in MODES {
        let (_, document) = saved(&editor, mode);
        assert_eq!(files(&document), std::slice::from_ref(&file), "{mode:?}");
        // By the tree, by the catalog and by the annotation, one file.
        let attached = document.attachments().remove(0).stream.expect("a stream");
        let associated = document.associated_files();
        assert_eq!(associated[0].stream, Some(attached), "{mode:?}");
        assert_eq!(
            associated[0].relationship_name.as_deref(),
            Some("Data"),
            "{mode:?}"
        );
        assert_eq!(associated[0].mime_type, file.mime_type, "{mode:?}");
        // The specification that had only the stream still has it, as it was.
        let twin = associated[1].stream.expect("a stream");
        assert_ne!(twin, attached, "{mode:?}");
        let twin = document.embedded_file_data(twin).expect("read");
        assert_eq!(twin.data, b"old", "{mode:?}");
        assert_eq!(twin.checksum, FileChecksum::Absent);
        if mode == WriteMode::Rewrite {
            continue;
        }
        let key = |name: &[u8]| document.cos().intern(name);
        let spec = dictionary(&document, 4);
        for gone in [&b"ID"[..], b"Thumb"] {
            assert!(!spec.contains_key(key(gone)), "{}", gone.escape_ascii());
        }
        assert_eq!(spec.get_ref(key(b"CI")), Some(ObjRef::new(8, 0)));
        let plain = |name: &[u8]| spec.get_string(key(name)).map(|text| text.bytes.clone());
        for name in [&b"F"[..], b"DOS"] {
            assert_eq!(plain(name).as_deref(), Some(&b"neu _ 1.txt"[..]));
        }
        let ef = spec.get_dict(key(b"EF")).expect("an /EF");
        let named: Vec<&Object> = ef.iter().map(|(_, value)| value).collect();
        assert_eq!(named, [&Object::Ref(stream); 3]);
        // Among those related to it, it is itself, and the other is as it was.
        let related = spec.get_dict(key(b"RF")).expect("an /RF");
        let related = related.get_array(key(b"F")).expect("a list");
        let text = |at: usize| related[at].as_string().map(|text| text.bytes.clone());
        assert_eq!(text(0).as_deref(), Some(&b"neu _ 1.txt"[..]));
        assert_eq!(related[1], Object::Ref(stream));
        assert_eq!(text(2).as_deref(), Some(&b"side.txt"[..]));
        assert_eq!(related[3], Object::Ref(ObjRef::new(10, 0)));
        // The picture was of the old bytes, and nothing else had it.
        let picture = document.cos().get(ObjRef::new(9, 0)).expect("read");
        assert_eq!(*picture, Object::Null);
        // The date it was last changed at is still in the words it was in.
        let dict = dictionary(&document, stream.num);
        let params = dict.get_dict(key(b"Params")).expect("/Params");
        let modified = params.get_string(key(b"ModDate")).expect("a date");
        assert_eq!(modified.bytes, b"D:20240503");
        assert!(!params.contains_key(key(b"Mac")), "of the old bytes");
    }
}

/// A file that something else in the document has is no longer among the document's files,
/// and still in it, which the answer says.
#[test]
fn a_detached_file_that_something_else_has_stays() {
    for mode in MODES {
        let document = shared("(old) 4 0 R", FULL);
        let mut editor = document.editor();
        assert_eq!(editor.detach_file("old"), Ok(Detached::HeldElsewhere));
        let (_, document) = saved(&editor, mode);
        assert!(document.attachments().is_empty(), "{mode:?}");
        // The catalog has the other specification, and the annotation this one.
        let associated = document.associated_files();
        let names: Vec<_> = associated.iter().map(|file| &file.filename).collect();
        assert_eq!(names, [&Some("twin.txt".to_string())], "{mode:?}");
        let (_, file) = attached_by(&document, 0);
        let stream = file.embedded.expect("its stream");
        let file = document.embedded_file_data(stream).expect("read");
        assert_eq!(file.data, b"old", "{mode:?}");
    }
}

/// A file that the tree has in place has no specification to change where it is: it is
/// given an object, and the tree names that.
#[test]
fn a_specification_in_place_is_replaced_and_detached() {
    let in_place = "(a) << /F (a.txt) /EF << /F 5 0 R >> >> (b) (b.txt)";
    let document = shared(in_place, FULL);
    let mut editor = document.editor();
    // A string is the specification of a file that is not in the document.
    let unreadable = Err(AttachError::Unreadable("b".to_string()));
    assert_eq!(editor.attached_file("b"), unreadable);

    let mut a = editor.attached_file("a").expect("read");
    a.data = b"new".to_vec();
    editor.replace_attached_file(&a).expect("replaced");
    let b = EmbeddedFile {
        name: "b".to_string(),
        filename: "b.txt".to_string(),
        data: b"now it is".to_vec(),
        ..EmbeddedFile::default()
    };
    editor.replace_attached_file(&b).expect("replaced");
    for mode in MODES {
        let (_, document) = saved(&editor, mode);
        assert_eq!(files(&document), [a.clone(), b.clone()], "{mode:?}");
    }
    assert_eq!(editor.detach_file("a"), Ok(Detached::Deleted));
    assert_eq!(editor.detach_file("b"), Ok(Detached::Deleted));
    let (_, document) = saved(&editor, WriteMode::Rewrite);
    assert!(document.attachments().is_empty());
    let twin = document.associated_files().remove(1).stream;
    let twin = document.embedded_file_data(twin.expect("a stream"));
    assert_eq!(twin.expect("read").data, b"old");
}

/// Which of two files of one name is meant cannot be told by it: neither is read or
/// replaced by it, and both are detached.
#[test]
fn two_files_of_one_name_are_told_apart_by_no_name() {
    let document = shared("(old) 4 0 R (old) 7 0 R", FULL);
    let mut editor = document.editor();
    let shared = AttachError::NameShared("old".to_string());
    assert_eq!(editor.attached_file("old"), Err(shared.clone()));
    let file = EmbeddedFile {
        name: "old".to_string(),
        ..notes()
    };
    assert_eq!(editor.replace_attached_file(&file), Err(shared));
    assert!(!editor.is_dirty(), "a refusal wrote something");
    editor.attach_file(&notes()).expect("another is attached");
    assert_eq!(editor.detach_file("old"), Ok(Detached::HeldElsewhere));
    let (_, document) = saved(&editor, WriteMode::Rewrite);
    assert_eq!(files(&document), [notes()]);
    assert!(document.associated_files().is_empty());
}

/// Several files are detached at once, and what became of each is told by its name: two
/// names of one specification have one file, and one that is asked for twice goes once.
#[test]
fn several_files_are_detached_together() {
    let named = "(a) 4 0 R (b) 4 0 R (c) << /F (c.txt) /EF << /F 10 0 R >> >> (d) (d.txt)";
    let document = shared(named, FULL);
    let mut editor = document.editor();
    let missing = AttachError::NotAttached("e".to_string());
    assert_eq!(editor.detach_files(&["a", "e", "c"]), Err(missing));
    assert_eq!(editor.detach_files(&[]), Ok(Vec::new()));
    assert!(!editor.is_dirty(), "a refusal wrote something");

    use Detached::{Deleted, HeldElsewhere};
    let names = ["c", "b", "a", "c", "d"];
    // The annotation has the specification that is under two names, which has the related
    // file that is under a third.
    let said = [
        HeldElsewhere,
        HeldElsewhere,
        HeldElsewhere,
        HeldElsewhere,
        Deleted,
    ];
    assert_eq!(editor.detach_files(&names), Ok(said.to_vec()));
    let (_, left) = saved(&editor, WriteMode::Rewrite);
    assert!(left.attachments().is_empty());

    // Without the annotation nothing has the specification: its twin has the stream.
    let mut editor = document.editor();
    editor.attach_file(&notes()).expect("another is attached");
    let first = BTreeMap::from([(0, vec![0])]);
    annotate::remove_from(&mut editor, &first).expect("removed");
    let said = [HeldElsewhere, Deleted, HeldElsewhere];
    assert_eq!(editor.detach_files(&["a", "c", "b"]), Ok(said.to_vec()));
    let (_, left) = saved(&editor, WriteMode::Rewrite);
    assert_eq!(files(&left), [notes()]);
    // The one that is only a name is still filed.
    let rest = left.editor().detach_files(&["d", "notes"]);
    assert_eq!(rest, Ok(vec![Deleted; 2]));
    let is_there = |number| {
        let object = left.cos().get(ObjRef::new(number, 0)).expect("read");
        *object != Object::Null
    };
    assert_eq!([4, 5, 7, 10].map(is_there), [false, true, true, false]);
}

/// A refusal writes nothing.
#[test]
fn what_is_refused_of_an_attached_file_writes_nothing() {
    let document = shared("(old) 4 0 R", FULL);
    let mut editor = document.editor();
    let missing = AttachError::NotAttached("missing".to_string());
    assert_eq!(editor.attached_file("missing"), Err(missing.clone()));
    assert_eq!(editor.detach_file("missing"), Err(missing.clone()));
    let mut file = notes();
    file.name = "missing".to_string();
    assert_eq!(editor.replace_attached_file(&file), Err(missing));
    file.name = "old".to_string();
    file.mime_type = Some("text plain".to_string());
    let refused = editor.replace_attached_file(&file);
    assert_eq!(
        refused,
        Err(AttachError::MimeType("text plain".to_string()))
    );
    file.mime_type = None;
    let no_day = Date { day: 0, ..date(1) };
    file.created = Some(no_day);
    let refused = editor.replace_attached_file(&file);
    assert_eq!(refused, Err(AttachError::Date(no_day)));
    assert!(!editor.is_dirty(), "a refusal wrote something");
}

/// The stream is found under whichever of the keys names one, and what it says of the file
/// is not taken on its word.
#[test]
fn a_file_is_read_under_any_of_its_keys() {
    let document = shared(
        "(old) 4 0 R",
        "/Unix (old) /EF << /UF 99 0 R /Unix 5 0 R >>",
    );
    let attached = document.attachments().remove(0);
    assert_eq!(attached.filename, "old");
    assert_eq!(attached.stream, Some(ObjRef::new(5, 0)));
    assert_eq!(document.associated_files()[0].stream, attached.stream);
    assert_eq!(
        document.associated_files()[0].filename.as_deref(),
        Some("old")
    );
    let (_, file) = attached_by(&document, 0);
    assert_eq!(
        (file.name.as_deref(), file.embedded),
        (Some("old"), attached.stream)
    );

    // No stream at all is not the same as none named.
    let document = shared("(old) 4 0 R", "/F (old) /EF << /F 8 0 R >>");
    let named = document.attachments().remove(0).stream;
    assert_eq!(named, Some(ObjRef::new(8, 0)));
    let read = document.embedded_file_data(ObjRef::new(8, 0));
    assert_eq!(read, Err(CosError::NotAStream(ObjRef::new(8, 0))));
    assert_eq!(document.embedded_file_info(ObjRef::new(8, 0)), None);

    // As many bytes as there are, whatever the stream says, and no checksum that is not
    // sixteen bytes.
    for (params, kinds) in [
        ("/Size 3", vec![]),
        ("/Size 4", vec![WarningKind::EmbeddedFileSize]),
        ("/Size -3", vec![WarningKind::EmbeddedFileSize]),
        ("/CheckSum ()", vec![WarningKind::EmbeddedFileChecksum]),
        (
            "/CheckSum <00112233445566778899AABBCCDDEEFF> /Size 0",
            vec![
                WarningKind::EmbeddedFileChecksum,
                WarningKind::EmbeddedFileSize,
            ],
        ),
    ] {
        let bodies = [
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Count 0 /Kids [] >>".to_vec(),
            stream_object(&format!("/Params << {params} >>"), b"old"),
        ];
        let document = Document::open(pdf_file(&bodies)).expect("it opens");
        let file = document
            .embedded_file_data(ObjRef::new(3, 0))
            .expect("read");
        assert_eq!(file.data, b"old");
        let raised: Vec<WarningKind> = document.warnings().iter().map(|w| w.kind).collect();
        assert_eq!(raised, kinds, "{params}");
    }
}

/// The files of the fixture, each with its bytes and a checksum that is theirs.
#[test]
fn the_fixtures_files_are_the_ones_they_say() {
    let bytes = include_bytes!("../../../testdata/annotations.pdf");
    let document = Document::open(bytes.to_vec()).expect("it opens");
    let mut streams: Vec<ObjRef> = document
        .attachments()
        .iter()
        .filter_map(|file| file.stream)
        .collect();
    streams.extend(document.pages().iter().flat_map(|page| {
        let annotations = page.annotations().into_iter();
        let files = annotations.filter_map(|annotation| match annotation.payload {
            AnnotationPayload::FileAttachment { file, .. } => file?.embedded,
            _ => None,
        });
        files.collect::<Vec<_>>()
    }));
    let lengths: Vec<usize> = streams
        .into_iter()
        .map(|stream| {
            let file = document.embedded_file_data(stream).expect("read");
            assert_eq!(file.checksum, FileChecksum::Matches);
            file.data.len()
        })
        .collect();
    assert_eq!(lengths, [32, 27, 28]);
    assert!(document.warnings().is_empty());
}

/// ED-39.2's exit: a file that an annotation is given to attach is in the document, whose
/// saves the strict validator finds nothing wrong with, and comes out of each byte for byte.
#[test]
fn file_attachment_annotations_round_trip() {
    let mut builder = DocumentBuilder::new();
    builder.add_page(200.0, 300.0, |_| {});
    let plain = authored("one page", builder.finish());
    // Every byte there is, in sixteen orders.
    let data = (0..4096u32).map(|at| (at ^ (at >> 8)) as u8).collect();
    let given = EmbeddedFile {
        name: "is not read".to_string(),
        filename: "\u{dc}bersicht.bin".to_string(),
        data,
        ..figures()
    };

    let mut editor = plain.editor();
    let file = annotate::embed(&mut editor, &given).expect("embedded");
    let mut attached = Annotation::file_attachment((20.0, 250.0, 34.0, 270.0), file.clone());
    attached.title = Some("Ben".to_string());
    annotate::add(&mut editor, 0, &attached).expect("added");
    let saves = MODES.into_iter().flat_map(|mode| {
        let options = [false, true].map(|compress| WriteOptions {
            mode,
            compress,
            garbage_collect: mode == WriteMode::Rewrite,
            ..WriteOptions::default()
        });
        options.map(|options| (format!("{mode:?}, {}", options.compress), options))
    });
    for (what, options) in saves {
        let document = authored(&what, editor.save(&options));
        let (annotation, read) = attached_by(&document, 0);
        assert!(annotation.has_appearance, "{what}");
        assert_eq!(
            (&read.name, &read.description),
            (&file.name, &file.description)
        );
        let stream = read.embedded.expect("a stream");
        let info = document.embedded_file_info(stream).expect("a stream");
        assert_eq!(info.mime_type, given.mime_type, "{what}");
        assert_eq!(info.size, Some(4096), "{what}");
        let dates = (info.created, info.modified);
        assert_eq!(dates, (given.created, given.modified), "{what}");
        let read = document.embedded_file_data(stream).expect("read");
        assert!(read.data == given.data, "{what}");
        assert_eq!(read.checksum, FileChecksum::Matches, "{what}");
        assert!(document.warnings().is_empty(), "{what}");
        // It is the page's, and not one of the document's.
        assert!(document.attachments().is_empty(), "{what}");
    }

    let nowhere = FileSpec {
        embedded: None,
        ..file
    };
    let outside = attaching(attached, nowhere);
    let missing = AnnotateError::Invalid {
        key: "FS",
        fault: Fault::Missing,
    };
    assert_eq!(annotate::add(&mut editor, 0, &outside), Err(missing));
}

/// The file an annotation does not attach any more is gone from the document with all that
/// was only its, and stays where something else has it.
#[test]
fn an_annotations_file_goes_with_it() {
    let given = EmbeddedFile {
        filename: "new.txt".to_string(),
        data: b"another".to_vec(),
        ..EmbeddedFile::default()
    };
    let is_there = |document: &Document, number: u32| {
        let object = document.cos().get(ObjRef::new(number, 0));
        object.is_ok_and(|object| *object != Object::Null)
    };
    for mode in MODES {
        // The tree and the catalog's `/AF` have the specification too.
        let document = shared("(old) 4 0 R", FULL);
        let (annotation, _) = attached_by(&document, 0);
        let reference = annotation.reference.expect("an object");
        let mut editor = document.editor();
        let file = annotate::embed(&mut editor, &given).expect("embedded");
        let changed = attaching(annotation, file);
        annotate::update(&mut editor, reference, &changed).expect("changed");
        let (_, both) = saved(&editor, mode);
        let (_, own) = attached_by(&both, 0);
        assert_eq!(own.name.as_deref(), Some("new.txt"), "{mode:?}");
        let read = |stream: Option<ObjRef>| {
            let read = both.embedded_file_data(stream.expect("a stream"));
            read.expect("read").data
        };
        assert_eq!(read(own.embedded), b"another", "{mode:?}");
        assert_eq!(files(&both)[0].data, b"old", "{mode:?}");
        assert_eq!(read(both.associated_files()[0].stream), b"old", "{mode:?}");

        // Nothing but the annotation has the specification, and its twin has the stream.
        let mut editor = document.editor();
        assert_eq!(editor.detach_file("old"), Ok(Detached::HeldElsewhere));
        let file = annotate::embed(&mut editor, &given).expect("embedded");
        let changed = attaching(changed, file);
        annotate::update(&mut editor, reference, &changed).expect("changed");
        if mode == WriteMode::Incremental {
            let (_, one) = saved(&editor, mode);
            // What is of the file stays with it, and what was of the old bytes does not.
            let stays = [(4, false), (5, true), (8, true), (9, false), (10, true)];
            for (number, stays) in stays {
                assert_eq!(is_there(&one, number), stays, "{number}");
            }
            let key = |name: &[u8]| one.cos().intern(name);
            let own = dictionary(&one, 6).get_ref(key(b"FS")).expect("an object");
            let own = dictionary(&one, own.num);
            let name = own.get_string(key(b"DOS")).expect("a name");
            assert_eq!(name.bytes, b"new.txt");
            assert_eq!(own.get_ref(key(b"CI")), Some(ObjRef::new(8, 0)));
        }
        annotate::remove(&mut editor, reference).expect("removed");
        let (bytes, none) = saved(&editor, mode);
        match mode {
            WriteMode::Incremental => {
                for (number, stays) in [(5, true), (6, false), (8, false), (10, false)] {
                    assert_eq!(is_there(&none, number), stays, "{number}");
                }
            }
            WriteMode::Rewrite => {
                for gone in [&b"another"[..], b"new.txt", b"CollectionItem"] {
                    assert!(!holds(&bytes, gone), "{}", gone.escape_ascii());
                }
                assert!(holds(&bytes, b"twin.txt"));
            }
        }
    }
}

/// An annotation that its page holds in place, with a specification in place, has a file as
/// any other has; and one that a producer had attach a file outside the document keeps it.
#[test]
fn a_file_is_attached_by_an_annotation_in_place() {
    let inside = "/FS << /Type /Filespec /F (a.txt) /EF << /F 4 0 R >> >>";
    let one = |file: &str| {
        let annotation = "/Type /Annot /Subtype /FileAttachment /Rect [10 10 30 30]";
        format!("<< {annotation} {file} >>")
    };
    let annotations = [one(inside), one("/FS (b.txt)")].concat();
    let bodies = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_string(),
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Annots [{annotations}] >>"),
        String::new(),
    ];
    let mut bodies = bodies.map(String::into_bytes);
    bodies[3] = stream_object("/Type /EmbeddedFile", b"in place");
    let document = Document::open(pdf_file(&bodies)).expect("it opens");
    let stream = attached_by(&document, 0).1.embedded.expect("a stream");
    let read = document.embedded_file_data(stream).expect("read");
    assert_eq!(
        (read.data, read.checksum),
        (b"in place".to_vec(), FileChecksum::Absent)
    );

    let mut editor = document.editor();
    let reference = annotate::reference_of(&mut editor, 0, 1).expect("there is one");
    let (outside, file) = attached_by(&document, 1);
    let mut said = attaching(
        outside,
        FileSpec {
            description: Some("elsewhere".to_string()),
            ..file
        },
    );
    said.contents = Some("See the file.".to_string());
    annotate::update(&mut editor, reference, &said).expect("changed");
    let first = BTreeMap::from([(0, vec![0])]);
    annotate::remove_from(&mut editor, &first).expect("removed");
    let (bytes, left) = saved(&editor, WriteMode::Rewrite);
    assert!(!holds(&bytes, b"in place"));
    let (annotation, file) = attached_by(&left, 0);
    assert_eq!(annotation.contents, said.contents);
    let stated = (
        file.name.as_deref(),
        file.description.as_deref(),
        file.embedded,
    );
    assert_eq!(stated, (Some("b.txt"), Some("elsewhere"), None));
}
