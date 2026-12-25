//! What an FDF file has beside the names and the values of its fields (ISO 32000-1 12.7.7.3).
//!
//! Every file here is written by hand from the clause's tables, and every form it goes into is
//! made with the editor.

use tinker_pdf::form_data::{apply, read_fdf, FormDataWarning};
use tinker_pdf::{
    Document, DocumentBuilder, DocumentEditor, FieldValue, NewField, NewFieldKind, Rect,
    WriteOptions,
};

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
