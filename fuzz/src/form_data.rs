//! The `form_data` target's run: a file of form data (`docs/features/forms.md`, *Exchanging form
//! data*), read, written, read again and put into a form.
//!
//! The input is the file, whole, and the form is [`form`], which has a field of every kind and
//! templates for pages with more of them. The host has the same form for whatever other file the
//! input names.
//!
//! The file reads `std` and `tinker_pdf` alone, so `crates/tinker-pdf/tests/hostile_input.rs`
//! includes it by path and holds the corpus, and the corpus damaged, to it on stable, as the
//! target runs it.

use std::sync::{Arc, OnceLock};

use tinker_pdf::form_actions::import_file_with;
use tinker_pdf::form_data::{read_fdf, read_xfdf, FdfFile, FieldData, FormData, FormDataError};
use tinker_pdf::{
    field_flags, ButtonFace, ChoiceOption, Dict, Document, DocumentBuilder, DocumentEditor,
    FieldValue, HostResources, LadderLevel, NewField, NewFieldKind, Object, PdfString, RadioButton,
    Rect, ResourceName, ResourceProvider, WriteOptions,
};

/// The password of the files of the corpus that are encrypted.
const PASSWORD: &str = "open-sesame";

/// What a run has found its input to be.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Found {
    /// It is an FDF file.
    pub is_fdf: bool,
    /// It is an FDF file whose values are all such as the form takes.
    pub is_applied: bool,
    /// It is an XFDF file.
    pub is_xfdf: bool,
}

/// Reads `data` as a file of either kind, and asserts what the target's header states of one that
/// is read.
pub fn exercise(data: &[u8]) -> Found {
    let mut found = Found::default();
    let values = read_fdf(data);
    if let Ok(values) = &values {
        found.is_fdf = true;
        in_fdf(values);
    }
    let file = FdfFile::read(data);
    if let Err(FormDataError::Encrypted) = file {
        if let Ok(file) = FdfFile::read_with_password(data, PASSWORD) {
            found.is_fdf = true;
            in_fdf(&file.data);
            whole(&file);
            found.is_applied = put_in(file);
        }
    }
    match (values, file) {
        (Ok(values), Ok(file)) => {
            assert_eq!(
                values.fields, file.data.fields,
                "the values of a whole file"
            );
            assert_eq!(values.source, file.data.source, "what a whole file is for");
            whole(&file);
            found.is_applied = put_in(file);
        }
        // What the values are read without costs a warning each.
        (Err(FormDataError::TooLarge), Ok(_)) => {}
        (values, file) => assert_eq!(values.err(), file.err(), "one is read, the other is not"),
    }
    if let Ok(values) = read_xfdf(data) {
        found.is_xfdf = true;
        if let Ok(xml) = values.to_xfdf() {
            let again = read_xfdf(xml.as_bytes()).expect("our own XFDF reads back");
            assert!(same_fields(&values, &again, true), "XFDF round trip");
        }
        in_fdf(&values);
    }
    found
}

/// The values, written as FDF and read again.
fn in_fdf(values: &FormData) {
    let again = read_fdf(&values.to_fdf()).expect("our own FDF reads back");
    assert!(same_fields(values, &again, false), "FDF round trip");
    assert_eq!(values.source, again.source);
}

/// A whole file, written and read again. What it names and has not got is gone then, and what is
/// left of it stays as it is.
fn whole(file: &FdfFile) {
    let read = |file: &FdfFile| {
        let read = FdfFile::read(&file.to_fdf()).expect("our own FDF reads back");
        assert_eq!(read.data.warnings, [], "of a file that this wrote");
        read
    };
    let once = read(file);
    assert_eq!(file.data.source, once.data.source);
    assert_eq!((&file.id, &file.status), (&once.id, &once.status));
    assert_eq!((&file.target, &file.scripts), (&once.target, &once.scripts));
    assert_eq!(file.embedded.len(), once.embedded.len());
    assert_eq!(templates(file), templates(&once));
    assert_eq!(file.annotations, once.annotations);
    let within = file.embedded.iter().zip(&once.embedded).take(16);
    for (file, once) in within.filter_map(|(file, once)| file.data.as_ref().zip(once.data.as_ref()))
    {
        assert_eq!(file.is_encrypted(), once.is_encrypted());
        let opened = file.read_with_password(PASSWORD);
        assert_eq!(opened, once.read_with_password(PASSWORD), "a file within");
        if let Ok(bytes) = opened {
            let _ = FdfFile::read(&bytes);
        }
    }
    assert_eq!(once, read(&once), "a whole file, written twice");
}

/// A host that has the form by whatever name it is asked for one.
struct Shelf;

impl ResourceProvider for Shelf {
    fn resource(&self, _: &ResourceName) -> Option<Vec<u8>> {
        Some(form().cos().bytes().to_vec())
    }
}

/// How many templates each page of `file` has.
fn templates(file: &FdfFile) -> Vec<usize> {
    let pages = file.pages.iter();
    pages.map(|page| page.templates.len()).collect()
}

