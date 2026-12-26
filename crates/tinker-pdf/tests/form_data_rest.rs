//! What an FDF file has beside the names and the values of its fields (ISO 32000-1 12.7.7.3).
//!
//! Every file here is written by hand from the clause's tables, and so is every form that has
//! more than a text field.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use tinker_pdf::form_actions::{
    import_file, import_file_with, submission, ActionTarget, FieldSelection, Sender,
    SentAnnotations, SentFile, SubmitForm, SubmitFormat,
};
use tinker_pdf::form_data::{
    apply, read_fdf, read_fdf_annotations, read_fdf_annotations_with_password, ButtonLooks,
    FdfData, FdfEntry, FdfField, FdfFile, FdfMatch, FdfNamedFile, FdfObject, FdfOption,
    FdfRejection, FieldData, FormDataError, FormDataWarning, ImportOutcome, PageError, PagePlace,
    UnfitEntry, UnplacedPage, MAX_FORM_DATA_BYTES,
};
use tinker_pdf::{
    AnnotationKind, Document, DocumentBuilder, DocumentEditor, Encryption, Field, FieldEvent,
    FieldValue, FileChecksum, FillError, FillRejection, FlagChange, HostResources, IconFit,
    NewField, NewFieldKind, ObjRef, Object, Rect, RenderOptions, ResourceName, ResourceProvider,
    Script, WriteMode, WriteOptions,
};
use tinker_pdf_cos::write::write_object;
use tinker_pdf_cos::CosDocument;
use tinker_pdf_crypto::handler::form_data_key;
use tinker_pdf_crypto::md5::md5;
use tinker_pdf_crypto::rc4::rc4;

mod render_support;
use render_support::{pixel, raw_pdf, raw_stream};
mod written_support;
use written_support::{authored, rewritten, Key, Locked};

fn text(value: &str) -> FieldValue {
    FieldValue::Text(value.to_owned())
}

/// An FDF file whose FDF dictionary has these entries, with `objects` after its catalogue.
fn fdf_of(entries: &[u8], objects: &[u8]) -> Vec<u8> {
    [
        b"%FDF-1.2\n1 0 obj\n<< /FDF << ",
        entries,
        b" >> >>\nendobj\n",
        objects,
        b"trailer\n<< /Root 1 0 R >>\n%%EOF\n",
    ]
    .concat()
}

/// A document of one page that has a text field of each of `names` on it.
fn form_of(names: &[&str]) -> Document {
    let mut builder = DocumentBuilder::new();
    builder.add_page(200.0, 300.0, |_| {});
    let blank = authored("a blank page", builder.finish());
    let mut editor = blank.editor();
    for (at, name) in names.iter().enumerate() {
        let y0 = 20.0 + 24.0 * at as f64;
        let rect = Rect {
            x0: 20.0,
            y0,
            x1: 180.0,
            y1: y0 + 20.0,
        };
        let kind = NewFieldKind::Text {
            page: 0,
            rect,
            value: None,
            max_len: None,
        };
        let made = editor.add_field(&NewField::new(*name, kind));
        made.expect("a field is made");
    }
    saved("a form", &blank, &editor)
}

/// The document as `editor` has it, saved and opened again.
fn saved(label: &str, before: &Document, editor: &DocumentEditor) -> Document {
    let bytes = editor.save(&WriteOptions::default());
    rewritten(label, before.cos().bytes(), &bytes)
}

/// The names and the values of a file that says what they are encoded in are read in that
/// encoding, one that begins with the mark of a Unicode encoding in that one, and go into the
/// form's fields as what they say.
#[test]
fn the_strings_of_a_file_are_in_the_encoding_it_names() {
    for (encoding, name, bytes) in [
        ("Shift_JIS", "漢字", &b"\x8A\xBF\x8E\x9A"[..]),
        ("BigFive", "漢字", b"\xBA\x7E\xA6\x72"),
        ("GBK", "汉字", b"\xBA\xBA\xD7\xD6"),
        ("UHC", "한글", b"\xC7\xD1\xB1\xDB"),
        ("utf_8", "é漢", b"\xC3\xA9\xE6\xBC\xA2"),
        ("utf_16", "漢字", b"\x6F\x22\x5B\x57"),
        ("PDFDocEncoding", "é\u{2022}", b"\xE9\x80"),
    ] {
        let hex = |bytes: &[u8]| -> String { bytes.iter().map(|b| format!("{b:02X}")).collect() };
        let bytes = hex(bytes);
        // The name, one with a mark, and the value of a list.
        let entries = format!(
            "/Encoding 7 0 R /Fields [<< /T <{bytes}> /V <{bytes}> >> \
             << /T (marked) /V <FEFF00E9> >> << /T (list) /V [<{bytes}> /Off] >>]"
        );
        let objects = format!("7 0 obj\n/{encoding}\nendobj\n");
        let mut data = read_fdf(&fdf_of(entries.as_bytes(), objects.as_bytes())).expect("it reads");
        assert_eq!(data.warnings, [], "{encoding}");
        let read: Vec<_> = data
            .fields
            .iter()
            .map(|field| (field.name.as_str(), field.value.clone()))
            .collect();
        let list = vec![name.to_owned(), "Off".to_owned()];
        // "marked" and "list" are ASCII, which no string in UTF-16 is without its mark.
        let ascii = |name: &str| match encoding {
            "utf_16" => {
                let pairs = name.as_bytes().chunks(2);
                let units = pairs.map(|pair| match pair {
                    [high, low] => u16::from_be_bytes([*high, *low]),
                    _ => 0xFFFD,
                });
                String::from_utf16_lossy(&units.collect::<Vec<_>>())
            }
            _ => name.to_owned(),
        };
        let expected = [
            (name.to_owned(), text(name)),
            (ascii("marked"), text("é")),
            (ascii("list"), FieldValue::Many(list)),
        ];
        let expected: Vec<_> = expected
            .iter()
            .map(|(name, value)| (name.as_str(), value.clone()))
            .collect();
        assert_eq!(read, expected, "{encoding}");

        let form = form_of(&[name]);
        data.fields.truncate(1);
        let mut editor = form.editor();
        apply(&mut editor, &data).expect("the form takes it");
        let filled = saved("a filled form", &form, &editor);
        assert_eq!(filled.form_fields()[0].value, text(name), "{encoding}");
    }

    // One that is not known is told, and its strings are read as they are without any.
    let unknown = fdf_of(b"/Encoding /EUC-JP /Fields [<< /T (a) /V (\x80) >>]", b"");
    let data = read_fdf(&unknown).expect("it reads");
    let told = FormDataWarning::NotRead {
        what: "Encoding".to_owned(),
        field: String::new(),
    };
    assert_eq!(data.warnings, [told]);
    assert_eq!(data.fields[0].value, text("\u{2022}"));
}

/// The place of a widget, one above the other by `at`, and its flags.
fn widget(at: u32) -> String {
    let (low, high) = (12 * at, 12 * at + 10);
    format!("/Type /Annot /Subtype /Widget /F 4 /Rect [10 {low} 90 {high}]")
}

/// A document of one page with a field of every kind that has what an FDF file may change, each
/// at the object that is named beside it below, and `/ID [(one) (two)]`.
fn every_kind() -> Vec<u8> {
    let look = |state: &str| format!("/AS /Off /AP << /N << /Off 30 0 R /{state} 30 0 R >> >>");
    let calculate = "<< /S /JavaScript /JS (event.value = 1;) >>";
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R /Names << /JavaScript 24 0 R >> /AcroForm << \
         /DA (/Helv 0 Tf 0 g) /DR << /Font << /Helv 31 0 R >> >> /CO [18 0 R] /Fields [5 0 R \
         8 0 R 11 0 R 12 0 R 13 0 R 14 0 R 15 0 R 16 0 R 17 0 R 18 0 R 19 0 R 21 0 R 22 0 R \
         23 0 R] >> >>"
            .to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 250] /Resources << >> /Annots [6 0 R \
         7 0 R 9 0 R 10 0 R 11 0 R 12 0 R 13 0 R 14 0 R 15 0 R 16 0 R 17 0 R 18 0 R 20 0 R \
         21 0 R 22 0 R 23 0 R] >>"
            .to_owned(),
        "null".to_owned(),
        // 5: a group, whose fields are read-only by it.
        "<< /T (person) /FT /Tx /Ff 1 /Kids [6 0 R 7 0 R] >>".to_owned(),
        format!("<< /Parent 5 0 R /T (name) {} >>", widget(1)),
        format!("<< /Parent 5 0 R /T (note) /V (later) {} >>", widget(2)),
        // 8: a field of two widgets.
        "<< /T (twice) /FT /Tx /Kids [9 0 R 10 0 R] >>".to_owned(),
        format!("<< /Parent 8 0 R {} >>", widget(3)),
        format!("<< /Parent 8 0 R {} >>", widget(4)),
        format!(
            "<< /T (size) /FT /Ch /Ff 131072 /Opt [(S) (M)] /V (M) {} >>",
            widget(5)
        ),
        "<< /T (days) /FT /Ch /Ff 2097152 /Opt [[(mon) (Monday)] (Friday)] \
         /V [(Monday) (Friday)] /I [0 1] /TI 1 \
         /Type /Annot /Subtype /Widget /F 4 /Rect [110 10 190 70] >>"
            .to_owned(),
        format!("<< /T (agree) /FT /Btn {} {} >>", look("Yes"), widget(7)),
        format!(
            "<< /T (go) /FT /Btn /Ff 65536 /MK << /CA (Go) /I 30 0 R /TP 1 >> \
             /AP << /N 30 0 R >> {} >>",
            widget(8)
        ),
        // 15 and 16: two fields of one name.
        format!("<< /T (same) /FT /Tx {} >>", widget(9)),
        format!("<< /T (same) /FT /Tx {} >>", widget(10)),
        format!("<< /T (rich) /FT /Tx /Ff 33554432 {} >>", widget(11)),
        // 18: a field that is worked out.
        format!(
            "<< /T (sum) /FT /Tx /AA << /C {calculate} >> {} >>",
            widget(12)
        ),
        // 19: a group that has the options for what is beneath it.
        "<< /T (kinds) /FT /Ch /Ff 131072 /Opt [(a) (b)] /Kids [20 0 R] >>".to_owned(),
        format!("<< /Parent 19 0 R /T (first) {} >>", widget(13)),
        // 21 and 22: two check boxes of one name that are ticked otherwise.
        format!("<< /T (tick) /FT /Btn {} {} >>", look("A"), widget(14)),
        format!("<< /T (tick) /FT /Btn {} {} >>", look("B"), widget(15)),
        // 23: a field for a file.
        format!(
            "<< /T (cv) /FT /Tx /Ff 1048576 /V (cv.txt) {} >>",
            widget(16)
        ),
        "<< /Names [(own) 25 0 R] >>".to_owned(),
        "<< /S /JavaScript /JS (var own = 1;) >>".to_owned(),
    ];
    objects.resize(29, "null".to_owned());
    let mut objects: Vec<Vec<u8>> = objects.into_iter().map(String::into_bytes).collect();
    let form = "/Type /XObject /Subtype /Form /BBox [0 0 40 5]";
    objects.push(raw_stream(form, b"0 0 40 5 re f"));
    objects.push(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec());
    let file = String::from_utf8(raw_pdf(&objects)).expect("ASCII");
    let root = "/Root 1 0 R >>";
    let with = "/Root 1 0 R /ID [(one) (two)] >>";
    file.replace(root, with).into_bytes()
}

/// What is under `number` in the document, at the end of the keys of `path`, in the syntax of a
/// file: `null` where there is nothing.
fn at(document: &Document, number: u32, path: &str) -> String {
    let doc = document.cos();
    let mut value = doc.get(ObjRef::new(number, 0)).expect("an object");
    for key in path.split('/') {
        let dict = value.as_dict().cloned().unwrap_or_default();
        value = doc.resolve_key(&dict, doc.intern(key.as_bytes()));
    }
    let mut said = Vec::new();
    write_object(&mut said, &value, doc.names_table());
    String::from_utf8_lossy(&said).into_owned()
}

/// What the stream draws that is there.
fn drawn(document: &Document, number: u32, path: &str) -> String {
    let doc = document.cos();
    let (path, key) = path.rsplit_once('/').expect("a path");
    let mut value = doc.get(ObjRef::new(number, 0)).expect("an object");
    for key in path.split('/') {
        let dict = value.as_dict().cloned().unwrap_or_default();
        value = doc.resolve_key(&dict, doc.intern(key.as_bytes()));
    }
    let look = value
        .as_dict()
        .and_then(|dict| dict.get(doc.intern(key.as_bytes())));
    let look = look.and_then(Object::as_objref).expect("a reference");
    let content = doc.stream_decoded(look).expect("a stream");
    String::from_utf8_lossy(&content).into_owned()
}

/// The same FDF file with each value of its dictionaries and arrays in an object of its own,
/// where any may stand (7.3.10): but for the length of a stream, which is as it is.
fn apart(file: &[u8]) -> Vec<u8> {
    fn spread(value: &Object, first: u32, made: &mut Vec<Object>) -> Object {
        let mut own = |value: &Object| match value {
            Object::Ref(_) => value.clone(),
            _ => {
                let value = spread(value, first, made);
                made.push(value);
                let at = u32::try_from(made.len()).expect("few objects") - 1;
                Object::Ref(ObjRef::new(first + at, 0))
            }
        };
        match value {
            Object::Array(items) => Object::Array(items.iter().map(own).collect()),
            Object::Dict(dict) => {
                let entries = dict.iter().map(|(key, value)| (*key, own(value)));
                Object::Dict(entries.collect())
            }
            value => value.clone(),
        }
    }
    let doc = Arc::new(CosDocument::open(file.to_vec()).expect("it opens"));
    let mut editor = DocumentEditor::new(Arc::clone(&doc));
    let first = editor.allocate().num;
    let mut made = Vec::new();
    let mut out = b"%FDF-1.2\n".to_vec();
    let mut put = |number: u32, value: &Object, data: Option<Vec<u8>>| {
        out.extend(format!("{number} 0 obj\n").into_bytes());
        write_object(&mut out, value, doc.names_table());
        if let Some(data) = data {
            out.extend_from_slice(b"\nstream\n");
            out.extend(data);
            out.extend_from_slice(b"\nendstream");
        }
        out.extend_from_slice(b"\nendobj\n");
    };
    for number in 1..first {
        let at = ObjRef::new(number, 0);
        let Some(object) = editor.get(at) else {
            continue;
        };
        let Object::Stream(stream) = &object else {
            put(number, &spread(&object, first, &mut made), None);
            continue;
        };
        let length = doc.intern(b"Length");
        let entries = stream.dict.iter().filter(|(key, _)| *key != length);
        let entries = Object::Dict(entries.cloned().collect());
        let Object::Dict(mut entries) = spread(&entries, first, &mut made) else {
            panic!("{entries:?}");
        };
        let data = doc.stream_raw(at).expect("what is stored");
        let stored = i64::try_from(data.len()).expect("a length");
        entries.insert(length, Object::Int(stored));
        put(number, &Object::Dict(entries), Some(data.to_vec()));
    }
    for (number, value) in (first..).zip(&made) {
        put(number, value, None);
    }
    out.extend_from_slice(b"trailer\n<< /Root 1 0 R >>\n%%EOF\n");
    out
}

