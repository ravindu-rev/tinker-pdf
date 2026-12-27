//! The fields of a form written as a text, each with what it is and what it has, and their
//! values read back from one.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fmt::{self, Write as _};

use tinker_pdf_content::serialize::json_string;
use tinker_pdf_cos::{form, pages, Field, FieldKind, FieldValue, Name, Rect, Resolve};
use tinker_pdf_xml::{Event, Limits, Source};

use super::description::{fields_in, Member, FORMAT, FORM_FORMAT_VERSION, TYPES};
use super::{csv, item, lines_of, selections, wrong, ImportDefect, ImportError};
use crate::form_data::{escape_xml, xml_char, FieldData, FormData};
use crate::json::Value;
use crate::{field_flags, ButtonFace, ChoiceOption, Document};

/// The most that is written of a form, in bytes: any number of widgets may have the one caption,
/// or the one state, and it is written with each.
pub(super) const MAX_EXPORT_BYTES: usize = 1 << 28;

/// What the type of a field is called that has none, or one that there is none of.
const UNKNOWN: &str = "unknown";

/// The columns of the comma-separated values.
const COLUMNS: [&str; 7] = [
    "name",
    "type",
    "value",
    "default",
    "flags",
    "maxLength",
    "options",
];

/// A text that the fields of a form are written as ([`export`]) and their values read from
/// ([`import`]).
///
/// Each says of every field its name; its type, by what [`fields_from_json`] calls it, or
/// `unknown` where it has none; its value, as data exported of the form has it
/// ([`Field::exported_value`]), and what it has once it is reset; its flags, by the names that
/// ISO 32000 has for them ([`field_flags::named`]) or, where one has none, by its place, the
/// lowest bit being 1; how many characters a text field takes; and what there is to choose:
/// the options of a choice field with what each is exported as, or the states that the buttons
/// of a check box or of a radio group turn on.
///
/// [`fields_from_json`]: super::fields_from_json
///
/// ```
/// # use tinker_pdf::form_batch::{export, import, ExportFormat};
/// # use tinker_pdf::{Document, DocumentBuilder, NewField, NewFieldKind, Rect};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # for (name, y0) in [("name", 60.0), ("town", 20.0)] {
/// #     let rect = Rect { x0: 20.0, y0, x1: 180.0, y1: y0 + 20.0 };
/// #     let kind = NewFieldKind::Text { page: 0, rect, value: None, max_len: None };
/// #     editor.add_field(&NewField::new(name, kind))?;
/// # }
/// # editor.fill_field("name", "Ada")?;
/// # let document = Document::open(editor.save(&Default::default()))?;
/// // Whichever of them the values of a form are kept as.
/// for format in [ExportFormat::Csv, ExportFormat::Json, ExportFormat::Xml] {
///     let text = export(&document, format)?;
///     assert_eq!(ExportFormat::of(&text), format);
///     let data = import(&text, format)?;
///     assert_eq!(data.fields[0].value.as_text(), "Ada");
/// }
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ExportFormat {
    /// Comma-separated values (RFC 4180): the names of the columns, which are `name`, `type`,
    /// `value`, `default`, `flags`, `maxLength` and `options`, and then a record for each
    /// field.
    ///
    /// What a list box has selected is a line each, and so is an option, with a tab and what it
    /// is exported as after its text where that is something else. One that is empty, begins
    /// with a quotation mark or has a control character in it is written as a string of JSON.
    /// Between flags is a space. Where there is nothing the value is empty, and a text of no
    /// characters is two quotation marks, as is a list of nothing selected.
    Csv,
    /// JSON (RFC 8259): the object that [`fields_from_json`] makes a form of, a field a line.
    ///
    /// So a field has its place here as well, a list box the option that it shows first and a
    /// push button its caption, and nothing is said of how a field looks: one that is made of
    /// this looks plain. What none is made with is said by keys that function refuses:
    /// `default` is what a field has once it is reset, where that is not its value; `widgets`,
    /// for a field of several, a list of an object for each, with its `page` and its `rect`;
    /// and `text` in the object of a button is what its state is called in exported data.
    ///
    /// [`fields_from_json`]: super::fields_from_json
    Json,
    /// XML 1.0: a `form` with the attributes `format` and `version` of the JSON object, and in
    /// it a `field` for each, with the attributes `name`, `type`, `flags`, which have a space
    /// between them, and `maxLength`. In that are a `value` for each that it has, a `default`
    /// for each that it has once it is reset, and an `option` for each there is, whose
    /// attribute `export` is what it is exported as where that is not its text.
    Xml,
}

impl ExportFormat {
    /// The format that `text` is in: JSON where it begins with a `{` and XML where it begins
    /// with a `<`, after any space, and otherwise comma-separated values, which [`export`]
    /// begins with the name of a column.
    #[must_use]
    pub fn of(text: &str) -> ExportFormat {
        let begins = text.strip_prefix('\u{FEFF}').unwrap_or(text).trim_start();
        match begins.chars().next() {
            Some('{') => ExportFormat::Json,
            Some('<') => ExportFormat::Xml,
            _ => ExportFormat::Csv,
        }
    }
}

