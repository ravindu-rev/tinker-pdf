//! Form data exchange: FDF (ISO 32000-1 12.7.7) and XFDF, both directions.
//!
//! Feature documentation: `docs/features/forms.md`.
//!
//! An FDF file is a PDF-syntax file whose root carries an `/FDF` dictionary,
//! and whose `/Fields` array is a field tree of its own — `/T` partial names,
//! `/Kids`, a `/V` on the leaves. XFDF is the same tree as XML: nested
//! `<field name="…">` elements under `<fields>`, a `<value>` in each leaf.
//! Both are read into one [`FormData`] — fully qualified names (12.7.3.2) and
//! the [`FieldValue`] the field-tree reader already uses — and both are
//! written from one, so a value exported from a document and imported into
//! another passes through exactly one model.
//!
//! **Held to the field tree this reader builds.** Export starts from
//! [`crate::Document::form_fields`] or [`crate::DocumentEditor::fields`] —
//! the walk that joins `/T` with periods and inherits `/V` — and import sinks
//! into [`crate::DocumentEditor::set_field_values`], which resolves names
//! against the same walk and refuses the whole import on the first field that
//! will not take its value. So a name in an FDF means what the same string
//! means to `fields()`, and a value a field would refuse from a user is refused
//! here too.
//!
//! # What is read, and what is named rather than read
//!
//! FDF: [`read_fdf`] reads the names and the values: the `/FDF` dictionary's `/Fields`,
//! `/F` and `/Encoding`, and a field's `/V` as a text string or a stream of text, a name
//! (a button's state), an array of either (a multiple selection) or a file specification
//! (the path that a field for a file has). [`read_fdf_annotations`] reads the annotations.
//! [`FdfFile::read`] reads all of the file: what it says of the fields beside their values and
//! of the document they are in, and the pages and the annotations that it has for that. Each
//! key that is met and not read is named in [`FormData::warnings`] rather than skipped in
//! silence (ruling 10). An encrypted file opens with its password
//! ([`FdfFile::read_with_password`]), and so does one that is within another
//! ([`FdfData::read_with_password`]); no password is kept, and none is in an error.
//!
//! XFDF: **the commonly documented core**, because the specification that
//! defines it — Adobe's *XML Forms Data Format Specification*, standardised
//! as ISO 19444-1 — was not available to this build. `<xfdf>`, `<f href>`,
//! `<fields>`, nested `<field name>`, and `<value>`, repeated for a multiple
//! selection. `<annots>`, `<ids>`, `<value-richtext>` and anything else are
//! named in the warnings and not read. A value is text: XFDF does not say
//! whether `On` is a button state or a word, and the field it lands in decides
//! — which is what [`crate::DocumentEditor::fill_field`] does with it.
//!
//! # Bounds
//!
//! An FDF is parsed by the same object reader every PDF is (ruling 1 is that
//! reader's, and its fuzzers'), and its `/Kids` walk carries the field tree's
//! own depth cap, `tinker_pdf_cos::limits::MAX_NEST_DEPTH` — the same bound
//! [`crate::Document::form_fields`] walks a document's tree under, so nothing
//! that tree could hold is refused here — and a visited set holding **every
//! object the walk descends through**: a field, a `/Kids` array, and each link
//! of a reference chain to either. A `/Kids` array two fields share would
//! otherwise be walked once per parent, and an array whose own entries name it
//! as their `/Kids` is walked `2^256` times. An XFDF is parsed by
//! `tinker-pdf-xml` under its default limits, which bound nesting and the
//! event total, and refuse a document type declaration outright.
//!
//! Neither bound says anything about what the reader **hands back**, and that
//! is where a small file becomes a large allocation: a qualified name repeats
//! every ancestor's partial name, a warning names the field it was met in, and
//! an FDF's `/T` or `/V` may be one indirect object every field shares. So
//! both readers spend one budget, [`MAX_FORM_DATA_BYTES`], charged before each
//! copy is made, and a file that asks for more is refused whole
//! ([`FormDataError::TooLarge`]). The qualified name being built is one buffer
//! the walk extends and truncates, not a string per level, so the walk itself
//! holds one name however deep it goes.
//!
//! What a whole FDF file says beside the names and the values spends as large a
//! budget of its own, and what finds nothing left of that is named in the warnings
//! and does not have the file refused: the values are what a form's data are.

mod annotations;
mod applied;
mod encoding;
mod encrypted;
mod fdf;
mod file;
mod others;
mod pages;
mod whole;
mod written;

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::mem::size_of;
use std::sync::Arc;

pub use annotations::{
    export_annotations, import_annotations, read_fdf_annotations,
    read_fdf_annotations_with_password, AnnotationData, AnnotationExport, AnnotationImport,
    AnnotationRefusal, ExchangedAnnotation, ExportedAnnotations, ImportOutcome, ImportedAnnotation,
    KnownAnnotations, RefusedAnnotation,
};
pub(crate) use annotations::{has_markup, write_markup};
use tinker_pdf_cos::resolve::text_stream;
use tinker_pdf_cos::{
    decode_text_string, encode_text_string, limits, CosDocument, Dict, DocumentEditor, Field,
    FieldKind, FieldValue, FillError, FillRejection, Given, Name, Object, OpenError, PdfString,
    Resolve, SkippedWidget,
};
// 7.3.5's one spelling of a name, for the content streams the colour glyphs
// write as for the FDF values here.
pub(crate) use applied::{as_stated, put, ReadAs};
pub use applied::{
    AddedPage, AddedTemplate, AppliedFdf, FdfEntry, FdfRejection, PageError, PagePlace, UnfitEntry,
    UnplacedPage,
};
pub(crate) use fdf::{write_names, Beside};
pub use file::{
    ButtonLooks, FdfData, FdfField, FdfFile, FdfMatch, FdfNamedFile, FdfObject, FdfOption,
    FdfScripts,
};
pub use pages::{FdfNamedPage, FdfPage, FdfTemplate};
pub(crate) use tinker_pdf_cos::write::write_name;
use tinker_pdf_xml::{Event, Limits, Source};

use encoding::Encoding;
use encrypted::opened;
use whole::Whole;

/// The XFDF namespace, which an `<xfdf>` element normally declares.
///
/// ```
/// # use tinker_pdf::form_data::{self, FieldData, XFDF_NAMESPACE};
/// # use tinker_pdf::FieldValue;
/// // What a program writes that has the values of a form and nothing to write XFDF by.
/// let xfdf = [
///     "<xfdf xmlns='",
///     XFDF_NAMESPACE,
///     "'><fields><field name='notes'><value>By post</value></field></fields></xfdf>",
/// ];
/// let data = form_data::read_xfdf(xfdf.concat().as_bytes())?;
/// let (name, value) = ("notes".to_string(), FieldValue::Text("By post".to_string()));
/// assert_eq!(data.fields, [FieldData { name, value }]);
/// # Ok::<(), form_data::FormDataError>(())
/// ```
pub const XFDF_NAMESPACE: &str = "http://ns.adobe.com/xfdf/";

/// How many bytes reading one FDF or XFDF file may hand back.
///
/// Everything a [`FormData`] holds is a copy, and a copy is where a small
/// file becomes a large allocation. A qualified name repeats every ancestor's
/// partial name; a [`FormDataWarning`] names the field it was met in; and an
/// FDF's `/T` or `/V` may be one indirect object that every field names. The
/// review of the exchange row found the readers had no answer for that, and
/// the shapes it named, measured with a counting allocator over the read
/// before this cap existed: a 66 KiB FDF of one field with a 32 KiB name and
/// four thousand keys this reader does not read peaked at 184 MB, each
/// warning holding the name; a 12 KiB FDF whose 127 inline nested fields
/// share one 8 KiB `/T` at 252 MB, and a 22 KiB one whose 256 nested fields
/// are indirect objects at 1.05 GB, the name growing a copy of it per level;
/// a 142 KiB FDF of five thousand fields sharing one 16 KiB `/V` at 394 MB;
/// and a 48 KiB XFDF of the first shape at 148 MB. Each is linear in both of
/// its factors — the shared `/T` quadratic in its depth — so megabytes of
/// input ask for terabytes.
///
/// So each read spends one budget, charged before each copy is made. A field
/// costs its [`FieldData`], its name and its value's text; a warning its own
/// size and the text it carries; the source's name its text; and an FDF `/T`
/// that is an indirect reference its decoded text **each time it is read**,
/// because any number of fields may share it and the name is built from it
/// whether or not a field ends up carrying that name. A `/T` written inline is
/// not charged: the walk reads each object once, so its bytes are the file's.
/// The fields that [`FdfFile::read`] finds on a page ([`FdfTemplate::values`])
/// are walked for each page that lists them, so there every `/T` is charged,
/// and the lists and dictionaries that are gone through as well.
/// A file that asks for more is **refused whole**, [`FormDataError::TooLarge`],
/// rather than read in part: an import is every field of the file or none of
/// them, and the part of a file that fitted imports as a different form.
/// [`FdfFile::read`] has as many bytes again for what the file says beside its
/// names and values, and its annotations have the room that
/// [`read_fdf_annotations`] gives them: what finds none is told.
///
/// | | Bytes |
/// | --- | --- |
/// | The most any fixture in this repository spends: the one built to spend it | 64 MiB |
/// | The honest form beside it: ten thousand fields, 46-byte names, 312-byte values | 4 140 000 |
/// | The most any other file `tests/form_data.rs` reads spends: a name ten thousand partial names deep | 20 125 |
/// | The most a hand-written fixture in `tests/form_data/` spends | 933 |
/// | A 200-page comic archive | 0 |
/// | A 200-page fixed document | 0 |
/// | A 300-page reflowable book | 0 |
/// | **This cap** | **64 MiB** |
///
/// Measured on 2 October 2026 over every read `tests/form_data.rs` makes. The
/// three zeros are facts about those paths: none of them reads form data. A
/// form is the yardstick that matters, and at 64 MiB a form of ten thousand
/// fields could give each a sixty-byte name and a six-kilobyte value and
/// still be read. `a_file_that_asks_for_more_than_the_budget_is_refused` in
/// `tests/form_data.rs` builds each of the shapes above and is what fires it.
///
/// A small file that asks for a great deal: its sixty fields are beneath 120 others, each beneath
/// the one before, which share one name of twelve kilobytes:
///
/// ```
/// # use tinker_pdf::form_data::{self, FormDataError, MAX_FORM_DATA_BYTES};
/// let name = "x".repeat(12 << 10);
/// let last = "<< /T (a) /V (1) >>".repeat(60);
/// let fields = "<< /T 2 0 R /Kids [".repeat(120) + &last + &"] >>".repeat(120);
/// let file = format!(
///     "%FDF-1.2\n1 0 obj\n<< /FDF << /Fields [{fields}] >> >>\nendobj\n\
///      2 0 obj\n({name})\nendobj\ntrailer\n<< /Root 1 0 R >>\n%%EOF"
/// );
/// assert!(file.len() < 20 << 10);
/// // What the names of the sixty come to, each with all that it is beneath.
/// assert!(60 * 120 * name.len() > MAX_FORM_DATA_BYTES);
/// assert_eq!(form_data::read_fdf(file.as_bytes()), Err(FormDataError::TooLarge));
/// ```
pub const MAX_FORM_DATA_BYTES: usize = 64 << 20;