/// Whether all of the values and the pages of `file` are such as the form takes, which has all
/// that it says of them then; and otherwise nothing of it.
fn put_in(file: FdfFile) -> bool {
    let form = form();
    let made = templates(&file);
    // A page of a file that is within this one can have any field, under the name that it has.
    let mut on_pages = file.pages.iter().flat_map(|page| &page.templates);
    let is_bringing = on_pages.any(|template| {
        let file = template.page.file.as_ref();
        !template.is_renamed && file.is_some_and(|file| file.data.is_some())
    });
    let mut host = HostResources::new(Arc::new(Shelf));
    let mut editor = form.editor();
    let is_applied = match file.apply_with(&mut editor, &mut host) {
        Ok(done) => {
            let there = done.pages.iter().map(|page| page.templates.len());
            assert_eq!(there.collect::<Vec<_>>(), made, "pages of a file");
            let document = still_the_form(&editor, made.len(), is_bringing);
            let scripts = document.document_scripts();
            let is_there = |name: &str| scripts.iter().any(|script| script.name == name);
            let mut stated = file.scripts.document.iter();
            assert!(stated.all(|(name, _)| is_there(name)), "{scripts:?}");
            true
        }
        Err(_) => {
            assert!(
                !editor.is_dirty(),
                "a file that is refused leaves something"
            );
            false
        }
    };
    let mut idle = file.clone();
    idle.remove_actions();
    let mut editor = form.editor();
    if idle.apply_with(&mut editor, &mut host).is_ok() {
        // The form has no script of its own.
        let document = still_the_form(&editor, made.len(), is_bringing);
        let scripts = document.script_summary();
        assert!(scripts.is_empty(), "{}", scripts.describe());
    }
    let mut editor = form.editor();
    let done = import_file_with(&mut editor, file, &mut host);
    let pages = done.pages.len();
    let is_whole = done.refused.is_empty() && pages == made.len();
    assert!(!is_applied || is_whole, "{:?}", done.refused);
    still_the_form(&editor, pages, is_bringing);
    is_applied
}

/// The document of `editor`, which is whole. Asserts that it has as many pages more than the form
/// as are `added`, and beside the fields that are called after one of these those of the form, no
/// fewer and, where the pages are not `bringing` any, no more.
fn still_the_form(editor: &DocumentEditor, added: usize, bringing: bool) -> Document {
    let document = opened(editor.save(&WriteOptions::default()));
    assert_eq!(document.ladder_level(), LadderLevel::Trust);
    let there = usize::try_from(document.page_count()).expect("a number of pages");
    assert_eq!(there, added + 1);
    let is_of_a_page = |name: &str| {
        let number = name.strip_prefix('P').and_then(|name| name.split_once('.'));
        number.is_some_and(|(number, _)| number.parse::<u32>().is_ok())
    };
    let names = |document: &Document| {
        let fields = document.form_fields().into_iter().map(|field| field.name);
        fields
            .filter(|name| !is_of_a_page(name))
            .collect::<Vec<_>>()
    };
    let (there, own) = (names(&document), names(form()));
    let mut among = there.iter();
    let has_all = own.iter().all(|name| among.any(|there| there == name));
    assert!(has_all, "{there:?} is short of the form's fields");
    assert!(bringing || there.len() == own.len(), "{there:?}");
    document
}

fn opened(bytes: Vec<u8>) -> Document {
    Document::open(bytes).expect("a form that data was put into opens")
}

/// A field as a comparable pair, values as text lists.
fn key(field: &FieldData, text_only: bool) -> (String, u8, Vec<String>) {
    let (kind, values) = match &field.value {
        FieldValue::Text(text) => (1, vec![text.clone()]),
        FieldValue::State(state) => (if text_only { 1 } else { 2 }, vec![state.clone()]),
        FieldValue::Many(values) => (3, values.clone()),
        _ => (0, Vec::new()),
    };
    (field.name.clone(), kind, values)
}

fn same_fields(a: &FormData, b: &FormData, text_only: bool) -> bool {
    let mut left: Vec<_> = a.fields.iter().map(|f| key(f, text_only)).collect();
    let mut right: Vec<_> = b.fields.iter().map(|f| key(f, text_only)).collect();
    left.sort();
    right.sort();
    left == right
}

