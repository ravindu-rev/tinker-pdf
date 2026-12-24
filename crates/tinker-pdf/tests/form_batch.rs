//! Forms by the batch (`tinker_pdf::form_batch`): a template filled from the rows of a table,
//! and a form made of the description of its fields, saved, read again and held to the rows and
//! to the description.

use std::fmt::Write as _;

use tinker_pdf::form_batch::{
    fields_from_json, fill, fill_each, join, FormTable, ImportDefect, JoinError,
};
use tinker_pdf::form_data::{FieldData, FormData};
use tinker_pdf::{
    field_flags, AddFieldError, ButtonFace, ChoiceOption, Document, DocumentBuilder,
    DocumentEditor, FieldBorder, FieldBorderStyle, FieldKind, FieldLook, FieldValue, FillError,
    MergeOptions, NewField, NewFieldKind, ObjRef, OutlineMode, RadioButton, Rect, Renaming,
    WriteOptions,
};

mod written_support;
use written_support::authored;

/// How many rows the tables have.
const ROWS: usize = 7;

fn rect(y0: f64) -> Rect {
    Rect {
        x0: 20.0,
        y0,
        x1: 180.0,
        y1: y0 + 20.0,
    }
}

fn saved(label: &str, editor: &DocumentEditor) -> Document {
    authored(label, editor.save(&WriteOptions::default()))
}

/// A form of every type of field that takes a value, on two pages, one of them with a value of
/// its own.
fn template() -> Document {
    let mut builder = DocumentBuilder::new();
    builder.add_page(200.0, 200.0, |_| {});
    builder.add_page(200.0, 200.0, |_| {});
    let blank = authored("two empty pages", builder.finish());
    let mut editor = blank.editor();
    let text = |page, y0, value: Option<&str>| NewFieldKind::Text {
        page,
        rect: rect(y0),
        value: value.map(str::to_owned),
        max_len: None,
    };
    let button = |export: &str, y0| RadioButton {
        export: export.to_owned(),
        page: 1,
        rect: Rect {
            x1: 40.0,
            ..rect(y0)
        },
    };
    let option = |(text, export): &(&str, &str)| ChoiceOption::new(*text).exported_as(*export);
    let kinds = [
        ("person.name", 0, text(0, 170.0, None)),
        ("person.town", 0, text(0, 140.0, Some("Paris"))),
        ("notes", field_flags::MULTILINE, text(0, 110.0, None)),
        (
            "agree",
            0,
            NewFieldKind::Checkbox {
                page: 0,
                rect: rect(80.0),
                export: "Yes".to_owned(),
                checked: false,
            },
        ),
        (
            "colour",
            0,
            NewFieldKind::Radio {
                buttons: vec![button("red", 170.0), button("blue", 140.0)],
                selected: None,
            },
        ),
        (
            "size",
            0,
            NewFieldKind::ComboBox {
                page: 1,
                rect: rect(110.0),
                options: SIZES.iter().map(option).collect(),
                editable: false,
                value: None,
            },
        ),
        (
            "days",
            field_flags::MULTI_SELECT,
            NewFieldKind::ListBox {
                page: 1,
                rect: rect(20.0),
                options: DAYS.iter().map(option).collect(),
                selected: Vec::new(),
                top: 0,
            },
        ),
    ];
    for (name, flags, kind) in kinds {
        let mut field = NewField::new(name, kind);
        field.flags = flags;
        editor.add_field(&field).expect(name);
    }
    saved("a template", &editor)
}

/// What the options are shown as, and what they are exported as.
const SIZES: [(&str, &str); 3] = [("Small", "S"), ("Medium", "M"), ("Large", "L")];
const DAYS: [(&str, &str); 3] = [("Monday", "mon"), ("Tuesday", "tue"), ("Friday", "fri")];

/// The names of the template's fields, in its order.
const NAMES: [&str; 7] = [
    "person.name",
    "person.town",
    "notes",
    "agree",
    "colour",
    "size",
    "days",
];

