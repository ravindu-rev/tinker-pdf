//! Forms by the batch: a template filled once for each row of a table, into a document each or
//! all into one, the fields that a form is made with, all of them from one text, and those of a
//! form written as one.
//!
//! Feature documentation: `docs/features/forms.md`.
//!
//! ```
//! # use tinker_pdf::{Document, DocumentBuilder, NewField, NewFieldKind, Rect};
//! # let mut builder = DocumentBuilder::new();
//! # builder.add_page(200.0, 100.0, |_| {});
//! # let blank = Document::open(builder.finish())?;
//! # let mut editor = blank.editor();
//! # for (name, y0) in [("name", 60.0), ("town", 20.0)] {
//! #     let rect = Rect { x0: 20.0, y0, x1: 180.0, y1: y0 + 20.0 };
//! #     let kind = NewFieldKind::Text { page: 0, rect, value: None, max_len: None };
//! #     editor.add_field(&NewField::new(name, kind))?;
//! # }
//! # let template = Document::open(editor.save(&WriteOptions::default()))?;
//! use tinker_pdf::form_batch::{fill_each, join, FormTable};
//! use tinker_pdf::{MergeOptions, WriteOptions};
//!
//! let table = FormTable::from_csv("name,town\r\nAda,London\r\nCharles,\r\n")?;
//! let copies = fill_each(&template, &table).collect::<Result<Vec<_>, _>>()?;
//! for copy in &copies {
//!     let bytes = copy.editor.save(&WriteOptions::default());
//!     assert_eq!(Document::open(bytes)?.page_count(), 1);
//! }
//!
//! let all = join(copies, MergeOptions::default())?;
//! assert_eq!(all.editor.page_count(), 2);
//! assert_eq!(all.copies[1].field_name("town"), "town_2");
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

mod csv;
mod description;
mod export;
mod table;

use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt;
use std::ops::Range;

use tinker_pdf_content::serialize::json_string;
use tinker_pdf_cos::{
    DocumentEditor, Field, FieldKind, FieldValue, FillRejection, SkippedWidget, WriteOptions,
};

use crate::form_data::{self, AppliedFdf, FdfFile, FdfRejection, FormData};
use crate::host_resources::HostResources;
use crate::json;
use crate::merge::{NameKind, OutlineMode};
use crate::{field_flags, Document, Merge, MergeError, MergeOptions, Merged, OpenError};

pub use description::{fields_from_json, FORM_FORMAT_VERSION};
pub use export::{choices, export, import, ExportError, ExportFormat};
pub use table::FormTable;

/// Why a text could not be read ([`FormTable::from_csv`], [`FormTable::from_json`],
/// [`fields_from_json`], [`import`]).
///
/// ```
/// # use tinker_pdf::form_batch::{FormTable, ImportDefect, ImportError};
/// // A line of a table that has a value too many, since nobody put the town in quotation marks.
/// let table = "name,town\r\nAda,London\r\nCharles,Walworth, Surrey\r\n";
/// let ImportError { line, defect } = FormTable::from_csv(table).err().ok_or("it reads")?;
/// assert_eq!((line, defect), (3, ImportDefect::Width { values: 3, columns: 2 }));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportError {
    /// The line it is wrong on, counted from 1.
    pub line: u32,
    /// What is wrong there.
    pub defect: ImportDefect,
}