/// Why the fields of a form are not written ([`export`]).
///
/// ```
/// # use tinker_pdf::form_batch::{export, ExportError, ExportFormat};
/// # use tinker_pdf::{Document, DocumentBuilder, NewField, NewFieldKind, Rect};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # for (name, y0) in [("name", 60.0), ("town", 20.0)] {
/// #     let rect = Rect { x0: 20.0, y0, x1: 180.0, y1: y0 + 20.0 };
/// #     let kind = NewFieldKind::Text { page: 0, rect, value: None, max_len: None };
/// #     editor.add_field(&NewField::new(name, kind))?;
/// # }
/// # editor.fill_field("name", "Ada\u{7}")?;
/// # let document = Document::open(editor.save(&Default::default()))?;
/// // A field that has a bell in it, for which there is no character in XML.
/// let refused = export(&document, ExportFormat::Xml);
/// assert_eq!(refused, Err(ExportError::NotRepresentable("name".to_string())));
/// assert!(export(&document, ExportFormat::Json).is_ok());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ExportError {
    /// What the field of this name has, or the name itself, has a character that XML has none
    /// for: a control character other than a tab and the ends of a line. The other formats
    /// have it.
    ///
    /// Remedy: export the form in another format, or take the character out of
    /// the field.
    NotRepresentable(String),
    /// They are more than 2^28 bytes of text.
    ///
    /// Remedy: export a part of the form at a time.
    TooLarge,
}

impl fmt::Display for ExportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ExportError::NotRepresentable(field) => {
                write!(f, "{field:?} holds a character XML cannot carry")
            }
            ExportError::TooLarge => {
                write!(
                    f,
                    "the fields are more than {MAX_EXPORT_BYTES} bytes of text"
                )
            }
        }
    }
}

impl std::error::Error for ExportError {}

/// The fields of `document` as a text in `format`, every one of them and in their order, whose
/// values [`import`] reads.
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, NewField, NewFieldKind, Rect, WriteOptions};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # let rect = Rect { x0: 20.0, y0: 60.0, x1: 180.0, y1: 80.0 };
/// # let kind = NewFieldKind::Text { page: 0, rect, value: Some("Ada".into()), max_len: None };
/// # editor.add_field(&NewField::new("person.name", kind))?;
/// # let document = Document::open(editor.save(&WriteOptions::default()))?;
/// use tinker_pdf::form_batch::{export, import, ExportFormat};
///
/// let text = export(&document, ExportFormat::Csv)?;
/// assert_eq!(text, "name,type,value,default,flags,maxLength,options\r\n\
///                   person.name,text,Ada,Ada,,,\r\n");
/// let data = import(&text, ExportFormat::of(&text))?;
/// assert_eq!(data.fields[0].name, "person.name");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Errors
///
/// [`ExportError`], where XML has not the characters that a field has, or there is more of the
/// form than is written of one. What is written of a part of a form would be another form's.
pub fn export(document: &Document, format: ExportFormat) -> Result<String, ExportError> {
    export_within(MAX_EXPORT_BYTES, document, format)
}

/// [`export`], of a text of `most` bytes at most.
fn export_within(
    most: usize,
    document: &Document,
    format: ExportFormat,
) -> Result<String, ExportError> {
    let writer = Writer {
        most,
        document,
        pages: match format {
            ExportFormat::Json => pages_of(document),
            _ => HashMap::new(),
        },
    };
    let mut out = String::new();
    // What begins the text cannot fail to be written into a string.
    let _ = match format {
        ExportFormat::Csv => {
            let names = COLUMNS.iter().map(|name| Some(Cow::Borrowed(*name)));
            csv::write_record(&mut out, names);
            Ok(())
        }
        ExportFormat::Json => write!(
            out,
            "{{\"format\":\"{FORMAT}\",\"version\":{FORM_FORMAT_VERSION},\"fields\":["
        ),
        ExportFormat::Xml => write!(
            out,
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <form format=\"{FORMAT}\" version=\"{FORM_FORMAT_VERSION}\">\n"
        ),
    };
    for (at, field) in document.form_fields().iter().enumerate() {
        match format {
            ExportFormat::Csv => writer.record(&mut out, field),
            ExportFormat::Json => {
                out.push_str(if at == 0 { "\n" } else { ",\n" });
                writer.object(&mut out, field);
            }
            ExportFormat::Xml => {
                let written = writer.element(&mut out, field);
                written.ok_or_else(|| ExportError::NotRepresentable(field.name.clone()))?;
            }
        }
        if writer.is_full(&out) {
            return Err(ExportError::TooLarge);
        }
    }
    out.push_str(match format {
        ExportFormat::Csv => "",
        ExportFormat::Json => "\n]}\n",
        ExportFormat::Xml => "</form>\n",
    });
    Ok(out)
}