/// What the row at `at` has for each of [`NAMES`], `None` for nothing.
fn row(at: usize) -> [Option<FieldValue>; 7] {
    let text = |text: String| Some(FieldValue::Text(text));
    let size = SIZES.get(at % 4).map(|(_, export)| *export);
    // Of the three days, those that the bits of the row's number have.
    let days = DAYS
        .iter()
        .enumerate()
        .filter(|(day, _)| at >> day & 1 == 1);
    let days: Vec<String> = days.map(|(_, (_, export))| (*export).to_owned()).collect();
    [
        text(format!("No. {at}, \"Ünique\"")),
        text(format!("Town {at}")).filter(|_| at % 3 != 0),
        text(format!("first line\nline of {at}")),
        text((at % 2 == 0).to_string()),
        text(["red", "blue"][at % 2].to_owned()).filter(|_| at != 4),
        size.and_then(|size| text(size.to_owned())),
        Some(FieldValue::Many(days)),
    ]
}

/// What the fields of [`NAMES`] have once the row at `at` is filled in, as a document has it.
fn expected(at: usize) -> Vec<FieldValue> {
    let state = |state: &str| FieldValue::State(state.to_owned());
    let text = |text: String| FieldValue::Text(text);
    let days = DAYS
        .iter()
        .enumerate()
        .filter(|(day, _)| at >> day & 1 == 1);
    let days: Vec<String> = days.map(|(_, (text, _))| (*text).to_owned()).collect();
    vec![
        text(format!("No. {at}, \"Ünique\"")),
        text(match at % 3 {
            0 => "Paris".to_owned(),
            _ => format!("Town {at}"),
        }),
        text(format!("first line\nline of {at}")),
        state(["Yes", "Off"][at % 2]),
        match at {
            4 => state("Off"),
            _ => state(["red", "blue"][at % 2]),
        },
        match SIZES.get(at % 4) {
            Some((size, _)) => text((*size).to_owned()),
            None => FieldValue::None,
        },
        match &days[..] {
            [] => FieldValue::None,
            [one] => text(one.clone()),
            _ => FieldValue::Many(days),
        },
    ]
}

/// The rows as comma-separated values, written here by RFC 4180's rules.
fn as_csv() -> String {
    let mut out = NAMES.join(",");
    out.push_str("\r\n");
    for at in 0..ROWS {
        let cells = row(at).map(|value| {
            let text = match value {
                None => return String::new(),
                Some(FieldValue::Many(texts)) => texts.join("\n"),
                Some(FieldValue::Text(text)) => text,
                Some(other) => panic!("no row has {other:?}"),
            };
            format!("\"{}\"", text.replace('"', "\"\""))
        });
        out.push_str(&cells.join(","));
        out.push_str("\r\n");
    }
    out
}

/// The rows as JSON, written here by RFC 8259's rules: the first two fields in their group,
/// what is ticked `true` and what is not `false`.
fn as_json() -> String {
    let string = |text: &str| {
        let text = text.replace('"', "\\\"").replace('\n', "\\n");
        format!("\"{text}\"")
    };
    let mut out = "[\n".to_owned();
    for at in 0..ROWS {
        let values = row(at).map(|value| match value {
            None => "null".to_owned(),
            Some(FieldValue::Many(texts)) => {
                let texts: Vec<String> = texts.iter().map(|text| string(text)).collect();
                format!("[{}]", texts.join(","))
            }
            Some(FieldValue::Text(text)) if text == "true" || text == "false" => text,
            Some(FieldValue::Text(text)) => string(&text),
            Some(other) => panic!("no row has {other:?}"),
        });
        let [name, town, rest @ ..] = &values;
        let end = if at + 1 < ROWS { "," } else { "" };
        write!(out, "{{\"person\": {{\"name\": {name}, \"town\": {town}}}").expect("written");
        for (name, value) in NAMES.iter().skip(2).zip(rest) {
            write!(out, ", \"{name}\": {value}").expect("written");
        }
        writeln!(out, "}}{end}").expect("written");
    }
    out.push(']');
    out
}

/// What the fields of [`NAMES`] have in `document`, by what `called` has them called.
fn values(document: &Document, called: impl Fn(&str) -> String) -> Vec<FieldValue> {
    let fields = document.form_fields();
    let value = |name: &&str| {
        let name = called(name);
        let field = fields.iter().find(|field| field.name == name);
        field.unwrap_or_else(|| panic!("{name}")).value.clone()
    };
    NAMES.iter().map(value).collect()
}