/// One field's value, by fully qualified name (12.7.3.2).
///
/// ```
/// # use tinker_pdf::form_data::{self, FieldData, FormData};
/// # use tinker_pdf::{Document, FieldValue};
/// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/form-fields.pdf");
/// # let form = Document::open(std::fs::read(file)?)?;
/// // Values that a program has from somewhere else, for two fields of a form.
/// let field = |name: &str, value: FieldValue| FieldData { name: name.to_string(), value };
/// let notes = field("notes", FieldValue::Text("By post".to_string()));
/// let agree = field("agree", FieldValue::State("On".to_string()));
/// let data = FormData { fields: vec![notes, agree], ..FormData::default() };
/// let mut editor = form.editor();
/// form_data::apply(&mut editor, &data)?;
/// let is_filled = |field: &FieldData| {
///     editor.fields().iter().any(|one| one.name == field.name && one.value == field.value)
/// };
/// assert!(data.fields.iter().all(is_filled));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct FieldData {
    /// The fully qualified name: partial names joined with periods.
    pub name: String,
    /// The value. [`FieldValue::None`] is a field the file names and gives no
    /// value, which an import leaves alone.
    pub value: FieldValue,
}

/// What an FDF or XFDF file says, or what one will be written from.
///
/// What somebody has filled in goes into another copy of the form:
///
/// ```
/// # use tinker_pdf::form_data::{self, FormData};
/// # use tinker_pdf::Document;
/// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/form-fields.pdf");
/// # let form = Document::open(std::fs::read(file)?)?;
/// let mut filled = form.editor();
/// filled.fill_field("notes", "By post")?;
/// let sent: Vec<u8> = FormData::from_fields(&filled.fields()).to_fdf();
///
/// let received: FormData = form_data::read_fdf(&sent)?;
/// assert!(received.warnings.is_empty());
/// let mut copy = form.editor();
/// form_data::apply(&mut copy, &received)?;
/// let notes = copy.fields().into_iter().find(|field| field.name == "notes");
/// assert_eq!(notes.map(|field| field.value.as_text().to_string()).as_deref(), Some("By post"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FormData {
    /// The fields, in the order the file's tree gives them.
    pub fields: Vec<FieldData>,
    /// The document the data belongs to: FDF's `/F` (12.7.7.3.1 Table 243),
    /// XFDF's `<f href>`. Recorded and written, never opened.
    pub source: Option<String>,
    /// What the file carried and this reader did not read, or read leniently
    /// (ruling 10).
    pub warnings: Vec<FormDataWarning>,
}

/// Something a form data file carried that was not read, or not read as
/// written.
///
/// ```
/// # use tinker_pdf::form_data::{self, FormDataWarning};
/// // A file with comments beside the values, which are read by another call.
/// let xfdf = "<xfdf xmlns='http://ns.adobe.com/xfdf/'><annots/><fields/></xfdf>";
/// let data = form_data::read_xfdf(xfdf.as_bytes())?;
/// let left = data.warnings.iter().filter_map(|warning| match warning {
///     FormDataWarning::NotRead { what, .. } => Some(what.as_str()),
///     _ => None,
/// });
/// assert_eq!(left.collect::<Vec<_>>(), ["annots"]);
/// # Ok::<(), form_data::FormDataError>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum FormDataWarning {
    /// A key of the FDF dictionary, or of a field, or an XFDF element, that
    /// this reader does not read: `/Annots`, `/AP`, `<annots>`,
    /// `<value-richtext>`, … Named once per place it was met.
    ///
    /// Remedy: none is needed for the values. `form_data::FdfFile::read` reads
    /// more of the file.
    NotRead {
        /// The key or element name.
        what: String,
        /// The field it was met in, or empty for the file itself.
        field: String,
    },
    /// An entry that this reader reads, and that is not what the standard has it
    /// be, or for which there is no room left: nothing of it is read. Of a list of
    /// fields (`/Fields`, `/Kids`), of what a field is called (`/T`), and of what is
    /// beside the names and the values of the fields, which only [`FdfFile::read`]
    /// reads.
    ///
    /// Remedy: have the program that made the file write it again, where the
    /// entry counts.
    Unreadable {
        /// The key.
        what: String,
        /// The field it was met in, or empty for the file itself.
        field: String,
    },
    /// The same of a part of an entry whose rest is read: a field that is no
    /// dictionary, an action on an event that there is none of, a script without a
    /// name, a file that is not named.
    ///
    /// Remedy: have the program that made the file write it again, where that
    /// part counts.
    PartUnreadable {
        /// The key.
        what: String,
        /// The field it was met in, or empty for the file itself.
        field: String,
    },
    /// A field's `/V` that is neither a string, a stream of text, a name, an array
    /// of strings and names nor a file specification — a number, another
    /// dictionary. The field is kept with no value.
    ///
    /// Remedy: have the program that made the file write the value again. The
    /// field keeps what it had.
    ValueUnreadable {
        /// The field it belongs to.
        field: String,
    },
    /// A `/Kids` entry already walked — or a `/Kids` array another field
    /// already has — or one past the depth cap: the tree is not a tree, and
    /// the walk stopped there.
    ///
    /// Remedy: have the program that made the file write it again. What was
    /// read is each field once.
    TreeCut {
        /// The field whose kids were cut.
        field: String,
    },
    /// A field whose fully qualified name is empty — an FDF entry with no
    /// `/T` or an empty one and no named ancestor, an XFDF `<field>` with no
    /// `name` or an empty one and no named ancestor — which nothing can
    /// address. It is not read: handed to [`apply`] as `""`, it would land
    /// in whichever of the document's fields has no name.
    ///
    /// Remedy: have the program that made the file name the field.
    Unnamed,
}

/// What is not read, after the name of the field it was met in where there is one.
impl core::fmt::Display for FormDataWarning {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let (field, what) = match self {
            FormDataWarning::NotRead { what, field } => (field.as_str(), what.as_str()),
            FormDataWarning::Unreadable { what, field }
            | FormDataWarning::PartUnreadable { what, field } => (field.as_str(), what.as_str()),
            FormDataWarning::ValueUnreadable { field } => (field.as_str(), "its value"),
            FormDataWarning::TreeCut { field } => {
                (field.as_str(), "what is beneath it, which is no tree,")
            }
            FormDataWarning::Unnamed => ("", "a field without a name"),
        };
        if !field.is_empty() {
            write!(f, "{field}: ")?;
        }
        match self {
            FormDataWarning::Unreadable { .. } => write!(f, "{what} cannot be read"),
            FormDataWarning::PartUnreadable { .. } => write!(f, "part of {what} cannot be read"),
            _ => write!(f, "{what} is not read"),
        }
    }
}

