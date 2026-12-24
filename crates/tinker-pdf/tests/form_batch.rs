//! Forms by the batch (`tinker_pdf::form_batch`): a template filled from the rows of a table,
//! saved, read again and held to the rows it was filled from.

use std::fmt::Write as _;

use tinker_pdf::form_batch::{fill, fill_each, join, FormTable, ImportDefect, JoinError};
use tinker_pdf::form_data::{FieldData, FormData};
use tinker_pdf::{
    field_flags, ChoiceOption, Document, DocumentBuilder, DocumentEditor, FieldValue, FillError,
    MergeOptions, NewField, NewFieldKind, OutlineMode, RadioButton, Rect, Renaming, WriteOptions,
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