/// AN-21.1: the rows of a table, read from comma-separated values and from JSON, are as many
/// documents, or one with as many copies, whose fields have what the rows have and what the
/// template has where a row has nothing.
#[test]
fn n_rows_make_n_filled_documents() {
    let template = template();
    let named = |name: &str| name.to_owned();
    for (form, table) in [
        ("csv", FormTable::from_csv(&as_csv())),
        ("json", FormTable::from_json(&as_json())),
    ] {
        let table = table.expect(form);
        assert_eq!(
            (table.len(), table.columns()),
            (ROWS, &NAMES.map(named)[..])
        );
        // One of each.
        let mut copies = Vec::new();
        for (at, filled) in fill_each(&template, &table).enumerate() {
            let filled = filled.expect("a row that is filled in");
            assert_eq!(filled.skipped, []);
            let document = saved(&format!("{form}, row {at}"), &filled.editor);
            assert_eq!(document.page_count(), 2);
            assert_eq!(document.form_fields().len(), NAMES.len());
            assert_eq!(values(&document, named), expected(at), "{form}, row {at}");
            copies.push(filled);
        }
        assert_eq!(copies.len(), ROWS);
        // And one of all.
        let joined = join(copies, MergeOptions::default()).expect("joined");
        assert_eq!(joined.merged.warnings, []);
        let document = saved(&format!("{form}, all of them"), &joined.editor);
        assert_eq!(document.page_count() as usize, 2 * ROWS);
        let fields = document.form_fields();
        assert_eq!(fields.len(), NAMES.len() * ROWS);
        assert_eq!(joined.copies.len(), ROWS);
        for (at, copy) in joined.copies.iter().enumerate() {
            let first = 2 * at as u32;
            assert_eq!(copy.pages, first..first + 2);
            let called = |name: &str| copy.field_name(name);
            assert_eq!(values(&document, called), expected(at), "{form}, copy {at}");
            // Each stands on the pages of its copy, and says so in its name.
            let person = if at == 0 {
                "person.name".to_owned()
            } else {
                format!("person_{}.name", at + 1)
            };
            assert_eq!(copy.field_name("person.name"), person);
            for (name, page) in [("person.name", first), ("days", first + 1)] {
                let field = fields.iter().find(|field| field.name == called(name));
                let widgets = document.page(page).expect("a page").annotations();
                let mut widgets = widgets.iter().filter_map(|widget| widget.reference);
                let widget = field.expect(name).widgets[0];
                assert!(widgets.any(|there| there == widget), "{name} of copy {at}");
            }
        }
    }
}

/// A row that a field refuses is told of with the field, and the rows after it are filled in.
#[test]
fn a_row_that_is_refused_leaves_the_others() {
    let template = template();
    let table = FormTable::from_csv("agree,size\ntrue,S\nmaybe,M\n,XL\nfalse,Large\n");
    let table = table.expect("a table");
    let filled = fill_each(&template, &table).map(|filled| match filled {
        Ok(filled) => Ok(values(&saved("a row", &filled.editor), str::to_owned)[3..6].to_vec()),
        Err(refused) => Err((refused.field, refused.reason)),
    });
    let state = |state: &str| FieldValue::State(state.to_owned());
    let refused = |name: &str| Err((name.to_owned(), FillError::ValueRefused));
    let of = |agree, size: &str| {
        Ok(vec![
            state(agree),
            state("Off"),
            FieldValue::Text(size.to_owned()),
        ])
    };
    let expected = [
        of("Yes", "Small"),
        refused("agree"),
        refused("size"),
        of("Off", "Large"),
    ];
    assert_eq!(filled.collect::<Vec<_>>(), expected);

    // A column that is no field's is refused, and one that has nothing is not looked for.
    let table = FormTable::from_csv("person.name,person.age\nAda,\nAda,36\n").expect("a table");
    let mut filled = fill_each(&template, &table);
    assert!(filled.next().expect("a row").is_ok());
    let refused = filled.next().expect("a row").err().expect("no such field");
    assert_eq!(
        (refused.field.as_str(), refused.reason),
        ("person.age", FillError::NoSuchField)
    );
    assert!(filled.next().is_none());
}

