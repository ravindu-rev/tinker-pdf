//! The fields of a form written as a text (`tinker_pdf::form_batch::export`), in each of its
//! formats: held to what the fields are, and read back into another copy of the form. And what
//! many copies have as one table: held to the table that they were filled from.

use tinker_pdf::form_batch::{
    export, fields_from_json, fill, fill_each, import, ExportError, ExportFormat, FormTable,
};
use tinker_pdf::form_data::{FieldData, FormData};
use tinker_pdf::{
    field_flags, ButtonFace, ChoiceOption, Document, DocumentBuilder, FieldKind, FieldValue,
    NewField, NewFieldKind, RadioButton, Rect, WriteOptions,
};

mod render_support;
mod written_support;
use render_support::raw_pdf;
use written_support::authored;

const FORMATS: [ExportFormat; 3] = [ExportFormat::Csv, ExportFormat::Json, ExportFormat::Xml];

fn rect(at: usize) -> Rect {
    let y0 = 780.0 - 40.0 * at as f64;
    Rect {
        x0: 20.0,
        y0,
        x1: 180.5,
        y1: y0 + 30.0,
    }
}

fn option(text: &str, export: Option<&str>) -> ChoiceOption {
    let option = ChoiceOption::new(text);
    match export {
        Some(export) => option.exported_as(export),
        None => option,
    }
}

/// Fields of every type, some of them with values that no format has as they are: what is to a
/// format the end of a value, of a line or of a string, and texts of no characters.
fn fields() -> Vec<NewField> {
    let mut fields: Vec<NewField> = Vec::new();
    let mut add = |name: &str, flags: i64, kind: &dyn Fn(u32, Rect) -> NewFieldKind| {
        let at = fields.len();
        let mut field = NewField::new(name, kind((at / 15) as u32, rect(at % 15)));
        field.flags = flags;
        fields.push(field);
    };
    let text = |value: Option<&str>, max_len| {
        let value = value.map(str::to_owned);
        move |page, rect| NewFieldKind::Text {
            page,
            rect,
            value: value.clone(),
            max_len,
        }
    };
    let check = |export: &str, checked| {
        let export = export.to_owned();
        move |page, rect| NewFieldKind::Checkbox {
            page,
            rect,
            export: export.clone(),
            checked,
        }
    };
    let radio = |selected: Option<&str>| {
        let selected = selected.map(str::to_owned);
        move |page, rect: Rect| {
            let button = |(at, export): (usize, &&str)| RadioButton {
                export: (*export).to_owned(),
                page,
                rect: Rect {
                    x0: rect.x0 + 40.0 * at as f64,
                    x1: rect.x0 + 40.0 * at as f64 + 30.0,
                    ..rect
                },
            };
            NewFieldKind::Radio {
                buttons: ["S", "M, <i>", "\"L\""]
                    .iter()
                    .enumerate()
                    .map(button)
                    .collect(),
                selected: selected.clone(),
            }
        }
    };
    let combo = |editable, value: Option<&str>| {
        let value = value.map(str::to_owned);
        move |page, rect| NewFieldKind::ComboBox {
            page,
            rect,
            options: vec![option("London", None), option("Paris", Some("PAR"))],
            editable,
            value: value.clone(),
        }
    };
    let list = |selected: &[usize], top| {
        let selected = selected.to_vec();
        move |page, rect| NewFieldKind::ListBox {
            page,
            rect,
            options: vec![
                option("Monday", Some("mon")),
                option("\"Tuesday\"", None),
                option("Friday, late", Some("fri\nlate")),
                option("\tnever", Some("")),
            ],
            selected: selected.clone(),
            top,
        }
    };
    let (required, several) = (field_flags::REQUIRED, field_flags::MULTI_SELECT);
    add(
        "person.name",
        required,
        &text(Some("Ada \"Countess\", Lovelace"), Some(64)),
    );
    let lines = "first\r\nsecond\nthird\ttab é \u{1F600} ]]> <a href='x'>&amp;</a>";
    add("notes", field_flags::MULTILINE, &text(Some(lines), None));
    add("spaced", 0, &text(Some("  a b  "), None));
    add("empty", 0, &text(Some(""), None));
    add(
        "none",
        field_flags::READ_ONLY | field_flags::NO_EXPORT,
        &text(None, None),
    );
    add("code", field_flags::COMB, &text(Some("12345"), Some(5)));
    add("agree", 0, &check("Yes & <No>", true));
    add("later", 0, &check("Yes", false));
    add(
        "size",
        field_flags::NO_TOGGLE_TO_OFF,
        &radio(Some("M, <i>")),
    );
    add("other size", 0, &radio(None));
    add("town", 0, &combo(false, Some("Paris")));
    add("any town", 0, &combo(true, Some("\"Elsewhere\"\u{B7}")));
    add("no town", 0, &combo(false, None));
    add("days", several, &list(&[0, 1, 2, 3], 1));
    add("a day", 0, &list(&[2], 0));
    add("a quoted day", 0, &list(&[1], 0));
    add("no exported day", 0, &list(&[3], 0));
    add("no day", several, &list(&[], 0));
    add("send", 0, &|page, rect| NewFieldKind::PushButton {
        page,
        rect,
        face: ButtonFace::Caption("Send, \"now\"".to_owned()),
    });
    add("signed", 0, &|page, rect| NewFieldKind::Signature {
        page,
        rect,
    });
    fields
}