/// What is wrong on a line of a text that could not be read ([`ImportError`]).
///
/// ```
/// # use tinker_pdf::form_batch::{fields_from_json, FormTable, ImportDefect};
/// let table = |text: &str| FormTable::from_csv(text).err().map(|error| error.defect);
/// assert_eq!(table("name,name\r\n"), Some(ImportDefect::Twice("name".to_string())));
/// let form = |text: &str| fields_from_json(text).err().map(|error| error.defect);
/// assert_eq!(form("{}"), Some(ImportDefect::NotAForm));
/// let newer = r#"{"format": "tinker-pdf/form", "version": 99, "fields": []}"#;
/// assert_eq!(form(newer), Some(ImportDefect::Version));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ImportDefect {
    /// It is not of the format: what was to be there.
    ///
    /// Remedy: write on that line what the format asks for there.
    Syntax(String),
    /// It is no well-formed XML, and why.
    ///
    /// Remedy: write the file as XML that is well formed.
    Xml(String),
    /// A row has more values than there are columns, or fewer, so that there is no telling
    /// which field each is for.
    ///
    /// Remedy: give the row a value for each column, an empty one where there
    /// is none.
    Width {
        /// How many values it has.
        values: usize,
        /// How many columns there are.
        columns: usize,
    },
    /// A field is there twice, among the columns or in a row, or a key of a description, or a
    /// column of the fields of a form.
    ///
    /// Remedy: say it once.
    Twice(String),
    /// A field has no name.
    ///
    /// Remedy: give the field the name that the form has for it.
    Unnamed,
    /// What is there for the field of this name is no value: a list in a list. In a
    /// description, what is under this key is not what is to be there.
    ///
    /// Remedy: give a text, a number, `true` or `false`, or a list of texts.
    Value(String),
    /// The object, or the element that is all of the XML, is not of `format`
    /// `tinker-pdf/form`.
    ///
    /// Remedy: give what `form_batch` wrote, or state the `format`.
    NotAForm,
    /// It is of another version than [`FORM_FORMAT_VERSION`].
    ///
    /// Remedy: write the file out again with this version of the engine.
    Version,
    /// There is no such key here, or none in the description of a field of that type.
    ///
    /// Remedy: correct the key, or leave it out.
    Unknown(String),
    /// There is nothing under this key, which is to have something, or no such column or
    /// attribute.
    ///
    /// Remedy: give what is to be under that key.
    Missing(String),
    /// The table has more than 2^26 values, a row having one for each column, or more of the
    /// fields' names than [`form_data::MAX_FORM_DATA_BYTES`].
    ///
    /// Remedy: import a part of the table at a time.
    TooLarge,
}

impl fmt::Display for ImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: ", self.line)?;
        match &self.defect {
            ImportDefect::Syntax(what) => write!(f, "{what} was to be there"),
            ImportDefect::Xml(why) => write!(f, "it is no well-formed XML: {why}"),
            ImportDefect::Width { values, columns } => {
                write!(
                    f,
                    "a row of {values} values, where there are {columns} columns"
                )
            }
            ImportDefect::Twice(name) => write!(f, "`{name}` is there twice"),
            ImportDefect::Unnamed => f.write_str("a field has no name"),
            ImportDefect::Value(name) => write!(f, "`{name}` cannot be that"),
            ImportDefect::NotAForm => f.write_str("it is not of the format tinker-pdf/form"),
            ImportDefect::Version => {
                write!(f, "it is no version {FORM_FORMAT_VERSION} of a form")
            }
            ImportDefect::Unknown(key) => write!(f, "there is no `{key}` here"),
            ImportDefect::Missing(key) => write!(f, "`{key}` is to be here"),
            ImportDefect::TooLarge => f.write_str("the table is larger than one is read to be"),
        }
    }
}

impl std::error::Error for ImportError {}

fn wrong(line: u32, defect: ImportDefect) -> ImportError {
    ImportError { line, defect }
}

fn not_json(no: json::NotJson) -> ImportError {
    wrong(
        no.line,
        ImportDefect::Syntax(match no.defect {
            json::Defect::Expected(what) => what.to_owned(),
            json::Defect::TooDeep => "a value in fewer lists and objects".to_owned(),
        }),
    )
}

/// A template with values in its fields ([`fill`], [`fill_each`]).
pub struct Filled {
    /// The document as it is then, to be saved or edited further. Nothing the form works out
    /// is worked out: [`DocumentEditor::recalculate`] does that.
    pub editor: DocumentEditor,
    /// What the copy is called where the document of several has a name for each ([`join`]):
    /// its item in the outline ([`OutlineMode::PerDocument`]), or what its names have before
    /// them ([`Renaming::Named`](crate::Renaming::Named)). Empty, unless it is given one.
    pub name: String,
    /// The widgets that have the value and could not be drawn with it.
    pub skipped: Vec<SkippedWidget>,
}