/// What a text says of a field that is not itself a text is what the field has for it.
#[test]
fn a_text_is_taken_as_the_field_has_it() {
    let template = template();
    let given = |name: &str, value: FieldValue| {
        let data = FormData {
            fields: vec![FieldData {
                name: name.to_owned(),
                value,
            }],
            ..FormData::default()
        };
        let filled = fill(&template, &data).map_err(|refused| refused.reason)?;
        let document = saved(name, &filled.editor);
        let field = document
            .form_fields()
            .into_iter()
            .find(|field| field.name == name);
        Ok(field.expect(name).value)
    };
    let text = |text: &str| FieldValue::Text(text.to_owned());
    let state = |state: &str| FieldValue::State(state.to_owned());
    let many =
        |texts: &[&str]| FieldValue::Many(texts.iter().map(|text| (*text).to_owned()).collect());
    for (name, value, expected) in [
        ("agree", text("TRUE"), Ok(state("Yes"))),
        ("agree", text("False"), Ok(state("Off"))),
        ("agree", text("Yes"), Ok(state("Yes"))),
        ("agree", text("yes"), Err(FillError::ValueRefused)),
        ("person.name", text("true"), Ok(text("true"))),
        // The lines of a text, each by what it is exported as or by what it shows.
        (
            "days",
            text("tue\r\n\"\\u0066ri\""),
            Ok(many(&["Tuesday", "Friday"])),
        ),
        ("days", text("mon"), Ok(text("Monday"))),
        ("days", text("mon\nsun"), Err(FillError::ValueRefused)),
        ("days", text(""), Ok(FieldValue::None)),
        ("size", text(""), Ok(FieldValue::None)),
        ("size", text("S\nM"), Err(FillError::ValueRefused)),
        (
            "person.name",
            many(&["a", "b"]),
            Err(FillError::ValueRefused),
        ),
    ] {
        assert_eq!(given(name, value.clone()), expected, "{name}: {value:?}");
    }
}

/// How the copies are told apart in the document of all of them is the caller's to say, and
/// what each is called is in its outline.
#[test]
fn copies_are_joined_as_they_are_asked_to_be() {
    let template = template();
    let table = FormTable::from_csv("person.name\nAda\nCharles\nGrace\n").expect("a table");
    let copies = fill_each(&template, &table)
        .enumerate()
        .map(|(at, filled)| {
            let mut filled = filled.expect("a row that is filled in");
            filled.name = ["Ada", "Charles", "Grace"][at].to_owned();
            filled
        });
    let options = MergeOptions {
        renaming: Renaming::Named,
        outline: OutlineMode::PerDocument {
            first: String::new(),
        },
    };
    let joined = join(copies, options).expect("joined");
    let names = joined
        .copies
        .iter()
        .map(|copy| copy.field_name("person.name"));
    let expected = ["person.name", "Charles_person.name", "Grace_person.name"];
    assert_eq!(names.collect::<Vec<_>>(), expected);
    let document = saved("three copies", &joined.editor);
    let titles = document.outline().into_iter().map(|entry| entry.title);
    assert_eq!(titles.collect::<Vec<_>>(), ["Ada", "Charles", "Grace"]);

    let none = join(Vec::new(), MergeOptions::default());
    assert_eq!(none.err(), Some(JoinError::NoCopies));
}

/// A table that a host makes of what it has, a row after another.
#[test]
fn rows_are_added_with_the_columns_they_need() {
    let text = |text: &str| FieldValue::Text(text.to_owned());
    let data = |fields: &[(&str, FieldValue)]| FormData {
        fields: fields
            .iter()
            .map(|(name, value)| FieldData {
                name: (*name).to_owned(),
                value: value.clone(),
            })
            .collect(),
        ..FormData::default()
    };
    let mut table = FormTable::default();
    assert!(table.is_empty());
    let first = data(&[("a.b", text("1")), ("c", FieldValue::None)]);
    let second = data(&[("d", text("2")), ("a.b", text("3")), ("d", text("4"))]);
    assert!(table.push(&first) && table.push(&second) && table.push(&data(&[])));
    assert_eq!(
        (table.len(), table.columns()),
        (3, &["a.b", "c", "d"].map(str::to_owned)[..])
    );
    assert_eq!(table.row(0), Some(data(&[("a.b", text("1"))])));
    assert_eq!(
        table.row(1),
        Some(data(&[("d", text("4")), ("a.b", text("3"))]))
    );
    assert_eq!(table.row(2), Some(data(&[])));
    assert_eq!(table.row(3), None);
    // It is the table that a text of the same rows is.
    let read = FormTable::from_csv("a.b,c,d\n1,,\n3,,4\n,,\n").expect("a table");
    assert_ne!(read, table, "the second row says them in another order");
    let read = FormTable::from_json("[{\"a\":{\"b\":1},\"c\":null},{\"d\":4,\"a.b\":3},{}]");
    assert_eq!(read.as_ref(), Ok(&table));

    let twice = FormTable::from_json("{\"a\": 1,\n\"a\": 2}").expect_err("twice");
    assert_eq!(
        (twice.line, twice.defect),
        (2, ImportDefect::Twice("a".to_owned()))
    );
}