/// A file of these entries reads with nothing left out, wherever its values stand, and reads as
/// the same once it is written again.
#[track_caller]
fn whole(entries: &str, objects: &[u8]) -> FdfFile {
    let bytes = fdf_of(entries.as_bytes(), objects);
    let file = FdfFile::read(&bytes).expect("it reads");
    assert_eq!(file.data.warnings, [], "{entries}");
    let twin = FdfFile::read(&apart(&bytes)).expect("its twin reads");
    assert_eq!(twin, file, "{entries}");
    let again = FdfFile::read(&file.to_fdf()).expect("what is written reads");
    assert_eq!(again, file, "{entries}");
    file
}

/// What a file has for a field, and what there is then: in which object, at which keys, and that.
type Case<'a> = (&'a str, &'a [(u32, &'a str, &'a str)]);

/// Each entry that Table 246 has for a field takes the place of what the field has, or what it
/// has from the one above it, on every field of its name and on every widget where it is one's;
/// and what of it the field has no place for is told, and is not written.
#[test]
fn every_entry_of_a_field_is_applied() {
    let form = Document::open(every_kind()).expect("the form opens");
    let mut looks = Vec::new();
    for (number, content) in [(40, "1 g"), (41, "0.5 g"), (42, "0 g")] {
        let entries = "/Type /XObject /Subtype /Form /BBox [0 0 9 9]";
        looks.extend(format!("{number} 0 obj\n").into_bytes());
        looks.extend(raw_stream(entries, content.as_bytes()));
        looks.extend_from_slice(b"\nendobj\n");
    }
    looks.extend_from_slice(b"43 0 obj\n<< /S /Named /N /NextPage >>\nendobj\n");

    let next = "<</S /Named/N /NextPage>>";
    let rich = "<body><p>so <b>bold</b></p></body>";
    // What the file has for its fields, and what there is then at which object.
    let cases: [Case<'_>; 28] = [
        // `/Ff`, `/SetFf` and `/ClrFf`, in the place of what is inherited too; a field takes its
        // value if it was read-only and is not, and if it is and was not.
        (
            "/T (person) /Kids [<< /T (name) /ClrFf 1 /V (Ada) >>]",
            &[
                (6, "Ff", "0"),
                (6, "V", "(Ada)"),
                (5, "Ff", "1"),
                (7, "Ff", "null"),
            ],
        ),
        (
            "/T (person) /SetFf 2 /ClrFf 1 /Kids [<< /T (note) /V (now) >>]",
            &[(5, "Ff", "2"), (7, "Ff", "null"), (7, "V", "(now)")],
        ),
        (
            "/T (twice) /Ff 3 /V (both)",
            &[(8, "Ff", "3"), (8, "V", "(both)"), (9, "V", "null")],
        ),
        (
            "/T (person.name) /SetFf 2",
            &[(6, "Ff", "3"), (5, "Ff", "1")],
        ),
        // `/Ff` counts, and not the two beside it.
        ("/T (twice) /Ff 2 /SetFf 1 /ClrFf 2", &[(8, "Ff", "2")]),
        // The flags of a widget: on each.
        (
            "/T (twice) /F 6",
            &[(9, "F", "6"), (10, "F", "6"), (8, "F", "null")],
        ),
        (
            "/T (twice) /SetF 2 /ClrF 4",
            &[(9, "F", "2"), (10, "F", "2")],
        ),
        ("/T (size) /F 6 /SetF 1 /ClrF 4", &[(11, "F", "6")]),
        // `/Opt`, where it is the field's own and where it is inherited, and a value of it.
        (
            "/T (size) /Opt [(L) (XL)] /V (XL)",
            &[(11, "Opt", "[(L) (XL)]"), (11, "V", "(XL)")],
        ),
        (
            "/T (kinds) /Kids [<< /T (first) /Opt [(c)] /V (c) >>]",
            &[
                (20, "Opt", "[(c)]"),
                (20, "V", "(c)"),
                (19, "Opt", "[(a) (b)]"),
            ],
        ),
        // What is selected is what the value says of what there is now.
        (
            "/T (days) /Opt [(Sunday) (Monday)]",
            &[
                (12, "Opt", "[(Sunday) (Monday)]"),
                (12, "V", "[(Monday) (Friday)]"),
                (12, "I", "[1]"),
                (12, "TI", "1"),
            ],
        ),
        (
            "/T (days) /Opt [(Sunday)] /V [(Sunday)]",
            &[(12, "I", "[0]"), (12, "V", "(Sunday)"), (12, "TI", "null")],
        ),
        // `/V` of a button, and of each of those that have the name.
        (
            "/T (agree) /V /Yes",
            &[(13, "V", "/Yes"), (13, "AS", "/Yes")],
        ),
        (
            "/T (same) /V (one)",
            &[(15, "V", "(one)"), (16, "V", "(one)")],
        ),
        // A check box that has no look for the state is off where another has it.
        (
            "/T (tick) /V /B",
            &[
                (21, "AS", "/Off"),
                (22, "AS", "/B"),
                (21, "V", "/Off"),
                (22, "V", "/B"),
            ],
        ),
        // `/IF`: what it does not say is as Table 247 has it.
        (
            "/T (go) /IF << /SW /B /S /A /A [0 1] /FB true >>",
            &[
                (14, "MK/IF", "<</SW /B/S /A/A [0 1]/FB true>>"),
                (14, "MK/CA", "(Go)"),
            ],
        ),
        (
            "/T (go) /IF << >>",
            &[(14, "MK/IF", "<</SW /A/S /P/A [0.5 0.5]>>")],
        ),
        // `/AP`, each entry of which is a stream.
        (
            "/T (go) /AP << /N 40 0 R >>",
            &[(14, "AP/R", "null"), (14, "AS", "null")],
        ),
        // `/A` and `/AA`, of which each event is one, a widget's or the field's.
        ("/T (go) /A 43 0 R", &[(14, "A", next)]),
        (
            "/T (twice) /A << /S /Named /N /NextPage >>",
            &[(9, "A", next), (10, "A", next)],
        ),
        (
            "/T (twice) /AA << /E 43 0 R /K 43 0 R >>",
            &[
                (9, "AA/E", next),
                (9, "AA/K", "null"),
                (8, "AA/K", next),
                (8, "AA/E", "null"),
            ],
        ),
        (
            "/T (sum) /AA << /F 43 0 R /D 43 0 R >>",
            &[
                (18, "AA/F", next),
                (18, "AA/D", next),
                (18, "AA/C", "null"),
                (1, "AcroForm/CO", "[]"),
            ],
        ),
        (
            "/T (sum) /AA << >>",
            &[(18, "AA", "null"), (1, "AcroForm/CO", "[]")],
        ),
        (
            "/T (twice) /AA << /C 43 0 R >>",
            &[(1, "AcroForm/CO", "[18 0 R 8 0 R]")],
        ),
        // `/RV` with its `/V`, and with none, which is then what the text of it is.
        (
            "/T (rich) /V (so bold) /RV (<body><p>so <b>bold</b></p></body>)",
            &[(17, "V", "(so bold)"), (17, "RV", rich)],
        ),
        (
            "/T (rich) /RV (<body><p>so <b>bold</b></p></body>)",
            &[(17, "V", "(so bold)"), (17, "RV", rich)],
        ),
        // What a field is made before its value: a text of a password is not shown.
        ("/T (twice) /V (secret) /SetFf 8192", &[(8, "Ff", "8192")]),
        (
            "/T (twice) /V (one) /SetFf 8192 /ClrFf 8192",
            &[(8, "Ff", "0")],
        ),
    ];
    for (entries, expected) in cases {
        let file = whole(&format!("/Fields [<< {entries} >>]"), &looks);
        let mut editor = form.editor();
        let done = file.apply(&mut editor).expect(entries);
        assert_eq!(
            (done.missing, done.unfit, done.skipped),
            (vec![], vec![], vec![])
        );
        let saved = saved(entries, &form, &editor);
        for (number, path, value) in expected {
            let value = match path.ends_with("RV") {
                true => format!("({value})"),
                false => (*value).to_owned(),
            };
            assert_eq!(
                at(&saved, *number, path),
                value,
                "{entries}: {number}, {path}"
            );
        }
    }

    let applied = |entries: &str| {
        let file = whole(&format!("/Fields [<< {entries} >>]"), &looks);
        let mut editor = form.editor();
        let done = file.apply(&mut editor).expect(entries);
        (done, saved(entries, &form, &editor))
    };
    // The looks are those that the file has, and what is drawn anew is what the field now is.
    let (_, button) = applied("/T (go) /AP << /N 40 0 R /R 41 0 R /D 42 0 R >>");
    for (key, content) in [("AP/N", "1 g"), ("AP/R", "0.5 g"), ("AP/D", "0 g")] {
        assert_eq!(drawn(&button, 14, key), content);
    }
    let shown = |entries: &str, number: u32| drawn(&applied(entries).1, number, "AP/N");
    for widget in [9, 10] {
        let hidden = shown("/T (twice) /V (secret) /SetFf 8192", widget);
        assert!(hidden.contains("(******) Tj"), "{hidden}");
        let both = shown("/T (twice) /V (both)", widget);
        assert!(both.contains("(both) Tj"), "{both}");
    }
    // The options that a list shows, and an icon that is not scaled to its box.
    let list = shown("/T (days) /Opt [(Sunday) (Monday)] /V [(Sunday)]", 12);
    assert!(
        list.contains("(Sunday) Tj") && list.contains("(Monday) Tj"),
        "{list}"
    );
    let fitted = |fit: &str| shown(&format!("/T (go) /IF << {fit} >>"), 14);
    assert!(
        fitted("/SW /N").contains("1 0 0 1 "),
        "{}",
        fitted("/SW /N")
    );
    assert_ne!(fitted("/SW /N"), fitted("/SW /A"));

    // What a field has no place for, one that others are beneath too, and what no field has.
    let unfit = |field: &str, entries: &[FdfEntry]| -> Vec<UnfitEntry> {
        let entries = entries.iter().map(|entry| UnfitEntry {
            field: field.to_owned(),
            entry: *entry,
        });
        entries.collect()
    };
    let action = "/A 43 0 R /AA << /E 43 0 R >>";
    let looks_like = "/AP << /N 40 0 R >> /IF << >>";
    for (entries, name, expected) in [
        (
            format!("/T (twice) /Opt [(a)] /RV (a) {looks_like}"),
            "twice",
            &[
                FdfEntry::Options,
                FdfEntry::RichText,
                FdfEntry::Looks,
                FdfEntry::IconFit,
            ][..],
        ),
        (
            "/T (agree) /Opt [(a)]".to_owned(),
            "agree",
            &[FdfEntry::Options],
        ),
        (
            "/T (size) /Opt [[(L) (/Helv 9 Tf 1 0 0 rg)] (XL)]".to_owned(),
            "size",
            &[FdfEntry::OptionAppearance],
        ),
        (
            format!("/T (person) /F 6 {action}"),
            "person",
            &[FdfEntry::WidgetFlags, FdfEntry::Action, FdfEntry::Events],
        ),
    ] {
        let (done, saved) = applied(&entries);
        assert_eq!(done.unfit, unfit(name, expected), "{entries}");
        for (number, key) in [
            (8, "Opt"),
            (8, "RV"),
            (9, "MK"),
            (13, "Opt"),
            (5, "F"),
            (5, "AA"),
        ] {
            assert_eq!(at(&saved, number, key), "null", "{entries}: {key}");
        }
    }
    let (done, _) = applied("/T (nobody) /Ff 1");
    assert_eq!(done.missing, ["nobody"]);
}

/// An embedded file stream of `data`, as an object of an FDF file.
fn embedded(number: u32, data: &[u8]) -> Vec<u8> {
    let stream = raw_stream("/Type /EmbeddedFile", data);
    let object = format!("{number} 0 obj\n").into_bytes();
    [object, stream, b"\nendobj\n".to_vec()].concat()
}

/// The names and the texts of the scripts of a document.
fn scripts(document: &Document) -> Vec<(String, String)> {
    let scripts = document.document_scripts().into_iter();
    let scripts = scripts.map(|it| match it.script {
        Script::Source(script) => (it.name, script),
        other => panic!("{}: {other:?}", it.name),
    });
    scripts.collect()
}