/// `fields` with nothing filled in.
fn blank(mut fields: Vec<NewField>) -> Vec<NewField> {
    for field in &mut fields {
        match &mut field.kind {
            NewFieldKind::Text { value, .. } | NewFieldKind::ComboBox { value, .. } => {
                *value = None;
            }
            NewFieldKind::Checkbox { checked, .. } => *checked = false,
            NewFieldKind::Radio { selected, .. } => *selected = None,
            NewFieldKind::ListBox { selected, .. } => selected.clear(),
            _ => {}
        }
    }
    fields
}

/// A form of two pages with these fields.
fn form(label: &str, fields: &[NewField]) -> Document {
    let mut builder = DocumentBuilder::new();
    for _ in 0..2 {
        builder.add_page(200.0, 820.0, |_| {});
    }
    let pages = authored("two empty pages", builder.finish());
    let mut editor = pages.editor();
    editor.add_fields(fields).expect(label);
    authored(label, editor.save(&WriteOptions::default()))
}

fn values(document: &Document) -> Vec<(String, FieldValue)> {
    let fields = document.form_fields().into_iter();
    fields.map(|field| (field.name, field.value)).collect()
}

/// AN-22.1: a form's fields in each format are read back as the values they have, and those
/// fill another copy of the form as the first is: whether what a field has is what it goes
/// back to or not.
#[test]
fn exports_re_import_to_the_values() {
    let empty = form("a blank form", &blank(fields()));
    let made = form("a form with values", &fields());
    let data = FormData::from_fields(&made.form_fields());
    let filled = fill(&empty, &data).expect("the form takes its own values");
    let filled = filled.editor.save(&WriteOptions::default());
    let filled = authored("a form that is filled in", filled);
    assert_eq!(values(&filled), values(&made));

    let is_filled = values(&made)
        .into_iter()
        .filter(|(_, value)| *value != FieldValue::None);
    assert_eq!(is_filled.count(), 15);
    for format in FORMATS {
        for (label, document) in [("made", &made), ("filled", &filled), ("blank", &empty)] {
            let text = export(document, format).expect(label);
            assert_eq!(ExportFormat::of(&text), format);
            let read = import(&text, format).unwrap_or_else(|error| panic!("{error}\n{text}"));
            let expected = FormData::from_fields(&document.form_fields());
            assert_eq!(read, expected, "{format:?}, {label}");

            let copy = fill(&empty, &read).expect("the form takes its own values");
            assert_eq!(copy.skipped, []);
            let copy = authored("a copy", copy.editor.save(&WriteOptions::default()));
            assert_eq!(values(&copy), values(document), "{format:?}, {label}");
        }
    }
}