/// What a document has of a field, all that a description can say of one.
#[derive(Debug, PartialEq)]
struct Has {
    name: &'static str,
    kind: FieldKind,
    flags: i64,
    value: FieldValue,
    /// The text of each option, and what it is exported as where that is another.
    options: Vec<(&'static str, &'static str)>,
    top: usize,
    max_len: Option<i64>,
    /// Each widget's page, box and on state.
    widgets: Vec<(u32, [f64; 4], Option<&'static str>)>,
    look: FieldLook,
    /// Its default appearance, where it has one of its own.
    da: Option<&'static str>,
    caption: Option<&'static str>,
}

/// A form of a field of every type, as it is described, and as a document is to have it.
fn described() -> Vec<(&'static str, Has)> {
    let plain = |name, kind| Has {
        name,
        kind,
        flags: 0,
        value: FieldValue::None,
        options: Vec::new(),
        top: 0,
        max_len: None,
        widgets: Vec::new(),
        look: FieldLook::default(),
        da: None,
        caption: None,
    };
    let text = |text: &str| FieldValue::Text(text.to_owned());
    let border = |colour, width, style| {
        Some(FieldBorder {
            colour,
            width,
            style,
        })
    };
    vec![
        (
            r#"{"name": "person.name", "type": "text", "page": 0, "rect": [20, 170, 180, 190],
                "value": "Ada \u00dc \"L\"", "maxLength": 40, "flags": ["Required"],
                "fontSize": 11.5, "color": [0.25, 0.5, 1], "background": [0.875],
                "border": {"color": [0, 1, 1, 0.5], "width": 2, "style": "dashed",
                           "dash": [4, 1.5]}, "rotation": 0}"#,
            Has {
                flags: field_flags::REQUIRED,
                value: text("Ada \u{dc} \"L\""),
                max_len: Some(40),
                widgets: vec![(0, [20.0, 170.0, 180.0, 190.0], None)],
                look: FieldLook {
                    background: Some(vec![0.875]),
                    border: border(
                        vec![0.0, 1.0, 1.0, 0.5],
                        2.0,
                        FieldBorderStyle::Dashed(vec![4.0, 1.5]),
                    ),
                    text: vec![0.25, 0.5, 1.0],
                    rotation: 0,
                },
                da: Some("/Helv 11.5 Tf 0.25 0.5 1 rg"),
                ..plain("person.name", FieldKind::Text)
            },
        ),
        (
            // The corners the other way round, and a flag by its place.
            r#"{"name": "person.code", "type": "text", "page": 0, "rect": [180, 160, 20, 140],
                "value": 1234567890123456789, "maxLength": 20, "flags": ["Comb", 3, "NoExport"],
                "border": {"color": [0], "style": "underline"}}"#,
            Has {
                flags: field_flags::COMB | field_flags::NO_EXPORT,
                value: text("1234567890123456789"),
                max_len: Some(20),
                widgets: vec![(0, [20.0, 140.0, 180.0, 160.0], None)],
                look: FieldLook {
                    border: border(vec![0.0], 1.0, FieldBorderStyle::Underline),
                    ..FieldLook::default()
                },
                da: Some("/Helv 0 Tf 0 g"),
                ..plain("person.code", FieldKind::Text)
            },
        ),
        (
            r#"{"name": "agree", "type": "checkbox", "page": 1, "rect": [20, 170, 40, 190],
                "value": true, "export": "agreed", "color": [1, 0, 0],
                "flags": ["ReadOnly"], "border": {"color": [0], "style": "inset"},
                "rotation": 270}"#,
            Has {
                flags: field_flags::READ_ONLY,
                value: FieldValue::State("agreed".to_owned()),
                widgets: vec![(1, [20.0, 170.0, 40.0, 190.0], Some("agreed"))],
                look: FieldLook {
                    border: border(vec![0.0], 1.0, FieldBorderStyle::Inset),
                    text: vec![1.0, 0.0, 0.0],
                    background: None,
                    rotation: 270,
                },
                da: Some("/Helv 0 Tf 1 0 0 rg"),
                ..plain("agree", FieldKind::Checkbox)
            },
        ),
        (
            r#"{"name": "size", "type": "radio", "value": "M", "flags": ["NoToggleToOff"],
                "buttons": [{"export": "S", "page": 0, "rect": [20, 110, 40, 130]},
                            {"export": "M", "page": 1, "rect": [60, 110, 80, 130]}]}"#,
            Has {
                flags: field_flags::RADIO | field_flags::NO_TOGGLE_TO_OFF,
                value: FieldValue::State("M".to_owned()),
                widgets: vec![
                    (0, [20.0, 110.0, 40.0, 130.0], Some("S")),
                    (1, [60.0, 110.0, 80.0, 130.0], Some("M")),
                ],
                ..plain("size", FieldKind::Radio)
            },
        ),
        (
            r#"{"name": "send", "type": "pushbutton", "page": 1, "rect": [100, 170, 180, 190],
                "caption": "Send", "fontSize": 9, "background": [0.75],
                "border": {"color": [0], "style": "beveled"}}"#,
            Has {
                flags: field_flags::PUSH_BUTTON,
                widgets: vec![(1, [100.0, 170.0, 180.0, 190.0], None)],
                look: FieldLook {
                    background: Some(vec![0.75]),
                    border: border(vec![0.0], 1.0, FieldBorderStyle::Beveled),
                    ..FieldLook::default()
                },
                da: Some("/Helv 9 Tf 0 g"),
                caption: Some("Send"),
                ..plain("send", FieldKind::PushButton)
            },
        ),
        (
            r#"{"name": "town", "type": "combobox", "page": 1, "rect": [20, 80, 180, 100],
                "options": ["London", {"text": "Paris", "export": "PAR"}], "value": "PAR",
                "flags": ["Edit", "Sort"]}"#,
            Has {
                flags: field_flags::COMBO | field_flags::EDIT | field_flags::SORT,
                value: text("Paris"),
                options: vec![("London", "London"), ("Paris", "PAR")],
                widgets: vec![(1, [20.0, 80.0, 180.0, 100.0], None)],
                da: Some("/Helv 0 Tf 0 g"),
                ..plain("town", FieldKind::ComboBox)
            },
        ),
        (
            r#"{"name": "days", "type": "listbox", "page": 1, "rect": [20, 20, 180, 40],
                "options": [{"text": "Monday", "export": "mon"}, "Tuesday", "Friday"],
                "value": ["Friday", "mon"], "flags": ["MultiSelect"], "topIndex": 1,
                "fontSize": 12}"#,
            Has {
                flags: field_flags::MULTI_SELECT,
                value: FieldValue::Many(vec!["Monday".to_owned(), "Friday".to_owned()]),
                options: vec![
                    ("Monday", "mon"),
                    ("Tuesday", "Tuesday"),
                    ("Friday", "Friday"),
                ],
                top: 1,
                widgets: vec![(1, [20.0, 20.0, 180.0, 40.0], None)],
                da: Some("/Helv 12 Tf 0 g"),
                ..plain("days", FieldKind::ListBox)
            },
        ),
        (
            r#"{"name": "signed", "type": "signature", "page": 0, "rect": [20, 20, 180, 60],
                "background": [1, 1, 0.5], "border": {"color": [0], "style": "solid"}}"#,
            Has {
                widgets: vec![(0, [20.0, 20.0, 180.0, 60.0], None)],
                look: FieldLook {
                    background: Some(vec![1.0, 1.0, 0.5]),
                    border: border(vec![0.0], 1.0, FieldBorderStyle::Solid),
                    ..FieldLook::default()
                },
                ..plain("signed", FieldKind::Signature)
            },
        ),
    ]
}