/// What a file says of itself and of the document (Tables 243 and 245) is read, and the scripts
/// that it has for the document are added to that: after its own, each under its name or the next
/// that is free, and once however often the file is applied.
#[test]
fn what_a_file_says_of_the_document_is_read() {
    let form = Document::open(every_kind()).expect("the form opens");
    let inner = fdf_of(b"/Fields [<< /T (a) /V (1) >>]", b"");
    let objects = [
        embedded(50, form.cos().bytes()),
        embedded(51, b"an update"),
        embedded(52, &inner),
        embedded(53, b"\x83 in a stream"),
        b"54 0 obj\n(var third = 3;)\nendobj\n".to_vec(),
    ];
    let file = whole(
        "/F << /Type /Filespec /F (form.pdf) /EF << /F 50 0 R >> >> /ID [(one) (two)] \
         /Status (Thank you) /Target (a frame) /Differences 51 0 R \
         /EmbeddedFDFs [<< /Type /Filespec /F (inner.fdf) /EF << /F 52 0 R >> >>] \
         /JavaScript << /Before (first) /After 53 0 R /AfterPermsReady (last) \
         /Doc [(own) (var own = 1;) /own (var other = 2;) (third) 54 0 R] >>",
        &objects.concat(),
    );
    assert_eq!(file.data.source.as_deref(), Some("form.pdf"));
    let document = file.document.as_ref().expect("the document is with it");
    assert_eq!(
        (document.name.as_str(), document.is_url),
        ("form.pdf", false)
    );
    let data = document.data.as_ref().expect("its bytes");
    assert!(data.read().expect("they are read") == form.cos().bytes());
    assert_eq!(data.checksum(), FileChecksum::Absent);
    let status = (file.status.as_deref(), file.target.as_deref());
    assert_eq!(status, (Some("Thank you"), Some("a frame")));
    let differences = file.differences.as_ref().expect("the updates");
    assert_eq!(differences.read().expect("they are read"), b"an update");
    let [within] = &file.embedded[..] else {
        panic!("{:?}", file.embedded);
    };
    assert_eq!(within.name, "inner.fdf");
    let within = within.data.as_ref().expect("it is within").read();
    let within = FdfFile::read(&within.expect("it is read")).expect("it is one");
    assert_eq!(within.data.fields[0].name, "a");
    let own = &file.scripts;
    assert_eq!(own.before.as_deref(), Some("first"));
    assert_eq!(own.after.as_deref(), Some("\u{2026} in a stream"));
    assert_eq!(own.after_permissions.as_deref(), Some("last"));

    // Which document it is for: by the identifiers of both.
    assert_eq!(file.is_for(&form), FdfMatch::Same);
    for (id, expected) in [
        ("/ID [(one) (three)]", FdfMatch::Changed),
        ("/ID [(two) (one)]", FdfMatch::Other),
        ("", FdfMatch::Unsaid),
    ] {
        assert_eq!(whole(id, b"").is_for(&form), expected, "{id}");
    }

    let named = |name: &str, script: &str| (name.to_owned(), script.to_owned());
    let expected = [
        named("own", "var own = 1;"),
        named("own 2", "var other = 2;"),
        named("third", "var third = 3;"),
    ];
    let mut editor = form.editor();
    file.apply(&mut editor).expect("it is applied");
    let once = saved("a form with scripts", &form, &editor);
    assert_eq!(scripts(&once), expected);
    let mut editor = once.editor();
    file.apply(&mut editor).expect("it is applied again");
    assert!(!editor.is_dirty());

    // With its actions taken out nothing of it is done by the document.
    let mut file = file;
    file.remove_actions();
    let mut editor = form.editor();
    file.apply(&mut editor).expect("it is applied");
    assert!(!editor.is_dirty());
    // A document that has no scripts yet is given its first.
    let blank = form_of(&["a"]);
    let mut editor = blank.editor();
    let file = whole("/JavaScript << /Doc [(b) (var b;) (a) (var a;)] >>", b"");
    file.apply(&mut editor).expect("it is applied");
    let expected = [named("a", "var a;"), named("b", "var b;")];
    assert_eq!(scripts(&saved("two scripts", &blank, &editor)), expected);
}

/// What is not as the tables have it is told, by the name of the entry and of the field, and
/// what stands beside it is read.
#[test]
fn what_is_none_of_an_entry_is_told() {
    let objects = b"43 0 obj\n<< /S /Named /N /NextPage >>\nendobj\n";
    let nothing = |what: &str, field: &str| FormDataWarning::Unreadable {
        what: what.to_owned(),
        field: field.to_owned(),
    };
    let part = |what: &str, field: &str| FormDataWarning::PartUnreadable {
        what: what.to_owned(),
        field: field.to_owned(),
    };
    for (entries, told) in [
        ("/F 5 /Status (ok)", vec![nothing("F", "")]),
        ("/ID [(one)] /Status (ok)", vec![nothing("ID", "")]),
        ("/ID [(one) 2] /Status (ok)", vec![nothing("ID", "")]),
        ("/Status (ok) /Target /a", vec![nothing("Target", "")]),
        (
            "/Differences (a) /Status (ok)",
            vec![nothing("Differences", "")],
        ),
        (
            "/EmbeddedFDFs 5 /Status (ok)",
            vec![nothing("EmbeddedFDFs", "")],
        ),
        (
            "/EmbeddedFDFs [5 (a.fdf)] /Status (ok)",
            vec![part("EmbeddedFDFs", "")],
        ),
        (
            "/JavaScript (a) /Status (ok)",
            vec![nothing("JavaScript", "")],
        ),
        (
            "/JavaScript << /Before 5 >> /Status (ok)",
            vec![part("JavaScript", "")],
        ),
        (
            "/JavaScript << /Else (a) >> /Status (ok)",
            vec![part("JavaScript", "")],
        ),
        (
            "/JavaScript << /Doc [(a)] >> /Status (ok)",
            vec![part("JavaScript", "")],
        ),
        (
            "/JavaScript << /Doc (a) >> /Status (ok)",
            vec![part("JavaScript", "")],
        ),
        (
            "/Fields [<< /T (a) /Ff (1) /V (b) >>] /Status (ok)",
            vec![nothing("Ff", "a")],
        ),
        (
            "/Fields [<< /T (a) /SetF 1.5 /V (b) >>] /Status (ok)",
            vec![nothing("SetF", "a")],
        ),
        (
            "/Fields [<< /T (a) /Opt 5 /V (b) >>] /Status (ok)",
            vec![nothing("Opt", "a")],
        ),
        (
            "/Fields [<< /T (a) /Opt [(b) [(c)]] /V (b) >>] /Status (ok)",
            vec![nothing("Opt", "a")],
        ),
        (
            "/Fields [<< /T (a) /RV 5 /V (b) >>] /Status (ok)",
            vec![nothing("RV", "a")],
        ),
        (
            "/Fields [<< /T (a) /AP << /N 43 0 R >> /V (b) >>] /Status (ok)",
            vec![nothing("AP", "a")],
        ),
        (
            "/Fields [<< /T (a) /AP << >> /V (b) >>] /Status (ok)",
            vec![nothing("AP", "a")],
        ),
        (
            "/Fields [<< /T (a) /IF << /A [2 0] >> /V (b) >>] /Status (ok)",
            vec![nothing("IF", "a")],
        ),
        (
            "/Fields [<< /T (a) /A 5 /V (b) >>] /Status (ok)",
            vec![nothing("A", "a")],
        ),
        (
            "/Fields [<< /T (a) /AA << /Zz 43 0 R >> /V (b) >>] /Status (ok)",
            vec![nothing("AA", "a")],
        ),
        (
            "/Fields [<< /T (a) /AA << /Zz 43 0 R /E 43 0 R >> /V (b) >>] /Status (ok)",
            vec![part("AA", "a")],
        ),
        (
            "/Fields [<< /T (a) /X 1 /V (b) >>] /Status (ok) /Thanks (you)",
            [("Thanks", ""), ("X", "a")]
                .map(|(what, field)| FormDataWarning::NotRead {
                    what: what.to_owned(),
                    field: field.to_owned(),
                })
                .into(),
        ),
        (
            "/Fields [<< /T (a) /APRef << >> /V (b) >>] /Status (ok)",
            vec![nothing("APRef", "a")],
        ),
        (
            "/Fields [<< /T (a) /APRef << /N << /Name (p) >> /D << /Name /p >> >> /V (b) >>] \
             /Status (ok)",
            vec![nothing("APRef", "a")],
        ),
        (
            "/Fields [<< /T (a) /APRef << /N << /Name (p) /X 1 >> >> /V (b) >>] /Status (ok)",
            vec![part("APRef", "a")],
        ),
        ("/Pages 5 /Status (ok)", vec![nothing("Pages", "")]),
        (
            "/Pages [5 << /Templates 5 >>] /Status (ok)",
            vec![nothing("Pages", "")],
        ),
        (
            "/Pages [<< /Templates [<< /TRef << /Name /p >> >>] >>] /Status (ok)",
            vec![nothing("Pages", "")],
        ),
        ("/Annots 5 /Status (ok)", vec![nothing("Annots", "")]),
        ("/Annots [5] /Status (ok)", vec![part("Annots", "")]),
        // Null is an entry that is not there (7.3.7).
        (
            "/F null /ID 99 0 R /Fields [<< /T (a) /A null /V (b) >>] /Status (ok)",
            vec![],
        ),
    ] {
        let file = FdfFile::read(&fdf_of(entries.as_bytes(), objects)).expect("it reads");
        assert_eq!(file.data.warnings, told, "{entries}");
        assert_eq!(file.status.as_deref(), Some("ok"), "{entries}");
        for field in &file.data.fields {
            assert_eq!(field.value, text("b"), "{entries}");
        }
    }
}

/// A file that a program makes is written with all that it has, of whichever documents that is,
/// reads as what it was made as, and says of which version it is.
#[test]
fn what_a_program_makes_reads_as_what_it_is() {
    let form = Document::open(every_kind()).expect("the form opens");
    let other = FdfFile::read(&fdf_of(
        b"/Fields [<< /T (a) /A << /S /Named /N /LastPage >> >>]",
        b"",
    ))
    .expect("it reads");
    let icon = FdfObject::new(&form, Object::Ref(ObjRef::new(30, 0)));
    assert!(std::ptr::eq(icon.document(), &*icon.shared_document()));
    let mut button = FdfField::new("go.now");
    button.flags = Some(FlagChange::To(65536));
    button.widget_flags = Some(FlagChange::By { set: 0, clear: 2 });
    button.looks = Some(ButtonLooks {
        normal: icon.clone(),
        rollover: None,
        down: Some(icon),
    });
    button.icon_fit = Some(IconFit {
        grows: false,
        whole: true,
        ..IconFit::default()
    });
    button.action = other.fields[0].action.clone();
    let action = button.action.clone().expect("an action");
    button.events = Some(vec![
        (FieldEvent::Enter, action.clone()),
        (FieldEvent::PageOpened, action),
    ]);
    let mut group = FdfField::new("go");
    group.flags = Some(FlagChange::By { set: 1, clear: 0 });
    let mut choice = FdfField::new("choice");
    let appearance = Some(b"/Helv 9 Tf".to_vec());
    choice.options = Some(vec![
        FdfOption::default(),
        FdfOption {
            text: "\u{6f22}".to_owned(),
            appearance,
        },
    ]);
    choice.rich_text = Some("<p>\u{e9}</p>".to_owned());
    let mut attached = FdfField::new("cv");
    let cv = FdfNamedFile::new("dir/\u{e9}.txt").with_data(b"a life".to_vec());
    attached.file = Some(cv);

    let value = |name: &str, value: FieldValue| FieldData {
        name: name.to_owned(),
        value,
    };
    let mut file = FdfFile::default();
    file.data.fields = vec![
        value(
            "choice",
            FieldValue::Many(vec!["a".to_owned(), "b".to_owned()]),
        ),
        value("cv", text("dir/\u{e9}.txt")),
        value("go.on", FieldValue::None),
    ];
    file.data.source = Some("https://example.org/form.pdf".to_owned());
    let mut document = FdfNamedFile::new("https://example.org/form.pdf");
    document.is_url = true;
    file.document = Some(document);
    file.fields = vec![choice, attached, group, button];
    file.id = Some([vec![0, 255], Vec::new()]);
    file.status = Some("\u{2026}".to_owned());
    file.target = Some("top".to_owned());
    file.differences = Some(FdfData::new(b"\nendstream in it".to_vec()));
    let embedded = FdfNamedFile::new("more.fdf").with_data(other.to_fdf());
    file.embedded = vec![embedded, FdfNamedFile::new("elsewhere.fdf")];
    file.scripts.before = Some("a".to_owned());
    file.scripts.after = Some("b".to_owned());
    file.scripts.after_permissions = Some("c".to_owned());
    file.scripts.document = vec![("\u{e9}".to_owned(), "d".to_owned())];

    let written = file.to_fdf();
    let read = FdfFile::read(&written).expect("it reads");
    // One of which no value is said is among the fields that are named without any.
    file.data.fields.push(value("go.now", FieldValue::None));
    let names = |file: &FdfFile| {
        let names = file.fields.iter().map(|field| field.name.clone());
        names.collect::<Vec<_>>()
    };
    assert_eq!(names(&read), ["choice", "cv", "go", "go.now"]);
    assert_eq!(read, file);
    assert_eq!(
        names(&FdfFile::read(&read.to_fdf()).expect("it reads")),
        names(&read)
    );
    let doc = tinker_pdf_cos::CosDocument::open(written).expect("it opens");
    let root = doc.catalog().expect("a catalogue");
    let version = doc.resolve_key(&root, doc.intern(b"Version"));
    let version = version.as_name().and_then(|name| doc.name_bytes(name));
    assert_eq!(version.as_deref(), Some(&b"1.7"[..]));
    // One that says no more than values is as it was.
    let mut plain = FdfFile::default();
    plain.data.fields = file.data.fields.clone();
    assert_eq!(plain.to_fdf(), plain.data.to_fdf());

    // What a file says of one name several times is one thing said of it when it is written.
    let twice = b"/Fields [<< /T (a) /Ff 3 /F 1 /V (1) >> << /T (a) /ClrFf 1 /SetF 2 /V (2) >>]";
    let twice = FdfFile::read(&fdf_of(twice, b"")).expect("it reads");
    let once = FdfFile::read(&twice.to_fdf()).expect("it reads");
    let mut said = FdfField::new("a");
    said.flags = Some(FlagChange::To(2));
    said.widget_flags = Some(FlagChange::To(3));
    assert_eq!(
        (twice.fields.len(), once.fields.as_slice()),
        (2, &[said][..])
    );
    assert_eq!(once.data, twice.data);
    assert_eq!(FdfFile::read(&once.to_fdf()).expect("it reads"), once);
}