/// What an export says of the fields is what they are: each is written out here.
#[test]
fn an_export_says_what_each_field_is() {
    let place = |at: usize| (0, rect(at));
    let mut fields = Vec::new();
    let mut add = |name: &str, flags: i64, kind: NewFieldKind| {
        let mut field = NewField::new(name, kind);
        field.flags = flags;
        fields.push(field);
    };
    let (page, rect) = place(0);
    let flags = field_flags::REQUIRED | field_flags::DO_NOT_SCROLL;
    let kind = NewFieldKind::Text {
        page,
        rect,
        value: Some("Ada".to_owned()),
        max_len: Some(32),
    };
    add("person.name", flags, kind);
    let (page, rect) = place(1);
    let kind = NewFieldKind::ComboBox {
        page,
        rect,
        options: vec![option("London", None), option("Paris", Some("PAR"))],
        editable: true,
        value: None,
    };
    add("town", 0, kind);
    let (page, rect) = place(2);
    let kind = NewFieldKind::ListBox {
        page,
        rect,
        options: vec![
            option("Monday", Some("mon")),
            option("Friday", Some("fri")),
            option("Sunday", Some("sun")),
        ],
        selected: Vec::new(),
        top: 1,
    };
    add("days", field_flags::MULTI_SELECT, kind);
    let (page, rect) = place(3);
    let kind = NewFieldKind::Checkbox {
        page,
        rect,
        export: "Yes".to_owned(),
        checked: false,
    };
    add("agree", 0, kind);
    let (page, rect) = place(4);
    let button = |export: &str, x0| RadioButton {
        export: export.to_owned(),
        page,
        rect: Rect {
            x0,
            x1: x0 + 30.0,
            ..rect
        },
    };
    let kind = NewFieldKind::Radio {
        buttons: vec![button("S", 20.0), button("M", 60.0)],
        selected: Some("M".to_owned()),
    };
    add("size", field_flags::NO_TOGGLE_TO_OFF, kind);
    let (page, rect) = place(5);
    let kind = NewFieldKind::PushButton {
        page,
        rect,
        face: ButtonFace::Caption("Send".to_owned()),
    };
    add("send", field_flags::NO_EXPORT, kind);
    let (page, rect) = place(6);
    add("signed", 0, NewFieldKind::Signature { page, rect });

    // Three are filled in after the form is made, and so go back to what it was made with.
    let document = form("a form", &fields);
    let mut editor = document.editor();
    editor.fill_field("town", "Paris").expect("filled");
    editor.fill_field("agree", "Yes").expect("filled");
    editor.select_options("days", &[1, 2]).expect("filled");
    let document = authored("a form filled in", editor.save(&WriteOptions::default()));

    let csv = [
        "name,type,value,default,flags,maxLength,options",
        "person.name,text,Ada,Ada,Required DoNotScroll,32,",
        "town,combobox,PAR,,Edit,,\"London\nParis\tPAR\"",
        "days,listbox,\"fri\nsun\",,MultiSelect,,\"Monday\tmon\nFriday\tfri\nSunday\tsun\"",
        "agree,checkbox,Yes,Off,,,Yes",
        "size,radio,M,M,NoToggleToOff,,\"S\nM\"",
        "send,pushbutton,,,NoExport,,",
        "signed,signature,,,,,",
        "",
    ];
    assert_eq!(
        export(&document, ExportFormat::Csv).expect("written"),
        csv.join("\r\n")
    );

    let json = r#"{"format":"tinker-pdf/form","version":1,"fields":[
{"name":"person.name","type":"text","page":0,"rect":[20,780,180.5,810],"value":"Ada","flags":["Required","DoNotScroll"],"maxLength":32},
{"name":"town","type":"combobox","page":0,"rect":[20,740,180.5,770],"value":"PAR","default":"","flags":["Edit"],"options":["London",{"text":"Paris","export":"PAR"}]},
{"name":"days","type":"listbox","page":0,"rect":[20,700,180.5,730],"value":["fri","sun"],"default":[],"flags":["MultiSelect"],"options":[{"text":"Monday","export":"mon"},{"text":"Friday","export":"fri"},{"text":"Sunday","export":"sun"}],"topIndex":1},
{"name":"agree","type":"checkbox","export":"Yes","page":0,"rect":[20,660,180.5,690],"value":"Yes","default":"Off"},
{"name":"size","type":"radio","buttons":[{"export":"S","page":0,"rect":[20,620,50,650]},{"export":"M","page":0,"rect":[60,620,90,650]}],"value":"M","flags":["NoToggleToOff"]},
{"name":"send","type":"pushbutton","caption":"Send","page":0,"rect":[20,580,180.5,610],"flags":["NoExport"]},
{"name":"signed","type":"signature","page":0,"rect":[20,540,180.5,570]}
]}
"#;
    assert_eq!(
        export(&document, ExportFormat::Json).expect("written"),
        json
    );

    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<form format="tinker-pdf/form" version="1">
  <field name="person.name" type="text" flags="Required DoNotScroll" maxLength="32">
    <value>Ada</value>
    <default>Ada</default>
  </field>
  <field name="town" type="combobox" flags="Edit">
    <value>PAR</value>
    <option>London</option>
    <option export="PAR">Paris</option>
  </field>
  <field name="days" type="listbox" flags="MultiSelect">
    <value>fri</value>
    <value>sun</value>
    <option export="mon">Monday</option>
    <option export="fri">Friday</option>
    <option export="sun">Sunday</option>
  </field>
  <field name="agree" type="checkbox">
    <value>Yes</value>
    <default>Off</default>
    <option>Yes</option>
  </field>
  <field name="size" type="radio" flags="NoToggleToOff">
    <value>M</value>
    <default>M</default>
    <option>S</option>
    <option>M</option>
  </field>
  <field name="send" type="pushbutton" flags="NoExport"/>
  <field name="signed" type="signature"/>