/// The values of the fields that `text` is of, written in `format` by [`export`], to be filled
/// into a form ([`fill`](super::fill)).
///
/// The names of the fields, their types and their values are read, and nothing else that is
/// said of them. A field that has no name is passed over, since there is none to fill in by it.
///
/// ```
/// # use tinker_pdf::form_batch::{export, fill, import, ExportFormat};
/// # use tinker_pdf::{Document, DocumentBuilder, NewField, NewFieldKind, Rect};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # for (name, y0) in [("name", 60.0), ("town", 20.0)] {
/// #     let rect = Rect { x0: 20.0, y0, x1: 180.0, y1: y0 + 20.0 };
/// #     let kind = NewFieldKind::Text { page: 0, rect, value: None, max_len: None };
/// #     editor.add_field(&NewField::new(name, kind))?;
/// # }
/// # editor.fill_field("name", "Ada")?;
/// # let old = Document::open(editor.save(&Default::default()))?;
/// # let mut editor = old.editor();
/// # editor.fill_field("name", "")?;
/// # let new = Document::open(editor.save(&Default::default()))?;
/// // The values of last year's form, in this year's.
/// let text = export(&old, ExportFormat::Json)?;
/// let filled = fill(&new, &import(&text, ExportFormat::Json)?)?;
/// assert_eq!(filled.editor.fields()[0].value.as_text(), "Ada");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Errors
///
/// [`ImportError`] on the first thing met that is no part of such a text, with its line.
pub fn import(text: &str, format: ExportFormat) -> Result<FormData, ImportError> {
    let mut fields = match format {
        ExportFormat::Csv => from_csv(text)?,
        ExportFormat::Json => from_json(text)?,
        ExportFormat::Xml => from_xml(text)?,
    };
    fields.retain(|field| !field.name.is_empty());
    Ok(FormData {
        fields,
        ..FormData::default()
    })
}

// ---------------------------------------------------------------------------
// What is said of a field
// ---------------------------------------------------------------------------

/// What the type of a field is called.
fn called(kind: FieldKind) -> &'static str {
    let mut types = TYPES.iter();
    let known = types.find(|(_, there)| *there == kind);
    known.map_or(UNKNOWN, |(name, _)| name)
}

/// The type of a field that is called `name`.
fn kind_called(name: &str) -> Option<FieldKind> {
    if name == UNKNOWN {
        return Some(FieldKind::Unknown);
    }
    let mut types = TYPES.iter();
    let known = types.find(|(there, _)| *there == name);
    known.map(|(_, kind)| *kind)
}

/// Whether a field of `kind` is in a state, and has no other value.
fn has_states(kind: FieldKind) -> bool {
    matches!(kind, FieldKind::Checkbox | FieldKind::Radio)
}

/// What `texts` are as the value of a field of `kind`.
fn value_of(kind: FieldKind, mut texts: Vec<String>) -> FieldValue {
    match texts.pop() {
        None => FieldValue::None,
        Some(only) if texts.is_empty() => match has_states(kind) {
            true => FieldValue::State(only),
            false => FieldValue::Text(only),
        },
        Some(last) => {
            texts.push(last);
            FieldValue::Many(texts)
        }
    }
}

/// The texts that `value` is of.
fn texts_of(value: &FieldValue) -> &[String] {
    match value {
        FieldValue::Text(only) | FieldValue::State(only) => std::slice::from_ref(only),
        FieldValue::Many(texts) => texts,
        FieldValue::None => &[],
    }
}

/// Whether `value` is as good as none.
fn is_nothing(value: &FieldValue) -> bool {
    match value {
        FieldValue::Text(text) => text.is_empty(),
        FieldValue::State(state) => state == "Off",
        FieldValue::Many(texts) => texts.is_empty(),
        FieldValue::None => true,
    }
}