/// AN-21.2: a form of a field of every type, made of its description in JSON, has in the saved
/// file what the description says of each, and nothing the strict validator finds.
#[test]
fn a_form_from_json_re_reads_to_its_description() {
    let described = described();
    let fields: Vec<&str> = described.iter().map(|(text, _)| *text).collect();
    let text = format!(
        "{{\"format\": \"tinker-pdf/form\", \"version\": 1, \"fields\": [{}]}}",
        fields.join(",\n")
    );
    let fields = fields_from_json(&text).expect("a description");
    let mut builder = DocumentBuilder::new();
    builder.add_page(200.0, 200.0, |_| {});
    builder.add_page(200.0, 200.0, |_| {});
    let blank = authored("two empty pages", builder.finish());
    let mut editor = blank.editor();
    let added = editor.add_fields(&fields).expect("every field is made");
    let form = saved("a form from JSON", &editor);
    let there = form.form_fields();
    assert_eq!(there.len(), described.len());

    let place = |widget: ObjRef| -> (u32, [f64; 4]) {
        let mut pages = (0..form.page_count()).flat_map(|at| {
            let page = form.page(at).expect("a page").annotations().into_iter();
            page.map(move |annotation| (at, annotation))
        });
        let (page, annotation) = pages
            .find(|(_, annotation)| annotation.reference == Some(widget))
            .expect("a widget on a page");
        let (x0, y0, x1, y1) = annotation.rect;
        (page, [x0, y0, x1, y1])
    };
    for ((field, reference), (text, expected)) in there.iter().zip(added).zip(described) {
        assert_eq!(field.reference, reference);
        assert_eq!(field.name, expected.name);
        assert_eq!(field.kind, expected.kind, "{text}");
        assert_eq!(field.flags, expected.flags, "{text}");
        assert_eq!(field.value, expected.value, "{text}");
        assert_eq!(field.default, expected.value, "{text}");
        let options = field.options.iter().enumerate();
        let options = options.map(|(at, option)| (option.as_str(), field.export_of(at)));
        let of = expected
            .options
            .iter()
            .map(|(text, export)| (*text, Some(*export)));
        assert_eq!(
            options.collect::<Vec<_>>(),
            of.collect::<Vec<_>>(),
            "{text}"
        );
        assert_eq!(field.top_index, expected.top, "{text}");
        assert_eq!(field.max_len, expected.max_len, "{text}");
        assert_eq!(field.widgets.len(), expected.widgets.len(), "{text}");
        for (widget, (page, rect, state)) in field.widgets.iter().zip(expected.widgets) {
            assert_eq!(place(*widget), (page, rect), "{text}");
            assert_eq!(
                form.field_look(*widget),
                Some(expected.look.clone()),
                "{text}"
            );
            if let Some(state) = state {
                let mut turned = form.editor();
                let filled = turned.fill_field(expected.name, state);
                let is_refused = field.flags & field_flags::READ_ONLY != 0;
                assert_eq!(filled.is_err(), is_refused, "{text}: {state}");
            }
        }
        let da = field.default_appearance.as_deref();
        assert_eq!(da, expected.da.map(str::as_bytes), "{text}");
        let face = form.button_face(field.widgets[0]);
        let caption = expected
            .caption
            .map(|text| ButtonFace::Caption(text.to_owned()));
        assert_eq!(face, caption, "{text}");
    }

    // And a form that a field of it cannot be in is not begun.
    let mut again = form.editor();
    let refused = again
        .add_fields(&fields[7..])
        .expect_err("there is one of its name");
    let taken = AddFieldError::NameTaken("signed".to_owned());
    assert_eq!((refused.field.as_str(), refused.reason), ("signed", taken));
    let mut fields = fields;
    fields[7].name = "signed.too".to_owned();
    fields[0].name = "someone".to_owned();
    let refused = again.add_fields(&[fields[0].clone(), fields[7].clone()]);
    let beneath = AddFieldError::AncestorIsTerminal("signed".to_owned());
    assert_eq!(refused.expect_err("it is a field").reason, beneath);
    assert!(!again.is_dirty());
}