/// Why a form data file could not be read, or written.
///
/// What a file is that somebody hands in, by which of the two readers takes it:
///
/// ```
/// # use tinker_pdf::form_data::{self, FormDataError};
/// let read = |file: &[u8]| match form_data::read_fdf(file) {
///     Err(FormDataError::NotFdf | FormDataError::NoFdfDictionary) => form_data::read_xfdf(file),
///     read => read,
/// };
/// let xfdf = b"<xfdf xmlns='http://ns.adobe.com/xfdf/'><fields/></xfdf>";
/// assert!(read(xfdf).is_ok());
/// assert_eq!(read(b"<html/>"), Err(FormDataError::NotXfdf));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum FormDataError {
    /// The bytes do not parse as a PDF-syntax file at all.
    ///
    /// Remedy: look at what the file is: it is no FDF file. XFDF is read by
    /// `form_data::read_xfdf`.
    NotFdf,
    /// The file parses, but its root has no `/FDF` dictionary (12.7.7.3.1).
    ///
    /// Remedy: have the program that made the file write it again.
    NoFdfDictionary,
    /// The FDF is encrypted and does not open without its password
    /// ([`FdfFile::read_with_password`], [`read_fdf_annotations_with_password`]).
    ///
    /// Remedy: read the file with its password
    /// (`form_data::FdfFile::read_with_password`).
    Encrypted,
    /// The FDF is encrypted, and this is not its password.
    /// [`FdfData::read_with_password`] says which damage to a file looks the same.
    ///
    /// Remedy: give the password again. Its capitals count.
    WrongPassword,
    /// The FDF is encrypted, and not in a way that a password of it opens here: for the
    /// holders of certificates, by a handler of its own, or by a revision of the encryption of
    /// forms data that is not known (12.7.7.3.1 Table 244).
    ///
    /// Remedy: have the file sent without encryption, or encrypted with a
    /// password.
    UnsupportedEncryption,
    /// The XML is not well formed, or refused under the reader's bounds.
    ///
    /// Remedy: write the file as XML that is well formed.
    Xml(String),
    /// Well-formed XML whose root is not `<xfdf>`.
    ///
    /// Remedy: give an XFDF file, whose first element is `<xfdf>`.
    NotXfdf,
    /// A name or value XML 1.0 cannot carry — a control character other than
    /// tab, line feed and carriage return — so no XFDF can hold it. The field
    /// is named.
    ///
    /// Remedy: write FDF, which has any character, or take the character out.
    NotRepresentable(String),
    /// Reading the file would hand back more than [`MAX_FORM_DATA_BYTES`] of
    /// names, values and warnings. Refused whole, because part of a form's
    /// data imports as a different form. So is what is said of annotations that
    /// comes to more, in a file or in a document.
    ///
    /// Remedy: write or read a part of the form at a time.
    TooLarge,
    /// The document that annotations are taken out of, or put into, or whose
    /// form is to be submitted, is encrypted and no password has opened it.
    ///
    /// Remedy: authenticate the document first (`Document::authenticate`).
    Locked,
    /// Bytes of the document that annotations are taken out of, or put into, have
    /// not arrived or cannot be read.
    Unreadable(OpenError),
    /// The document that annotations are taken out of has no revision of the
    /// number that they are to be new since.
    ///
    /// Remedy: name a revision from 1 to `Document::revision_count`.
    NoSuchRevision,
}

impl core::fmt::Display for FormDataError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            FormDataError::NotFdf => f.write_str("not an FDF file"),
            FormDataError::NoFdfDictionary => f.write_str("the file has no /FDF dictionary"),
            FormDataError::Encrypted => f.write_str("the FDF is encrypted and needs its password"),
            FormDataError::WrongPassword => f.write_str("the password does not open the FDF"),
            FormDataError::UnsupportedEncryption => {
                f.write_str("the FDF is encrypted in a way that a password does not open here")
            }
            FormDataError::Xml(error) => write!(f, "not well-formed XML: {error}"),
            FormDataError::NotXfdf => f.write_str("the XML's root is not <xfdf>"),
            FormDataError::NotRepresentable(field) => {
                write!(f, "{field:?} holds a character XML cannot carry")
            }
            FormDataError::TooLarge => write!(
                f,
                "the file asks for more than {MAX_FORM_DATA_BYTES} bytes of form data"
            ),
            FormDataError::Locked => f.write_str("the document is encrypted and not unlocked"),
            FormDataError::Unreadable(error) => {
                write!(f, "the document cannot be read whole: {error}")
            }
            FormDataError::NoSuchRevision => f.write_str("the document has no such revision"),
        }
    }
}

impl std::error::Error for FormDataError {}

impl FormData {
    /// The data a document's fields hold, in the tree's order: every
    /// terminal field with a name, its value as the field-tree reader reads
    /// it, and of a choice field what the options that are selected are
    /// exported as (12.7.4.4 Table 231).
    ///
    /// A field with no name — no `/T` anywhere up its tree — cannot be
    /// addressed by an import and is left out.
    ///
    /// ```
    /// # use tinker_pdf::form_data::FormData;
    /// # use tinker_pdf::Document;
    /// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/form-fields.pdf");
    /// # let form = Document::open(std::fs::read(file)?)?;
    /// let data = FormData::from_fields(&form.form_fields());
    /// let names: Vec<&str> = data.fields.iter().map(|field| field.name.as_str()).collect();
    /// assert_eq!(names, ["name", "agree", "colour", "notes"]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn from_fields(fields: &[Field]) -> FormData {
        FormData {
            fields: fields
                .iter()
                .filter(|field| !field.name.is_empty())
                .map(|field| FieldData {
                    name: field.name.clone(),
                    value: field.exported_value(),
                })
                .collect(),
            source: None,
            warnings: Vec::new(),
        }
    }

    /// Writes this data as an FDF file (12.7.7).
    ///
    /// The names become a tree again — `a.b` and `a.c` are two kids of one
    /// `a` — because 12.7.7.3.2 makes `/T` a *partial* name. A text value is
    /// a text string (7.9.2.2), a state a name, several selections an array
    /// of text strings. A cross-reference table is written although FDF makes
    /// it optional, so the file opens without a repair.
    ///
    /// ```
    /// # use tinker_pdf::form_data::{self, FieldData, FormData};
    /// # use tinker_pdf::FieldValue;
    /// let value = |name: &str, value: &str| FieldData {
    ///     name: name.to_string(),
    ///     value: FieldValue::Text(value.to_string()),
    /// };
    /// let fields = vec![value("home.street", "Elm Row"), value("home.town", "Leeds")];
    /// let source = Some("order.pdf".to_string());
    /// let data = FormData { fields, source, ..FormData::default() };
    /// let file = data.to_fdf();
    /// assert!(file.starts_with(b"%FDF-"));
    /// // The two are beneath one field there, and are what they were when it is read.
    /// assert_eq!(form_data::read_fdf(&file)?, data);
    /// # Ok::<(), form_data::FormDataError>(())
    /// ```
    #[must_use]
    pub fn to_fdf(&self) -> Vec<u8> {
        self.to_fdf_with(Beside::default())
    }

    /// [`FormData::to_fdf`] with what is said beside this data.
    pub(crate) fn to_fdf_with(&self, mut beside: Beside) -> Vec<u8> {
        let mut body = b"<<".to_vec();
        // Table 243: pages and a list of fields are not both there.
        let has_fields = !self.fields.is_empty() || !beside.others.is_empty();
        if has_fields || !beside.has_pages {
            body.extend_from_slice(b" /Fields [");
            fdf_fields(&self.fields, &mut beside, |root| {
                body.push(b' ');
                write_fdf_node(&mut body, root);
            });
            body.extend_from_slice(b" ]");
        }
        if let Some(source) = beside.source.take() {
            body.extend_from_slice(b" /F ");
            body.extend_from_slice(&source);
        } else if let Some(source) = &self.source {
            body.extend_from_slice(b" /F ");
            write_string(&mut body, &encode_text_string(source, (1, 7)));
        }
        body.append(&mut beside.entries);
        body.extend_from_slice(b" >>");
        beside.into_file(&body)
    }

    /// Writes this data as XFDF.
    ///
    /// Nested `<field>` elements, one `<value>` per selection. A carriage
    /// return is written as `&#13;`, because XML 1.0 turns a literal one into
    /// a line feed on the way in (2.11) and the value would come back
    /// changed; tab, line feed and carriage return in a name, which sits in
    /// an attribute, likewise, because 3.3.3 turns those into spaces.
    ///
    /// ```
    /// # use tinker_pdf::form_data::{self, FieldData, FormData, FormDataError};
    /// # use tinker_pdf::FieldValue;
    /// let data = |text: &str| FormData {
    ///     fields: vec![FieldData {
    ///         name: "notes".to_string(),
    ///         value: FieldValue::Text(text.to_string()),
    ///     }],
    ///     ..FormData::default()
    /// };
    /// let file = data("Fish & chips\rTwice").to_xfdf()?;
    /// assert!(file.contains("Fish &amp; chips&#13;Twice"));
    /// // A bell, which no XML has a character for.
    /// let refused = data("Ring\u{7}").to_xfdf();
    /// assert_eq!(refused, Err(FormDataError::NotRepresentable("notes".to_string())));
    /// # Ok::<(), form_data::FormDataError>(())
    /// ```
    ///
    /// # Errors
    ///
    /// [`FormDataError::NotRepresentable`] for a name or value holding a
    /// character XML 1.0 has no way to carry at all (2.2): the other C0
    /// controls. Written some other way, the value would come back different,
    /// and an exchange format that changes a value is worse than a refusal.
    pub fn to_xfdf(&self) -> Result<String, FormDataError> {
        for field in &self.fields {
            let values = match &field.value {
                FieldValue::Text(text) | FieldValue::State(text) => vec![text.as_str()],
                FieldValue::Many(values) => values.iter().map(String::as_str).collect(),
                _ => Vec::new(),
            };
            let clean = |text: &str| text.chars().all(xml_char);
            if !clean(&field.name) || !values.iter().all(|v| clean(v)) {
                return Err(FormDataError::NotRepresentable(field.name.clone()));
            }
        }
        if self
            .source
            .as_deref()
            .is_some_and(|s| !s.chars().all(xml_char))
        {
            return Err(FormDataError::NotRepresentable(String::new()));
        }

        let entries = BTreeMap::new();
        let tree = Tree::of(&self.fields, &entries);
        let mut out = String::new();
        out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
        out.push_str("<xfdf xmlns=\"");
        out.push_str(XFDF_NAMESPACE);
        out.push_str("\" xml:space=\"preserve\">\n");
        if let Some(source) = &self.source {
            out.push_str("<f href=\"");
            escape_xml(&mut out, source, true);
            out.push_str("\"/>\n");
        }
        out.push_str("<fields>\n");
        for node in &tree.roots.nodes {
            write_xfdf_node(&mut out, node);
        }
        out.push_str("</fields>\n</xfdf>\n");
        Ok(out)
    }
}