/// A flag of a field.
enum Flag {
    Named(&'static str),
    /// One that ISO 32000 has no name for there, by its place, the lowest bit being 1.
    At(u32),
}

/// The flags of `field`, without the one that is its type.
fn flags_of(field: &Field) -> Vec<Flag> {
    let mut left = match field.kind {
        FieldKind::Radio => field.flags & !field_flags::RADIO,
        FieldKind::PushButton => field.flags & !field_flags::PUSH_BUTTON,
        FieldKind::ComboBox => field.flags & !field_flags::COMBO,
        _ => field.flags,
    };
    let mut flags = Vec::new();
    for (name, flag) in field_flags::named(field.kind) {
        if left & flag != 0 {
            flags.push(Flag::Named(name));
            left &= !flag;
        }
    }
    // `/Ff` is an integer of 32 bits.
    let places = (1..=32).filter(|place| left >> (place - 1) & 1 == 1);
    flags.extend(places.map(Flag::At));
    flags
}

/// The flags of `field` with a space between them, `None` where it has none.
fn flags_in_a_row(field: &Field) -> Option<String> {
    let flags = flags_of(field).into_iter().map(|flag| match flag {
        Flag::Named(name) => name.to_owned(),
        Flag::At(place) => place.to_string(),
    });
    let flags: Vec<String> = flags.collect();
    (!flags.is_empty()).then(|| flags.join(" "))
}

/// What there is to choose of `field`, one of `document`'s: the options of a choice field, or
/// the states that the buttons of a check box or of a radio group turn on, each once.
///
/// What a state is to a user is its name, or what the field calls it where the names of the
/// states are only the places of the buttons (12.7.4.2.3), and then its
/// [`export`](ChoiceOption::export) is the name. The export value of an option is there only
/// where it is something else than the option's text.
///
/// ```
/// # use tinker_pdf::form_batch::choices;
/// # use tinker_pdf::Document;
/// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/form-fields.pdf");
/// let form = Document::open(std::fs::read(file)?)?;
/// for field in form.form_fields() {
///     let states: Vec<String> = choices(&form, &field).into_iter().map(|one| one.text).collect();
///     match field.name.as_str() {
///         "agree" => assert_eq!(states, ["On"]),
///         "colour" => assert_eq!(states.len(), 2),
///         _ => assert!(states.is_empty(), "a text is typed"),
///     }
/// }
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[must_use]
pub fn choices(document: &Document, field: &Field) -> Vec<ChoiceOption> {
    if !has_states(field.kind) {
        let options = field
            .options
            .iter()
            .enumerate()
            .map(|(at, text)| ChoiceOption {
                text: text.clone(),
                export: field
                    .export_of(at)
                    .filter(|export| export != text)
                    .map(str::to_owned),
            });
        return options.collect();
    }
    let mut states = HashSet::new();
    let widgets = field.widgets.iter().enumerate();
    let choices = widgets.filter_map(|(at, widget)| {
        let state = form::on_state(&document.inner, *widget)?;
        let name = states.insert(state).then(|| name_of(document, state))?;
        Some(match field.options.get(at) {
            Some(text) if *text != name => ChoiceOption::new(text.clone()).exported_as(name),
            _ => ChoiceOption::new(name),
        })
    });
    choices.collect()
}

/// `name` as the value of a field has it.
fn name_of(document: &Document, name: Name) -> String {
    let name = document.inner.name_bytes(name);
    let name = name.map(|name| String::from_utf8_lossy(&name).into_owned());
    name.unwrap_or_default()
}

/// What writes the fields of a document.
struct Writer<'d> {
    /// How many bytes the text may have.
    most: usize,
    document: &'d Document,
    /// The page that each annotation is on ([`pages_of`]), of which JSON alone says anything.
    pages: HashMap<u32, u32>,
}

/// The index of the page that each annotation is on, by its number: of the first, where several
/// pages have it.
fn pages_of(document: &Document) -> HashMap<u32, u32> {
    let doc = &*document.inner;
    let annots = doc.intern(b"Annots");
    let mut places = HashMap::new();
    let mut read = HashSet::new();
    for page in pages::collect(doc) {
        // A page may be in the document many times, and a list be that of many pages.
        if !read.insert(page.reference) {
            continue;
        }
        let Ok(object) = doc.get(page.reference) else {
            continue;
        };
        let Some(dict) = object.as_dict() else {
            continue;
        };
        let shared = dict.get_ref(annots);
        if shared.is_some_and(|list| !read.insert(list)) {
            continue;
        }
        let list = doc.resolve_key(dict, annots);
        for entry in list.as_array().unwrap_or_default() {
            if let Some(annotation) = doc.object_named(entry) {
                places.entry(annotation.num).or_insert(page.index);
            }
        }
    }
    places
}