</form>
"#;
    assert_eq!(export(&document, ExportFormat::Xml).expect("written"), xml);
}

/// The JSON of a form is the description of one: what is read of it is what the form was made
/// with, which has no looks here, and the form that is made of it is exported as the first.
#[test]
fn a_form_is_made_again_of_its_export() {
    let described = fields();
    let document = form("a form", &described);
    let text = export(&document, ExportFormat::Json).expect("written");
    let read = fields_from_json(&text).unwrap_or_else(|error| panic!("{error}\n{text}"));
    assert_eq!(read, described);
    let again = form("the form again", &read);
    assert_eq!(
        export(&again, ExportFormat::Json).as_deref(),
        Ok(text.as_str())
    );

    // One that goes back to something else than it has is not made as it is, and that is said.
    let mut editor = document.editor();
    editor.fill_field("spaced", "other").expect("filled");
    let document = authored("a form filled in", editor.save(&WriteOptions::default()));
    let text = export(&document, ExportFormat::Json).expect("written");
    let error = fields_from_json(&text).expect_err("no such key");
    assert_eq!(error.to_string(), "line 4: there is no `default` here");
}

/// What the engine makes no field with: several widgets, one that no page has and one without a
/// place, a list of annotations that two pages have, buttons whose states are their places, a
/// type that there is none of, no name, two of one name, and a flag of no name.
#[test]
fn what_no_field_is_made_with_is_exported_too() {
    let said = |text: &str| text.as_bytes().to_vec();
    let mut objects = vec![
        said("<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [6 0 R 7 0 R 8 0 R 9 0 R 10 0 R 11 0 R] >> >>"),
        said("<< /Type /Pages /Kids [3 0 R 4 0 R 3 0 R] /Count 3 /MediaBox [0 0 100 100] >>"),
        said("<< /Type /Page /Parent 2 0 R >>"),
        said("<< /Type /Page /Parent 2 0 R /Annots 5 0 R >>"),
        said("[6 0 R 12 0 R 13 0 R 14 0 R 15 0 R]"),
        // A text and its widget in one, whose value is not what it goes back to.
        said("<< /Subtype /Widget /T (a) /FT /Tx /V (new) /DV (old) /Ff 2147483652 /MaxLen -1 /Rect [9 8 1 2] >>"),
        // Two boxes that turn on states of two names, one of them on no page.
        said("<< /T (b) /FT /Btn /V /On /Kids [12 0 R 16 0 R] >>"),
        // Buttons whose states are their places, called otherwise.
        said("<< /T (c) /FT /Btn /Ff 32768 /V /1 /Opt [(Red) (Blue)] /Kids [13 0 R 14 0 R] >>"),
        said("<< /FT /Tx /V (nameless) >>"),
        said("<< /T (d) /FT /Odd /V (typeless) /Kids [15 0 R] >>"),
        said("<< /T (d) /FT /Tx /V (again) >>"),
    ];
    let states = |parent: u32, state: &str, rect: &str| {
        let widget = format!(
            "<< /Subtype /Widget /Parent {parent} 0 R /AP << /N << /Off 17 0 R /{state} 17 0 R >> >> {rect} >>"
        );
        widget.into_bytes()
    };
    objects.push(states(7, "On", "/Rect [0 0 5 5]"));
    objects.push(states(8, "0", "/Rect [10 0 15 5]"));
    objects.push(states(8, "1", ""));
    objects.push(said("<< /Subtype /Widget /Parent 10 0 R >>"));
    objects.push(states(7, "Other", "/Rect [20 0 25.25 5]"));
    objects.push(render_support::raw_stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 5 5]",
        b"",
    ));
    let document = Document::open(raw_pdf(&objects)).expect("the document opens");
    let kinds: Vec<_> = document
        .form_fields()
        .iter()
        .map(|field| field.kind)
        .collect();
    assert_eq!(kinds[4], FieldKind::Unknown);

    let json = r#"{"format":"tinker-pdf/form","version":1,"fields":[
{"name":"a","type":"text","page":1,"rect":[1,2,9,8],"value":"new","default":"old","flags":["NoExport",32],"maxLength":-1},
{"name":"b","type":"checkbox","widgets":[{"export":"On","page":1,"rect":[0,0,5,5]},{"export":"Other","rect":[20,0,25.25,5]}],"value":"On","default":"Off"},
{"name":"c","type":"radio","buttons":[{"export":"0","text":"Red","page":1,"rect":[10,0,15,5]},{"export":"1","text":"Blue","page":1}],"value":"1","default":"Off"},
{"name":"","type":"text","value":"nameless","default":""},
{"name":"d","type":"unknown","page":1,"value":"typeless","default":""},
{"name":"d","type":"text","value":"again","default":""}
]}
"#;
    assert_eq!(
        export(&document, ExportFormat::Json).expect("written"),
        json
    );
    let csv = export(&document, ExportFormat::Csv).expect("written");
    let lines: Vec<&str> = csv.split("\r\n").collect();
    assert_eq!(lines[1], "a,text,new,old,NoExport 32,-1,");
    assert_eq!(lines[2], "b,checkbox,On,,,,\"On\nOther\"");
    assert_eq!(lines[3], "c,radio,1,,,,\"Red\t0\nBlue\t1\"");
    assert_eq!(lines[4], "\"\",text,nameless,,,,");

    // Nothing is filled in by no name.
    let mut expected = FormData::from_fields(&document.form_fields());
    expected.fields.retain(|field| !field.name.is_empty());
    assert_eq!(expected.fields.len(), 5);
    for format in FORMATS {
        let text = export(&document, format).expect("written");
        assert_eq!(import(&text, format).as_ref(), Ok(&expected), "{format:?}");
    }
}