/// Reads an FDF file (12.7.7).
///
/// ```
/// # use tinker_pdf::form_data::self;
/// let file = b"%FDF-1.2
/// 1 0 obj
/// << /FDF << /F (order.pdf) /Fields [<< /T (size) /V (Large) >>] >> >>
/// endobj
/// trailer
/// << /Root 1 0 R >>
/// %%EOF";
/// let data = form_data::read_fdf(file)?;
/// assert_eq!(data.source.as_deref(), Some("order.pdf"));
/// assert_eq!(data.fields[0].value.as_text(), "Large");
/// # Ok::<(), form_data::FormDataError>(())
/// ```
///
/// # Errors
///
/// [`FormDataError::NotFdf`] for bytes the object reader cannot open,
/// [`FormDataError::Encrypted`] for a file that needs a password, which
/// [`FdfFile::read_with_password`] takes, or
/// [`FormDataError::UnsupportedEncryption`], [`FormDataError::NoFdfDictionary`]
/// for a root with no `/FDF`, and [`FormDataError::TooLarge`] for a file that
/// asks for more than [`MAX_FORM_DATA_BYTES`].
pub fn read_fdf(bytes: &[u8]) -> Result<FormData, FormDataError> {
    Ok(read_opened(&opened(bytes, None)?, None)?.data)
}

/// Reads the file `doc`: the names and the values of its fields, and the rest into `whole`.
fn read_opened(doc: &CosDocument, whole: Option<Whole>) -> Result<Answer, FormDataError> {
    let root = doc.catalog().ok_or(FormDataError::NoFdfDictionary)?;
    let fdf = doc.resolve_key(&root, doc.intern(b"FDF"));
    let fdf = fdf.as_dict().ok_or(FormDataError::NoFdfDictionary)?;

    let mut answer = Answer::new();
    answer.whole = whole;
    let fields_key = doc.intern(b"Fields");
    let source_key = doc.intern(b"F");
    let encoding = Encoding::of(doc, fdf);
    let encoding_key = encoding.map(|_| doc.intern(b"Encoding"));
    answer.encoding = encoding.unwrap_or_default();
    // Their fields are read as those of the file are, and after them.
    let pages_key = answer.whole.is_some().then(|| doc.intern(b"Pages"));
    let pages = pages_key.and_then(|key| fdf.get(key));
    let read_apart = [Some(fields_key), encoding_key, pages_key];
    for (key, value) in fdf.iter() {
        if read_apart.contains(&Some(*key)) {
            continue;
        }
        let bytes = doc.name_bytes(*key).unwrap_or_default();
        let read = answer.whole.as_mut();
        match read.and_then(|whole| whole.entry(&bytes, value)) {
            Some(read) => answer.unread(read, name_text(doc, *key), "")?,
            None if *key == source_key => {}
            None => answer.not_read(name_text(doc, *key), "")?,
        }
    }
    if let Some(source) = file_name(doc, &doc.resolve_key(fdf, source_key)) {
        answer.charge(source.len())?;
        answer.data.source = Some(source);
    }

    if let Some(fields) = fdf.get(fields_key) {
        let read = read_fields(doc, fields, &mut answer)?;
        answer.unread(read, "Fields".to_owned(), "")?;
    }
    if let Some(pages) = pages {
        let read = pages::read(doc, pages, &mut answer)?;
        answer.unread(read, "Pages".to_owned(), "")?;
    }
    Ok(answer)
}

/// Reads the fields that `fields`, a `/Fields`, has at its root, and answers how much of it they
/// are.
fn read_fields(
    doc: &CosDocument,
    fields: &Object,
    answer: &mut Answer,
) -> Result<whole::Read, FormDataError> {
    let mut visited = HashSet::new();
    let Some(roots) = walked(doc, fields, &mut visited) else {
        answer.tree_cut("")?;
        return Ok(whole::Read::All);
    };
    read_fdf_list(doc, &roots, &mut String::new(), 0, &mut visited, answer)
}

/// Reads an XFDF file: the core named in the module comment.
///
/// ```
/// # use tinker_pdf::form_data::self;
/// # use tinker_pdf::FieldValue;
/// let file = "<xfdf xmlns='http://ns.adobe.com/xfdf/'><fields><field name='extras'>\
///             <value>Nuts</value><value>Milk</value></field></fields></xfdf>";
/// let data = form_data::read_xfdf(file.as_bytes())?;
/// // A field of which two options are selected.
/// let extras = FieldValue::Many(vec!["Nuts".to_string(), "Milk".to_string()]);
/// assert_eq!(data.fields[0].value, extras);
/// # Ok::<(), form_data::FormDataError>(())
/// ```
///
/// # Errors
///
/// [`FormDataError::Xml`] for markup the XML reader refuses,
/// [`FormDataError::NotXfdf`] for a root element that is not `<xfdf>`, and
/// [`FormDataError::TooLarge`] for a file that asks for more than
/// [`MAX_FORM_DATA_BYTES`].
pub fn read_xfdf(bytes: &[u8]) -> Result<FormData, FormDataError> {
    let source = Source::new(bytes).map_err(|e| FormDataError::Xml(e.to_string()))?;
    let mut answer = Answer::new();

    // The element names from the root down; an element this reader does not
    // read is on the path as `None`, and so is everything inside it.
    let mut path: Vec<Option<String>> = Vec::new();
    // The qualified name of the innermost open `<field>`: one buffer, each
    // field appending its partial name and truncating it again on the way
    // out, so a field nested two hundred deep holds one name rather than two
    // hundred growing copies of it.
    let mut name = String::new();
    // One entry per open `<field>`.
    let mut open: Vec<OpenField> = Vec::new();
    // The text of the `<value>` being read.
    let mut value: Option<String> = None;
    let mut root_seen = false;

    for event in source.reader(&Limits::DEFAULT) {
        let event = event.map_err(|e| FormDataError::Xml(e.to_string()))?;
        match event {
            Event::Start(element) => {
                let local = element.local();
                if !root_seen {
                    let namespace = element.namespace();
                    let ours = namespace.is_none() || namespace == Some(XFDF_NAMESPACE);
                    if local != "xfdf" || !ours {
                        return Err(FormDataError::NotXfdf);
                    }
                    root_seen = true;
                    path.push(Some(local.to_string()));
                    continue;
                }
                let parent = match path.last() {
                    Some(Some(parent)) => parent.as_str(),
                    // Inside something unread: walked for nesting, not read.
                    _ => {
                        path.push(None);
                        continue;
                    }
                };
                let read = match (parent, local) {
                    ("xfdf", "f") => {
                        if let Some(href) = element.attribute(None, "href") {
                            answer.charge(href.len())?;
                            answer.data.source = Some(href.to_string());
                        }
                        true
                    }
                    ("xfdf", "fields") => true,
                    ("fields" | "field", "field") => {
                        if let Some(parent) = open.last_mut() {
                            parent.has_kids = true;
                        }
                        open.push(OpenField {
                            mark: name.len(),
                            values: None,
                            has_kids: false,
                        });
                        // 12.7.3.2's rule, as the field-tree reader applies
                        // it: a node with no name contributes nothing.
                        if let Some(own) = element.attribute(None, "name") {
                            extend(&mut name, own);
                        }
                        true
                    }
                    ("field", "value") => {
                        value = Some(String::new());
                        true
                    }
                    _ => false,
                };
                if read {
                    path.push(Some(local.to_string()));
                } else {
                    answer.not_read(local.to_string(), &name)?;
                    path.push(None);
                }
            }
            Event::End(_) => match path.pop().flatten().as_deref() {
                Some("value") => {
                    if let (Some(text), Some(field)) = (value.take(), open.last_mut()) {
                        field.values.get_or_insert_with(Vec::new).push(text);
                    }
                }
                Some("field") => {
                    let Some(field) = open.pop() else {
                        continue;
                    };
                    let value = match field.values {
                        Some(mut list) if list.len() == 1 => {
                            Some(FieldValue::Text(list.pop().unwrap_or_default()))
                        }
                        Some(list) => Some(FieldValue::Many(list)),
                        // A field with fields beneath it and no value of its
                        // own is a group, and says nothing about itself.
                        None if field.has_kids => None,
                        None => Some(FieldValue::None),
                    };
                    if let Some(value) = value {
                        answer.charge(value_cost(&value))?;
                        answer.field(&name, value)?;
                    }
                    name.truncate(field.mark);
                }
                _ => {}
            },
            Event::Text(text) | Event::Cdata(text) => {
                if matches!(path.last(), Some(Some(last)) if last == "value") {
                    if let Some(value) = value.as_mut() {
                        value.push_str(&text);
                    }
                }
            }
            Event::Comment(_) | Event::Instruction { .. } => {}
        }
    }
    if !root_seen {
        return Err(FormDataError::NotXfdf);
    }
    Ok(answer.data)
}