/// Fills `template` with `data`, all of it or, where a field refuses what it is given, none.
///
/// Each value is taken as [`form_data::apply`] takes it, and further
///
/// - `true` and `false`, in capitals or not, tick a check box and clear it, unless it has a
///   state of that name;
/// - a text of several lines selects what each says in a list box that has no option of the
///   whole text, a line that is a string of JSON being what that says;
/// - an empty text selects nothing in a choice field that has no empty option.
///
/// ```
/// # use tinker_pdf::form_batch::{fill, FormTable};
/// # use tinker_pdf::{Document, DocumentBuilder, NewField, NewFieldKind, Rect};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # for (name, y0) in [("name", 60.0), ("town", 20.0)] {
/// #     let rect = Rect { x0: 20.0, y0, x1: 180.0, y1: y0 + 20.0 };
/// #     let kind = NewFieldKind::Text { page: 0, rect, value: None, max_len: None };
/// #     editor.add_field(&NewField::new(name, kind))?;
/// # }
/// # let template = Document::open(editor.save(&Default::default()))?;
/// let table = FormTable::from_json(r#"[{"name": "Ada", "town": "London"}, {"fax": "none"}]"#)?;
/// let row = |at: usize| table.row(at).unwrap_or_default();
/// let filled = fill(&template, &row(0))?;
/// assert_eq!(filled.editor.fields()[1].value.as_text(), "London");
/// // The second row has a value for a field that the form has not.
/// let refused = fill(&template, &row(1)).err().ok_or("it has a fax")?;
/// assert_eq!(refused.field, "fax");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Errors
///
/// [`FillRejection`], with the field that refused, or the name there is no field of.
pub fn fill(template: &Document, data: &FormData) -> Result<Filled, FillRejection> {
    let values = data.fields.iter();
    filled(
        template,
        values.map(|field| (field.name.as_str(), &field.value)),
    )
}

/// Puts `file` into `template`, all of its values or, where a field refuses the one it is given,
/// nothing, and answers the document with what has become of it. Nothing the form works out is
/// worked out.
///
/// That is [`FdfFile::apply`], each value being taken as [`fill`] takes it.
///
/// ```
/// # use tinker_pdf::form_batch::fill_file;
/// # use tinker_pdf::{Document, DocumentBuilder, NewField, NewFieldKind, Rect};
/// # use tinker_pdf::form_data::FdfFile;
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # for (name, y0) in [("name", 60.0), ("town", 20.0)] {
/// #     let rect = Rect { x0: 20.0, y0, x1: 180.0, y1: y0 + 20.0 };
/// #     let kind = NewFieldKind::Text { page: 0, rect, value: None, max_len: None };
/// #     editor.add_field(&NewField::new(name, kind))?;
/// # }
/// # let template = Document::open(editor.save(&Default::default()))?;
/// // Two answers to one form, each in a copy of its own.
/// for name in ["Ada", "Charles"] {
///     let answer = format!(
///         "%FDF-1.2\n1 0 obj\n<< /FDF << /Fields [<< /T (name) /V ({name}) >>] >> >>\nendobj\n\
///          trailer\n<< /Root 1 0 R >>\n%%EOF"
///     );
///     let (copy, done) = fill_file(&template, &FdfFile::read(answer.as_bytes())?)?;
///     assert_eq!(done.filled.len(), 1);
///     assert_eq!(copy.fields()[0].value.as_text(), name);
/// }
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Errors
///
/// [`FdfRejection`].
pub fn fill_file(
    template: &Document,
    file: &FdfFile,
) -> Result<(DocumentEditor, AppliedFdf), FdfRejection> {
    let mut editor = template.editor();
    let put = form_data::put(&mut editor, (file, None), as_given, true)?;
    Ok((editor, put.applied))
}

/// [`fill_file`], with `files` to ask for the other files that the named pages of `file` are in,
/// as [`FdfFile::apply_with`] asks.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf::form_batch::fill_file_with;
/// # use tinker_pdf::{Dict, Document, DocumentBuilder, HostResources, Object, ResourceName};
/// # use tinker_pdf::form_data::{FdfFile, FdfNamedFile, FdfNamedPage, FdfPage, FdfTemplate};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let template = Document::open(builder.finish())?;
/// # let mut editor = template.editor();
/// # let page = editor.page_ref(0).ok_or("no page")?;
/// # let tree = editor.add_name_tree(vec![(b"GUEST".to_vec(), Object::Ref(page))])?;
/// # let names = Dict::from_entries([(editor.intern(b"Pages"), Object::Ref(tree))]);
/// # editor.set_entry("/Root/Names", Object::Dict(names))?;
/// # let bytes = editor.save(&Default::default());
/// # let mut guest = FdfNamedPage::new("GUEST");
/// # guest.file = Some(FdfNamedFile::new("guests.pdf"));
/// # let mut file = FdfFile::default();
/// # file.pages.push(FdfPage::new(vec![FdfTemplate::new(guest)]));
/// // `file` has a page for the form that is in `guests.pdf`, which the program has.
/// let ours = move |name: &ResourceName| {
///     name.as_str().ends_with("guests.pdf").then(|| bytes.clone())
/// };
/// let mut files = HostResources::new(Arc::new(ours));
/// let (copy, done) = fill_file_with(&template, &file, &mut files)?;
/// assert_eq!((copy.page_count(), done.unplaced.len()), (2, 0));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Errors
///
/// [`FdfRejection`].
pub fn fill_file_with(
    template: &Document,
    file: &FdfFile,
    files: &mut HostResources,
) -> Result<(DocumentEditor, AppliedFdf), FdfRejection> {
    let mut editor = template.editor();
    let put = form_data::put(&mut editor, (file, Some(files)), as_given, true)?;
    Ok((editor, put.applied))
}