/// All of a file is applied or nothing of it where a field refuses its value, and an import
/// takes of it what the form takes, and tells of the rest.
#[test]
fn a_value_that_is_refused_keeps_all_of_a_file_out() {
    let form = Document::open(every_kind()).expect("the form opens");
    let more = "/JavaScript << /Doc [(new) (var a;)] >>";
    let of = |fields: &str| whole(&format!("/Fields [{fields}] {more}"), b"");
    let before = form.editor().save(&WriteOptions::default());
    for (field, name, reason) in [
        ("<< /T (size) /V (XXL) >>", "size", FillError::ValueRefused),
        ("<< /T (go) /V (on) >>", "go", FillError::ValueRefused),
        ("<< /T (nobody) /V (a) >>", "nobody", FillError::NoSuchField),
        ("<< /T (person) /V (a) >>", "person", FillError::NoSuchField),
        // One that is read-only, and still is.
        (
            "<< /T (person.name) /SetFf 2 /V (a) >>",
            "person.name",
            FillError::ValueRefused,
        ),
        // One that is not among the options that the file has for it.
        (
            "<< /T (size) /Opt [(L)] /V (M) >>",
            "size",
            FillError::ValueRefused,
        ),
    ] {
        let file = of(&format!("<< /T (twice) /V (both) /F 6 /SetFf 2 >> {field}"));
        let mut editor = form.editor();
        let field_of_it = name.to_owned();
        let refused = FillRejection {
            field: field_of_it,
            reason,
        };
        let done = file.apply(&mut editor);
        assert_eq!(done, Err(FdfRejection::Field(refused.clone())), "{field}");
        assert!(!editor.is_dirty(), "{field}");
        assert!(editor.save(&WriteOptions::default()) == before, "{field}");

        let done = import_file(&mut editor, file.clone());
        let given = ObjRef::new(8, 0);
        assert_eq!(done.filled[0], given, "{field}");
        match (name, reason) {
            // What is read-only is so for the user.
            ("person.name", _) => {
                assert_eq!(done.filled, [given, ObjRef::new(6, 0)]);
                assert_eq!((done.refused, done.missing), (vec![], vec![]));
            }
            (_, FillError::NoSuchField) => {
                assert_eq!(
                    (done.refused, done.missing),
                    (vec![], vec![name.to_owned()])
                );
            }
            _ => assert_eq!((done.refused, done.missing), (vec![refused], vec![])),
        }
        assert_eq!(done.file, file);
        let saved = saved("an import", &form, &editor);
        assert_eq!(
            (at(&saved, 8, "Ff"), at(&saved, 9, "F")),
            ("2".into(), "6".into())
        );
        assert_eq!(scripts(&saved).len(), 2, "{field}");
    }
}

/// A document of two pages, with a button and a field to fill in on the first, of which the
/// second is shown under the name `LEGAL`; and three that are not shown: `ORDER`, with a field of
/// each kind that an FDF file says something of, `SEAL`, and one whose name is not ASCII. Each
/// draws a square of its own colour.
fn with_templates() -> Document {
    let square = |colour: &str, x: u32, y: u32| {
        raw_stream("", format!("{colour} rg {x} {y} 30 30 re f").as_bytes())
    };
    let look = |state: &str| format!("/AP << /N << /Off 21 0 R /{state} 21 0 R >> >> /AS /Off");
    let place = |x: u32, y: u32| {
        let (x1, y1) = (x + 20, y + 8);
        format!("/Type /Annot /Subtype /Widget /F 4 /Rect [{x} {y} {x1} {y1}]")
    };
    let template = "/Type /Template /Resources << >>";
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R /Names << /Pages << /Names [(LEGAL) 4 0 R] >> \
         /Templates << /Names [(ORDER) 5 0 R (SEAL) 6 0 R <FEFF00E9> 8 0 R] >> >> \
         /AcroForm << /DA (/Helv 5 Tf 0 g) /DR << /Font << /Helv 7 0 R >> >> /Fields [10 0 R \
         11 0 R 12 0 R 13 0 R 14 0 R 15 0 R 17 0 R 18 0 R] >> >>"
            .to_owned(),
        "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 /MediaBox [0 0 100 100] >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /Resources << >> /Annots [10 0 R 11 0 R] >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /Resources << >> /Contents 22 0 R /Rotate 90 >>".to_owned(),
        format!(
            "<< {template} /MediaBox [0 0 100 100] /Contents 23 0 R \
             /Annots [12 0 R 13 0 R 16 0 R 17 0 R 18 0 R] >>"
        ),
        format!("<< {template} /MediaBox [0 0 60 80] /Contents 24 0 R /Annots [14 0 R] >>"),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
        format!("<< {template} /MediaBox [0 0 10 10] >>"),
        "null".to_owned(),
        // 10 and 11: on the first page.
        format!(
            "<< /T (go) /FT /Btn /Ff 65536 /AP << /N 21 0 R >> {} >>",
            place(5, 5)
        ),
        format!("<< /T (total) /FT /Tx {} >>", place(5, 20)),
        // 12 to 18: on the templates.
        format!("<< /T (item) /FT /Tx /Ff 1 /V (none) {} >>", place(5, 5)),
        format!("<< /T (agree) /FT /Btn {} {} >>", look("Yes"), place(35, 5)),
        format!("<< /T (by) /FT /Tx {} >>", place(5, 20)),
        "<< /T (line) /FT /Tx /Kids [16 0 R] >>".to_owned(),
        format!("<< /Parent 15 0 R /T (count) {} >>", place(35, 20)),
        format!(
            "<< /T (size) /FT /Ch /Ff 131072 /Opt [(S) (M)] {} >>",
            place(65, 45)
        ),
        format!(
            "<< /T (press) /FT /Btn /Ff 65536 /AP << /N 21 0 R >> {} >>",
            place(65, 60)
        ),
        "null".to_owned(),
        "null".to_owned(),
    ];
    let mut objects: Vec<Vec<u8>> = objects.into_iter().map(String::into_bytes).collect();
    let form = "/Type /XObject /Subtype /Form /BBox [0 0 20 8]";
    objects.push(raw_stream(form, b"0.5 g 0 0 20 8 re f"));
    objects.push(square("1 0 0", 65, 5));
    objects.push(square("0 1 0", 5, 65));
    objects.push(square("0 0 1", 25, 45));
    Document::open(raw_pdf(&objects)).expect("the form opens")
}

/// What the fields of a document are called, each with its value.
fn values_of(document: &Document) -> Vec<(String, FieldValue)> {
    let fields = document.form_fields().into_iter();
    fields.map(|field| (field.name, field.value)).collect()
}

/// The fields of a document, each with its value.
fn values(fields: &[Field]) -> Vec<(&str, FieldValue)> {
    let fields = fields.iter();
    let fields = fields.map(|field| (field.name.as_str(), field.value.clone()));
    fields.collect()
}

/// The objects that the pages of a file have here: what is said of the fields of `ORDER`, of the
/// one of `SEAL`, and of the one that is on neither.
const OF_THE_TEMPLATES: &str = "\
    50 0 obj\n<< /T (item) /V (Pen) >>\nendobj\n\
    51 0 obj\n<< /T (agree) /V /Yes >>\nendobj\n\
    52 0 obj\n<< /T (line) /SetFf 2 /Kids [<< /T (count) /V (7) >>] >>\nendobj\n\
    53 0 obj\n<< /T (size) /Opt [(L)] /V (L) >>\nendobj\n\
    54 0 obj\n<< /T (press) /F 6 /A << /S /Named /N /NextPage >> >>\nendobj\n\
    55 0 obj\n<< /T (by) /V (Ada) >>\nendobj\n\
    56 0 obj\n<< /T (total) /V (9) >>\nendobj\n";

/// A page of a file is one page of the document, whichever templates it has: they are drawn one
/// over the other, each with its fields, which have names of their own there and what the file
/// has for them. Where they are not renamed the fields of those names have it, on the template
/// and wherever else they are.
#[test]
fn a_page_of_the_file_is_made_of_its_templates() {
    let form = with_templates();
    let file = whole(
        "/Pages [<< /Templates [<< /TRef << /Name (ORDER) >> /Fields [50 0 R 51 0 R 52 0 R \
         53 0 R 54 0 R] >> << /TRef << /Name (SEAL) >> /Fields [55 0 R] /Rename true >> \
         << /TRef << /Name (LEGAL) >> >>] /Info << /About (it) >> >> << /Templates [<< /TRef \
         << /Name (ORDER) >> /Rename false /Fields [51 0 R 52 0 R 56 0 R] >>] >>]",
        OF_THE_TEMPLATES.as_bytes(),
    );
    let [first, second] = &file.pages[..] else {
        panic!("{:?}", file.pages);
    };
    assert_eq!(first.templates.len(), 3);
    let info = first.info.as_ref().expect("what the file has for the page");
    let about = info
        .value()
        .as_dict()
        .and_then(|dict| dict.iter().next().cloned());
    assert_eq!(
        about.map(|(_, value)| value.as_string().cloned().expect("a string").bytes),
        Some(b"it".to_vec())
    );
    assert!(first.templates[1].is_renamed && !second.templates[0].is_renamed);

    let mut editor = form.editor();
    let done = file.apply(&mut editor).expect("it is applied");
    assert_eq!(
        (&done.missing, &done.unfit, &done.unplaced),
        (&vec![], &vec![], &vec![])
    );
    let pages = editor.page_refs();
    assert_eq!(pages.len(), 4);
    let added: Vec<_> = done
        .pages
        .iter()
        .map(|page| (page.index, page.page))
        .collect();
    assert_eq!(added, [(0, pages[2]), (1, pages[3])]);
    let prefixes: Vec<Vec<&str>> = done
        .pages
        .iter()
        .map(|page| {
            page.templates
                .iter()
                .map(|template| &*template.prefix)
                .collect()
        })
        .collect();
    assert_eq!(prefixes, [vec!["P3.ORDER_0.", "P3.SEAL_1.", ""], vec![""]]);
    assert_eq!(
        done.pages[0].templates[0].field_name("line.count"),
        "P3.ORDER_0.line.count"
    );
    assert_eq!(
        done.pages[1].templates[0].field_name("line.count"),
        "line.count"
    );

    let saved = saved("pages of templates", &form, &editor);
    let fields = saved.form_fields();
    let state = |state: &str| FieldValue::State(state.to_owned());
    assert_eq!(
        values(&fields),
        [
            ("go", FieldValue::None),
            ("total", text("9")),
            ("item", text("none")),
            ("agree", state("Yes")),
            ("by", FieldValue::None),
            ("line.count", text("7")),
            ("size", FieldValue::None),
            ("press", FieldValue::None),
            ("P3.ORDER_0.item", text("Pen")),
            ("P3.ORDER_0.agree", state("Yes")),
            ("P3.ORDER_0.line.count", text("7")),
            ("P3.ORDER_0.size", text("L")),
            ("P3.ORDER_0.press", FieldValue::None),
            ("P3.SEAL_1.by", text("Ada")),
        ]
    );
    let field = |name: &str| fields.iter().find(|field| field.name == name).expect(name);
    // A page has further widgets of the fields that keep their names, and the template its own.
    for (name, widgets) in [("item", 2), ("line.count", 2), ("P3.ORDER_0.item", 1)] {
        assert_eq!(field(name).widgets.len(), widgets, "{name}");
    }
    let agree = &field("agree").widgets;
    let states: Vec<String> = agree.iter().map(|it| at(&saved, it.num, "AS")).collect();
    assert_eq!(states, ["/Yes", "/Yes"]);
    // What the file says of the field that some are beneath is so for them.
    for name in ["line.count", "P3.ORDER_0.line.count"] {
        assert_eq!(field(name).flags, 2, "{name}");
    }
    let sizes =
        ["size", "P3.ORDER_0.size"].map(|name| at(&saved, field(name).reference.num, "Opt"));
    assert_eq!(sizes, ["[(S) (M)]", "[(L)]"]);
    let [press, own] = ["P3.ORDER_0.press", "press"].map(|name| field(name).widgets[0].num);
    assert_eq!(at(&saved, press, "A"), "<</S /Named/N /NextPage>>");
    let flags = [press, own].map(|widget| at(&saved, widget, "F"));
    assert_eq!(flags, ["6", "4"]);

    // The size is the first one's, and what each draws is where it draws it.
    let page = saved.page(2).expect("the first of the pages");
    let drawn = page.render(&RenderOptions::default());
    assert_eq!((drawn.width, drawn.height), (100, 100));
    let (green, blue, red) = ((0, 255, 0), (0, 0, 255), (255, 0, 0));
    for (x, y, colour) in [
        (10, 10, green),
        // Over the first of them.
        (30, 30, blue),
        (50, 50, blue),
        // One that is shown turned is here in the space of the page.
        (80, 80, red),
        (95, 5, (255, 255, 255)),
    ] {
        assert_eq!(pixel(&drawn, x, y), colour, "{x}, {y}");
    }
    let page = saved.page(3).expect("the second of the pages");
    let drawn = page.render(&RenderOptions::default());
    assert_eq!(
        (pixel(&drawn, 10, 10), pixel(&drawn, 50, 50)),
        (green, (255, 255, 255))
    );
}

/// A page is read as far as it is one, and what of it is not is told as a part of them all: a
/// template that says of no page that it is it is left out, and so is a page without any.
#[test]
fn a_page_is_read_as_far_as_it_is_one() {
    let named = "/TRef << /Name (p) >>";
    let one = format!("<< {named} >>");
    for (pages, templates, is_all) in [
        (String::new(), &[][..], true),
        (format!("<< /Templates [{one}] >>"), &[1], true),
        (
            format!("<< /Templates [{one} {one}] /Info << >> >>"),
            &[2],
            true,
        ),
        (
            format!("<< /Templates [{one}] /Info null /X null >>"),
            &[1],
            true,
        ),
        (
            format!("<< /Templates [{one} 5 {one} << >>] >>"),
            &[2],
            false,
        ),
        (
            format!("<< /Templates [{one}] >> 5 << /Templates [] >>"),
            &[1],
            false,
        ),
        (format!("<< /Templates [{one}] /Info 5 >>"), &[1], false),
        (format!("<< /Templates [{one}] /X 1 >>"), &[1], false),
        (
            format!("<< /Templates [<< {named} /X 1 >>] >>"),
            &[1],
            false,
        ),
        (
            format!("<< /Templates [<< {named} /Rename 1 >>] >>"),
            &[1],
            false,
        ),
        (
            format!("<< /Templates [<< {named} /Fields 5 >>] >>"),
            &[1],
            false,
        ),
        (
            "<< /Templates [<< /TRef << /Name (p) /X 1 >> >>] >>".to_owned(),
            &[1],
            false,
        ),
        // Which file it is in is not known, so that it is no page of the document.
        (
            format!("<< /Templates [<< /TRef << /Name (p) /F 5 >> >> {one}] >>"),
            &[1],
            false,
        ),
    ] {
        let bytes = fdf_of(format!("/Pages [{pages}] /Status (ok)").as_bytes(), b"");
        let file = FdfFile::read(&bytes).expect("it reads");
        let read: Vec<usize> = file.pages.iter().map(|page| page.templates.len()).collect();
        assert_eq!(read, templates, "{pages}");
        let part = FormDataWarning::PartUnreadable {
            what: "Pages".to_owned(),
            field: String::new(),
        };
        let told = if is_all { vec![] } else { vec![part] };
        assert_eq!(file.data.warnings, told, "{pages}");
        assert_eq!(file.status.as_deref(), Some("ok"));
        let again = FdfFile::read(&file.to_fdf()).expect("it reads");
        assert_eq!(again.pages, file.pages, "{pages}");
        // `read_fdf` has no place for a page.
        let told = read_fdf(&bytes).expect("it reads").warnings;
        assert!(told.iter().any(|it| it.to_string() == "Pages is not read"));
    }
    // What is not read of the fields of one is told as of those of the file.
    let fields = "/Fields [<< /T (a) /X 1 /V (1) >> << /V (2) >>]";
    let bytes = format!("/Pages [<< /Templates [<< {named} {fields} >>] >>]");
    let file = FdfFile::read(&fdf_of(bytes.as_bytes(), b"")).expect("it reads");
    let not_read = FormDataWarning::NotRead {
        what: "X".to_owned(),
        field: "a".to_owned(),
    };
    assert_eq!(file.data.warnings, [not_read, FormDataWarning::Unnamed]);
    let value = FieldData {
        name: "a".to_owned(),
        value: text("1"),
    };
    assert_eq!(file.pages[0].templates[0].values, [value]);
    assert_eq!((file.data.fields, file.fields), (vec![], vec![]));
}