impl Writer<'_> {
    fn is_full(&self, out: &str) -> bool {
        out.len() > self.most
    }

    // -----------------------------------------------------------------------
    // Comma-separated values
    // -----------------------------------------------------------------------

    /// Writes the record of `field`.
    fn record(&self, out: &mut String, field: &Field) {
        let value = |value: &FieldValue| match value {
            FieldValue::None => None,
            FieldValue::Text(text) if field.kind != FieldKind::ListBox => Some(text.clone()),
            FieldValue::State(state) => Some(state.clone()),
            several => Some(lines_of(texts_of(several))),
        };
        let choices = choices(self.document, field);
        let options = (!choices.is_empty()).then(|| {
            let mut cell = String::new();
            for (at, choice) in choices.iter().enumerate() {
                if at > 0 {
                    cell.push('\n');
                }
                item(&mut cell, &choice.text);
                if let Some(export) = &choice.export {
                    cell.push('\t');
                    item(&mut cell, export);
                }
            }
            cell
        });
        let cells = [
            Some(field.name.clone()),
            Some(called(field.kind).to_owned()),
            value(&field.exported_value()),
            value(&field.exported_default()),
            flags_in_a_row(field),
            field.max_len.map(|length| length.to_string()),
            options,
        ];
        csv::write_record(out, cells.into_iter().map(|cell| cell.map(Cow::Owned)));
    }

    // -----------------------------------------------------------------------
    // JSON
    // -----------------------------------------------------------------------

    /// Writes the object of `field`.
    fn object(&self, out: &mut String, field: &Field) {
        let mut object = ObjectWriter::of(out);
        json_string(object.key("name"), &field.name);
        json_string(object.key("type"), called(field.kind));
        match field.widgets[..] {
            [_] if field.kind != FieldKind::Radio => self.widget(&mut object, field, 0),
            _ => {
                let key = match field.kind {
                    FieldKind::Radio => "buttons",
                    _ => "widgets",
                };
                list(object.key(key), 0..field.widgets.len(), |out, at| {
                    let mut widget = ObjectWriter::of(out);
                    self.widget(&mut widget, field, at);
                    widget.end();
                });
            }
        }
        let value = field.exported_value();
        if value != FieldValue::None {
            json_value(object.key("value"), &value);
        }
        let default = field.exported_default();
        let is_other = match is_nothing(&default) {
            true => !is_nothing(&value),
            false => texts_of(&default) != texts_of(&value),
        };
        if is_other {
            // No default is one that says that there is nothing: a key that has `null` is as
            // one that is not there.
            let nothing = match field.kind {
                FieldKind::ListBox => FieldValue::Many(Vec::new()),
                kind if has_states(kind) => FieldValue::State("Off".to_owned()),
                _ => FieldValue::Text(String::new()),
            };
            let default = match default {
                FieldValue::None => nothing,
                default => default,
            };
            json_value(object.key("default"), &default);
        }
        let flags = flags_of(field);
        if !flags.is_empty() {
            list(object.key("flags"), flags, |out, flag| match flag {
                Flag::Named(name) => json_string(out, name),
                Flag::At(place) => {
                    let _ = write!(out, "{place}");
                }
            });
        }
        if let Some(length) = field.max_len {
            let _ = write!(object.key("maxLength"), "{length}");
        }
        // Those of a button are said with it.
        let choices = match has_states(field.kind) {
            true => Vec::new(),
            false => choices(self.document, field),
        };
        if !choices.is_empty() {
            list(object.key("options"), choices, |out, choice| {
                let Some(export) = choice.export else {
                    json_string(out, &choice.text);
                    return;
                };
                let mut option = ObjectWriter::of(out);
                json_string(option.key("text"), &choice.text);
                json_string(option.key("export"), &export);
                option.end();
            });
        }
        if field.top_index > 0 {
            let _ = write!(object.key("topIndex"), "{}", field.top_index);
        }
        object.end();
    }

    /// Writes what `object` says of the widget of `field` at `at`: the state that it turns on,
    /// its caption, and where it is.
    fn widget(&self, object: &mut ObjectWriter<'_>, field: &Field, at: usize) {
        let doc = self.document.inner.as_ref();
        let Some(widget) = field.widgets.get(at).filter(|_| !self.is_full(object.out)) else {
            return;
        };
        if has_states(field.kind) {
            if let Some(state) = form::on_state(doc, *widget) {
                json_string(object.key("export"), &name_of(self.document, state));
            }
            if let Some(text) = field.options.get(at) {
                json_string(object.key("text"), text);
            }
        }
        if field.kind == FieldKind::PushButton {
            match self.document.button_face(*widget) {
                Some(ButtonFace::Caption(caption) | ButtonFace::Both { caption, .. })
                    if !caption.is_empty() =>
                {
                    json_string(object.key("caption"), &caption);
                }
                _ => {}
            }
        }
        if let Some(page) = self.pages.get(&widget.num) {
            let _ = write!(object.key("page"), "{page}");
        }
        let dict = doc.get(*widget).ok();
        let dict = dict.as_deref().and_then(|widget| widget.as_dict());
        let rect = dict.and_then(|widget| Rect::read(doc, widget, doc.intern(b"Rect")));
        if let Some(Rect { x0, y0, x1, y1 }) = rect {
            list(object.key("rect"), [x0, y0, x1, y1], |out, number| {
                let _ = write!(out, "{number}");
            });
        }
    }

    // -----------------------------------------------------------------------
    // XML
    // -----------------------------------------------------------------------

    /// Writes the element of `field`. `None` where XML has not every character of it.
    fn element(&self, out: &mut String, field: &Field) -> Option<()> {
        out.push_str("  <field");
        attribute(out, "name", &field.name)?;
        attribute(out, "type", called(field.kind))?;
        if let Some(flags) = flags_in_a_row(field) {
            attribute(out, "flags", &flags)?;
        }
        if let Some(length) = field.max_len {
            attribute(out, "maxLength", &length.to_string())?;
        }
        let value = field.exported_value();
        let default = field.exported_default();
        let choices = choices(self.document, field);
        if texts_of(&value).is_empty() && texts_of(&default).is_empty() && choices.is_empty() {
            out.push_str("/>\n");
            return Some(());
        }
        out.push_str(">\n");
        let values = texts_of(&value).iter().map(|text| ("value", text));
        let defaults = texts_of(&default).iter().map(|text| ("default", text));
        for (name, text) in values.chain(defaults) {
            let _ = write!(out, "    <{name}>");
            characters(out, text, false)?;
            let _ = writeln!(out, "</{name}>");
        }
        for choice in choices {
            out.push_str("    <option");
            if let Some(export) = choice.export {
                attribute(out, "export", &export)?;
            }
            out.push('>');
            characters(out, &choice.text, false)?;
            out.push_str("</option>\n");
        }
        out.push_str("  </field>\n");
        Some(())
    }
}