/// A `<field>` element being read.
struct OpenField {
    /// The length of the qualified name before this field's partial name
    /// was appended, which is where it is truncated back to.
    mark: usize,
    values: Option<Vec<String>>,
    has_kids: bool,
}

/// Appends a partial name to a qualified one, as 12.7.3.2 joins them: with a
/// period, unless nothing named comes before it.
fn extend(name: &mut String, partial: &str) {
    if !name.is_empty() {
        name.push('.');
    }
    name.push_str(partial);
}

/// What one read has built, and what it has left to spend of
/// [`MAX_FORM_DATA_BYTES`].
struct Answer {
    data: FormData,
    left: usize,
    /// What the strings of an FDF file are in.
    encoding: Encoding,
    /// What its values that are streams say.
    streams: TextStreams,
    /// What it says beside the names and the values, where that is read as well.
    whole: Option<Whole>,
    /// Whether the fields that are read are those of a page, which another may have too: what is
    /// gone through is paid for then, however little of it is handed back.
    is_of_a_page: bool,
}

/// What streams of text say (7.9.3), by their numbers: any number of entries may name one,
/// which is decoded for the first of them.
#[derive(Default)]
struct TextStreams(HashMap<u32, Option<Arc<str>>>);

impl TextStreams {
    /// What the stream says that `value` names. `None` where that is none, or cannot be
    /// decoded, or was first asked for where it is longer than the `left` that it may be.
    fn text(&mut self, doc: &CosDocument, value: &Object, left: usize) -> Option<Arc<str>> {
        let stream = doc.stream_named(value)?;
        let read = || {
            let text = decode_text_string(&text_stream(doc, stream).ok()?);
            (text.len() <= left).then(|| Arc::from(text))
        };
        self.0.entry(stream.num).or_insert_with(read).clone()
    }
}

impl Answer {
    fn new() -> Answer {
        Answer {
            data: FormData::default(),
            left: MAX_FORM_DATA_BYTES,
            encoding: Encoding::default(),
            streams: TextStreams::default(),
            whole: None,
            is_of_a_page: false,
        }
    }

    /// Takes `bytes` from the budget, or refuses the file.
    fn charge(&mut self, bytes: usize) -> Result<(), FormDataError> {
        self.left = self
            .left
            .checked_sub(bytes)
            .ok_or(FormDataError::TooLarge)?;
        Ok(())
    }

    /// Pays for going through a list or a dictionary of as many `entries`, where that may be so
    /// more than once.
    fn goes_through(&mut self, entries: usize) -> Result<(), FormDataError> {
        match self.is_of_a_page {
            true => self.charge(entries.saturating_mul(size_of::<Object>())),
            false => Ok(()),
        }
    }

    /// A field, its value already paid for. A field nothing can address — an
    /// empty qualified name — is named in the warnings instead.
    fn field(&mut self, name: &str, value: FieldValue) -> Result<(), FormDataError> {
        if name.is_empty() {
            return self.warn(0, || FormDataWarning::Unnamed);
        }
        self.charge(size_of::<FieldData>().saturating_add(name.len()))?;
        self.data.fields.push(FieldData {
            name: name.to_string(),
            value,
        });
        Ok(())
    }

    /// A warning costing its own size and `text` bytes, built only once it
    /// has been paid for.
    fn warn(
        &mut self,
        text: usize,
        warning: impl FnOnce() -> FormDataWarning,
    ) -> Result<(), FormDataError> {
        self.charge(size_of::<FormDataWarning>().saturating_add(text))?;
        self.data.warnings.push(warning());
        Ok(())
    }

    fn not_read(&mut self, what: String, field: &str) -> Result<(), FormDataError> {
        self.warn(what.len().saturating_add(field.len()), || {
            FormDataWarning::NotRead {
                what,
                field: field.to_string(),
            }
        })
    }

    /// Tells of the entry `what` what of it is not `read`.
    fn unread(
        &mut self,
        read: whole::Read,
        what: String,
        field: &str,
    ) -> Result<(), FormDataError> {
        let is_part = match read {
            whole::Read::All => return Ok(()),
            whole::Read::Part => true,
            whole::Read::Nothing => false,
        };
        self.warn(what.len().saturating_add(field.len()), || {
            let field = field.to_string();
            match is_part {
                true => FormDataWarning::PartUnreadable { what, field },
                false => FormDataWarning::Unreadable { what, field },
            }
        })
    }

    fn tree_cut(&mut self, field: &str) -> Result<(), FormDataError> {
        self.warn(field.len(), || FormDataWarning::TreeCut {
            field: field.to_string(),
        })
    }

    fn value_unreadable(&mut self, field: &str) -> Result<(), FormDataError> {
        self.warn(field.len(), || FormDataWarning::ValueUnreadable {
            field: field.to_string(),
        })
    }
}

/// What a value costs against the budget: its text, and for a selection
/// each entry's `String` as well. The same for both readers, so a value read
/// from one format costs what it costs read back from the other.
pub(crate) fn value_cost(value: &FieldValue) -> usize {
    match value {
        FieldValue::Text(text) | FieldValue::State(text) => text.len(),
        FieldValue::Many(values) => values.iter().fold(0usize, |sum, value| {
            sum.saturating_add(size_of::<String>().saturating_add(value.len()))
        }),
        _ => 0,
    }
}

/// Imports form data into an editor: every field with a value, all of them
/// or none of them.
///
/// Through [`DocumentEditor::fill_field`], so a name resolves against the same
/// field tree export walked, a value a field would refuse from a user is
/// refused, and the first refusal rolls back every field before it. A text or a
/// state goes in as it is — a check box takes the name of the state to show —
/// and several values of a field that has one go in where they are one. A choice
/// field has the options selected that the values are the export values of, or
/// the texts: all of them, or none for an empty list
/// ([`DocumentEditor::select_options`]). A field the data names with no value is
/// left alone. Of several values for one field the last stays, and each of the
/// others has to be one that it takes.
///
/// ```
/// # use tinker_pdf::form_data::{self, FieldData, FormData};
/// # use tinker_pdf::{Document, FieldValue, FillError};
/// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/form-fields.pdf");
/// # let form = Document::open(std::fs::read(file)?)?;
/// let field = |name: &str, value: &str| FieldData {
///     name: name.to_string(),
///     value: FieldValue::Text(value.to_string()),
/// };
/// // The second field is not in the form, and then the first keeps what it had.
/// let fields = vec![field("notes", "By post"), field("fax", "none")];
/// let mut editor = form.editor();
/// let refused = form_data::apply(&mut editor, &FormData { fields, ..FormData::default() });
/// let refused = refused.err().ok_or("it has a fax")?;
/// assert_eq!((refused.field.as_str(), refused.reason), ("fax", FillError::NoSuchField));
/// assert!(!editor.is_dirty());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Errors
///
/// [`FillRejection`] naming the first field that would not take its value,
/// with nothing written. A field the document does not have is
/// [`FillError::NoSuchField`], and so is the empty name: the field-tree
/// walk gives `""` to every field with no `/T` up its tree, so it addresses
/// whichever of them comes first rather than a field the data meant — the
/// readers never produce one ([`FormDataWarning::Unnamed`]), and a
/// [`FormData`] built by hand is held to the same rule. Several values are
/// [`FillError::ValueRefused`] where the field has one, or where one of them is
/// no option of it.
pub fn apply(
    editor: &mut DocumentEditor,
    data: &FormData,
) -> Result<Vec<SkippedWidget>, FillRejection> {
    let _entry = editor.enter("form_data::apply");
    let values = data.fields.iter();
    let values = values.map(|field| (field.name.as_str(), &field.value));
    put_all(editor, values, |_, _, value| Cow::Borrowed(value))
}

/// Gives the fields of these names these values, all of them or none, each as `read` has it
/// for the field.
pub(crate) fn put_all<'d>(
    editor: &mut DocumentEditor,
    values: impl Iterator<Item = (&'d str, &'d FieldValue)>,
    read: ReadAs,
) -> Result<Vec<SkippedWidget>, FillRejection> {
    let values = values.filter(|(_, value)| !matches!(value, FieldValue::None));
    let values: Vec<(&str, &FieldValue)> = values.collect();
    editor.give_all(&values, |editor, field, value| {
        if field.name.is_empty() {
            return Err(FillError::NoSuchField);
        }
        given(field, read(editor, field, value))
    })
}