/// A named page is what a button looks like, drawn as it is shown and once for all that it is
/// the look of; `/AP` counts where both are there; and one that is not there is told of, and the
/// button is as it was where that is the look it needs.
#[test]
fn a_button_looks_like_a_page() {
    let form = with_templates();
    let looks = raw_stream("/Type /XObject /Subtype /Form /BBox [0 0 9 9]", b"1 g");
    let looks = [b"40 0 obj\n", &looks[..], b"\nendobj\n"].concat();
    let page = |name: &str| format!("<< /Name ({name}) >>");
    let of = |entries: &str| {
        let file = whole(&format!("/Fields [<< {entries} >>]"), &looks);
        let mut editor = form.editor();
        let done = file.apply(&mut editor).expect(entries);
        (done, saved(entries, &form, &editor))
    };
    let pages = format!(
        "/APRef << /N {} /R {} /D {0} >>",
        page("LEGAL"),
        page("SEAL")
    );
    let (done, document) = of(&format!("/T (go) {pages}"));
    assert_eq!((done.unplaced, done.unfit), (vec![], vec![]));
    assert_eq!(done.changed, [ObjRef::new(10, 0)]);
    let normal = at(&document, 10, "AP");
    let (legal, down) = (drawn(&document, 10, "AP/N"), drawn(&document, 10, "AP/D"));
    assert!(
        legal.contains("1 0 0 rg 65 5 30 30 re f") && legal == down,
        "{legal}"
    );
    assert!(drawn(&document, 10, "AP/R").contains("0 0 1 rg"));
    let [first, last] = ["/N ", "/D "].map(|key| {
        normal
            .split_once(key)
            .expect(key)
            .1
            .split_once(" 0")
            .expect("a number")
            .0
    });
    assert_eq!(first, last);
    // It is turned as the page is, whose box it has.
    let look: u32 = first.parse().expect("a number");
    assert_eq!(at(&document, look, "BBox"), "[0 0 100 100]");
    assert_eq!(at(&document, look, "Matrix"), "[0 -1 1 0 0 100]");
    let picture = document
        .page(0)
        .expect("a page")
        .render(&RenderOptions::default());
    // The widget is 20 by 8 at (5, 5), and the square is at its lower left as the page is shown.
    assert_eq!(pixel(&picture, 7, 93), (255, 0, 0));

    let (done, document) = of(&format!("/T (go) /AP << /N 40 0 R >> {pages}"));
    assert_eq!(done.unplaced, []);
    assert_eq!(
        (drawn(&document, 10, "AP/N"), at(&document, 10, "AP/R")),
        ("1 g".into(), "null".into())
    );

    let lost = |name: &str, reason: PageError, page: &UnplacedPage| {
        let place = PagePlace::Button {
            field: "go".to_owned(),
        };
        assert_eq!(
            (&page.name[..], &page.place, &page.reason),
            (name.as_bytes(), &place, &reason)
        );
    };
    // The others are there without one of them, and nothing is without the first.
    let (done, document) = of(&format!(
        "/T (go) /APRef << /N {} /D {} >>",
        page("SEAL"),
        page("NONE")
    ));
    let [no] = &done.unplaced[..] else {
        panic!("{:?}", done.unplaced)
    };
    lost("NONE", PageError::NoSuchPage, no);
    assert!(drawn(&document, 10, "AP/N").contains("0 0 1 rg"));
    assert_eq!(at(&document, 10, "AP/D"), "null");
    let elsewhere = "<< /Name (SEAL) /F (other.pdf) >>";
    let (done, document) = of(&format!(
        "/T (go) /F 6 /APRef << /N {elsewhere} /D {} >>",
        page("SEAL")
    ));
    let [no] = &done.unplaced[..] else {
        panic!("{:?}", done.unplaced)
    };
    let file = "other.pdf".to_owned();
    lost("SEAL", PageError::NoSuchFile { file }, no);
    assert_eq!(drawn(&document, 10, "AP/N"), "0.5 g 0 0 20 8 re f");
    assert_eq!(at(&document, 10, "F"), "6");
    // What is no button has no place for them.
    let (done, _) = of(&format!("/T (total) {pages}"));
    let unfit = UnfitEntry {
        field: "total".to_owned(),
        entry: FdfEntry::Looks,
    };
    assert_eq!((done.unfit, done.unplaced), (vec![unfit], vec![]));
}

/// A field that is to keep its name and cannot, since something else has it, takes what the file
/// says of it under the name that it has on the page, and so does what it is beneath there; what
/// is beside it takes it under the name that it kept.
#[test]
fn a_field_that_cannot_keep_its_name_takes_what_is_said_of_it() {
    let place = "/Type /Annot /Subtype /Widget /F 4 /Rect [5 5 25 13]";
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R /Names << /Templates << /Names [(T) 4 0 R] >> >> \
         /AcroForm << /DA (/Helv 5 Tf 0 g) /DR << /Font << /Helv 7 0 R >> >> /Fields [5 0 R] \
         >> >>"
            .to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 100 100] >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /Resources << >> /Annots [6 0 R] >>".to_owned(),
        // None of its fields is one of the form.
        "<< /Type /Template /MediaBox [0 0 100 100] /Resources << >> /Annots [9 0 R 10 0 R] >>"
            .to_owned(),
        "<< /T (line) /Kids [6 0 R] >>".to_owned(),
        format!("<< /Parent 5 0 R /T (count) /FT /Tx {place} >>"),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
        "<< /T (line) /Kids [9 0 R 10 0 R] >>".to_owned(),
        format!(
            "<< /Parent 8 0 R /T (count) /FT /Btn /AP << /N << /Off 11 0 R /Yes 11 0 R >> >> \
             /AS /Off {place} >>"
        ),
        format!("<< /Parent 8 0 R /T (note) /FT /Tx {place} >>"),
    ];
    let mut objects: Vec<Vec<u8>> = objects.into_iter().map(String::into_bytes).collect();
    let form = "/Type /XObject /Subtype /Form /BBox [0 0 20 8]";
    objects.push(raw_stream(form, b"0.5 g 0 0 20 8 re f"));
    let form = Document::open(raw_pdf(&objects)).expect("the form opens");
    let file = whole(
        "/Pages [<< /Templates [<< /TRef << /Name (T) >> /Rename false /Fields [50 0 R] >>] >>]",
        b"50 0 obj\n<< /T (line) /SetFf 2 /Kids [<< /T (count) /V /Yes >> \
          << /T (note) /V (so) >>] >>\nendobj\n",
    );
    let mut editor = form.editor();
    let done = file.apply(&mut editor).expect("it is applied");
    let [template] = &done.pages[0].templates[..] else {
        panic!("{:?}", done.pages);
    };
    let moved: Vec<&str> = template.moved.iter().map(String::as_str).collect();
    assert_eq!((&*template.prefix, moved), ("P2.T_0.", vec!["line.count"]));
    assert_eq!(template.field_name("line.count"), "P2.T_0.line.count");
    assert_eq!(done.missing, Vec::<String>::new());
    let saved = saved("a form with a page", &form, &editor);
    let fields = saved.form_fields();
    let fields: Vec<_> = fields
        .iter()
        .map(|field| (field.name.as_str(), field.value.clone(), field.flags))
        .collect();
    let ticked = FieldValue::State("Yes".to_owned());
    assert_eq!(
        fields,
        [
            ("line.count", FieldValue::None, 2),
            ("line.note", text("so"), 2),
            ("P2.T_0.line.count", ticked, 2),
        ]
    );
}

/// A page is found by its name as text too, and in the document that the FDF file says it is
/// for. One that cannot be made has all of the file refused, where an import has the rest of it.
#[test]
fn a_page_that_cannot_be_made_is_told() {
    let form = with_templates();
    let of = |page: &str| format!("/Pages [<< /Templates [<< /TRef << {page} >> >>] >>]");
    for entries in [
        of("/Name <E9>"),
        of("/Name (LEGAL)"),
        format!("/F (a.pdf) {}", of("/Name (SEAL) /F (a.pdf)")),
        format!(
            "/F << /FS /URL /F (http://a.org/a.pdf) >> {}",
            of("/Name (SEAL) /F << /FS /URL /F (http://a.org/a.pdf) >>")
        ),
    ] {
        let mut editor = form.editor();
        let done = whole(&entries, b"").apply(&mut editor).expect(&entries);
        assert_eq!((done.pages.len(), editor.page_count()), (1, 3), "{entries}");
        saved(&entries, &form, &editor);
    }

    let fields = "/Fields [<< /T (item) /V (Pen) >> << /T (total) /V (3) >>]";
    let made = "<< /TRef << /Name (SEAL) >> /Fields [<< /T (by) /V (Ada) >>] >>";
    let file = |name: &str| PageError::NoSuchFile {
        file: name.to_owned(),
    };
    for (template, name, reason) in [
        ("/Name (NONE)", "NONE", PageError::NoSuchPage),
        ("/Name (ORDER) /F (b.pdf)", "ORDER", file("b.pdf")),
        // A path that is called as the URL of the document is.
        (
            "/Name (ORDER) /F (http://a.org/a.pdf)",
            "ORDER",
            file("http://a.org/a.pdf"),
        ),
    ] {
        let file = whole(
            &format!(
                "/F << /FS /URL /F (http://a.org/a.pdf) >> /Pages [<< /Templates [<< /TRef << {template} >> {fields} >> \
                 {made}] >> << /Templates [<< /TRef << {template} >> >>] >>]"
            ),
            b"",
        );
        let unplaced = |page: usize, no: &UnplacedPage| {
            let place = PagePlace::Page { page, template: 0 };
            assert_eq!(
                (&no.name[..], &no.place, &no.reason),
                (name.as_bytes(), &place, &reason)
            );
        };
        let mut editor = form.editor();
        match file.apply(&mut editor) {
            Err(FdfRejection::Page(no)) => unplaced(0, &no),
            done => panic!("{template}: {done:?}"),
        }
        assert!(!editor.is_dirty());

        // The template that is there has the place that it has in the file, and a page that is
        // left with none is not there.
        let done = import_file(&mut editor, file);
        let [first, second] = &done.unplaced[..] else {
            panic!("{:?}", done.unplaced);
        };
        unplaced(0, first);
        unplaced(1, second);
        assert_eq!((done.pages.len(), editor.page_count()), (1, 3));
        let [on_it] = &done.pages[0].templates[..] else {
            panic!("{:?}", done.pages);
        };
        assert_eq!((on_it.index, &*on_it.prefix), (1, "P3.SEAL_1."));
        // What the file has for the fields of the other is not for those of the document.
        assert_eq!((done.missing, done.refused), (vec![], vec![]));
        let saved = saved(template, &form, &editor);
        let fields = saved.form_fields();
        let value = |name: &str| {
            fields
                .iter()
                .find(|field| field.name == name)
                .map(|field| field.value.clone())
        };
        assert_eq!(value("total"), Some(FieldValue::None));
        assert_eq!(value("P3.SEAL_1.by"), Some(text("Ada")));
    }

    // Under a name that is one of a field to fill in there can be none.
    let mut editor = form.editor();
    let rect = Rect {
        x0: 5.0,
        y0: 40.0,
        x1: 25.0,
        y1: 48.0,
    };
    let kind = NewFieldKind::Text {
        page: 0,
        rect,
        value: None,
        max_len: None,
    };
    editor
        .add_field(&NewField::new("P3", kind))
        .expect("a field is made");
    let taken = editor.fields().len();
    let file = whole(&of("/Name (SEAL)"), b"");
    let no = file
        .apply(&mut editor)
        .expect_err("its fields have no place");
    let reason = PageError::NameTaken {
        field: "P3".to_owned(),
    };
    assert!(
        matches!(&no, FdfRejection::Page(page) if page.reason == reason),
        "{no:?}"
    );
    assert_eq!((editor.fields().len(), editor.page_count()), (taken, 2));

    // A field that keeps its name is the one that the document has, which is read-only: one that
    // is made for the page is not until the page is there.
    for (rename, is_refused) in [("true", false), ("false", true)] {
        let page = format!(
            "<< /TRef << /Name (ORDER) >> /Rename {rename} /Fields [<< /T (item) /V (Pen) >>] >>"
        );
        let bytes = fdf_of(
            format!("/Pages [<< /Templates [{page}] >>]").as_bytes(),
            b"",
        );
        let file = FdfFile::read(&bytes).expect("it reads");
        let done = file.apply(&mut form.editor());
        let no = FillRejection {
            field: "item".to_owned(),
            reason: FillError::ValueRefused,
        };
        match done {
            Ok(done) => assert!(!is_refused && done.filled.len() == 1, "{rename}"),
            Err(refused) => {
                assert!(is_refused, "{rename}");
                assert_eq!(refused, FdfRejection::Field(no));
            }
        }
        let done = import_file(&mut form.editor(), file);
        assert_eq!((done.filled.len(), done.refused.len()), (1, 0), "{rename}");
    }

    // A value for a field that the template has not, whatever the document has by that name.
    for (template, name) in [("SEAL", "P3.SEAL_0.total"), ("LEGAL", "total")] {
        let file = whole(&format!("/Pages [<< /Templates [<< /TRef << /Name ({template}) >> /Fields [<< /T (total) /V (3) >>] >>] >>]"), b"");
        let mut editor = form.editor();
        let field = name.to_owned();
        let no = FillRejection {
            field,
            reason: FillError::NoSuchField,
        };
        assert_eq!(file.apply(&mut editor), Err(FdfRejection::Field(no)));
        let done = import_file(&mut editor, file);
        assert_eq!(
            (&done.missing[..], done.filled.len(), done.pages.len()),
            (&[name.to_owned()][..], 0, 1)
        );
    }
}