/// A form with a field of every kind that has a value, a push button and a group, on a page that
/// is called `FRONT`; and with two templates, `ROW`, which has fields that an FDF file says
/// something of as well, and `SEAL`, which has one.
pub fn form() -> &'static Document {
    static FORM: OnceLock<Document> = OnceLock::new();
    FORM.get_or_init(|| {
        let mut builder = DocumentBuilder::new();
        for colour in ["1 0 0", "0 1 0", "0 0 1"] {
            builder.add_page(200.0, 300.0, |page| {
                page.raw(format!("{colour} rg 20 270 160 20 re f").as_bytes());
            });
        }
        let mut editor = opened(builder.finish()).editor();
        let rect = |row: u32| Rect {
            x0: 20.0,
            y0: f64::from(row) * 25.0,
            x1: 180.0,
            y1: f64::from(row) * 25.0 + 20.0,
        };
        let text_of = |page, row| NewFieldKind::Text {
            page,
            rect: rect(row),
            value: None,
            max_len: None,
        };
        let text = |row| text_of(0, row);
        let options = ["small", "medium", "large"].map(ChoiceOption::new);
        let buttons = (0..).zip(["red", "green", "blue"]).map(|(at, export)| {
            let mut rect = rect(4);
            rect.x0 += f64::from(at) * 40.0;
            rect.x1 = rect.x0 + 20.0;
            RadioButton {
                page: 0,
                rect,
                export: export.to_owned(),
            }
        });
        let fields = [
            ("name", 0, text(1)),
            ("notes", field_flags::MULTILINE, text(2)),
            (
                "agree",
                0,
                NewFieldKind::Checkbox {
                    page: 0,
                    rect: rect(3),
                    export: "On".to_owned(),
                    checked: false,
                },
            ),
            (
                "colour",
                0,
                NewFieldKind::Radio {
                    buttons: buttons.collect(),
                    selected: None,
                },
            ),
            (
                "size",
                0,
                NewFieldKind::ComboBox {
                    page: 0,
                    rect: rect(5),
                    options: options.to_vec(),
                    editable: false,
                    value: None,
                },
            ),
            (
                "days",
                field_flags::MULTI_SELECT,
                NewFieldKind::ListBox {
                    page: 0,
                    rect: rect(6),
                    options: options.to_vec(),
                    selected: Vec::new(),
                    top: 0,
                },
            ),
            (
                "go",
                0,
                NewFieldKind::PushButton {
                    page: 0,
                    rect: rect(7),
                    face: ButtonFace::Caption("Go".to_owned()),
                },
            ),
            ("letter", field_flags::RICH_TEXT, text(8)),
            ("person.name", 0, text(9)),
            ("person.born", 0, text(10)),
            ("item", field_flags::READ_ONLY, text_of(1, 1)),
            ("line.count", 0, text_of(1, 2)),
            (
                "tick",
                0,
                NewFieldKind::Checkbox {
                    page: 1,
                    rect: rect(3),
                    export: "Yes".to_owned(),
                    checked: false,
                },
            ),
            (
                "press",
                0,
                NewFieldKind::PushButton {
                    page: 1,
                    rect: rect(4),
                    face: ButtonFace::Caption("Press".to_owned()),
                },
            ),
            ("by", 0, text_of(2, 1)),
        ];
        for (name, flags, kind) in fields {
            let mut field = NewField::new(name, kind);
            field.flags = flags;
            editor.add_field(&field).expect("a field");
        }
        with_templates(&opened(editor.save(&WriteOptions::default())))
    })
}

/// `form`, whose first page has a name, and whose others are none of its pages and templates.
fn with_templates(form: &Document) -> Document {
    let mut editor = form.editor();
    let pages = editor.page_refs();
    let [front, row, seal] = pages[..] else {
        panic!("{pages:?}");
    };
    let document = form.cos();
    let key = |key: &str| document.intern(key.as_bytes());
    let own = |of| {
        let object = editor.get(of).expect("it is there");
        object.as_dict().expect("a dictionary").clone()
    };
    let named = |pages: &[(&str, Object)]| {
        let pages = pages.iter();
        let pages = pages.flat_map(|(name, page)| {
            let name = Object::String(PdfString::literal(name.as_bytes().to_vec()));
            [name, page.clone()]
        });
        let names = Object::Array(pages.collect());
        Object::Dict(Dict::from_iter([(key("Names"), names)]))
    };
    let trailer = document.trailer();
    let root = trailer.get_ref(key("Root")).expect("a catalogue");
    let mut catalogue = own(root);
    let tree = catalogue.get_ref(key("Pages")).expect("a page tree");
    let mut shown = own(tree);
    shown.insert(key("Kids"), Object::Array(vec![Object::Ref(front)]));
    shown.insert(key("Count"), Object::Int(1));
    let named = [
        (key("Pages"), named(&[("FRONT", Object::Ref(front))])),
        (
            key("Templates"),
            named(&[("ROW", Object::Ref(row)), ("SEAL", Object::Ref(seal))]),
        ),
    ];
    catalogue.insert(key("Names"), Object::Dict(Dict::from_iter(named)));
    let templates = [row, seal].map(|page| {
        let entries = own(page).into_iter().cloned().collect::<Vec<_>>();
        let entries = entries.into_iter().filter(|(of, _)| *of != key("Parent"));
        let mut template = Dict::from_iter(entries);
        template.insert(key("Type"), Object::Name(key("Template")));
        (page, template)
    });
    for (at, object) in [(root, catalogue), (tree, shown)]
        .into_iter()
        .chain(templates)
    {
        editor.put(at, Object::Dict(object));
    }
    opened(editor.save(&WriteOptions::default()))
}