/// What `value`, one of a form data file, gives `field`: of a choice field the options that
/// are exported as it, where all of it are.
pub(crate) fn given<'v>(field: &Field, value: Cow<'v, FieldValue>) -> Result<Given<'v>, FillError> {
    let texts: Cow<'v, [String]> = match value {
        Cow::Borrowed(FieldValue::Text(text) | FieldValue::State(text)) => {
            Cow::Borrowed(std::slice::from_ref(text))
        }
        Cow::Borrowed(FieldValue::Many(texts)) => Cow::Borrowed(texts),
        Cow::Owned(FieldValue::Text(text) | FieldValue::State(text)) => Cow::Owned(vec![text]),
        Cow::Owned(FieldValue::Many(texts)) => Cow::Owned(texts),
        Cow::Borrowed(FieldValue::None) | Cow::Owned(FieldValue::None) => {
            return Err(FillError::ValueRefused)
        }
    };
    if matches!(field.kind, FieldKind::ComboBox | FieldKind::ListBox) {
        if let Some(places) = field.options_exported_as(&texts) {
            return Ok(Given::Options(places));
        }
    }
    match texts {
        Cow::Borrowed([text]) => Ok(Given::Value(Cow::Borrowed(text))),
        Cow::Owned(mut texts) if texts.len() == 1 => Ok(Given::Value(Cow::Owned(texts.remove(0)))),
        _ => Err(FillError::ValueRefused),
    }
}

// ---- the name tree both writers share ------------------------------------

/// One node of the tree the qualified names describe.
struct Node<'a> {
    partial: &'a str,
    leaf: Option<Leaf<'a>>,
    /// The entries that an FDF file has for what is no leaf ([`Beside::others`]).
    said: &'a [u8],
    kids: Level<'a>,
}

/// What a file says of a field beside its name.
#[derive(Clone, Copy)]
struct Leaf<'a> {
    value: &'a FieldValue,
    entries: Entries<'a>,
}

/// The entries that an FDF file has of a field.
#[derive(Clone, Copy, Default)]
struct Entries<'a> {
    /// The one in the place of its value ([`Beside::fields`]).
    value: Option<&'a [u8]>,
    /// Those beside that ([`Beside::said`]).
    others: &'a [u8],
}

/// The nodes of one level, in first-seen order, and an index into them.
#[derive(Default)]
struct Level<'a> {
    nodes: Vec<Node<'a>>,
    /// For each partial name, the first node carrying it that can be a
    /// parent ([`can_parent`]). Once there is one it stays the answer: nodes
    /// are only ever appended, and a node's value only ever goes from none
    /// to a value that can parent. So finding where a name descends is one
    /// probe of this map, where it was a scan of every sibling before it —
    /// forty thousand flat names took seven seconds to write that way, and
    /// ten times as many would have taken a hundred times as long.
    parents: HashMap<&'a str, usize>,
}

impl<'a> Level<'a> {
    /// Appends a node, recorded as its name's parent if it is the first
    /// that can be one, and answers its index.
    fn push(&mut self, node: Node<'a>) -> usize {
        let index = self.nodes.len();
        if can_parent(&node) {
            self.parents.entry(node.partial).or_insert(index);
        }
        self.nodes.push(node);
        index
    }
}

struct Tree<'a> {
    roots: Level<'a>,
    /// How many existing nodes the inserts compared a partial name with: at
    /// most one per partial name, the node its level's index names, which is
    /// what makes writing linear in the names. A scan of the level compares
    /// it with every sibling before it.
    #[cfg_attr(not(test), allow(dead_code))]
    compared: usize,
}

/// How deep the written tree goes before the rest of a name stays whole.
///
/// Not a cap on what is written — every name is written, exactly — but on
/// how it is *spelled*: a name of more partial names than this has its last
/// ones kept together, periods and all, in the deepest `/T` or `name`, and
/// reads back as the same qualified name because a reader joins partial
/// names with periods. It is a quarter of the object parser's nesting bound,
/// `limits::MAX_NEST_DEPTH`, so an inline FDF tree (a dictionary and a
/// `/Kids` array a level) and an XFDF one (an element a level, under
/// `tinker-pdf-xml`'s `MAX_XML_DEPTH`, which is the same 256) both read back
/// whole — and so writing a name of a million periods, which a caller can
/// hand over, does not recurse a million frames deep.
const WRITTEN_DEPTH: usize = limits::MAX_NEST_DEPTH as usize / 4;

impl<'a> Tree<'a> {
    /// The tree `fields` describe, in first-seen order.
    ///
    /// Each field is its own leaf: a name that repeats gets a second node
    /// beside the first rather than overwriting it, so what is written is
    /// everything that was given.
    fn of(fields: &'a [FieldData], entries: &BTreeMap<usize, Entries<'a>>) -> Tree<'a> {
        let mut roots = Level::default();
        let mut compared = 0;
        for (at, field) in fields.iter().enumerate() {
            let leaf = Leaf {
                value: &field.value,
                entries: entries.get(&at).copied().unwrap_or_default(),
            };
            insert(&mut roots, &parts_of(&field.name), leaf, &mut compared);
        }
        Tree { roots, compared }
    }

    /// Has the file say `said` of `name`, which none of the fields has: of what some of them
    /// are beneath, where it is that and nothing is said of it yet, and otherwise of one that
    /// has no value.
    fn say(&mut self, name: &'a str, said: &'a [u8]) {
        let mut level = &mut self.roots;
        let parts = parts_of(name);
        for (depth, part) in parts.iter().enumerate() {
            let is_last = depth + 1 == parts.len();
            let there = level.parents.get(part).copied();
            let is_free = |node: &Node<'_>| !is_last || node.leaf.is_none() && node.said.is_empty();
            let there = there.filter(|at| level.nodes.get(*at).is_some_and(is_free));
            let at = there.unwrap_or_else(|| {
                level.push(Node {
                    partial: part,
                    leaf: None,
                    said: &[],
                    kids: Level::default(),
                })
            });
            let Some(node) = level.nodes.get_mut(at) else {
                return;
            };
            if is_last {
                node.said = said;
            }
            level = &mut node.kids;
        }
    }
}

/// The partial names that a file has for a field called `name`, the outermost first.
///
/// A name with an empty partial name in it — a leading, trailing or doubled
/// period — is written whole. Split, the empty `/T` would read back as no name at
/// all, which is how a reader joins one (12.7.3.2: a node without `/T` contributes
/// nothing), and `.x` would come back as `x`.
fn parts_of(name: &str) -> Vec<&str> {
    match name.split('.').any(str::is_empty) {
        true => vec![name],
        false => name.splitn(WRITTEN_DEPTH, '.').collect(),
    }
}

/// Whether a node can hold kids and still read back as the field it is.
///
/// A reader takes a node with kids and no value for a group, so a field whose
/// value is *none* cannot also be a parent: it stands beside a group of the
/// same name instead, and both read back. Any other value can — `/V` beside
/// `/Kids`, `<value>` beside `<field>` — and does.
fn can_parent(node: &Node<'_>) -> bool {
    node.leaf
        .is_none_or(|leaf| !matches!(leaf.value, FieldValue::None))
}

fn insert<'a>(level: &mut Level<'a>, parts: &[&'a str], leaf: Leaf<'a>, compared: &mut usize) {
    let Some((first, rest)) = parts.split_first() else {
        return;
    };
    let parent = level.parents.get(first).copied();
    if parent.is_some() {
        *compared += 1;
    }
    if rest.is_empty() {
        // A leaf: joins a group of that name that has no value yet — unless
        // it has none to give, see `can_parent` — or stands beside whatever
        // else carries the name. A group with no value is always its name's
        // parent, because one is only made where nothing else could be.
        if !matches!(leaf.value, FieldValue::None) {
            if let Some(node) = parent
                .and_then(|index| level.nodes.get_mut(index))
                .filter(|node| node.leaf.is_none())
            {
                node.leaf = Some(leaf);
                return;
            }
        }
        level.push(Node {
            partial: first,
            leaf: Some(leaf),
            said: &[],
            kids: Level::default(),
        });
        return;
    }
    let index = match parent {
        Some(index) => index,
        None => level.push(Node {
            partial: first,
            leaf: None,
            said: &[],
            kids: Level::default(),
        }),
    };
    if let Some(node) = level.nodes.get_mut(index) {
        insert(&mut node.kids, rest, leaf, compared);
    }
}

// ---- FDF ----------------------------------------------------------------