/// The entries of the FDF dictionary and of what is in it, each by its table.
const TABLES: [(u32, &str); 8] = [
    (
        243,
        "F ID Fields Status Pages Encoding Annots Differences Target EmbeddedFDFs JavaScript",
    ),
    (245, "Before After AfterPermsReady Doc"),
    (
        246,
        "Kids T V Ff SetFf ClrFf F SetF ClrF AP APRef IF Opt A AA RV",
    ),
    (247, "SW S A FB"),
    (248, "Templates Info"),
    (249, "TRef Fields Rename"),
    (250, "Name F"),
    (251, "Page"),
];

/// Every entry that the tables have is read, and what each says of the form is so once the file
/// is applied.
#[test]
fn every_key_reads_and_applies() {
    let form = with_templates();
    let look = raw_stream("/Type /XObject /Subtype /Form /BBox [0 0 9 9]", b"1 g");
    let objects = [
        b"40 0 obj\n",
        &look[..],
        b"\nendobj\n43 0 obj\n<< /S /Named /N /NextPage >>\nendobj\n",
        &embedded(51, b"an update"),
    ]
    .concat();
    let next = "<</S /Named/N /NextPage>>";
    // What a file has for the fields of a document, and what it has pages for go in two.
    let of_fields = "/F (form.pdf) /ID [(one) (two)] /Encoding /utf_8 /Status (Done) \
        /Target (top) /Differences 51 0 R /EmbeddedFDFs [(more.fdf)] /JavaScript << \
        /Before (b) /After (a) /AfterPermsReady (p) /Doc [(name) (var x;)] >> /Fields [\
        << /T (go) /SetFf 2 /ClrFf 1 /SetF 2 /ClrF 4 /AP << /N 40 0 R /R 40 0 R /D 40 0 R >> \
        /IF << /SW /B /S /A /A [0 1] /FB true >> /A 43 0 R /AA << /E 43 0 R >> >> \
        << /T (press) /Ff 65537 /F 6 /APRef << /N << /Name (SEAL) /F (form.pdf) >> \
        /R << /Name (LEGAL) >> /D << /Name (ORDER) >> >> >> \
        << /T (size) /Opt [(L) (XL)] /V (XL) >> \
        << /T (line) /Kids [<< /T (count) /SetFf 33554432 /RV (<p>so</p>) /V (so) >>] >>]";
    let of_pages = "/Pages [<< /Templates [<< /TRef << /Name (SEAL) /F (form.pdf) >> \
        /Fields [<< /T (by) /V (Ada) >>] >> << /TRef << /Name (ORDER) >> /Rename false \
        /Fields [<< /T (total) /V (9) >>] >>] /Info << /About (it) >> >>] /F (form.pdf) \
        /Annots [<< /Subtype /Square /Page 2 /Rect [9 9 30 30] /Contents (new) >> \
        << /Subtype /Text /Page 0 /Rect [40 40 60 60] /Contents (old) >>]";
    let all = [of_fields, of_pages].concat();
    for (table, keys) in TABLES {
        for key in keys.split(' ') {
            assert!(all.contains(&format!("/{key} ")), "Table {table}, {key}");
        }
    }
    let file = whole(of_fields, &objects);
    assert_eq!(file.data.source.as_deref(), Some("form.pdf"));
    assert_eq!(file.id, Some([b"one".to_vec(), b"two".to_vec()]));
    let said = [
        &file.status,
        &file.target,
        &file.scripts.before,
        &file.scripts.after,
    ];
    let said = said.map(|said| said.as_deref().unwrap_or_default());
    assert_eq!(said, ["Done", "top", "b", "a"]);
    assert_eq!(file.scripts.after_permissions.as_deref(), Some("p"));
    let update = file
        .differences
        .as_ref()
        .map(|update| update.read().expect("it is read"));
    assert_eq!(update.as_deref(), Some(&b"an update"[..]));
    assert_eq!(file.embedded, [FdfNamedFile::new("more.fdf")]);
    let mut editor = form.editor();
    let done = file.apply(&mut editor).expect("it is applied");
    assert_eq!(
        (done.missing, done.unfit, done.unplaced),
        (vec![], vec![], vec![])
    );
    let document = saved("a form with all that a file says", &form, &editor);
    assert_eq!(
        scripts(&document),
        [("name".to_owned(), "var x;".to_owned())]
    );
    for (number, path, value) in [
        (10, "Ff", "65538"),
        (10, "F", "2"),
        (10, "MK/IF", "<</SW /B/S /A/A [0 1]/FB true>>"),
        (10, "A", next),
        (10, "AA/E", next),
        (18, "Ff", "65537"),
        (18, "F", "6"),
        (17, "Opt", "[(L) (XL)]"),
        (17, "V", "(XL)"),
        (16, "Ff", "33554432"),
        (16, "V", "(so)"),
        (16, "RV", "(<p>so</p>)"),
        (15, "Ff", "null"),
    ] {
        assert_eq!(at(&document, number, path), value, "{number}, {path}");
    }
    for (number, path, content) in [
        (10, "AP/N", "1 g"),
        (10, "AP/R", "1 g"),
        (10, "AP/D", "1 g"),
        (18, "AP/N", "0 0 1 rg"),
        (18, "AP/R", "1 0 0 rg"),
        (18, "AP/D", "0 1 0 rg"),
    ] {
        let drawn = drawn(&document, number, path);
        assert!(drawn.contains(content), "{number}, {path}: {drawn}");
    }

    let file = whole(of_pages, &objects);
    assert!(file.pages[0].info.is_some());
    let mut editor = form.editor();
    let done = file.apply(&mut editor).expect("it is applied");
    assert_eq!(
        (done.missing, done.unfit, done.unplaced),
        (vec![], vec![], vec![])
    );
    let document = saved("a form with the pages of a file", &form, &editor);
    assert_eq!(document.page_count(), 3);
    let fields = document.form_fields();
    let values = values(&fields);
    assert_eq!(values.last(), Some(&("P3.SEAL_0.by", text("Ada"))));
    assert!(values.contains(&("total", text("9"))));
    let item = fields.iter().find(|field| field.name == "item");
    assert_eq!(item.map(|item| item.widgets.len()), Some(2));
    // One of the annotations is on the page that is of the file.
    let became = done.annotations.iter().map(|one| (one.outcome, one.onto));
    let added = ImportOutcome::Added;
    assert_eq!(
        became.collect::<Vec<_>>(),
        [(added, Some(2)), (added, Some(0))]
    );
    for (page, kind, says) in [
        (2, AnnotationKind::Square, "new"),
        (0, AnnotationKind::Text, "old"),
    ] {
        let page = document.page(page).expect("the page");
        let last = page.annotations().pop().expect("an annotation");
        assert_eq!((last.kind, last.contents.as_deref()), (kind, Some(says)));
    }
}

/// What a submission of the form sends as FDF (12.7.5.2) reads as all that it says, and goes
/// into another copy of the form.
#[test]
fn what_is_submitted_goes_into_another_copy() {
    let form = Document::open(every_kind()).expect("the form opens");
    let mut editor = form.editor();
    let given = editor.fill_field("twice", "both").expect("it is filled in");
    assert_eq!(given, []);
    let read = |path: &str| Some(format!("what is in {path}").into_bytes());
    let listed = ["twice", "go", "cv"].map(|name| ActionTarget::Field(name.to_owned()));
    let action = SubmitForm {
        url: Some("https://example.org/".to_owned()),
        fields: FieldSelection::Only(listed.to_vec()),
        format: SubmitFormat::Fdf {
            updates: true,
            annotations: SentAnnotations::None,
            file: SentFile::Embedded,
        },
        ..SubmitForm::default()
    };
    let sender = Sender {
        file: Some("a form.pdf"),
        read: Some(&read),
        ..Sender::default()
    };
    let sent = submission(&editor, &action, &sender).expect("a payload");
    let file = FdfFile::read(&sent.body).expect("it reads");
    assert_eq!(file.data.warnings, []);
    assert_eq!(FdfFile::read(&file.to_fdf()).expect("it reads"), file);
    assert_eq!(file.is_for(&form), FdfMatch::Same);
    let document = file.document.as_ref().expect("the document is with it");
    assert_eq!(document.name, "a form.pdf");
    let document = document.data.as_ref().expect("its bytes").read();
    let update = file.differences.as_ref().expect("the update").read();
    let [mut document, update] = [document, update].map(|data| data.expect("it is read"));
    assert!(document == form.cos().bytes());
    document.extend(update);
    let updated = Document::open(document).expect("it opens");
    assert_eq!(at(&updated, 8, "V"), "(both)");
    let [button, chosen] = &file.fields[..] else {
        panic!("{:?}", file.fields);
    };
    assert_eq!((button.name.as_str(), chosen.name.as_str()), ("go", "cv"));
    let within = chosen.file.as_ref().expect("a file");
    assert_eq!(within.name, "cv.txt");
    let within = within.data.as_ref().expect("its contents").read();
    assert_eq!(within.expect("they are read"), b"what is in cv.txt");
    let looks = button.looks.as_ref().expect("the looks of the button");
    assert_eq!(
        looks.normal,
        FdfObject::new(&form, Object::Ref(ObjRef::new(30, 0)))
    );

    let mut other = form.editor();
    let done = import_file(&mut other, file);
    assert_eq!(
        (done.refused, done.missing, done.unfit),
        (vec![], vec![], vec![])
    );
    assert_eq!(done.changed, [ObjRef::new(14, 0)]);
    let saved = saved("a filled copy", &form, &other);
    assert_eq!(at(&saved, 8, "V"), "(both)");
    assert_eq!(drawn(&saved, 14, "AP/N"), "0 0 40 5 re f");
}