/// XML has no way to write some characters, and the others have.
#[test]
fn a_character_that_a_format_has_not_is_refused_with_the_field() {
    let kind = |value: &str| NewFieldKind::Text {
        page: 0,
        rect: rect(0),
        value: Some(value.to_owned()),
        max_len: None,
    };
    let fields = [
        NewField::new("a", kind("plain")),
        NewField::new("b", kind("a\u{1}b")),
    ];
    let document = form("a form", &fields);
    let refused = export(&document, ExportFormat::Xml);
    assert_eq!(refused, Err(ExportError::NotRepresentable("b".to_owned())));
    let expected = FormData::from_fields(&document.form_fields());
    for format in [ExportFormat::Csv, ExportFormat::Json] {
        let text = export(&document, format).expect("written");
        assert_eq!(import(&text, format).as_ref(), Ok(&expected));
    }
}

/// What the copy at `at` of the form of [`fields`] has in each field that can have something,
/// as data exported of it has it: no two copies the same, and each field with and without a
/// value where it can be without one.
fn row(at: usize) -> FormData {
    let text = |text: &str| FieldValue::Text(text.to_owned());
    let state = |state: &str| FieldValue::State(state.to_owned());
    let every = |nth: usize, value: FieldValue| match at % nth {
        0 => FieldValue::None,
        _ => value,
    };
    let days = ["mon", "\"Tuesday\"", "fri\nlate", ""];
    let mut selected = days.iter().enumerate();
    let selected = selected.by_ref().filter(|(day, _)| at >> day & 1 == 1);
    let mut selected: Vec<String> = selected.map(|(_, day)| (*day).to_owned()).collect();
    let selected = match selected.len() {
        0 => FieldValue::None,
        1 => FieldValue::Text(selected.remove(0)),
        _ => FieldValue::Many(selected),
    };
    let values = [
        (
            "person.name",
            text(&format!("Copy \"{at}\", the {}th", at + 1)),
        ),
        ("notes", every(3, text(&format!("line\r\nline {at}\n")))),
        ("spaced", every(4, text(&" ".repeat(at)))),
        ("empty", every(2, text(""))),
        ("none", FieldValue::None),
        ("code", text(&format!("{:05}", at * 7_919 % 100_000))),
        ("agree", state(["Off", "Yes & <No>"][at % 2])),
        ("later", state(["Yes", "Off"][at % 2])),
        ("size", state(["S", "M, <i>", "\"L\"", "Off"][at % 4])),
        ("other size", state("Off")),
        ("town", every(3, text(["London", "PAR"][at % 2]))),
        ("any town", every(2, text(&format!("Town no. {at}")))),
        ("no town", FieldValue::None),
        ("days", selected),
        ("a day", every(2, text(days[at % 4]))),
        ("a quoted day", text("\"Tuesday\"")),
        ("no exported day", every(3, text(""))),
        ("no day", FieldValue::None),
    ];
    let fields = values.map(|(name, value)| FieldData {
        name: name.to_owned(),
        value,
    });
    FormData {
        fields: fields.to_vec(),
        ..FormData::default()
    }
}