/// Has `write` each of the roots of the tree that an FDF file has for `fields`, with what
/// `beside` has for them, and has none of any more: a file has a list of them for each template
/// of its pages too.
fn fdf_fields(fields: &[FieldData], beside: &mut Beside, mut write: impl FnMut(&Node<'_>)) {
    let (values, said) = (
        std::mem::take(&mut beside.fields),
        std::mem::take(&mut beside.said),
    );
    let mut entries: BTreeMap<usize, Entries<'_>> = BTreeMap::new();
    for (at, value) in &values {
        entries.entry(*at).or_default().value = Some(value);
    }
    for (at, said) in &said {
        entries.entry(*at).or_default().others = said;
    }
    let others = std::mem::take(&mut beside.others);
    let mut tree = Tree::of(fields, &entries);
    for (name, said) in &others {
        tree.say(name, said);
    }
    for root in &tree.roots.nodes {
        write(root);
    }
}

fn write_fdf_node(out: &mut Vec<u8>, node: &Node<'_>) {
    out.extend_from_slice(b"<< /T ");
    write_string(out, &encode_text_string(node.partial, (1, 7)));
    let entries = node.leaf.map_or(Entries::default(), |leaf| leaf.entries);
    if let Some(entry) = entries.value {
        out.push(b' ');
        out.extend_from_slice(entry);
    }
    let value = node.leaf.filter(|_| entries.value.is_none());
    let value = value.map(|leaf| leaf.value);
    match value {
        Some(FieldValue::Text(text)) => {
            out.extend_from_slice(b" /V ");
            write_string(out, &encode_text_string(text, (1, 7)));
        }
        Some(FieldValue::State(state)) => {
            out.extend_from_slice(b" /V ");
            write_name(out, state.as_bytes());
        }
        Some(FieldValue::Many(values)) => {
            out.extend_from_slice(b" /V [");
            for value in values {
                out.push(b' ');
                write_string(out, &encode_text_string(value, (1, 7)));
            }
            out.extend_from_slice(b" ]");
        }
        _ => {}
    }
    out.extend_from_slice(entries.others);
    out.extend_from_slice(node.said);
    if !node.kids.nodes.is_empty() {
        out.extend_from_slice(b" /Kids [");
        for kid in &node.kids.nodes {
            out.push(b' ');
            write_fdf_node(out, kid);
        }
        out.extend_from_slice(b" ]");
    }
    out.extend_from_slice(b" >>");
}

/// A string as 7.3.4 spells it: a literal for printable ASCII, escaped where
/// 7.3.4.2 says; hex for anything else, which is what a marked text string
/// is written as anyway.
pub(crate) fn write_string(out: &mut Vec<u8>, string: &PdfString) {
    let printable = string.bytes.iter().all(|b| (0x20..0x7F).contains(b));
    if printable && !string.hex {
        out.push(b'(');
        for &byte in &string.bytes {
            if matches!(byte, b'(' | b')' | b'\\') {
                out.push(b'\\');
            }
            out.push(byte);
        }
        out.push(b')');
    } else {
        out.push(b'<');
        for byte in &string.bytes {
            out.extend_from_slice(format!("{byte:02X}").as_bytes());
        }
        out.push(b'>');
    }
}

fn name_text(doc: &CosDocument, name: Name) -> String {
    doc.name_bytes(name)
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default()
}

/// A file specification's name: a string, or a dictionary's `/UF` or `/F`
/// (7.11).
fn file_name(doc: &CosDocument, spec: &Object) -> Option<String> {
    match spec {
        Object::String(text) => Some(decode_text_string(&text.bytes)),
        Object::Dict(dict) => [b"UF".as_slice(), b"F"].iter().find_map(|key| {
            doc.resolve_key(dict, doc.intern(key))
                .as_string()
                .map(|s| decode_text_string(&s.bytes))
        }),
        _ => None,
    }
}

/// The keys of an FDF field dictionary this reader reads (12.7.7.3.2 Table
/// 246): the rest are named in the warnings.
const FIELD_KEYS_READ: [&[u8]; 3] = [b"T", b"V", b"Kids"];

/// An object as the walk holds it: borrowed where it was written inline,
/// shared where it was loaded, and never deep-copied — a direct `/Kids` array
/// copied at every level is the whole subtree beneath it copied once per
/// ancestor, held all at once down the recursion.
enum Held<'o> {
    Inline(&'o Object),
    Loaded(Arc<Object>),
}

impl std::ops::Deref for Held<'_> {
    type Target = Object;

    fn deref(&self) -> &Object {
        match self {
            Held::Inline(object) => object,
            Held::Loaded(object) => object,
        }
    }
}

/// `object`, for the walk to descend through: resolved one reference at a
/// time, every object number on the way marked as walked, and `None` when
/// one of them already was. Marking only the first reference would let two
/// references to a third reach the same array twice. A chain past
/// `limits::MAX_RESOLVE_DEPTH` is null, as [`CosDocument::resolve`] makes it.
fn walked<'o>(
    doc: &CosDocument,
    object: &'o Object,
    visited: &mut HashSet<u32>,
) -> Option<Held<'o>> {
    let Some(mut reference) = object.as_objref() else {
        return Some(Held::Inline(object));
    };
    for _ in 0..limits::MAX_RESOLVE_DEPTH {
        if !visited.insert(reference.num) {
            return None;
        }
        let Ok(loaded) = doc.get(reference) else {
            break;
        };
        match loaded.as_objref() {
            Some(next) => reference = next,
            None => return Some(Held::Loaded(loaded)),
        }
    }
    Some(Held::Loaded(Arc::new(Object::Null)))
}

/// `object` resolved, for an entry the walk reads rather than descends
/// through — a `/T`, a `/V` — which any number of fields may share, so it is
/// not marked; what it costs is charged where it is copied instead.
fn held<'o>(doc: &CosDocument, object: &'o Object) -> Held<'o> {
    match object.as_objref() {
        Some(_) => Held::Loaded(doc.resolve(object)),
        None => Held::Inline(object),
    }
}

/// The fields of `list`, a `/Fields` or a `/Kids`, beneath one whose qualified
/// name is `name`, and how much of it they are. There is none in a list that is
/// null, which is one that is not there (7.3.9).
fn read_fdf_list(
    doc: &CosDocument,
    list: &Object,
    name: &mut String,
    depth: u32,
    visited: &mut HashSet<u32>,
    answer: &mut Answer,
) -> Result<whole::Read, FormDataError> {
    let entries = match list {
        Object::Array(entries) => entries,
        Object::Null => return Ok(whole::Read::All),
        _ => return Ok(whole::Read::Nothing),
    };
    answer.goes_through(entries.len())?;
    let mut read = whole::Read::All;
    for entry in entries {
        if !read_fdf_field(doc, entry, name, depth, visited, answer)? {
            read = whole::Read::Part;
        }
    }
    Ok(read)
}

/// One entry of a `/Fields` or `/Kids` array: whether it is a field. `name` is
/// the qualified name of its parent on the way in, and is again on the way out.
fn read_fdf_field(
    doc: &CosDocument,
    entry: &Object,
    name: &mut String,
    depth: u32,
    visited: &mut HashSet<u32>,
    answer: &mut Answer,
) -> Result<bool, FormDataError> {
    let Some(resolved) = walked(doc, entry, visited) else {
        answer.tree_cut(name)?;
        return Ok(true);
    };
    let Some(dict) = resolved.as_dict() else {
        return Ok(false);
    };

    let mark = name.len();
    if let Some(title) = dict.get(doc.intern(b"T")) {
        match &*held(doc, title) {
            Object::String(own) => {
                let own = answer.encoding.text(&own.bytes);
                // An inline /T is read once, because the walk reads its field
                // once, unless that is a page's; an indirect one may be every
                // field's /T, and is paid for each time it is read.
                if title.as_objref().is_some() || answer.is_of_a_page {
                    answer.charge(own.len())?;
                }
                extend(name, &own);
            }
            Object::Null => {}
            _ => answer.unread(whole::Read::Nothing, "T".to_owned(), name)?,
        }
    }
    let read = read_fdf_entries(doc, dict, name, depth, visited, answer);
    name.truncate(mark);
    read.map(|()| true)
}

/// The rest of a field dictionary, once its name is known.
fn read_fdf_entries(
    doc: &CosDocument,
    dict: &Dict,
    name: &mut String,
    depth: u32,
    visited: &mut HashSet<u32>,
    answer: &mut Answer,
) -> Result<(), FormDataError> {
    answer.goes_through(dict.len())?;
    // What nothing can address has nothing said of it.
    let encoding = answer.encoding;
    let whole = answer.whole.as_mut().filter(|_| !name.is_empty());
    let unread = whole.map(|whole| whole.field(dict, name, encoding));
    for (key, _) in dict.iter() {
        let bytes = doc.name_bytes(*key).unwrap_or_default();
        let is_read = unread.is_some() && whole::is_of_a_field(&bytes);
        if !is_read && !FIELD_KEYS_READ.contains(&bytes.as_ref()) {
            answer.not_read(String::from_utf8_lossy(&bytes).into_owned(), name)?;
        }
    }
    for (key, read) in unread.into_iter().flatten() {
        answer.unread(read, key.to_owned(), name)?;
    }

    // A /Kids array another field already has is cut rather than walked
    // again: it is the same fields a second time, and an array whose own
    // entries name it as their /Kids is the same fields 2^256 times.
    let (kids, cut) = match dict.get(Name::KIDS).map(|kids| walked(doc, kids, visited)) {
        None => (None, false),
        Some(None) => (None, true),
        Some(Some(kids)) => (Some(kids), false),
    };
    let has_kids = kids.as_ref().and_then(|kids| kids.as_array());
    let has_kids = has_kids.is_some_and(|kids| !kids.is_empty());
    let value = dict.get(doc.intern(b"V"));
    if value.is_some() || !(has_kids || cut) {
        let read = read_value(doc, value, answer)?;
        if matches!(read, FieldValue::None) && value.is_some() {
            answer.value_unreadable(name)?;
        }
        answer.field(name, read)?;
    }
    if cut {
        return answer.tree_cut(name);
    }
    // The field tree's own bound: nothing a document's tree could hold is
    // refused here, and nothing deeper is followed.
    if has_kids && depth >= limits::MAX_NEST_DEPTH {
        return answer.tree_cut(name);
    }
    if let Some(kids) = kids {
        let read = read_fdf_list(doc, &kids, name, depth + 1, visited, answer)?;
        answer.unread(read, "Kids".to_owned(), name)?;
    }
    Ok(())
}