/// Writes `text` into XML, where that has every character of it.
fn characters(out: &mut String, text: &str, is_attribute: bool) -> Option<()> {
    let is_xml = text.chars().all(xml_char);
    is_xml.then(|| escape_xml(out, text, is_attribute))
}

fn attribute(out: &mut String, name: &str, value: &str) -> Option<()> {
    let _ = write!(out, " {name}=\"");
    characters(out, value, true)?;
    out.push('"');
    Some(())
}

/// An object of JSON as it is written.
pub(super) struct ObjectWriter<'o> {
    out: &'o mut String,
    is_first: bool,
}

impl ObjectWriter<'_> {
    pub(super) fn of(out: &mut String) -> ObjectWriter<'_> {
        out.push('{');
        ObjectWriter {
            out,
            is_first: true,
        }
    }

    /// Writes `key`, and gives what its value is to be written to.
    pub(super) fn key(&mut self, key: &str) -> &mut String {
        if !std::mem::take(&mut self.is_first) {
            self.out.push(',');
        }
        json_string(self.out, key);
        self.out.push(':');
        self.out
    }

    /// How long the text is that it is written to.
    pub(super) fn len(&self) -> usize {
        self.out.len()
    }

    pub(super) fn end(self) {
        self.out.push('}');
    }
}

/// Writes a list of JSON, each of `items` as `write` has it.
fn list<T>(out: &mut String, items: impl IntoIterator<Item = T>, write: impl Fn(&mut String, T)) {
    out.push('[');
    for (at, item) in items.into_iter().enumerate() {
        if at > 0 {
            out.push(',');
        }
        write(out, item);
    }
    out.push(']');
}

pub(super) fn json_value(out: &mut String, value: &FieldValue) {
    match value {
        FieldValue::Text(text) | FieldValue::State(text) => json_string(out, text),
        several => list(out, texts_of(several), |out, text| json_string(out, text)),
    }
}

// ---------------------------------------------------------------------------
// Reading
// ---------------------------------------------------------------------------

fn from_csv(text: &str) -> Result<Vec<FieldData>, ImportError> {
    let syntax = |(line, what): csv::NotCsv| wrong(line, ImportDefect::Syntax(what.into()));
    let mut records = csv::Records::of(text);
    let mut cells = Vec::new();
    let first = records.next(&mut cells).map_err(syntax)?;
    let first = first.ok_or_else(|| syntax((1, "the names of the columns")))?;
    let columns = cells.len();
    let place = |name: &str| {
        let mut places = cells
            .iter()
            .enumerate()
            .filter(|(_, cell)| cell.text == name);
        match (places.next(), places.next()) {
            (Some((at, _)), None) => Ok(at),
            (None, _) => Err(wrong(first, ImportDefect::Missing(name.to_owned()))),
            _ => Err(wrong(first, ImportDefect::Twice(name.to_owned()))),
        }
    };
    let places = [place("name")?, place("type")?, place("value")?];
    let mut fields = Vec::new();
    while let Some(line) = records.next(&mut cells).map_err(syntax)? {
        if matches!(&cells[..], [only] if only.is_none()) {
            continue;
        }
        let [Some(name), Some(kind), Some(value)] = places.map(|at| cells.get(at)) else {
            let values = cells.len();
            return Err(wrong(line, ImportDefect::Width { values, columns }));
        };
        if cells.len() != columns {
            let values = cells.len();
            return Err(wrong(line, ImportDefect::Width { values, columns }));
        }
        let refused = || wrong(line, ImportDefect::Value("type".to_owned()));
        let kind = kind_called(&kind.text).ok_or_else(refused)?;
        fields.push(FieldData {
            name: name.text.to_string(),
            value: match (value.is_none(), kind) {
                (true, _) => FieldValue::None,
                (false, FieldKind::ListBox) if value.text.is_empty() => {
                    FieldValue::Many(Vec::new())
                }
                (false, FieldKind::ListBox) => value_of(kind, selections(&value.text)),
                (false, _) => value_of(kind, vec![value.text.to_string()]),
            },
        });
    }
    Ok(fields)
}

fn from_json(text: &str) -> Result<Vec<FieldData>, ImportError> {
    let field = |item: Member| {
        let mut field = item.members()?;
        let name = field.need("name")?.text()?;
        let kind = field.need("type")?;
        let refused = kind.refused();
        let kind = kind_called(&kind.text()?).ok_or(refused)?;
        let value = match field.take("value") {
            None => FieldValue::None,
            Some(value) => match &value.value {
                Value::List(_) => {
                    let texts = value.list()?.into_iter().map(Member::text);
                    FieldValue::Many(texts.collect::<Result<_, _>>()?)
                }
                Value::Text(_) => value_of(kind, vec![value.text()?]),
                // Not said as a state is: `true` of a check box.
                _ => FieldValue::Text(value.text()?),
            },
        };
        field.once()?;
        Ok(FieldData { name, value })
    };
    fields_in(text)?.into_iter().map(field).collect()
}