/// Fills `template` once for each row of `table`, as [`fill`] does, one after another as they
/// are asked for.
///
/// A row that cannot be filled in is [`FillRejection`], and the others are not the worse for
/// it.
pub fn fill_each<'t>(
    template: &'t Document,
    table: &'t FormTable,
) -> impl Iterator<Item = Result<Filled, FillRejection>> + 't {
    (0..table.len()).map(|at| filled(template, table.values(at)))
}

fn filled<'v>(
    template: &Document,
    values: impl Iterator<Item = (&'v str, &'v FieldValue)>,
) -> Result<Filled, FillRejection> {
    let mut editor = template.editor();
    let skipped = form_data::put_all(&mut editor, values, as_given)?;
    Ok(Filled {
        editor,
        name: String::new(),
        skipped,
    })
}

/// `value`, which a text says for `field`, as the field takes it ([`fill`]).
fn as_given<'v>(
    editor: &DocumentEditor,
    field: &Field,
    value: &'v FieldValue,
) -> Cow<'v, FieldValue> {
    let FieldValue::Text(text) = value else {
        return Cow::Borrowed(value);
    };
    match field.kind {
        FieldKind::Checkbox => {
            let is_on = text.eq_ignore_ascii_case("true");
            if !is_on && !text.eq_ignore_ascii_case("false") {
                return Cow::Borrowed(value);
            }
            match editor.on_state(field) {
                Some(state) if state == *text => Cow::Borrowed(value),
                Some(state) if is_on => Cow::Owned(FieldValue::State(state)),
                _ if is_on => Cow::Borrowed(value),
                _ => Cow::Owned(FieldValue::State("Off".to_owned())),
            }
        }
        FieldKind::ListBox | FieldKind::ComboBox => {
            let is_typed = field.flags & field_flags::EDIT != 0;
            if is_typed || field.option_exported_as(text).is_some() {
                return Cow::Borrowed(value);
            }
            match text.is_empty() {
                true => Cow::Owned(FieldValue::Many(Vec::new())),
                false => Cow::Owned(FieldValue::Many(selections(text))),
            }
        }
        _ => Cow::Borrowed(value),
    }
}

/// Writes `text`, one of several on a line each, as [`selections`] reads it: as a string of JSON
/// where it is empty, begins with a quotation mark or has a control character.
fn item(out: &mut String, text: &str) {
    let is_plain = !text.is_empty() && !text.starts_with('"') && !text.contains(char::is_control);
    match is_plain {
        true => out.push_str(text),
        false => json_string(out, text),
    }
}

/// `texts` on a line each ([`item`]).
fn lines_of(texts: &[String]) -> String {
    let mut out = String::new();
    for (at, text) in texts.iter().enumerate() {
        if at > 0 {
            out.push('\n');
        }
        item(&mut out, text);
    }
    out
}

/// The texts that the lines of `text` say, one that is a string of JSON what it is of.
fn selections(text: &str) -> Vec<String> {
    let lines = text.split('\n').flat_map(|line| {
        let line = line.strip_suffix('\r').unwrap_or(line);
        line.split('\r')
    });
    lines
        .map(|line| match json::quoted(line) {
            Ok((said, "")) => said,
            _ => line.to_owned(),
        })
        .collect()
}

/// One document of several copies of a form ([`join`]).
pub struct Joined {
    /// The document, to be saved or edited further.
    pub editor: DocumentEditor,
    /// Where each copy is in it, in their order.
    pub copies: Vec<JoinedCopy>,
    /// What else is called otherwise in it, and what it has not that a copy had. The first
    /// copy is document 0 there, which the others are put into.
    pub merged: Merged,
}

/// A copy of a form in a document of several ([`Joined`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct JoinedCopy {
    /// The indices of its pages.
    pub pages: Range<u32>,
    /// The first parts of the names of its fields that are others here, with those.
    renamed: HashMap<String, String>,
}