/// AN-22.2: the copies of a form that are filled from a table come to that table again, each
/// to its row, and either text of it makes the same copies.
#[test]
fn copies_aggregate_into_the_table() {
    let empty = form("a blank form", &blank(fields()));
    let mut table = FormTable::default();
    for at in 0..16 {
        assert!(table.push(&row(at)));
    }
    let gathered = |table: &FormTable| {
        let mut gathered = FormTable::default();
        for (at, copy) in fill_each(&empty, table).enumerate() {
            let copy = copy.unwrap_or_else(|no| panic!("row {at}: {no}"));
            let copy = copy.editor.save(&WriteOptions::default());
            assert!(gathered.push_copy(&authored("a returned copy", copy)));
        }
        gathered
    };
    assert_eq!(gathered(&table), table);

    let csv = table.to_csv();
    let csv = FormTable::from_csv(&csv).unwrap_or_else(|no| panic!("{no}\n{csv}"));
    assert_eq!(gathered(&csv), table);
    let json = table.to_json().expect("it is written");
    let json = FormTable::from_json(&json).unwrap_or_else(|no| panic!("{no}\n{json}"));
    assert_eq!(gathered(&json), table);

    // A copy of another edition of the form has a column more, and lacks one.
    let mut other = blank(fields());
    other.remove(0);
    other[0].name = "remarks".to_owned();
    let other = form("another edition", &other);
    assert!(table.push_copy(&other));
    let columns = table.columns();
    assert_eq!(columns.len(), row(0).fields.len() + 1);
    assert_eq!(columns.last().map(String::as_str), Some("remarks"));
    let last = table.row(16).expect("its row").fields;
    let last: Vec<&str> = last.iter().map(|field| field.name.as_str()).collect();
    assert_eq!(
        last,
        ["agree", "later", "size", "other size"],
        "what is off"
    );
}