fn from_xml(text: &str) -> Result<Vec<FieldData>, ImportError> {
    let not_xml =
        |line, error: tinker_pdf_xml::Error| wrong(line, ImportDefect::Xml(error.to_string()));
    let source = Source::new(text.as_bytes()).map_err(|error| not_xml(1, error))?;
    // An event is of a byte of the text at least, and no more is kept of one than it is of.
    let limits = Limits {
        max_tokens: usize::MAX,
        ..Limits::DEFAULT
    };
    let mut events = source.reader(&limits);
    let mut fields = Vec::new();
    // The field that is open, and the value in it that is.
    let mut open: Option<(String, FieldKind, Vec<String>)> = None;
    let mut value: Option<String> = None;
    let mut depth = 0;
    while let Some(event) = events.next() {
        let line = || {
            let before = source.text().as_bytes().get(..events.offset());
            let before = before.unwrap_or_default().iter();
            let lines = before.filter(|byte| **byte == b'\n').count();
            u32::try_from(lines).unwrap_or(u32::MAX).saturating_add(1)
        };
        match event.map_err(|error| not_xml(line(), error))? {
            Event::Start(element) => {
                depth += 1;
                let has = |name: &'static str| {
                    let missing = || wrong(line(), ImportDefect::Missing(name.to_owned()));
                    element.attribute(None, name).ok_or_else(missing)
                };
                match (depth, element.local()) {
                    (1, name) => {
                        let format = element.attribute(None, "format");
                        if name != "form" || format != Some(FORMAT) {
                            return Err(wrong(line(), ImportDefect::NotAForm));
                        }
                        if has("version")? != FORM_FORMAT_VERSION.to_string() {
                            return Err(wrong(line(), ImportDefect::Version));
                        }
                    }
                    (2, "field") => {
                        let refused = || wrong(line(), ImportDefect::Value("type".to_owned()));
                        let kind = kind_called(has("type")?).ok_or_else(refused)?;
                        open = Some((has("name")?.to_owned(), kind, Vec::new()));
                    }
                    (3, "value") if open.is_some() => value = Some(String::new()),
                    _ => {}
                }
            }
            Event::End(_) => {
                match depth {
                    2 => {
                        let closed = open.take().map(|(name, kind, texts)| FieldData {
                            name,
                            value: value_of(kind, texts),
                        });
                        fields.extend(closed);
                    }
                    3 => {
                        if let (Some((_, _, texts)), Some(text)) = (&mut open, value.take()) {
                            texts.push(text);
                        }
                    }
                    _ => {}
                }
                depth -= 1;
            }
            Event::Text(text) | Event::Cdata(text) if depth == 3 => {
                if let Some(value) = &mut value {
                    value.push_str(&text);
                }
            }
            _ => {}
        }
    }
    Ok(fields)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::subset::tests_support::written_support::authored;
    use crate::{DocumentBuilder, NewField, NewFieldKind, WriteOptions};

    #[test]
    fn what_is_no_export_is_told_with_its_line() {
        let missing = |key: &str| ImportDefect::Missing(key.to_owned());
        let value = |key: &str| ImportDefect::Value(key.to_owned());
        let twice = |key: &str| ImportDefect::Twice(key.to_owned());
        let syntax = |what: &str| ImportDefect::Syntax(what.to_owned());
        let json = |field: &str| {
            format!("{{\"format\": \"{FORMAT}\", \"version\": 1, \"fields\": [\n{field}]}}")
        };
        let xml =
            |fields: &str| format!("<form format=\"{FORMAT}\" version=\"1\">\n{fields}</form>");
        let short = ImportDefect::Width {
            values: 2,
            columns: 3,
        };
        for (text, line, defect) in [
            (String::new(), 1, syntax("the names of the columns")),
            ("name,type\n".into(), 1, missing("value")),
            ("name,type,value,type\n".into(), 1, twice("type")),
            ("name,type,value\na,text\n".into(), 2, short),
            (
                "name,type,value\na,text,1\nb,date,2".into(),
                3,
                value("type"),
            ),
            (
                "name,type,value\na,text,\"1".into(),
                2,
                syntax("the quotation mark after a value"),
            ),
            (
                "{\"format\": \"tinker-pdf/outline\"}".into(),
                1,
                ImportDefect::NotAForm,
            ),
            (json("{\"type\": \"text\"}"), 2, missing("name")),
            (
                json("{\"name\": \"a\", \"type\": \"date\"}"),
                2,
                value("type"),
            ),
            (
                json("{\"name\": \"a\", \"type\": \"text\",\n\"value\": {}}"),
                3,
                value("value"),
            ),
            (
                json("{\"name\": \"a\", \"type\": \"text\", \"value\": 1,\n\"value\": 2}"),
                3,
                twice("value"),
            ),
            ("<xfdf/>".into(), 1, ImportDefect::NotAForm),
            ("<form/>".into(), 1, ImportDefect::NotAForm),
            (
                format!("<form\nformat=\"{FORMAT}\"/>"),
                2,
                missing("version"),
            ),
            (
                format!("<form format=\"{FORMAT}\" version=\"2\"/>"),
                1,
                ImportDefect::Version,
            ),
            (xml("<field type=\"text\"/>"), 2, missing("name")),
            (xml("<field name=\"a\"/>"), 2, missing("type")),
            (xml("\n<field name=\"a\" type=\"date\"/>"), 3, value("type")),
        ] {
            let error = import(&text, ExportFormat::of(&text)).expect_err(&text);
            assert_eq!((error.line, error.defect), (line, defect), "{text}");
        }
        let error = import(
            &xml("<field name=\"a\" type=\"text\">\n"),
            ExportFormat::Xml,
        );
        let error = error.expect_err("the field is not closed");
        assert_eq!(error.line, 3);
        assert!(matches!(error.defect, ImportDefect::Xml(_)), "{error}");
    }

    /// The names, the types and the values are read, wherever they stand and whatever else is
    /// there.
    #[test]
    fn no_more_is_read_of_a_field_than_its_value() {
        let texts = |texts: &[&str]| texts.iter().map(|text| (*text).to_owned()).collect();
        let expected = [
            ("a", FieldValue::Text("1".to_owned())),
            ("b", FieldValue::State("Yes".to_owned())),
            ("c", FieldValue::Many(texts(&["x", "y"]))),
            ("d", FieldValue::None),
        ];
        for text in [
            "value,note,name,type\n1,first,a,text\nYes,,b,checkbox\n\n\"x\n\"\"y\"\"\",,c,listbox\n\
             ,,d,text\nlast,,,text\n"
                .to_owned(),
            format!(
                "{{\"format\": \"{FORMAT}\", \"version\": 1, \"fields\": [\
                 {{\"value\": 1, \"type\": \"text\", \"name\": \"a\", \"tip\": [1, {{}}]}},\
                 {{\"name\": \"b\", \"type\": \"checkbox\", \"value\": \"Yes\"}},\
                 {{\"name\": \"c\", \"type\": \"listbox\", \"value\": [\"x\", \"y\"]}},\
                 {{\"name\": \"d\", \"type\": \"listbox\", \"value\": null}},\
                 {{\"name\": \"\", \"type\": \"text\", \"value\": \"last\"}}]}}"
            ),
            format!(
                "<form version=\"1\" format=\"{FORMAT}\"><!-- all of them --><value>0</value>\
                 <field type=\"text\" name=\"a\"> <option>2</option><tip><value>3</value></tip>\
                 <value><![CDATA[1]]><b>4</b></value> 5 </field>\
                 <field name=\"b\" type=\"checkbox\"><value>Yes</value></field>\
                 <field name=\"c\" type=\"listbox\"><value>x</value><value>y</value></field>\
                 <field name=\"d\" type=\"text\"/>\
                 <field name=\"\" type=\"text\"><value>last</value></field></form>"
            ),
        ] {
            let data = import(&text, ExportFormat::of(&text)).expect(&text);
            let fields = data.fields.iter();
            let fields = fields.map(|field| (field.name.as_str(), field.value.clone()));
            assert_eq!(fields.collect::<Vec<_>>(), expected, "{text}");
        }

        // A list of nothing selected is one, and an option may be exported as nothing.
        let none = FieldValue::Many(Vec::new());
        for (value, expected) in [
            ("\"\"", none),
            ("\"\"\"\"\"\"", FieldValue::Text(String::new())),
        ] {
            let text = format!("name,type,value\na,listbox,{value}\n");
            let data = import(&text, ExportFormat::Csv).expect(&text);
            assert_eq!(data.fields[0].value, expected, "{text}");
        }
    }

    /// There is as much of a text as there is room for, or none.
    #[test]
    fn an_export_is_whole_or_refused() {
        let mut builder = DocumentBuilder::new();
        builder.add_page(200.0, 200.0, |_| {});
        let mut editor = authored("a blank page", builder.finish()).editor();
        let caption = "x".repeat(1_000);
        for at in 0..20 {
            let kind = NewFieldKind::PushButton {
                page: 0,
                rect: Rect {
                    x0: 0.0,
                    y0: 0.0,
                    x1: 9.0,
                    y1: 9.0,
                },
                face: ButtonFace::Caption(caption.clone()),
            };
            let field = NewField::new(format!("button {at}"), kind);
            editor.add_field(&field).expect("a button");
        }
        let document = authored("a form of buttons", editor.save(&WriteOptions::default()));
        for format in [ExportFormat::Csv, ExportFormat::Json, ExportFormat::Xml] {
            let whole = export(&document, format).expect("it is written");
            let within = |most| export_within(most, &document, format);
            assert_eq!(within(whole.len()).as_ref(), Ok(&whole));
            assert_eq!(within(whole.len() / 2), Err(ExportError::TooLarge));
        }
    }
}
