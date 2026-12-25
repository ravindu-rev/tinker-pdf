//! What an FDF file has beside the names and the values of its fields (ISO 32000-1 12.7.7.3).
//!
//! Every file here is written by hand from the clause's tables, and so is every form that has
//! more than a text field.

use tinker_pdf::form_actions::{
    import_file, submission, ActionTarget, FieldSelection, Sender, SentAnnotations, SentFile,
    SubmitForm, SubmitFormat,
};
use tinker_pdf::form_data::{
    apply, read_fdf, ButtonLooks, FdfData, FdfEntry, FdfField, FdfFile, FdfMatch, FdfNamedFile,
    FdfObject, FdfOption, FdfRejection, FieldData, FormDataError, FormDataWarning, UnfitEntry,
    MAX_FORM_DATA_BYTES,
};
use tinker_pdf::{
    Document, DocumentBuilder, DocumentEditor, FieldEvent, FieldValue, FileChecksum, FillError,
    FillRejection, FlagChange, IconFit, NewField, NewFieldKind, ObjRef, Object, Rect, Script,
    WriteOptions,
};
use tinker_pdf_cos::write::write_object;
use tinker_pdf_crypto::handler::form_data_key;
use tinker_pdf_crypto::md5::md5;
use tinker_pdf_crypto::rc4::rc4;

mod render_support;
use render_support::{raw_pdf, raw_stream};
mod written_support;
use written_support::{authored, rewritten};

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

/// A file of these entries reads with nothing left out, and reads as the same once it is
/// written again.
#[track_caller]
fn whole(entries: &str, objects: &[u8]) -> FdfFile {
    let file = FdfFile::read(&fdf_of(entries.as_bytes(), objects)).expect("it reads");
    assert_eq!(file.data.warnings, [], "{entries}");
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
            "/Annots [] /Pages [] /Fields [<< /T (a) /X 1 /APRef << >> /V (b) >>] /Status (ok)",
            ["Annots", "Pages"]
                .map(|what| (what, ""))
                .into_iter()
                .chain([("X", "a"), ("APRef", "a")])
                .map(|(what, field)| FormDataWarning::NotRead {
                    what: what.to_owned(),
                    field: field.to_owned(),
                })
                .collect(),
        ),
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
    let entries = format!(
        "/Fields [<< /T <{name}> /V <{value}> /SetFf 2 >>] /Status <{status}> /Differences 2 0 R"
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
        let filled = &saved("filled from an encrypted file", &form, &editor).form_fields()[0];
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