/// A `/V` as the field-tree reader types one (12.7.7.3.2): a text string or a
/// stream of text, a name, an array of strings and names, or the path that a file
/// specification has — each copy paid for before the next is made, so an array
/// naming one shared string a million times stops at the budget rather than after
/// the millionth copy, and so does one with a million of what is no text that every
/// field shares.
fn read_value(
    doc: &CosDocument,
    value: Option<&Object>,
    answer: &mut Answer,
) -> Result<FieldValue, FormDataError> {
    let Some(value) = value else {
        return Ok(FieldValue::None);
    };
    let encoding = answer.encoding;
    Ok(match &*held(doc, value) {
        Object::String(text) => {
            let text = encoding.text(&text.bytes);
            answer.charge(text.len())?;
            FieldValue::Text(text)
        }
        Object::Name(name) => {
            let state = name_text(doc, *name);
            answer.charge(state.len())?;
            FieldValue::State(state)
        }
        Object::Array(items) => {
            let mut values = Vec::new();
            for item in items {
                let text = match &*held(doc, item) {
                    Object::String(text) => encoding.text(&text.bytes),
                    Object::Name(name) => name_text(doc, *name),
                    _ => {
                        // Every field may have this one array, and goes through all of it.
                        answer.charge(size_of::<String>())?;
                        continue;
                    }
                };
                answer.charge(size_of::<String>().saturating_add(text.len()))?;
                values.push(text);
            }
            if values.is_empty() {
                FieldValue::None
            } else {
                FieldValue::Many(values)
            }
        }
        // 12.7.4.3: a text may be in a stream.
        Object::Stream(_) => match answer.streams.text(doc, value, usize::MAX) {
            Some(text) => {
                answer.charge(text.len())?;
                FieldValue::Text(text.to_string())
            }
            None => FieldValue::None,
        },
        // The file that a field for one names (12.7.4.3).
        file => {
            answer.goes_through(file.as_dict().map_or(0, Dict::len))?;
            match file_name(doc, file) {
                Some(path) => {
                    answer.charge(path.len())?;
                    FieldValue::Text(path)
                }
                None => FieldValue::None,
            }
        }
    })
}

// ---- XFDF ---------------------------------------------------------------

/// Whether XML 1.0 can carry `c` at all (2.2 `Char`).
pub(crate) fn xml_char(c: char) -> bool {
    !matches!(c, '\u{0}'..='\u{8}' | '\u{B}' | '\u{C}' | '\u{E}'..='\u{1F}' | '\u{FFFE}' | '\u{FFFF}')
}

/// Escapes text for element content, or for a double-quoted attribute.
pub(crate) fn escape_xml(out: &mut String, text: &str, attribute: bool) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' if attribute => out.push_str("&quot;"),
            // 2.11: a literal carriage return reads back as a line feed.
            '\r' => out.push_str("&#13;"),
            // 3.3.3: whitespace in an attribute reads back as a space.
            '\t' if attribute => out.push_str("&#9;"),
            '\n' if attribute => out.push_str("&#10;"),
            c => out.push(c),
        }
    }
}

fn write_xfdf_node(out: &mut String, node: &Node<'_>) {
    out.push_str("<field name=\"");
    escape_xml(out, node.partial, true);
    out.push_str("\">");
    match node.leaf.map(|leaf| leaf.value) {
        Some(FieldValue::Text(text)) | Some(FieldValue::State(text)) => {
            out.push_str("<value>");
            escape_xml(out, text, false);
            out.push_str("</value>");
        }
        Some(FieldValue::Many(values)) => {
            for value in values {
                out.push_str("<value>");
                escape_xml(out, value, false);
                out.push_str("</value>");
            }
        }
        _ => {}
    }
    for kid in &node.kids.nodes {
        write_xfdf_node(out, kid);
    }
    out.push_str("</field>\n");
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writing names back into a tree compares each partial name with one
    /// sibling at most, however many siblings there are.
    ///
    /// The review of the exchange row found the insert scanning its whole
    /// level for every name: forty thousand flat fields took seven seconds to
    /// write, ten times as many would take a hundred times as long, and a file
    /// of them reads back in a fraction of a second — so reading a large file
    /// and writing it out again took minutes. Counted rather than timed,
    /// because a clock passes on a fast machine with the scan put back.
    #[test]
    fn writing_names_compares_each_partial_name_once() {
        let field = |name: String| FieldData {
            name,
            value: FieldValue::Text("v".into()),
        };
        let mut fields: Vec<FieldData> = (0..5_000).map(|i| field(format!("f{i}"))).collect();
        for group in 0..50 {
            fields.extend((0..100).map(|kid| field(format!("g{group}.k{kid}"))));
        }
        // And every flat name again: a second leaf beside the first.
        fields.extend((0..5_000).map(|i| field(format!("f{i}"))));

        let entries = BTreeMap::new();
        let tree = Tree::of(&fields, &entries);
        let partials: usize = fields.iter().map(|f| f.name.split('.').count()).sum();
        assert!(
            tree.compared <= partials,
            "{} comparisons for {partials} partial names",
            tree.compared
        );
        // The same tree a scan built: each repeat a leaf of its own, each
        // group's kids under the one group.
        assert_eq!(tree.roots.nodes.len(), 5_000 + 50 + 5_000);
        let groups: Vec<&Node<'_>> = tree
            .roots
            .nodes
            .iter()
            .filter(|node| node.partial.starts_with('g'))
            .collect();
        assert_eq!(groups.len(), 50);
        assert!(groups.iter().all(|group| group.kids.nodes.len() == 100));
    }

    /// What stands where a field is to be and is none is told, by the list that it is in and the
    /// field that this is beneath, and so is a name that is no text. What is null is not there.
    #[test]
    fn what_is_no_field_is_told() {
        for (fields, names, told) in [
            ("(none)", "", &["Fields cannot be read"][..]),
            ("null", "", &[]),
            ("[]", "", &[]),
            (
                "[<< /T (a) >> (b) 2 0 R << /T (c) >>]",
                "a c",
                &["part of Fields cannot be read"],
            ),
            (
                "[<< /T (a) /Kids << /T (b) >> >>]",
                "a",
                &["a: Kids cannot be read"],
            ),
            (
                "[<< /T (a) /Kids [<< /T (b) >> /c] >>]",
                "a.b",
                &["a: part of Kids cannot be read"],
            ),
            ("[<< /T (a) /Kids null >>]", "a", &[]),
            (
                "[<< /T (a) /Kids [<< /T /b /V (1) >>] >>]",
                "a",
                &["a: T cannot be read"],
            ),
        ] {
            let bytes = format!(
                "%FDF-1.2\n1 0 obj\n<< /FDF << /Fields {fields} >> >>\nendobj\ntrailer\n\
                 << /Root 1 0 R >>\n%%EOF\n"
            );
            let read = read_fdf(bytes.as_bytes()).expect(fields);
            let there: Vec<&str> = read.fields.iter().map(|field| &*field.name).collect();
            assert_eq!(there.join(" "), names, "{fields}");
            let said: Vec<String> = read.warnings.iter().map(ToString::to_string).collect();
            assert_eq!(said, told, "{fields}");
            let whole = FdfFile::read(bytes.as_bytes()).expect(fields);
            assert_eq!(whole.data, read, "{fields}");
        }
    }

    #[test]
    fn a_warning_names_what_is_not_read() {
        let field = || "address.street".to_string();
        let not_read = |field: String| FormDataWarning::NotRead {
            what: "/AP".into(),
            field,
        };
        let what = || "/Opt".to_string();
        let said = [
            not_read(field()),
            not_read(String::new()),
            FormDataWarning::Unreadable {
                what: what(),
                field: field(),
            },
            FormDataWarning::PartUnreadable {
                what: what(),
                field: String::new(),
            },
            FormDataWarning::ValueUnreadable { field: field() },
            FormDataWarning::TreeCut { field: field() },
            FormDataWarning::Unnamed,
        ]
        .map(|warning| warning.to_string());
        assert_eq!(
            said,
            [
                "address.street: /AP is not read",
                "/AP is not read",
                "address.street: /Opt cannot be read",
                "part of /Opt cannot be read",
                "address.street: its value is not read",
                "address.street: what is beneath it, which is no tree, is not read",
                "a field without a name is not read",
            ]
        );
    }
}