/// The two texts of a table, written out here by their formats (RFC 4180, RFC 8259).
#[test]
fn a_table_is_written_as_it_is_read() {
    let text = |text: &str| FieldValue::Text(text.to_owned());
    let several = |texts: &[&str]| {
        let texts = texts.iter().map(|text| (*text).to_owned());
        FieldValue::Many(texts.collect())
    };
    let of = |rows: &[&[(&str, FieldValue)]]| {
        let mut table = FormTable::default();
        for row in rows {
            let fields = row.iter().map(|(name, value)| FieldData {
                name: (*name).to_owned(),
                value: value.clone(),
            });
            let row = FormData {
                fields: fields.collect(),
                ..FormData::default()
            };
            assert!(table.push(&row));
        }
        table
    };
    let table = of(&[
        &[
            ("b", FieldValue::None),
            ("a, \"x\"", text("1")),
            ("c", several(&["mon", "fri\nlate", ""])),
        ],
        &[("c", several(&[])), ("b", text(""))],
        &[],
        // There is no filling in a field that has no name.
        &[("", text("nameless")), ("d", text(" On"))],
    ]);
    assert_eq!(table.columns(), ["b", "a, \"x\"", "c", "d"]);

    let csv = [
        "b,\"a, \"\"x\"\"\",c,d",
        ",1,\"mon\n\"\"fri\\nlate\"\"\n\"\"\"\"\",",
        "\"\",,\"\",",
        ",,,",
        ",,,\" On\"",
        "",
    ];
    assert_eq!(table.to_csv(), csv.join("\r\n"));
    let read = FormTable::from_csv(&table.to_csv()).expect("a table");
    let lines = text("mon\n\"fri\\nlate\"\n\"\"");
    let expected = of(&[
        &[
            ("b", FieldValue::None),
            ("a, \"x\"", text("1")),
            ("c", lines),
            ("d", FieldValue::None),
        ],
        &[("b", text("")), ("c", text(""))],
        &[],
        &[("d", text(" On"))],
    ]);
    assert_eq!(read, expected);

    let json = r#"[
{"b":null,"a, \"x\"":"1","c":["mon","fri\nlate",""],"d":null},
{"c":[],"b":""},
{},
{"d":" On"}
]
"#;
    assert_eq!(table.to_json().as_deref(), Ok(json));
    assert_eq!(FormTable::from_json(json).as_ref(), Ok(&table));
}