/// What a file has once, any number of its fields may name: what is read of it all has the
/// room there is, and what finds none is told; and one action that they share is one object of
/// the document.
#[test]
fn what_many_fields_share_is_not_multiplied() {
    let long = 64 << 10;
    let count = 2 * MAX_FORM_DATA_BYTES / long;
    let rich = format!("7 0 obj\n({})\nendobj\n", "a".repeat(long));
    let events = "<< /E << /S /Named /N /NextPage >> /X << /S /Named /N /PrevPage >> >>";
    let shared = format!("{rich}8 0 obj\n{events}\nendobj\n");
    let fields: String = (0..count)
        .map(|at| format!("<< /T (f{at}) /AA 8 0 R /RV 7 0 R >> "))
        .collect();
    let bytes = fdf_of(
        format!("/Fields [{fields}] /Status (late)").as_bytes(),
        shared.as_bytes(),
    );
    let file = FdfFile::read(&bytes).expect("it reads");
    let read = file.fields.iter().filter(|field| field.rich_text.is_some());
    let read = read.count();
    assert!((1000..1024).contains(&read), "{read}");
    // Once there is no room there is none, whatever it is for: the status is read first.
    assert_eq!(file.status.as_deref(), Some("late"));
    let told = file.data.warnings.len();
    assert_eq!(told, count - read + (count - file.fields.len()));
    assert_eq!(file.data.fields.len(), count);

    let names: Vec<String> = (0..40).map(|at| format!("f{at}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let form = form_of(&names);
    let mut editor = form.editor();
    let done = import_file(&mut editor, file);
    assert_eq!((done.changed.len(), done.unfit.len()), (40, 40));
    // The two actions, whichever field they are of.
    let first = form.editor().allocate().num;
    assert_eq!(editor.allocate().num, first + 2);
}

/// A file that `/Encrypt` in its trailer encrypts, revision 2 (7.6.3.3, 7.6.3.4), as another
/// program has written it: with the entries `/O` and `/U`, and the strings and the stream by the
/// key of those.
fn encrypted_as_a_document(
    o: &str,
    u: &str,
    [name, value, status]: [&str; 3],
    stream: &[u8],
) -> Vec<u8> {
    // One key is for all the strings of an object, and each is encrypted from its beginning.
    let entries = format!(
        "/Fields [<< /T <{name}> /V <{value}> /SetFf 2 >>] /Status <{status}> /Differences 2 0 R \
         /Annots [<< /Subtype /Text /Page 0 /Rect [9 9 29 29] /Contents <{value}> >>]"
    );
    let objects = [
        &b"2 0 obj\n<< /Length 13 /Filter /ASCIIHexDecode >>\nstream\n"[..],
        stream,
        b"\nendstream\nendobj\n3 0 obj\n<< /Filter /Standard /V 1 /R 2 /P -4 /O <",
        o.as_bytes(),
        b"> /U <",
        u.as_bytes(),
        b"> >>\nendobj\n",
    ];
    let file = fdf_of(entries.as_bytes(), &objects.concat());
    let end = b"trailer\n<< /Root 1 0 R ";
    let at = file.windows(end.len()).position(|bytes| bytes == end);
    let (file, rest) = file.split_at(at.expect("its trailer") + end.len());
    let id = "<30313233343536373839414243444546>";
    let entries = format!("/Encrypt 3 0 R /ID [{id} {id}] ");
    [file, entries.as_bytes(), rest].concat()
}

/// An FDF file that has another within it, whose bytes are `data`, with these `entries` beside
/// those that say so.
fn with_encrypted(data: &[u8], entries: &str) -> FdfFile {
    let stream = raw_stream(&format!("/Type /EmbeddedFile {entries}"), data);
    let object = [b"2 0 obj\n", &stream[..], b"\nendobj\n"].concat();
    let within = b"/EmbeddedFDFs [<< /Type /Filespec /F (within.fdf) /EF << /F 2 0 R >> >>]";
    FdfFile::read(&fdf_of(within, &object)).expect("it reads")
}

/// A file that is encrypted opens with its password and with no other, whichever way it is: as a
/// document is, for its user and its owner, or as a whole within another file, by revision 1 of
/// that (12.7.7.3.1 Table 244). It says what any file says then. What is encrypted here was so by
/// another program.
#[test]
fn an_encrypted_fdf_opens_with_its_password() {
    let form = form_of(&["name"]);
    let field = form.form_fields()[0].reference;
    let ada = FieldData {
        name: "name".to_owned(),
        value: text("Ada"),
    };
    let bytes = encrypted_as_a_document(
        "8EEB09581CAA015A6B5A146EF5738F0163A1708027C4864F3411C83C0E76A901",
        "9C04E002D071D04CCE29FB948F1AA698F57A4DC8A8398243D1BC1D0AA8191D45",
        ["C4C06755", "EBC56B", "FEC96B5E0DB07153CD"],
        b"2\xC7\x86\x80<&\xF8Dw8_\xD5\x14",
    );
    assert_eq!(FdfFile::read(&bytes), Err(FormDataError::Encrypted));
    assert_eq!(read_fdf(&bytes), Err(FormDataError::Encrypted));
    for wrong in ["", "Open-sesame", "open-sesame "] {
        let no = FdfFile::read_with_password(&bytes, wrong);
        assert_eq!(no, Err(FormDataError::WrongPassword), "{wrong:?}");
    }
    for password in ["open-sesame", "owner"] {
        let file = FdfFile::read_with_password(&bytes, password).expect(password);
        assert_eq!(file.data.warnings, []);
        assert_eq!(file.data.fields, std::slice::from_ref(&ada));
        assert_eq!(file.status.as_deref(), Some("Thank you"));
        let updates = file.differences.as_ref().expect("the updates").read();
        assert_eq!(updates.expect("a stream"), b"beyond");
        let mut editor = form.editor();
        let done = file.apply(&mut editor).expect("it is applied");
        assert_eq!((done.filled, done.changed), (vec![field], vec![field]));
        let filled = saved("filled from an encrypted file", &form, &editor);
        let page = filled.page(0).expect("its page").annotations();
        assert_eq!(
            page.last().and_then(|note| note.contents.as_deref()),
            Some("Ada")
        );
        let filled = &filled.form_fields()[0];
        assert_eq!((&filled.value, filled.flags), (&text("Ada"), 2));
        // What is written again is in the clear, and says nothing of the password.
        assert_eq!(FdfFile::read(&file.to_fdf()).as_ref(), Ok(&file));
        assert!(!format!("{file:?}").contains(password));
    }
    // One that nobody needs a password for.
    let open = encrypted_as_a_document(
        "C92422687FACEE686E373F10B5C7D04738053152F7E2EE30E11C69EC442576AB",
        "7E9BBA7DC6EB0FA4882B35893C5EC98A44A82456EF81211B375CCD291D246A87",
        ["621EC063", "4D1BCC", "5817CC681DD1D71299"],
        b"\xCA\x90\xA8\xDB\xC9\xFB\xCD\xA4T=U\xB0\xBB",
    );
    let file = FdfFile::read(&open).expect("it opens");
    assert_eq!(file.data.fields, std::slice::from_ref(&ada));
    let values = read_fdf(&open).map(|data| data.fields);
    assert_eq!(values, Ok(vec![ada.clone()]));
    assert_eq!(read_fdf_annotations(&open).ok(), file.annotations);
    let whatever = read_fdf_annotations_with_password(&open, "whatever");
    assert_eq!(whatever.ok(), file.annotations);
    let annotations = file.annotations.iter().flat_map(|all| all.annotations());
    let says: Vec<_> = annotations.map(|one| one.annotation.contents).collect();
    assert_eq!(says, [Some("Ada".to_owned())]);
    assert_eq!(
        FdfFile::read_with_password(&open, "any").as_ref(),
        Ok(&file)
    );

    // Of these bytes a checksum is stated, which is right.
    let within = "BBC2B667E09DF3A6AF886A5934F471871D27993FDB7C8C256DDEA6D5FAE729EE2F149DC72F7A\
        2BF6AFC61F0B4023E70A0E63273DDF59C270D2E6930288653DC6A460DC1AE116FC3F58E55B1583E087FD078A\
        4BC7052C2685AA08C4D7596664F4A9F1CD863E2738E86B3A1415>";
    let stated = "/EncryptionRevision 1 /Filter /ASCIIHexDecode \
        /Params << /Size 108 /CheckSum <4F252CAEF69E2E32C9B4667B0945694F> >>";
    let file = with_encrypted(within.as_bytes(), stated);
    let again = FdfFile::read(&file.to_fdf()).expect("our own reads back");
    assert_eq!(again, file);
    for file in [&file, &again] {
        let data = file.embedded[0].data.as_ref().expect("a file within");
        assert!(data.is_encrypted());
        assert_eq!(data.checksum(), FileChecksum::Matches);
        for wrong in ["", "Open-sesame"] {
            let no = data.read_with_password(wrong);
            assert_eq!(no, Err(FormDataError::WrongPassword), "{wrong:?}");
        }
        let bytes = data.read_with_password("open-sesame").expect("it is right");
        let within = FdfFile::read(&bytes).expect("a file");
        assert_eq!(within.data.fields, std::slice::from_ref(&ada));
    }
}

/// What tells a wrong password from a file that was damaged, of one that is encrypted as a whole:
/// it has nothing of its own that does.
#[test]
fn a_wrong_password_is_told_from_a_damaged_file() {
    let plain = fdf_of(b"/Fields [<< /T (name) /V (Ada) >>]", b"");
    let bare = plain[9..].to_vec();
    let encrypted = |file: &[u8], password: &[u8]| rc4(&form_data_key(password), file);
    let sum = |bytes: &[u8]| {
        let sum: String = md5(bytes)
            .iter()
            .map(|byte| format!("{byte:02X}"))
            .collect();
        format!("/EncryptionRevision 1 /Params << /CheckSum <{sum}> >>")
    };
    let read = |data: &[u8], entries: &str, password: &str| {
        let file = with_encrypted(data, entries);
        let data = file.embedded[0].data.as_ref().expect("a file within");
        (data.checksum(), data.read_with_password(password))
    };
    const PLAIN: &str = "/EncryptionRevision 1";
    let sealed = encrypted(&plain, b"key");
    let (absent, matches) = (FileChecksum::Absent, FileChecksum::Matches);
    let wrong = Err(FormDataError::WrongPassword);
    let mut later = sealed.clone();
    later[60] ^= 1;
    let mut damaged = plain.clone();
    damaged[60] ^= 1;
    for (label, (data, entries, password), is) in [
        ("the right one", (&sealed, PLAIN, "key"), (absent, Ok(plain.clone()))),
        ("a wrong one", (&sealed, PLAIN, "lock"), (absent, wrong.clone())),
        // Whatever the password is, the bytes are what was written.
        ("a wrong one, the bytes as stated", (&sealed, &sum(&sealed), "lock"), (matches, wrong.clone())),
        ("damaged further on", (&later, &sum(&sealed), "key"), (absent, Ok(damaged))),
        // The checksum may be that of the file before it was encrypted.
        ("the file as stated", (&sealed, &sum(&plain), "key"), (absent, Ok(plain.clone()))),
        ("without a header, as stated", (&encrypted(&bare, b"key"), &sum(&bare), "key"), (absent, Ok(bare.clone()))),
        ("without a header", (&encrypted(&bare, b"key"), PLAIN, "key"), (absent, wrong.clone())),
        // PDFDocEncoding has one byte for the letter, and UTF-8 two.
        ("a letter of one byte", (&encrypted(&plain, b"schl\xFCssel"), PLAIN, "schl\u{FC}ssel"), (absent, Ok(plain.clone()))),
        ("a letter of two", (&encrypted(&plain, "schl\u{FC}ssel".as_bytes()), PLAIN, "schl\u{FC}ssel"), (absent, Ok(plain.clone()))),
        ("not in PDFDocEncoding", (&encrypted(&plain, "\u{9375}".as_bytes()), PLAIN, "\u{9375}"), (absent, Ok(plain.clone()))),
        ("more than 32 bytes", (&encrypted(&plain, &[b'a'; 32]), PLAIN, &"a".repeat(40)), (absent, Ok(plain.clone()))),
        ("another revision", (&sealed, "/EncryptionRevision 2", "key"), (absent, Err(FormDataError::UnsupportedEncryption))),
        ("no revision", (&sealed, "/EncryptionRevision /One", "key"), (absent, Err(FormDataError::UnsupportedEncryption))),
        ("not encrypted", (&plain, "/EncryptionRevision null", "key"), (absent, Ok(plain.clone()))),
        // Nothing comes out of its stream, whatever the password is.
        ("damaged", (&sealed, "/EncryptionRevision 1 /Filter /FlateDecode /DecodeParms << /Predictor 12 /Columns 0 >>", "key"), (absent, Err(FormDataError::NotFdf))),
    ] {
        assert_eq!(read(data, entries, password), is, "{label}");
    }
}

/// A host that has files, each under what it is asked for by, and keeps what it was asked for.
#[derive(Default)]
struct Shelf {
    files: Vec<(&'static str, Vec<u8>)>,
    asked: Mutex<Vec<String>>,
}

impl ResourceProvider for Shelf {
    fn resource(&self, name: &ResourceName) -> Option<Vec<u8>> {
        let name = name.as_str();
        let mut asked = self.asked.lock().expect("no one else asks");
        asked.push(name.to_owned());
        let mut files = self.files.iter();
        let file = files.find(|(called, _)| *called == name);
        file.map(|(_, bytes)| bytes.clone())
    }
}

/// A document of one page with a button on it, whose form says nothing for its fields.
fn with_a_button() -> Document {
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [10 0 R] >> >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 100 100] >>",
        "<< /Type /Page /Parent 2 0 R /Resources << >> /Annots [10 0 R] >>",
        "null",
        "null",
        "null",
        "null",
        "null",
        "null",
        "<< /T (go) /FT /Btn /Ff 65536 /Type /Annot /Subtype /Widget /F 4 /Rect [5 5 25 13] >>",
    ];
    let objects: Vec<Vec<u8>> = objects.iter().map(|it| it.as_bytes().to_vec()).collect();
    Document::open(raw_pdf(&objects)).expect("the form opens")
}

/// A page that a file has for the document may be in another file, which the FDF file has within
/// it or its host has: it is brought in, and is drawn, called and filled in there as the same
/// page of the document is, and so is the look of a button. A host is asked for a file once.
#[test]
fn a_page_of_another_file_is_brought_in() {
    // A widget that a field gets here is drawn with what that has, as those of the template are
    // once this one of them has a look too.
    let form = with_templates();
    let mut editor = form.editor();
    let item = whole("/Fields [<< /T (item) /V (none) >>]", b"");
    let done = import_file(&mut editor, item);
    assert_eq!(done.filled, [ObjRef::new(12, 0)]);
    let form = saved("the form, with each value drawn", &form, &editor);
    let of = |file: &str| {
        let page = |name: &str| format!("<< /Name ({name}) {file} >>");
        let [order, seal, legal] = ["ORDER", "SEAL", "LEGAL"].map(page);
        let pages = format!(
            "/Pages [<< /Templates [<< /TRef {order} /Fields [50 0 R 51 0 R 52 0 R 53 0 R \
             54 0 R] >> << /TRef {seal} /Fields [55 0 R] >> << /TRef {legal} >>] >> \
             << /Templates [<< /TRef {order} /Rename false /Fields [51 0 R 52 0 R] >>] >>]"
        );
        let button = format!("/Fields [<< /T (go) /APRef << /N {legal} /D {seal} >> >>]");
        let objects = [
            OF_THE_TEMPLATES.as_bytes(),
            &embedded(60, form.cos().bytes()),
        ]
        .concat();
        [pages, button].map(|entries| whole(&entries, &objects))
    };
    // What there is once `files` are applied: how much each has done, the pages as they are drawn,
    // the fields on them by what they are called behind the number of the page, and the button.
    let applied = |label: &str, document: &Document, files: &[FdfFile; 2], shelf: &Arc<Shelf>| {
        let mut editor = document.editor();
        let mut host = HostResources::new(shelf.clone());
        let done = files.each_ref().map(|file| {
            let done = file.apply_with(&mut editor, &mut host).expect(label);
            let lost = (done.missing, done.unfit, done.unplaced, done.skipped);
            assert_eq!(lost, (vec![], vec![], vec![], vec![]), "{label}");
            (done.pages.len(), done.filled.len(), done.changed.len())
        });
        let saved = saved(label, document, &editor);
        let first = document.page_count();
        let drawn = |page: u32| {
            let page = saved.page(page).expect("a page");
            let drawn = page.render(&RenderOptions::default());
            (drawn.width, drawn.height, drawn.data, drawn.warnings)
        };
        let pages = [first, first + 1].map(drawn);
        let on_it = |field: &Field| {
            let mut on_it = saved.page(first).into_iter().chain(saved.page(first + 1));
            on_it.any(|page| {
                let mut annotations = page.annotations().into_iter();
                annotations.any(|it| it.reference.is_some_and(|it| field.widgets.contains(&it)))
            })
        };
        let front = format!("P{}.", first + 1);
        let fields = saved.form_fields();
        let fields = fields.iter().filter(|field| on_it(field)).map(|field| {
            let name = field.name.strip_prefix(&front).unwrap_or(&field.name);
            (
                name.to_owned(),
                (field.value.clone(), field.flags, field.options.clone()),
            )
        });
        let fields: BTreeMap<_, _> = fields.collect();
        assert_eq!(fields.len(), 11, "{label}: {fields:?}");
        let button = saved
            .page(0)
            .expect("a page")
            .render(&RenderOptions::default());
        (done, pages, fields, pixel(&button, 7, 93))
    };
    let shelf = |files: &[&'static str]| {
        let files = files
            .iter()
            .map(|name| (*name, form.cos().bytes().to_vec()));
        Arc::new(Shelf {
            files: files.collect(),
            ..Shelf::default()
        })
    };
    let none = shelf(&[]);
    let own = applied("pages of the document's own", &form, &of(""), &none);
    assert_eq!((own.0, own.3), ([(2, 7, 4), (0, 0, 1)], (255, 0, 0)));

    let bare = with_a_button();
    let within = "/F << /Type /Filespec /F (pages.pdf) /EF << /F 60 0 R >> >>";
    for (file, asked) in [
        (within, None),
        ("/F (more/the pages.pdf)", Some("more/the pages.pdf")),
        (
            "/F << /FS /URL /F (https://Example.org/pages.pdf) >>",
            Some("https://example.org/pages.pdf"),
        ),
    ] {
        let shelf = shelf(asked.as_slice());
        for (label, document) in [("the form", &form), ("another form", &bare)] {
            let label = format!("{label}, with pages {file}");
            assert!(
                applied(&label, document, &of(file), &shelf) == own,
                "{label}"
            );
        }
        // Twice, once for each of the two hosts.
        let asked: Vec<&str> = asked.into_iter().chain(asked).collect();
        assert_eq!(*shelf.asked.lock().expect("it is done"), asked, "{file}");
    }
}

/// A form can leave the looks of its fields to whoever shows it (12.7.2 Table 218), and says so
/// no more once a file has given it something. Whatever has no look has one by then, drawn for
/// what the field has after all of the file is in, and drawn once.
#[test]
fn what_a_form_leaves_to_draw_is_drawn_with_what_a_file_gives() {
    let widget = |y: u32, rest: &str| {
        let (y1, kind) = (y + 10, "/Subtype /Widget /Type /Annot /F 4");
        format!("<< {kind} /Rect [5 {y} 95 {y1}] {rest} >>")
    };
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [5 0 R 6 0 R 7 0 R] \
         /DA (/Helv 9 Tf 0 g) /DR << /Font << /Helv 4 0 R >> >> /NeedAppearances true >> >>"
            .to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Resources << >> \
         /Annots [5 0 R 6 0 R 7 0 R] >>"
            .to_owned(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
        widget(5, "/T (name) /FT /Tx /V (Bob)"),
        widget(25, "/T (city) /FT /Tx /V (Oslo)"),
        widget(45, "/T (size) /FT /Ch /Ff 131072 /Opt [(S) (L)] /V (S)"),
    ];
    let objects: Vec<Vec<u8>> = objects.into_iter().map(String::into_bytes).collect();
    let form = Document::open(raw_pdf(&objects)).expect("the form opens");
    let cases = [
        ("/Fields [<< /T (name) /V (Ada) >>]", ["Ada", "Oslo", "S"]),
        (
            "/Fields [<< /T (size) /V (L) >> << /T (city) /V (Rome) >> << /T (name) /V (Ada) >>]",
            ["Ada", "Rome", "L"],
        ),
        // Nothing is given, but what is offered is drawn again.
        (
            "/Fields [<< /T (size) /Opt [(M) (S)] >>]",
            ["Bob", "Oslo", "S"],
        ),
    ];
    for (entries, shown) in cases {
        let mut editor = form.editor();
        whole(entries, b"").apply(&mut editor).expect(entries);
        let after = saved(entries, &form, &editor);
        assert_eq!(
            at(&after, 1, "AcroForm/NeedAppearances"),
            "null",
            "{entries}"
        );
        for (widget, shown) in (5..).zip(shown) {
            let look = drawn(&after, widget, "AP/N");
            assert!(look.contains(&format!("({shown}) Tj")), "{entries}: {look}");
        }
        // Three looks, and nothing that stands for none.
        let last = after.cos().max_object_number();
        assert_eq!(last, form.cos().max_object_number() + 3, "{entries}");
    }

    // What says nothing that is drawn leaves the looks to whoever shows them.
    let mut editor = form.editor();
    let file = whole("/JavaScript << /Doc [(a) (var a;)] >>", b"");
    file.apply(&mut editor).expect("it is applied");
    let after = saved("a script", &form, &editor);
    assert_eq!(at(&after, 1, "AcroForm/NeedAppearances"), "true");
}

/// A document with a page that is called `T` and does something wherever one can: as it is
/// opened, on the events of a field and of an annotation, as a link is followed, and as an
/// artwork is shown; by actions in their places, and by one that is an object of its own.
fn acting() -> Document {
    let place = |x: u32, y: u32| {
        let (x1, y1) = (x + 30, y + 10);
        format!("/Type /Annot /F 4 /Rect [{x} {y} {x1} {y1}]")
    };
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R /Names << /Templates << /Names [(T) 4 0 R] >> >> \
         /AcroForm << /DA (/Helv 5 Tf 0 g) /DR << /Font << /Helv 5 0 R >> >> /Fields [6 0 R] \
         /CO [6 0 R] >> >>"
            .to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 100 100] >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /Resources << >> >>".to_owned(),
        "<< /Type /Template /MediaBox [0 0 100 100] /Resources << >> /AA << /O 10 0 R >> \
         /Annots [6 0 R 7 0 R 8 0 R 9 0 R] >>"
            .to_owned(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
        format!(
            "<< /T (sum) /FT /Tx /V (7) /Subtype /Widget {} \
             /AA << /C << /S /JavaScript /JS (it counts) >> /E 10 0 R >> >>",
            place(5, 5)
        ),
        format!(
            "<< /Subtype /Link /Border [0 0 0] {} /PA << /S /URI /URI (https://was.example/) >> \
             /A << /S /URI /URI (https://is.example/) /Next 10 0 R >> >>",
            place(5, 20)
        ),
        format!(
            "<< /Subtype /Square {} /AP << /N 13 0 R >> /AA << /X 10 0 R >> \
             /A << /S /Launch /F (a program) /Next [<< /S /Hide /T (sum) >> 10 0 R] >> >>",
            place(5, 35)
        ),
        format!(
            "<< /Subtype /3D {} /3DD 11 0 R /AP << /N 13 0 R >> >>",
            place(5, 50)
        ),
        "<< /S /JavaScript /JS (it acts) >>".to_owned(),
    ];
    let mut objects: Vec<Vec<u8>> = objects.into_iter().map(String::into_bytes).collect();
    let artwork = "/Type /3D /Subtype /U3D /OnInstantiate 12 0 R";
    objects.push(raw_stream(artwork, b"U3D"));
    objects.push(raw_stream("", b"it turns"));
    let form = "/Type /XObject /Subtype /Form /BBox [0 0 30 10]";
    objects.push(raw_stream(form, b"0 0 1 rg 0 0 30 10 re f"));
    Document::open(raw_pdf(&objects)).expect("the document opens")
}