impl JoinedCopy {
    /// What the field `name` of the form is called in this copy.
    #[must_use]
    pub fn field_name(&self, name: &str) -> String {
        let (first, rest) = match name.find('.') {
            Some(at) => name.split_at(at),
            None => (name, ""),
        };
        let first = self.renamed.get(first).map_or(first, String::as_str);
        [first, rest].concat()
    }
}

/// Why copies were not joined ([`join`]).
///
/// ```
/// # use tinker_pdf::form_batch::{fill_each, join, FormTable, JoinError};
/// # use tinker_pdf::{Document, DocumentBuilder, NewField, NewFieldKind, Rect};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # for (name, y0) in [("name", 60.0), ("town", 20.0)] {
/// #     let rect = Rect { x0: 20.0, y0, x1: 180.0, y1: y0 + 20.0 };
/// #     let kind = NewFieldKind::Text { page: 0, rect, value: None, max_len: None };
/// #     editor.add_field(&NewField::new(name, kind))?;
/// # }
/// # let template = Document::open(editor.save(&Default::default()))?;
/// // A table that has the names of the fields and no row.
/// let table = FormTable::from_csv("name,town\r\n")?;
/// let copies = fill_each(&template, &table).collect::<Result<Vec<_>, _>>()?;
/// let refused = join(copies, Default::default()).err();
/// assert_eq!(refused, Some(JoinError::NoCopies));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum JoinError {
    /// There are none, and a document of nothing is no document.
    ///
    /// Remedy: give one row at least.
    NoCopies,
    /// One could not be put in.
    Refused {
        /// Which, counted from 0.
        copy: usize,
        /// Why.
        error: MergeError,
    },
    /// One is no document once it is saved.
    Unreadable {
        /// Which, counted from 0.
        copy: usize,
        /// Why.
        error: OpenError,
    },
}

impl fmt::Display for JoinError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            JoinError::NoCopies => f.write_str("there is no copy"),
            JoinError::Refused { copy, error } => write!(f, "copy {}: {error}", copy + 1),
            JoinError::Unreadable { copy, error } => write!(f, "copy {}: {error}", copy + 1),
        }
    }
}

impl std::error::Error for JoinError {}

/// Puts copies of a form into one document, in their order, each with its fields.
///
/// A field of one name is one field to a reader (12.7.3.2), so those of every copy but the
/// first are called otherwise, as `options` has it: [`JoinedCopy::field_name`] says what. A
/// script that asks for a field by its name goes on asking for the first copy's, which
/// [`Merged::warnings`] tells of; what the form is to work out is worked out in each copy
/// before ([`DocumentEditor::recalculate`]).
///
/// Where the outline has an item for each and [`OutlineMode::PerDocument`] has no name for
/// the first, it is called what the first copy is.
///
/// # Errors
///
/// [`JoinError`], where there is no copy, or one cannot be put in.
pub fn join(
    copies: impl IntoIterator<Item = Filled>,
    mut options: MergeOptions,
) -> Result<Joined, JoinError> {
    let mut copies = copies.into_iter();
    let first = copies.next().ok_or(JoinError::NoCopies)?;
    if let OutlineMode::PerDocument { first: called } = &mut options.outline {
        if called.is_empty() {
            *called = first.name;
        }
    }
    let mut editor = first.editor;
    let mut places = vec![JoinedCopy {
        pages: 0..editor.page_count(),
        renamed: HashMap::new(),
    }];
    // What a copy is saved as is read once, and the document it goes into compresses it.
    let plain = WriteOptions {
        compress: false,
        ..WriteOptions::default()
    };
    let mut merge = Merge::new(&mut editor, options);
    for (before, filled) in copies.enumerate() {
        let copy = before + 1;
        let refused = |error| JoinError::Refused { copy, error };
        let held = filled.editor.document().hold_whole();
        held.map_err(|miss| refused(miss.into()))?;
        let document = Document::open(filled.editor.save(&plain));
        let document = document.map_err(|error| JoinError::Unreadable { copy, error })?;
        let pages = merge.append(&document, &filled.name).map_err(refused)?;
        places.push(JoinedCopy {
            pages,
            renamed: HashMap::new(),
        });
    }
    let merged = merge.finish();
    for renamed in &merged.renamed {
        if renamed.kind != NameKind::Field {
            continue;
        }
        if let Some(place) = places.get_mut(renamed.document) {
            let (old, new) = (renamed.old_text(), renamed.new_text());
            place.renamed.insert(old, new);
        }
    }
    Ok(Joined {
        editor,
        copies: places,
        merged,
    })
}