/// What a page does that comes out of another file is left out with the actions of the FDF file,
/// whether that has the other within it or its host has it, and whatever the fields are called:
/// the page has all else that it has there but a link that is one for its action. What a page
/// does that is made of the document's own is what that has it do.
#[test]
fn what_a_page_of_another_file_does_is_left_out() {
    let other = acting();
    let bytes = other.cos().bytes();
    let blank = with_a_button();
    let page = |file: &str, rest: &str| {
        let entries = format!(
            "/Pages [<< /Templates [<< /TRef << /Name (T) {file} >> {rest} \
             /Fields [<< /T (sum) /V (9) /A << /S /Named /N /LastPage >> >>] >>] >>]"
        );
        let mut file = whole(&entries, &embedded(60, bytes));
        let acting = file.clone();
        file.remove_actions();
        (acting, file)
    };
    let within = "/F << /Type /Filespec /F (t.pdf) /EF << /F 60 0 R >> >>";
    let cases = [within, "/F (t.pdf)"].map(|file| {
        let names = ["", "/Rename false"];
        names.map(|rest| (format!("{file} {rest}"), page(file, rest)))
    });
    for (label, (acting, idle)) in cases.into_iter().flatten() {
        // What of it does something there is in the document, and what else the page has.
        let applied = |file: &FdfFile| {
            let shelf = Shelf {
                files: vec![("t.pdf", bytes.to_vec())],
                ..Shelf::default()
            };
            let mut host = HostResources::new(Arc::new(shelf));
            let mut editor = blank.editor();
            let done = file.apply_with(&mut editor, &mut host).expect(&label);
            assert_eq!((done.pages.len(), done.filled.len()), (1, 1), "{label}");
            let saved = editor.save(&WriteOptions {
                mode: WriteMode::Rewrite,
                ..WriteOptions::default()
            });
            let after = rewritten(&label, blank.cos().bytes(), &saved);
            let saved = String::from_utf8_lossy(&saved).into_owned();
            let does = [
                "it counts",
                "it acts",
                "it turns",
                "https://was.example/",
                "https://is.example/",
                "a program",
                "/Hide",
                "/LastPage",
                "/OnInstantiate",
            ];
            let does = does.map(|does| saved.contains(does));
            let page = after.page(1).expect("the page");
            let kinds = page.annotations().into_iter().map(|it| it.kind);
            let kinds = kinds.filter(|kind| *kind != AnnotationKind::Link);
            let drawn = page.render(&RenderOptions::default());
            let there = (values_of(&after), kinds.collect::<Vec<_>>(), drawn.data);
            (does, page.annotations().len(), there)
        };
        let (does, count, there) = applied(&acting);
        assert_eq!((does, count), ([true; 9], 4), "{label}");
        let (does, count, left) = applied(&idle);
        assert_eq!((does, count), ([false; 9], 3), "{label}");
        assert!(left == there, "{label}");
    }

    let (_, file) = page("", "");
    let mut editor = other.editor();
    let done = file.apply(&mut editor).expect("it is applied");
    let page = done.pages[0].page.num;
    let after = saved("a page of the document's own", &other, &editor);
    assert_eq!(at(&after, page, "AA/O/JS"), "(it acts)");
    let there = after.page(1).expect("the page").annotations();
    assert_eq!(there.len(), 4);
    let link = there.iter().find(|it| it.kind == AnnotationKind::Link);
    let link = link.and_then(|link| link.reference).expect("the link");
    assert_eq!(at(&after, link.num, "A/URI"), "(https://is.example/)");
}

/// Of a named page that is in another file and not to be had it is told why not, with what the
/// FDF file calls that; and what is on a page that is brought in is the page's own.
#[test]
fn a_page_that_is_not_in_another_file_is_told() {
    let form = with_templates();
    let locked = |user_password: &str| {
        let options = WriteOptions {
            encryption: Some(Encryption {
                user_password: user_password.to_owned(),
                owner_password: "owner".to_owned(),
                permissions: -1,
                entropy: [0x5A; 48],
            }),
            ..WriteOptions::default()
        };
        let bytes = form.editor().save(&options);
        let key = Key::Password(user_password);
        rewritten(
            "a locked form",
            form.cos().bytes(),
            Locked {
                bytes: bytes.clone(),
                key,
            },
        );
        bytes
    };
    let shelf = Arc::new(Shelf {
        files: vec![
            ("open.pdf", locked("")),
            ("locked.pdf", locked("sesame")),
            ("none.pdf", b"This is no document.".to_vec()),
        ],
        ..Shelf::default()
    });
    let within = |name: &str| format!("/F << /Type /Filespec /F ({name}) /EF << /F 60 0 R >> >>");
    let file = |name: &str| name.to_owned();
    for (page, reason) in [
        ("/Name (SEAL) /F (open.pdf)".to_owned(), None),
        // What is within is damaged, and the host has the file.
        (format!("/Name (SEAL) {}", within("open.pdf")), None),
        (
            "/Name (NONE) /F (open.pdf)".to_owned(),
            Some(PageError::NotInFile {
                file: file("open.pdf"),
            }),
        ),
        (
            "/Name (SEAL) /F (gone.pdf)".to_owned(),
            Some(PageError::NoSuchFile {
                file: file("gone.pdf"),
            }),
        ),
        // Outside of what the host has.
        (
            "/Name (SEAL) /F (../open.pdf)".to_owned(),
            Some(PageError::NoSuchFile {
                file: file("../open.pdf"),
            }),
        ),
        (
            "/Name (SEAL) /F (none.pdf)".to_owned(),
            Some(PageError::NoDocument {
                file: file("none.pdf"),
            }),
        ),
        (
            format!("/Name (SEAL) {}", within("gone.pdf")),
            Some(PageError::NoDocument {
                file: file("gone.pdf"),
            }),
        ),
        (
            "/Name (SEAL) /F (locked.pdf)".to_owned(),
            Some(PageError::NeedsPassword {
                file: file("locked.pdf"),
            }),
        ),
    ] {
        let entries = format!(
            "/Pages [<< /Templates [<< /TRef << {page} >> /Fields [<< /T (by) /V (Ada) >>] >>] \
             >>] /Fields [<< /T (go) /F 6 /APRef << /N << {page} >> >> >>]"
        );
        let file = whole(&entries, &embedded(60, b"%PDF-1.7 and no more"));
        let mut host = HostResources::new(shelf.clone());
        let mut editor = form.editor();
        let done = file.apply_with(&mut editor, &mut host);
        let Some(reason) = reason else {
            let done = done.expect(&page);
            assert_eq!(done.pages[0].templates[0].prefix, "P3.SEAL_0.", "{page}");
            let saved = saved(&page, &form, &editor);
            let fields = saved.form_fields();
            let by = fields.iter().find(|field| field.name == "P3.SEAL_0.by");
            assert_eq!(by.map(|by| by.value.clone()), Some(text("Ada")), "{page}");
            assert!(drawn(&saved, 10, "AP/N").contains("0 0 1 rg"), "{page}");
            continue;
        };
        match done {
            Err(FdfRejection::Page(no)) => assert_eq!(no.reason, reason, "{page}"),
            done => panic!("{page}: {done:?}"),
        }
        assert!(!editor.is_dirty(), "{page}");
        // An import has the rest of the file, without the page and without the look.
        let done = import_file_with(&mut editor, file, &mut host);
        let reasons: Vec<&PageError> = done.unplaced.iter().map(|no| &no.reason).collect();
        assert_eq!((done.pages.len(), reasons), (0, vec![&reason; 2]), "{page}");
        let saved = saved(&page, &form, &editor);
        assert_eq!(
            (saved.page_count(), at(&saved, 10, "F")),
            (2, "6".into()),
            "{page}"
        );
        // Nobody is asked where no one is there to be.
        let done = import_file(&mut form.editor(), done.file);
        let file = match &reason {
            // The one within is all that there is.
            PageError::NoDocument { file } if file == "gone.pdf" => reason.clone(),
            PageError::NotInFile { file }
            | PageError::NoSuchFile { file }
            | PageError::NoDocument { file }
            | PageError::NeedsPassword { file } => PageError::NoSuchFile { file: file.clone() },
            other => panic!("{other:?}"),
        };
        assert_eq!(done.unplaced[0].reason, file, "{page}");
    }
}
