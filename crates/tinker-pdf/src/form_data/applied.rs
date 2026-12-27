//! What an FDF file says, put into a document (12.7.7.3).
//!
//! Its pages come first, for what it says of the fields that are on them. The flags of the fields
//! come before all else that it says of one, and then what each has to choose from, so that a
//! value is one for the field as the file has it; then the values, the looks and the actions, and
//! the scripts of the document. What a file has once may be for any number of fields: an action or
//! a look is one object that all of them name, and a text is counted for each that is given it.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt;
use std::mem::size_of;
use std::sync::Arc;

use tinker_pdf_cos::appearance::IconFit;
use tinker_pdf_cos::{
    decode_text_string, limits, CosDocument, DocumentEditor, Dressing, Field, FieldEvent,
    FieldKind, FieldValue, FillError, FillRejection, FlagChange, Given, GraftMap, LaidTemplate,
    ObjRef, Object, PageTemplate, Resolve, SkippedWidget, TreeWriteError, Unlaid,
};

use super::file::{ButtonLooks, FdfField, FdfFile, FdfNamedFile, FdfObject, FdfOption};
use super::others::{NamedPages, Others};
use super::pages::{FdfNamedPage, FdfTemplate};
use super::{
    given, import_annotations, value_cost, AnnotationImport, FieldData, FormDataError,
    ImportedAnnotation,
};
use crate::field_flags as flags;
use crate::host_resources::HostResources;
use crate::{rich_words, XmlLimits};

/// As what a field takes a value.
pub(crate) type ReadAs = for<'v> fn(&DocumentEditor, &Field, &'v FieldValue) -> Cow<'v, FieldValue>;

/// As the value that it is.
pub(crate) fn as_stated<'v>(
    _: &DocumentEditor,
    _: &Field,
    value: &'v FieldValue,
) -> Cow<'v, FieldValue> {
    Cow::Borrowed(value)
}

/// What an FDF file has changed in a document ([`FdfFile::apply`]).
///
/// What somebody is told of a file that was put into a form:
///
/// ```
/// # use tinker_pdf::form_data::{AppliedFdf, FdfField, FdfFile, FieldData};
/// # use tinker_pdf::{Document, FieldValue, FlagChange};
/// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/form-fields.pdf");
/// # let form = Document::open(std::fs::read(file)?)?;
/// let mut file = FdfFile::default();
/// let (name, value) = ("notes".to_string(), FieldValue::Text("By post".to_string()));
/// file.data.fields.push(FieldData { name, value });
/// let mut fax = FdfField::new("fax");
/// fax.flags = Some(FlagChange::To(1));
/// file.fields.push(fax);
/// let mut editor = form.editor();
/// let done: AppliedFdf = file.apply(&mut editor)?;
/// assert_eq!(done.filled.len(), 1);
/// assert_eq!(done.missing, ["fax"], "of which the file says something, and the form has none");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct AppliedFdf {
    /// The fields that have the value that the file has for them.
    pub filled: Vec<ObjRef>,
    /// The fields, and those that others are beneath, that the file has changed otherwise.
    pub changed: Vec<ObjRef>,
    /// The names that the file says something of beside a value, and that no field has.
    pub missing: Vec<String>,
    /// What the file says of a field that has no place for it.
    pub unfit: Vec<UnfitEntry>,
    /// The widgets whose look could not be drawn.
    pub skipped: Vec<SkippedWidget>,
    /// The pages that the document has got after its own, in their order.
    pub pages: Vec<AddedPage>,
    /// The named pages that are not where the file has them: as one of the looks of a button,
    /// which has none of the file's then where it is the normal one.
    pub unplaced: Vec<UnplacedPage>,
    /// What became of each annotation that the file has, as [`import_annotations`] says it: one
    /// that its page has already is left as it is there.
    pub annotations: Vec<ImportedAnnotation>,
}

/// A page that a document has got of an FDF file ([`FdfFile::pages`]).
///
/// ```
/// # use tinker_pdf::form_data::{AddedPage, FdfFile, FdfNamedPage, FdfPage, FdfTemplate};
/// # use tinker_pdf::{Dict, Document, DocumentBuilder, NewField, NewFieldKind, Object, Rect};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.fill_rect(20.0, 20.0, 160.0, 4.0, 0.5));
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # let rect = Rect { x0: 20.0, y0: 40.0, x1: 180.0, y1: 60.0 };
/// # let kind = NewFieldKind::Text { page: 0, rect, value: None, max_len: None };
/// # editor.add_field(&NewField::new("guest", kind))?;
/// # let page = editor.page_ref(0).ok_or("no page")?;
/// # let tree = editor.add_name_tree(vec![(b"GUEST".to_vec(), Object::Ref(page))])?;
/// # let names = Dict::from_entries([(editor.intern(b"Pages"), Object::Ref(tree))]);
/// # editor.set_entry("/Root/Names", Object::Dict(names))?;
/// # let form = Document::open(editor.save(&Default::default()))?;
/// # let mut file = FdfFile::default();
/// # file.pages.push(FdfPage::new(vec![FdfTemplate::new(FdfNamedPage::new("GUEST"))]));
/// # let mut editor = form.editor();
/// // `file` has one page for the form, which becomes its second.
/// let added: AddedPage = file.apply(&mut editor)?.pages.remove(0);
/// assert_eq!(editor.page_ref(1), Some(added.page));
/// assert_eq!((added.index, added.templates.len()), (0, 1));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct AddedPage {
    /// Its place among the pages of the file.
    pub index: usize,
    /// The page.
    pub page: ObjRef,
    /// The templates that are on it, in their order.
    pub templates: Vec<AddedTemplate>,
}

/// A template that is on a page which a document has got of an FDF file
/// ([`FdfPage::templates`](super::FdfPage::templates)).
///
/// ```
/// # use tinker_pdf::form_data::{AddedTemplate, FdfFile, FdfNamedPage, FdfPage, FdfTemplate};
/// # use tinker_pdf::{Dict, Document, DocumentBuilder, NewField, NewFieldKind, Object, Rect};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.fill_rect(20.0, 20.0, 160.0, 4.0, 0.5));
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # let rect = Rect { x0: 20.0, y0: 40.0, x1: 180.0, y1: 60.0 };
/// # let kind = NewFieldKind::Text { page: 0, rect, value: None, max_len: None };
/// # editor.add_field(&NewField::new("guest", kind))?;
/// # let page = editor.page_ref(0).ok_or("no page")?;
/// # let tree = editor.add_name_tree(vec![(b"GUEST".to_vec(), Object::Ref(page))])?;
/// # let names = Dict::from_entries([(editor.intern(b"Pages"), Object::Ref(tree))]);
/// # editor.set_entry("/Root/Names", Object::Dict(names))?;
/// # let form = Document::open(editor.save(&Default::default()))?;
/// # let mut file = FdfFile::default();
/// # file.pages.push(FdfPage::new(vec![FdfTemplate::new(FdfNamedPage::new("GUEST"))]));
/// # let mut editor = form.editor();
/// // The field of a page that was added is filled in by the name that it has there.
/// let mut added = file.apply(&mut editor)?.pages.remove(0);
/// let template: AddedTemplate = added.templates.remove(0);
/// let name = template.field_name("guest");
/// assert_eq!(name, format!("{}guest", template.prefix));
/// editor.fill_field(&name, "Ada")?;
/// let filled = editor.fields().into_iter().find(|field| field.name == name);
/// assert_eq!(filled.map(|field| field.value.as_text().to_string()).as_deref(), Some("Ada"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct AddedTemplate {
    /// Its place among the templates that the file has for the page.
    pub index: usize,
    /// What stands in front of what its fields are called on the template that have a name of
    /// their own on the page, such as `P5.REPEAT_0.`; empty where none has.
    pub prefix: String,
    /// Whether all of them have ([`FdfTemplate::is_renamed`]).
    pub is_renamed: bool,
    /// Those that have although they were to keep their names, by these: fields to sign, and
    /// those whose name something else has that is none of their kind.
    pub moved: BTreeSet<String>,
    /// How many of the template's scripts say what one of its fields is called there, as
    /// [`SpawnedPage::scripts`](crate::SpawnedPage::scripts) counts them.
    pub scripts: usize,
}

impl AddedTemplate {
    /// What the field is called on the page that is called `name` on the template.
    #[must_use]
    pub fn field_name(&self, name: &str) -> String {
        match self.is_renamed || self.moved.contains(name) {
            true => format!("{}{name}", self.prefix),
            false => name.to_owned(),
        }
    }
}

/// A named page of an FDF file ([`FdfNamedPage`]) that is not where the file has it.
///
/// ```
/// # use tinker_pdf::form_data::{
/// #     ButtonLooks, FdfField, FdfFile, FdfNamedPage, PageError, PagePlace, UnplacedPage,
/// # };
/// # use tinker_pdf::{ButtonFace, Document, DocumentBuilder, NewField, NewFieldKind, Object, Rect};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # let rect = Rect { x0: 20.0, y0: 20.0, x1: 100.0, y1: 44.0 };
/// # let face = ButtonFace::Caption("Send".to_string());
/// # editor.add_field(&NewField::new("send", NewFieldKind::PushButton { page: 0, rect, face }))?;
/// // A button that is to look like a page, which the document has not.
/// let mut send = FdfField::new("send");
/// let normal = FdfNamedPage::new("SEAL");
/// send.page_looks = Some(ButtonLooks { normal, rollover: None, down: None });
/// let mut file = FdfFile::default();
/// file.fields.push(send);
/// let unplaced: UnplacedPage = file.apply(&mut editor)?.unplaced.remove(0);
/// assert_eq!(unplaced.name, b"SEAL");
/// assert_eq!(unplaced.place, PagePlace::Button { field: "send".to_string() });
/// assert_eq!(unplaced.reason, PageError::NoSuchPage);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct UnplacedPage {
    /// What it is called.
    pub name: Vec<u8>,
    /// Where it was to be.
    pub place: PagePlace,
    /// Why it is not.
    pub reason: PageError,
}

/// Where an FDF file has a named page.
///
/// ```
/// # use tinker_pdf::form_data::{
/// #     FdfFile, FdfNamedPage, FdfPage, FdfRejection, FdfTemplate, PagePlace,
/// # };
/// # use tinker_pdf::{Dict, Document, DocumentBuilder, NewField, NewFieldKind, Object, Rect};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.fill_rect(20.0, 20.0, 160.0, 4.0, 0.5));
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # let rect = Rect { x0: 20.0, y0: 40.0, x1: 180.0, y1: 60.0 };
/// # let kind = NewFieldKind::Text { page: 0, rect, value: None, max_len: None };
/// # editor.add_field(&NewField::new("guest", kind))?;
/// # let page = editor.page_ref(0).ok_or("no page")?;
/// # let tree = editor.add_name_tree(vec![(b"GUEST".to_vec(), Object::Ref(page))])?;
/// # let names = Dict::from_entries([(editor.intern(b"Pages"), Object::Ref(tree))]);
/// # editor.set_entry("/Root/Names", Object::Dict(names))?;
/// # let form = Document::open(editor.save(&Default::default()))?;
/// // Which page of a file cannot be made, of two.
/// let mut file = FdfFile::default();
/// for name in ["GUEST", "GHOST"] {
///     file.pages.push(FdfPage::new(vec![FdfTemplate::new(FdfNamedPage::new(name))]));
/// }
/// let Err(FdfRejection::Page(refused)) = file.apply(&mut form.editor()) else {
///     return Err("both of them are there".into());
/// };
/// assert_eq!(refused.place, PagePlace::Page { page: 1, template: 0 });
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PagePlace {
    /// On a page of its own.
    Page {
        /// The place of that among the pages of the file ([`FdfFile::pages`]).
        page: usize,
        /// Its place among the templates that the file has for that
        /// ([`FdfPage::templates`](super::FdfPage::templates)).
        template: usize,
    },
    /// In a push button, as one of its looks ([`FdfField::page_looks`]).
    Button {
        /// The name of the field.
        field: String,
    },
}

/// Why a named page of an FDF file is not where the file has it ([`UnplacedPage`]).
///
/// ```
/// # use tinker_pdf::form_data::{
/// #     FdfFile, FdfNamedFile, FdfNamedPage, FdfPage, FdfRejection, FdfTemplate, PageError,
/// # };
/// # use tinker_pdf::Document;
/// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/form-fields.pdf");
/// # let form = Document::open(std::fs::read(file)?)?;
/// let refused = |page: FdfNamedPage| {
///     let mut file = FdfFile::default();
///     file.pages.push(FdfPage::new(vec![FdfTemplate::new(page)]));
///     match file.apply(&mut form.editor()) {
///         Err(FdfRejection::Page(page)) => Some(page.reason),
///         _ => None,
///     }
/// };
/// assert_eq!(refused(FdfNamedPage::new("GUEST")), Some(PageError::NoSuchPage));
/// // One in another file, which nobody has handed in.
/// let mut elsewhere = FdfNamedPage::new("GUEST");
/// elsewhere.file = Some(FdfNamedFile::new("guests.pdf"));
/// let file = "guests.pdf".to_string();
/// assert_eq!(refused(elsewhere), Some(PageError::NoSuchFile { file }));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PageError {
    /// The document has no page of this name.
    ///
    /// Remedy: name a page or a template that the document has.
    NoSuchPage,
    /// It is in this file, which has no page of this name.
    ///
    /// Remedy: name a page or a template that the file has.
    NotInFile {
        /// The name that the FDF file has for it.
        file: String,
    },
    /// It is in this file, which is not at hand: the FDF file has it not within, and nobody else
    /// has it either.
    ///
    /// Remedy: have the host hand the file in.
    NoSuchFile {
        /// The name that the FDF file has for it.
        file: String,
    },
    /// It is in this file, which is no PDF document that can be read.
    ///
    /// Remedy: get the file again from where it came.
    NoDocument {
        /// The name that the FDF file has for it.
        file: String,
    },
    /// It is in this file, which is encrypted and does not open without a password.
    ///
    /// Remedy: decrypt the file, and hand it in so.
    NeedsPassword {
        /// The name that the FDF file has for it.
        file: String,
    },
    /// Its fields would be under one that is a field to fill in, which can have none under it
    /// (12.7.3.2).
    ///
    /// Remedy: rename that field, or the page's.
    NameTaken {
        /// What that field is called.
        field: String,
    },
    /// It comes to more than there is room for: what an FDF file has pages made of, and buttons
    /// drawn with, is held to 256 MiB in all, and the other files that these are in with it.
    ///
    /// Remedy: apply fewer pages at a time.
    TooMuch,
}

impl fmt::Display for UnplacedPage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = decode_text_string(&self.name);
        match &self.place {
            PagePlace::Page { page, .. } => {
                write!(f, "page {} of the file: the template `{name}`", page + 1)?;
            }
            PagePlace::Button { field } => write!(f, "{field}: its look, the page `{name}`,")?,
        }
        match &self.reason {
            PageError::NoSuchPage => f.write_str(" is not in the document"),
            PageError::NotInFile { file } => write!(f, " is not in `{file}`"),
            PageError::NoSuchFile { file } => write!(f, " is in `{file}`, which is not at hand"),
            PageError::NoDocument { file } => {
                write!(
                    f,
                    " is in `{file}`, which is no PDF document that can be read"
                )
            }
            PageError::NeedsPassword { file } => {
                write!(f, " is in `{file}`, which does not open without a password")
            }
            PageError::NameTaken { field } => {
                write!(f, " has fields that would be under {field}, one to fill in")
            }
            PageError::TooMuch => f.write_str(" comes to more than there is room for"),
        }
    }
}

/// Why an FDF file is not applied ([`FdfFile::apply`]). Nothing is written then.
///
/// ```
/// # use tinker_pdf::form_data::{FdfFile, FdfRejection, FieldData};
/// # use tinker_pdf::{Document, FieldValue, FillError};
/// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/form-fields.pdf");
/// # let form = Document::open(std::fs::read(file)?)?;
/// let mut file = FdfFile::default();
/// let (name, value) = ("fax".to_string(), FieldValue::Text("none".to_string()));
/// file.data.fields.push(FieldData { name, value });
/// let mut editor = form.editor();
/// let Err(FdfRejection::Field(refused)) = file.apply(&mut editor) else {
///     return Err("it has a fax".into());
/// };
/// assert_eq!((refused.field.as_str(), refused.reason), ("fax", FillError::NoSuchField));
/// assert!(!editor.is_dirty());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum FdfRejection {
    /// A field does not take its value, or there is no such field.
    Field(FillRejection),
    /// A page of the file cannot be made as it has it.
    ///
    /// Remedy: apply the file without its pages, or mend what
    /// `form_data::UnplacedPage` names.
    Page(UnplacedPage),
    /// The scripts of the file cannot be added to those of the document.
    Scripts(TreeWriteError),
    /// The annotations of the file cannot be put beside those of the document, and why, as
    /// [`import_annotations`] has it.
    Annotations(FormDataError),
}

impl fmt::Display for FdfRejection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FdfRejection::Field(no) => write!(f, "{no}"),
            FdfRejection::Page(no) => write!(f, "{no}"),
            FdfRejection::Scripts(no) => write!(f, "its scripts cannot be added: {no}"),
            FdfRejection::Annotations(no) => write!(f, "its annotations cannot be added: {no}"),
        }
    }
}

impl std::error::Error for FdfRejection {}

/// Something that an FDF file says of a field that has no place for it.
///
/// ```
/// # use tinker_pdf::form_data::{FdfEntry, FdfField, FdfFile, FdfOption, UnfitEntry};
/// # use tinker_pdf::Document;
/// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/form-fields.pdf");
/// # let form = Document::open(std::fs::read(file)?)?;
/// // A field that text is typed into has nothing to choose from.
/// let mut notes = FdfField::new("notes");
/// notes.options = Some(vec![FdfOption::default()]);
/// let mut file = FdfFile::default();
/// file.fields.push(notes);
/// let unfit: Vec<UnfitEntry> = file.apply(&mut form.editor())?.unfit;
/// assert_eq!(unfit, [UnfitEntry { field: "notes".to_string(), entry: FdfEntry::Options }]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct UnfitEntry {
    /// The name of the field.
    pub field: String,
    /// What there is no place for.
    pub entry: FdfEntry,
}

impl fmt::Display for UnfitEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: it has no place for {}", self.field, self.entry)
    }
}

/// What an FDF file says of a field beside its value (12.7.7.3.2 Table 246).
///
/// ```
/// # use tinker_pdf::form_data::{FdfEntry, FdfField, FdfFile};
/// # use tinker_pdf::Document;
/// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/form-fields.pdf");
/// # let form = Document::open(std::fs::read(file)?)?;
/// let mut notes = FdfField::new("notes");
/// notes.rich_text = Some("<body><p>By <b>post</b></p></body>".to_string());
/// let mut file = FdfFile::default();
/// file.fields.push(notes);
/// let done = file.apply(&mut form.editor())?;
/// // Whether the styles of a value were lost, the field being one of plain text.
/// let lost = done.unfit.iter().filter(|unfit| unfit.entry == FdfEntry::RichText);
/// assert_eq!(lost.map(|unfit| unfit.field.as_str()).collect::<Vec<_>>(), ["notes"]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum FdfEntry {
    /// The flags of its widgets ([`FdfField::widget_flags`]): it has none, or others are beneath
    /// it.
    WidgetFlags,
    /// What there is to choose from ([`FdfField::options`]): it is no choice field.
    Options,
    /// How one of its options is drawn ([`FdfOption::appearance`]), which no field says.
    OptionAppearance,
    /// Its value with styles ([`FdfField::rich_text`]): it is none of rich text.
    RichText,
    /// The looks of a push button ([`FdfField::looks`], [`FdfField::page_looks`]): it is none, or
    /// has no widget.
    Looks,
    /// How the icon of a push button is fitted ([`FdfField::icon_fit`]): it is none, or has no
    /// widget.
    IconFit,
    /// What is done when its widget is activated ([`FdfField::action`]): it has none.
    Action,
    /// What is done on an event of its widget ([`FdfField::events`]): it has none.
    Events,
}

impl fmt::Display for FdfEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            FdfEntry::WidgetFlags => "the flags of a widget",
            FdfEntry::Options => "options",
            FdfEntry::OptionAppearance => "the appearance of an option",
            FdfEntry::RichText => "rich text",
            FdfEntry::Looks => "the looks of a button",
            FdfEntry::IconFit => "the fit of an icon",
            FdfEntry::Action => "an action",
            FdfEntry::Events => "the actions on the events of a widget",
        })
    }
}

impl FdfFile {
    /// Puts what this file says into the document that `editor` has: all of the values and the
    /// pages or, where a field refuses the value there is for it, nothing at all.
    ///
    /// Every field that has the name of an entry takes what the entry says, each part of it in the
    /// place of what the field has or takes from one above it (12.7.7.3.2). Its flags come before
    /// all, and what it has to choose from before its value: a field that the file makes writable
    /// takes the value beside that, and so does one that it makes read-only; one that is read-only
    /// before and after refuses it. Of check boxes and radio buttons with one name, those that have
    /// no look for the state that another of them takes are off. Otherwise a value is taken as
    /// [`apply`](super::apply) takes it.
    ///
    /// Each of [`FdfFile::pages`] is a page after the last one that there is, made of the pages
    /// that have the names of its templates (12.7.6), in the document or in another file
    /// ([`FdfNamedPage::file`]). The first of these is what the page is, as
    /// [`DocumentEditor::spawn_page`] makes one, and what each of the others draws is drawn over
    /// that, with its annotations, in the space of the page as it is. Its fields are under a name
    /// of the page's own, by the number that it has and the place of the template, or they keep
    /// their names and are further widgets of the fields that there are
    /// ([`FdfTemplate::is_renamed`]). They take what the file has for them on the page, and a new
    /// one also where it is read-only. A page that is one of the looks of a button
    /// ([`FdfField::page_looks`]) is drawn there as it is shown, without its annotations.
    ///
    /// Its annotations are put on the pages that it has them on, those of its own among them, as
    /// [`import_annotations`] puts them unless it is told otherwise: one that its page has already
    /// is left as it is there. One that does not get into the document is told and hinders nothing.
    ///
    /// The scripts that the file has for the document are added to its own, each once however often
    /// the file is applied. What the file says of a field that has no place for it, and of a name
    /// that no field has, is told and hinders nothing, unless it is a value for such a name; and so
    /// is a page that a button is to look like and that is not there. Nothing is calculated
    /// ([`DocumentEditor::recalculate`]), and nothing is made of what is not for the document:
    /// [`FdfFile::status`], [`FdfFile::target`], [`FdfFile::differences`], [`FdfFile::embedded`],
    /// [`FdfPage::info`](super::FdfPage::info) and the scripts for the time of the import.
    ///
    /// A named page that is in another file is copied out of that, with what it draws with and its
    /// annotations, and its fields say themselves what the form there says for all of its own.
    /// What else that document has stays there: its scripts, its named destinations, and each page
    /// that this file makes none of, so that a link to one leads nowhere. The file is the one that
    /// this file has within ([`FdfNamedFile::data`]). Nobody is asked for another:
    /// [`FdfFile::apply_with`] does that.
    ///
    /// # Errors
    ///
    /// [`FdfRejection`], with nothing written.
    pub fn apply(&self, editor: &mut DocumentEditor) -> Result<AppliedFdf, FdfRejection> {
        let _entry = editor.enter("form_data::FdfFile::apply");
        Ok(put(editor, (self, None), as_stated, true)?.applied)
    }

    /// [`FdfFile::apply`], with `files` to ask for the other files that its named pages are in
    /// and that it has not within: each by the path or the URL that this file has for it, from
    /// where `files` has this one lie, and once.
    ///
    /// Whoever wrote this file says which are asked for, and gets what is on their pages into the
    /// document.
    ///
    /// A page out of a file that the program has, and the form data only names:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf::form_data::{FdfFile, FdfNamedFile, FdfNamedPage, FdfPage, FdfTemplate};
    /// # use tinker_pdf::{
    /// #     Dict, Document, DocumentBuilder, HostResources, NewField, NewFieldKind, Object,
    /// #     Rect, ResourceName,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |page| page.fill_rect(20.0, 20.0, 160.0, 4.0, 0.5));
    /// # let mut editor = Document::open(builder.finish())?.editor();
    /// # let rect = Rect { x0: 20.0, y0: 40.0, x1: 180.0, y1: 60.0 };
    /// # let kind = NewFieldKind::Text { page: 0, rect, value: None, max_len: None };
    /// # editor.add_field(&NewField::new("guest", kind))?;
    /// # let page = editor.page_ref(0).ok_or("no page")?;
    /// # let tree = editor.add_name_tree(vec![(b"GUEST".to_vec(), Object::Ref(page))])?;
    /// # let names = Dict::from_entries([(editor.intern(b"Pages"), Object::Ref(tree))]);
    /// # editor.set_entry("/Root/Names", Object::Dict(names))?;
    /// # let form = Document::open(editor.save(&Default::default()))?;
    /// # let bytes = editor.save(&Default::default());
    /// # let mut guest = FdfNamedPage::new("GUEST");
    /// # guest.file = Some(FdfNamedFile::new("guests.pdf"));
    /// # let mut file = FdfFile::default();
    /// # file.pages.push(FdfPage::new(vec![FdfTemplate::new(guest)]));
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = Document::open(builder.finish())?.editor();
    /// // `file` has a page for the form that is in `guests.pdf`.
    /// let ours = move |name: &ResourceName| {
    ///     name.as_str().ends_with("guests.pdf").then(|| bytes.clone())
    /// };
    /// let mut files = HostResources::new(Arc::new(ours));
    /// assert_eq!(file.apply_with(&mut editor, &mut files)?.pages.len(), 1);
    /// assert_eq!(files.tally().unanswered, 0);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// [`FdfRejection`], with nothing written.
    pub fn apply_with(
        &self,
        editor: &mut DocumentEditor,
        files: &mut HostResources,
    ) -> Result<AppliedFdf, FdfRejection> {
        let _entry = editor.enter("form_data::FdfFile::apply_with");
        Ok(put(editor, (self, Some(files)), as_stated, true)?.applied)
    }
}

/// What a push button is to look like.
#[derive(Clone, Copy)]
pub(super) enum Looks<'f> {
    Forms(&'f ButtonLooks<FdfObject>),
    Pages(&'f ButtonLooks<FdfNamedPage>),
}

/// What an FDF file says of the fields of one name: of what it says several times the last, and
/// of flags each change after the other.
#[derive(Default)]
pub(super) struct Said<'f> {
    value: Option<&'f FieldValue>,
    pub(super) flags: Option<FlagChange>,
    pub(super) widget_flags: Option<FlagChange>,
    pub(super) options: Option<&'f [FdfOption]>,
    pub(super) rich_text: Option<&'f str>,
    pub(super) file: Option<&'f FdfNamedFile>,
    pub(super) looks: Option<Looks<'f>>,
    pub(super) icon_fit: Option<IconFit>,
    pub(super) action: Option<&'f FdfObject>,
    pub(super) events: Option<&'f [(FieldEvent, FdfObject)]>,
}

impl<'f> Said<'f> {
    fn say(&mut self, field: &'f FdfField) {
        let then = |was: Option<FlagChange>, next: Option<FlagChange>| match (was, next) {
            (Some(was), Some(next)) => Some(was.then(next)),
            (was, next) => next.or(was),
        };
        self.flags = then(self.flags, field.flags);
        self.widget_flags = then(self.widget_flags, field.widget_flags);
        self.options = field.options.as_deref().or(self.options);
        self.rich_text = field.rich_text.as_deref().or(self.rich_text);
        self.file = field.file.as_ref().or(self.file);
        let looks = field.looks.as_ref().map(Looks::Forms);
        let looks = looks.or(field.page_looks.as_ref().map(Looks::Pages));
        self.looks = looks.or(self.looks);
        self.icon_fit = field.icon_fit.or(self.icon_fit);
        self.action = field.action.as_ref().or(self.action);
        self.events = field.events.as_deref().or(self.events);
    }

    /// What is said that only a widget has a place for.
    fn of_a_widget(&self) -> impl Iterator<Item = FdfEntry> {
        let entries = [
            (self.widget_flags.is_some(), FdfEntry::WidgetFlags),
            (self.looks.is_some(), FdfEntry::Looks),
            (self.icon_fit.is_some(), FdfEntry::IconFit),
            (self.action.is_some(), FdfEntry::Action),
        ];
        let entries = entries.into_iter().filter(|(is_said, _)| *is_said);
        entries.map(|(_, entry)| entry)
    }
}

/// What an FDF file says, by the names that it says it of, in the order it first has them.
#[derive(Default)]
pub(super) struct Names<'f> {
    pub(super) said: Vec<(&'f str, Said<'f>)>,
    places: HashMap<&'f str, usize>,
}

/// One thing that an FDF file says of a field.
#[derive(Clone, Copy)]
enum Stated<'f> {
    Value(&'f FieldValue),
    Beside(&'f FdfField),
}

/// All that `values` and `fields` say, each with the name that they say it of.
fn stated<'f>(
    values: &'f [FieldData],
    fields: &'f [FdfField],
) -> impl Iterator<Item = (&'f str, Stated<'f>)> {
    let values = values.iter();
    let values = values.map(|field| (&*field.name, Stated::Value(&field.value)));
    let fields = fields.iter();
    values.chain(fields.map(|field| (&*field.name, Stated::Beside(field))))
}

impl<'f> Names<'f> {
    pub(super) fn of(values: &'f [FieldData], fields: &'f [FdfField]) -> Names<'f> {
        let mut names = Names::default();
        for (name, stated) in stated(values, fields) {
            names.say(name, stated);
        }
        names
    }

    fn say(&mut self, name: &'f str, stated: Stated<'f>) {
        match stated {
            Stated::Value(FieldValue::None) => {}
            Stated::Value(value) => self.of_name(name).value = Some(value),
            Stated::Beside(field) => self.of_name(name).say(field),
        }
    }

    fn of_name(&mut self, name: &'f str) -> &mut Said<'f> {
        let next = self.said.len();
        let at = *self.places.entry(name).or_insert(next);
        if at == next {
            self.said.push((name, Said::default()));
        }
        &mut self.said[at].1
    }

    /// What is to become of the flags of a field, or a group of them, that has this name.
    fn flags_of(&self, name: &str) -> Option<FlagChange> {
        // What has no name is not what a file without one for it is of.
        let at = self.places.get(name).filter(|_| !name.is_empty())?;
        self.said.get(*at)?.1.flags
    }
}

/// What has become of a file that was put into a document.
#[derive(Default)]
pub(crate) struct Put {
    pub(crate) applied: AppliedFdf,
    /// The fields that do not take their value.
    pub(crate) refused: Vec<FillRejection>,
    /// Why the document has not got the scripts of the file.
    pub(crate) scripts: Option<TreeWriteError>,
    /// Why it has none of the annotations.
    pub(crate) annotations: Option<FormDataError>,
}

/// Puts what `file` says into the document that `editor` has, each value as `read` has it for
/// the field: as [`FdfFile::apply`] where that `is_strict`, and otherwise as much of it as the
/// document takes, whether or not a field is read-only. With it is who is asked for the files
/// that it names.
pub(crate) fn put(
    editor: &mut DocumentEditor,
    (file, host): (&FdfFile, Option<&mut HostResources>),
    read: ReadAs,
    is_strict: bool,
) -> Result<Put, FdfRejection> {
    editor.transaction(|editor| {
        let others = Others::of(host, file.idle_pages);
        let mut import = Import::new(editor, (file, others), read, is_strict);
        let on_pages = import.pages()?;
        let mut names = Names::of(&file.data.fields, &file.fields);
        for (name, stated) in &on_pages {
            names.say(name, *stated);
        }
        import.fields(&names)?;
        let added = import.editor.add_document_scripts(&file.scripts.document);
        if let Err(no) = added {
            if is_strict {
                return Err(FdfRejection::Scripts(no));
            }
            import.put.scripts = Some(no);
        }
        let Import {
            editor, mut put, ..
        } = import;
        if let Some(annotations) = &file.annotations {
            // One may be on a page of the file, which is there by now.
            match import_annotations(editor, annotations, &AnnotationImport::default()) {
                Ok(told) => put.applied.annotations = told,
                Err(no) if is_strict => return Err(FdfRejection::Annotations(no)),
                Err(no) => put.annotations = Some(no),
            }
        }
        Ok(put)
    })
}

/// The flags that the look of a field is of.
const DRAWN: i64 = flags::MULTILINE
    | flags::PASSWORD
    | flags::COMB
    | flags::RICH_TEXT
    | flags::EDIT
    | flags::COMBO
    | flags::PUSH_BUTTON
    | flags::RADIO;

struct Import<'e, 'f, 'h> {
    editor: &'e mut DocumentEditor,
    file: &'f FdfFile,
    read: ReadAs,
    is_strict: bool,
    /// How many bytes the fields may be given yet: a form of more is not read whole.
    left: usize,
    /// How many bytes may yet be read and written for pages, and for looks that are one.
    room: usize,
    /// The pages of the document that have a name, once one is asked for, and the other files.
    named: Option<NamedPages>,
    others: Others<'h>,
    /// The looks that are a page, by the place of the other file that this is in and its number.
    looks: HashMap<(Option<usize>, u32), Result<ObjRef, PageError>>,
    /// The fields that there were before the pages of the file, where it has some and that
    /// matters.
    there: Option<HashSet<ObjRef>>,
    copies: Copies,
    changed: HashSet<ObjRef>,
    put: Put,
}

impl<'e, 'f, 'h> Import<'e, 'f, 'h> {
    fn new(
        editor: &'e mut DocumentEditor,
        (file, others): (&'f FdfFile, Others<'h>),
        read: ReadAs,
        is_strict: bool,
    ) -> Import<'e, 'f, 'h> {
        Import {
            editor,
            file,
            read,
            is_strict,
            left: limits::MAX_FIELD_BYTES,
            room: limits::MAX_FIELD_BYTES,
            named: None,
            others,
            looks: HashMap::new(),
            there: None,
            copies: Copies::default(),
            changed: HashSet::new(),
            put: Put::default(),
        }
    }

    /// Makes the pages that the file has for the document. What it says of the fields that are on
    /// them, each by what it is called there.
    fn pages(&mut self) -> Result<Vec<(Cow<'f, str>, Stated<'f>)>, FdfRejection> {
        let pages = &self.file.pages;
        if pages.is_empty() {
            return Ok(Vec::new());
        }
        if self.is_strict {
            let there = self.editor.fields().into_iter();
            self.there = Some(there.map(|field| field.reference).collect());
        }
        let laid = pages.iter().map(|page| {
            let templates = page.templates.iter().map(|template| {
                // One that is not there has its place among them all the same.
                let page = self.page_of(&template.page).ok();
                LaidTemplate {
                    other: page.and_then(|(other, _)| other),
                    template: page.map(|(_, page)| page.reference),
                    name: page.map(|(_, page)| page.name.clone()).unwrap_or_default(),
                    is_renamed: template.is_renamed,
                }
            });
            templates.collect()
        });
        let laid: Vec<Vec<LaidTemplate>> = laid.collect();
        let others = &mut self.others.sources;
        let made = self.editor.make_pages(&laid, others, &mut self.room);
        self.skip(made.skipped);
        let mut on_pages = Vec::new();
        for (index, (page, made)) in pages.iter().zip(made.pages).enumerate() {
            let mut templates = Vec::new();
            for (at, (template, laid)) in page.templates.iter().zip(made.templates).enumerate() {
                let made = match laid {
                    Ok(made) => made,
                    Err(why) => {
                        let place = PagePlace::Page {
                            page: index,
                            template: at,
                        };
                        let reason = self.page_of(&template.page).map(|_| match why {
                            Unlaid::NoPage => PageError::NoSuchPage,
                            Unlaid::NameTaken { field } => PageError::NameTaken { field },
                            Unlaid::TooMuch => PageError::TooMuch,
                        });
                        let reason = reason.unwrap_or_else(|no| no);
                        let no = unplaced(&template.page, place, reason);
                        if self.is_strict {
                            return Err(FdfRejection::Page(no));
                        }
                        self.put.applied.unplaced.push(no);
                        continue;
                    }
                };
                let added = AddedTemplate {
                    index: at,
                    prefix: made.prefix,
                    is_renamed: template.is_renamed,
                    moved: made.moved.into_iter().collect(),
                    scripts: made.scripts,
                };
                self.stated_on(template, &added, &mut on_pages)?;
                templates.push(added);
            }
            self.put
                .applied
                .pages
                .extend(made.page.map(|page| AddedPage {
                    index,
                    page,
                    templates,
                }));
        }
        Ok(on_pages)
    }

    /// Puts into `on_pages` what the file says of the fields of `template`, which is on a page as
    /// `added` has it, each by what it is called there.
    fn stated_on(
        &mut self,
        template: &'f FdfTemplate,
        added: &AddedTemplate,
        on_pages: &mut Vec<(Cow<'f, str>, Stated<'f>)>,
    ) -> Result<(), FdfRejection> {
        let AddedTemplate { prefix, moved, .. } = added;
        if template.is_renamed && prefix.is_empty() {
            // It has no field, and what the document has by such a name is none of its.
            let names = Names::of(&template.values, &template.fields);
            for (name, said) in &names.said {
                self.not_of_a_field(name, said, false)?;
            }
            return Ok(());
        }
        // What some of those that are moved are beneath is there twice: for them, and for those
        // beneath it that keep their names.
        let mut above = HashSet::new();
        for name in moved {
            let ends = name.match_indices('.').map(|(at, _)| at);
            above.extend(ends.filter_map(|end| name.get(..end)));
        }
        for (name, stated) in stated(&template.values, &template.fields) {
            let is_moved = template.is_renamed || moved.contains(name);
            if !is_moved {
                on_pages.push((Cow::Borrowed(name), stated));
            }
            if is_moved || above.contains(name) {
                match self.pays(prefix.len().saturating_add(name.len())) {
                    true => on_pages.push((Cow::Owned(format!("{prefix}{name}")), stated)),
                    false => self.refuse(name, FillError::ValueRefused)?,
                }
            }
        }
        Ok(())
    }

    /// The page that `page` is: where it is not in the document, after the place of the other
    /// file that it is in.
    fn page_of(
        &mut self,
        page: &FdfNamedPage,
    ) -> Result<(Option<usize>, &PageTemplate), PageError> {
        let file = page
            .file
            .as_ref()
            .filter(|file| !self.is_the_document(file));
        let Some(file) = file else {
            let editor = &*self.editor;
            let named = || NamedPages::of(editor.page_templates());
            let named = self.named.get_or_insert_with(named).find(&page.name);
            return Ok((None, named.ok_or(PageError::NoSuchPage)?));
        };
        let other = self.others.place_of(file, &mut self.room)?;
        let named = self.others.named(other);
        let named = named.and_then(|named| named.find(&page.name));
        let file = || file.name.clone();
        let named = named.ok_or_else(|| PageError::NotInFile { file: file() })?;
        Ok((Some(other), named))
    }

    /// Whether `file` is the document that the FDF file is for, by what this says that it is
    /// called.
    fn is_the_document(&self, file: &FdfNamedFile) -> bool {
        let FdfFile { data, document, .. } = self.file;
        let document = document.as_ref().filter(|_| data.source.is_some());
        let is_url = document.is_some_and(|document| document.is_url);
        let is_called = data.source.as_ref() == Some(&file.name);
        file.data.is_none() && file.is_url == is_url && is_called
    }

    /// `page` as the look of a button.
    fn look_of(&mut self, page: &FdfNamedPage) -> Result<ObjRef, PageError> {
        let (other, named) = self.page_of(page)?;
        let (named, at) = (named.reference, (other, named.reference.num));
        if let Some(known) = self.looks.get(&at) {
            return known.clone();
        }
        let other = other.and_then(|other| self.others.sources.get_mut(other));
        let look = self.editor.page_as_a_look(named, other, &mut self.room);
        let look = look.ok_or_else(|| match (self.room, &page.file) {
            (0, _) => PageError::TooMuch,
            (_, Some(file)) => PageError::NotInFile {
                file: file.name.clone(),
            },
            (_, None) => PageError::NoSuchPage,
        });
        self.looks.insert(at, look.clone());
        look
    }

    /// The looks of the button `name` that are `pages`, and tells which of them it has not.
    /// `None` where the normal one is not there, which it has any other in the place of.
    fn looks_of(
        &mut self,
        name: &str,
        pages: &ButtonLooks<FdfNamedPage>,
    ) -> Option<[Option<ObjRef>; 3]> {
        let mut look = |page: &FdfNamedPage| match self.look_of(page) {
            Ok(look) => Some(look),
            Err(reason) => {
                let field = name.to_owned();
                let no = unplaced(page, PagePlace::Button { field }, reason);
                self.put.applied.unplaced.push(no);
                None
            }
        };
        let normal = look(&pages.normal)?;
        let others = [&pages.rollover, &pages.down];
        let [rollover, down] = others.map(|page| page.as_ref().and_then(&mut look));
        Some([Some(normal), rollover, down])
    }

    /// Has the field `name` not take its value, or, of a file that is taken strictly, none of the
    /// fields theirs.
    fn refuse(&mut self, name: &str, reason: FillError) -> Result<(), FdfRejection> {
        let field = name.to_owned();
        let no = FillRejection { field, reason };
        if self.is_strict {
            return Err(FdfRejection::Field(no));
        }
        self.put.refused.push(no);
        Ok(())
    }

    fn fields(&mut self, names: &Names<'_>) -> Result<(), FdfRejection> {
        let (mut fields, groups) = self.editor.fields_and_groups();
        let mut changes = Vec::new();
        // Those that others are beneath first: what is beneath takes its flags from them.
        for group in &groups {
            let change = names.flags_of(&group.name);
            changes.extend(change.map(|change| (group.reference, group.flags, change)));
        }
        for field in &fields {
            let change = names.flags_of(&field.name);
            changes.extend(change.map(|change| (field.reference, field.flags, change)));
        }
        let mut was: HashMap<ObjRef, (i64, FieldKind)> = HashMap::new();
        if !changes.is_empty() {
            let all = fields.iter();
            was.extend(all.map(|field| (field.reference, (field.flags, field.kind))));
            self.editor.restate_flags(&changes);
            fields = self.editor.fields();
            for (field, _, _) in &changes {
                self.has_changed(*field);
            }
        }

        let mut named: HashMap<&str, Vec<usize>> = HashMap::new();
        for (at, field) in fields.iter().enumerate() {
            if !field.name.is_empty() && names.places.contains_key(field.name.as_str()) {
                named.entry(&field.name).or_default().push(at);
            }
        }
        let groups = groups.iter().map(|group| group.name.as_str());
        let groups: HashSet<&str> = groups.filter(|name| !name.is_empty()).collect();
        let there = self.there.as_ref();
        let was_there = |field: &Field| there.is_none_or(|there| there.contains(&field.reference));
        let mut places: Vec<Place<'_>> = fields
            .iter()
            .map(|field| {
                let (flags, kind) = was
                    .get(&field.reference)
                    .copied()
                    .unwrap_or((field.flags, field.kind));
                let is_kept = field.flags & flags & flags::READ_ONLY != 0;
                Place {
                    is_stale: (field.flags ^ flags) & DRAWN != 0 || field.kind != kind,
                    is_locked: self.is_strict && is_kept && was_there(field),
                    field: Cow::Borrowed(field),
                    dressing: None,
                }
            })
            .collect();
        for (name, said) in &names.said {
            match named.get(name) {
                Some(at) => self.say(name, said, at, &mut places)?,
                None => self.not_of_a_field(name, said, groups.contains(name))?,
            }
        }

        let mut is_drawn = !self.put.applied.filled.is_empty();
        let mut dressed = Vec::new();
        for Place {
            field,
            is_stale,
            dressing,
            ..
        } in &mut places
        {
            if *is_stale {
                let skipped = self.editor.redraw_field(field);
                self.skip(skipped);
                is_drawn = true;
            }
            dressed.extend(dressing.take().map(|dressing| (&**field, dressing)));
        }
        let skipped = self.editor.dress_fields(&dressed);
        self.skip(skipped);
        if is_drawn {
            self.editor.settle_looks();
        }
        Ok(())
    }

    /// What is `said` of a name that no field has: one that others are beneath where that
    /// `is_group`, which has been given its flags.
    fn not_of_a_field(
        &mut self,
        name: &str,
        said: &Said<'_>,
        is_group: bool,
    ) -> Result<(), FdfRejection> {
        if said.value.is_some() && self.is_strict {
            return self.refuse(name, FillError::NoSuchField);
        }
        if said.value.is_some() || !is_group {
            self.put.applied.missing.push(name.to_owned());
        }
        if is_group {
            let mut unfit: Vec<FdfEntry> = said.of_a_widget().collect();
            unfit.extend(said.options.map(|_| FdfEntry::Options));
            unfit.extend(said.rich_text.map(|_| FdfEntry::RichText));
            unfit.extend(said.events.map(|_| FdfEntry::Events));
            self.tell(name, unfit);
        }
        Ok(())
    }

    /// Has those of `places` that are `at` these, all the fields called `name`, take what is
    /// `said` of it.
    fn say(
        &mut self,
        name: &str,
        said: &Said<'_>,
        at: &[usize],
        places: &mut [Place<'_>],
    ) -> Result<(), FdfRejection> {
        let mut unfit = Vec::new();
        if let Some(options) = said.options {
            let texts: Vec<String> = options.iter().map(|option| option.text.clone()).collect();
            let sizes = texts.iter().map(|text| size_of::<String>() + text.len());
            let size = sizes.fold(0, usize::saturating_add);
            for at in at {
                let Some(place) = places.get_mut(*at) else {
                    continue;
                };
                let kind = place.field.kind;
                let is_choice = matches!(kind, FieldKind::ComboBox | FieldKind::ListBox);
                if !is_choice || !self.pays(size) {
                    unfit.push(FdfEntry::Options);
                    continue;
                }
                let field = self.editor.restate_options(&place.field, &texts);
                self.has_changed(field.reference);
                (place.field, place.is_stale) = (Cow::Owned(field), true);
                if options.iter().any(|option| option.appearance.is_some()) {
                    unfit.push(FdfEntry::OptionAppearance);
                }
            }
        }
        self.give(name, said, at, places, &mut unfit)?;
        // Drawn, and told of where one is not there, for the first that has a place for them.
        let mut looks = None;
        for at in at {
            if let Some(place) = places.get_mut(*at) {
                place.dressing = self.dressing(&place.field, said, &mut looks, &mut unfit);
            }
        }
        self.tell(name, unfit);
        Ok(())
    }

    /// [`Import::say`] of the value.
    fn give(
        &mut self,
        name: &str,
        said: &Said<'_>,
        at: &[usize],
        places: &mut [Place<'_>],
        unfit: &mut Vec<FdfEntry>,
    ) -> Result<(), FdfRejection> {
        // What a rich text says is the value where there is none beside it.
        let mut words = None;
        if let (None, Some(rich)) = (said.value, said.rich_text) {
            let said = rich_words::words(rich, &XmlLimits::DEFAULT);
            let said = said.strip_suffix('\n').unwrap_or(&said);
            words = Some(FieldValue::Text(said.to_owned()));
        }
        let mut is_given = false;
        let mut refused = Vec::new();
        for at in at {
            let Some(place) = places.get_mut(*at) else {
                continue;
            };
            let is_rich =
                place.field.kind == FieldKind::Text && place.field.flags & flags::RICH_TEXT != 0;
            if said.rich_text.is_some() && !is_rich {
                unfit.push(FdfEntry::RichText);
            }
            let rich = said.rich_text.filter(|_| is_rich);
            let value = said.value.or(words.as_ref().filter(|_| is_rich));
            let Some(value) = value else {
                continue;
            };
            match self.give_one(place, value, rich) {
                Ok(()) => {
                    is_given = true;
                    self.put.applied.filled.push(place.field.reference);
                }
                Err(reason) => refused.push((at, reason)),
            }
        }
        let off = FieldValue::State("Off".to_owned());
        for (at, reason) in refused {
            let place = places.get_mut(*at);
            let place = place.filter(|place| {
                let is_ticked = matches!(place.field.kind, FieldKind::Checkbox | FieldKind::Radio);
                is_given && is_ticked
            });
            if place.is_some_and(|place| self.give_one(place, &off, None).is_ok()) {
                continue;
            }
            self.refuse(name, reason)?;
        }
        Ok(())
    }

    fn give_one(
        &mut self,
        place: &mut Place<'_>,
        value: &FieldValue,
        rich: Option<&str>,
    ) -> Result<(), FillError> {
        let mut field = Cow::Borrowed(&*place.field);
        // A flag that the file sets, or takes away, does not keep its own value out.
        if !place.is_locked && field.is_read_only() {
            field.to_mut().flags &= !flags::READ_ONLY;
        }
        let size = value_cost(value).saturating_add(rich.map_or(0, str::len));
        if !self.pays(size) {
            return Err(FillError::ValueRefused);
        }
        let read = (self.read)(self.editor, &field, value);
        let given = match (given(&field, read)?, rich) {
            (Given::Value(value), Some(rich)) => Given::Rich {
                value,
                rich: Cow::Borrowed(rich),
            },
            (given, _) => given,
        };
        let skipped = self.editor.give(&field, &given)?;
        self.skip(skipped);
        place.is_stale = false;
        Ok(())
    }

    /// What is `said` of the widgets of `field` and of what is done with it; and what of that
    /// it has no place for, in `unfit`.
    fn dressing(
        &mut self,
        field: &Field,
        said: &Said<'_>,
        looks: &mut Option<Option<[Option<ObjRef>; 3]>>,
        unfit: &mut Vec<FdfEntry>,
    ) -> Option<Dressing> {
        let is_button = field.kind == FieldKind::PushButton;
        let has_widgets = !field.widgets.is_empty();
        let mut dressing = Dressing::default();
        for entry in said.of_a_widget() {
            let is_of_a_button = matches!(entry, FdfEntry::Looks | FdfEntry::IconFit);
            let is_there = match entry {
                _ if !has_widgets || is_of_a_button && !is_button => false,
                FdfEntry::WidgetFlags => {
                    dressing.flags = said.widget_flags;
                    true
                }
                FdfEntry::IconFit => {
                    dressing.icon_fit = said.icon_fit;
                    true
                }
                FdfEntry::Looks => {
                    dressing.looks = *looks.get_or_insert_with(|| match said.looks? {
                        Looks::Forms(looks) => self.copies.looks(self.editor, looks),
                        Looks::Pages(pages) => self.looks_of(&field.name, pages),
                    });
                    // Of a page it is told that it is not there.
                    dressing.looks.is_some() || matches!(said.looks, Some(Looks::Pages(_)))
                }
                _ => {
                    let action = said.action;
                    dressing.action = action.and_then(|it| self.copies.object(self.editor, it));
                    dressing.action.is_some()
                }
            };
            if !is_there {
                unfit.push(entry);
            }
        }
        if let Some(events) = said.events {
            let mut there = Vec::with_capacity(events.len());
            for (event, action) in events {
                let has_place = has_widgets || event.is_of_the_field();
                let action = has_place.then(|| self.copies.object(self.editor, action));
                match action.flatten() {
                    Some(action) => there.push((*event, action)),
                    None => unfit.push(FdfEntry::Events),
                }
            }
            dressing.events = Some(there);
        }
        if dressing == Dressing::default() {
            return None;
        }
        self.has_changed(field.reference);
        Some(dressing)
    }

    /// Whether the fields may be given `size` bytes more, which are taken then.
    fn pays(&mut self, size: usize) -> bool {
        let left = self.left.checked_sub(size);
        self.left = left.unwrap_or(self.left);
        left.is_some()
    }

    fn has_changed(&mut self, field: ObjRef) {
        if self.changed.insert(field) {
            self.put.applied.changed.push(field);
        }
    }

    /// Tells that the field `name` has no place for each of `entries`, once for each.
    fn tell(&mut self, name: &str, entries: Vec<FdfEntry>) {
        let mut told = Vec::new();
        for entry in entries {
            if !told.contains(&entry) {
                told.push(entry);
                self.put.applied.unfit.push(UnfitEntry {
                    field: name.to_owned(),
                    entry,
                });
            }
        }
    }

    fn skip(&mut self, skipped: Vec<SkippedWidget>) {
        self.put.applied.skipped.extend(skipped);
    }
}

/// That `page` is not at its `place`.
fn unplaced(page: &FdfNamedPage, place: PagePlace, reason: PageError) -> UnplacedPage {
    UnplacedPage {
        name: page.name.clone(),
        place,
        reason,
    }
}

/// A field that a file is put into.
struct Place<'f> {
    /// The field as it is now.
    field: Cow<'f, Field>,
    /// Whether it is read-only, whatever the file has made of that.
    is_locked: bool,
    /// Whether it has to be drawn again.
    is_stale: bool,
    dressing: Option<Dressing>,
}

/// What the objects of other documents are in the one that is edited.
#[derive(Default)]
struct Copies {
    maps: HashMap<*const CosDocument, GraftMap>,
    /// The values that stand in place in a file, by where they are held: each is one object
    /// here, whoever names it.
    made: HashMap<*const Object, ObjRef>,
}

impl Copies {
    /// `object` as an object of the document that `editor` has.
    fn object(&mut self, editor: &mut DocumentEditor, object: &FdfObject) -> Option<ObjRef> {
        let place = Arc::as_ptr(&object.value);
        if let Some(made) = self.made.get(&place) {
            return Some(*made);
        }
        let map = self.maps.entry(Arc::as_ptr(&object.document));
        let map = map.or_insert_with(|| GraftMap::new(Arc::clone(&object.document)));
        match editor.graft(map, &object.value) {
            Object::Ref(copy) => Some(copy),
            Object::Null => None,
            value => {
                let made = editor.allocate();
                editor.put_stated(made, value);
                self.made.insert(place, made);
                Some(made)
            }
        }
    }

    /// The looks of a button in the document that `editor` has. `None` where the normal one is
    /// none.
    fn looks(
        &mut self,
        editor: &mut DocumentEditor,
        looks: &ButtonLooks<FdfObject>,
    ) -> Option<[Option<ObjRef>; 3]> {
        let mut copy = |look: &FdfObject| self.stream(editor, look);
        let normal = copy(&looks.normal)?;
        let others = [&looks.rollover, &looks.down];
        let [rollover, down] = others.map(|look| look.as_ref().and_then(&mut copy));
        Some([Some(normal), rollover, down])
    }

    /// The same of what is to be a stream.
    fn stream(&mut self, editor: &mut DocumentEditor, object: &FdfObject) -> Option<ObjRef> {
        let stream = Resolve::stream_named(&*object.document, &object.value);
        stream.and_then(|_| self.object(editor, object))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::form_data::FdfPage;
    use crate::Document;

    #[test]
    fn a_refusal_and_what_does_not_fit_are_said() {
        let no = FdfRejection::Field(FillRejection {
            field: "name".to_owned(),
            reason: FillError::NoSuchField,
        });
        assert_eq!(no.to_string(), "name: no such field");
        let no = FdfRejection::Scripts(TreeWriteError::ReadShort);
        assert!(no.to_string().starts_with("its scripts cannot be added: "));
        let unfit = |entry| {
            let field = "go".to_owned();
            UnfitEntry { field, entry }.to_string()
        };
        assert_eq!(unfit(FdfEntry::Options), "go: it has no place for options");
        assert_eq!(
            unfit(FdfEntry::Events),
            "go: it has no place for the actions on the events of a widget"
        );
    }

    /// What a file has pages made of, and buttons drawn with, has a room of its own, and what the
    /// fields are given another: what finds none left there is told.
    #[test]
    fn what_there_is_no_room_for_is_told() {
        let document = Document::open(
            b"%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R /Names << /Templates << \
              /Names [(T) 3 0 R] >> >> /AcroForm << /Fields [4 0 R] >> >>\nendobj\n\
              2 0 obj\n<< /Type /Pages /Kids [] /Count 0 >>\nendobj\n\
              3 0 obj\n<< /Type /Template /MediaBox [0 0 9 9] /Resources << >> \
              /Annots [4 0 R] >>\nendobj\n\
              4 0 obj\n<< /Subtype /Widget /T (a) /FT /Tx /Rect [0 0 9 9] >>\nendobj\n\
              trailer\n<< /Root 1 0 R >>\n%%EOF"
                .to_vec(),
        );
        let document = document.expect("it opens");
        let page = FdfNamedPage::new("T");
        let mut template = FdfTemplate::new(page.clone());
        template.values.push(FieldData {
            name: "a".to_owned(),
            value: FieldValue::Text("v".to_owned()),
        });
        let of = |pages: usize| FdfFile {
            pages: vec![FdfPage::new(vec![template.clone()]); pages],
            ..FdfFile::default()
        };
        fn import_of<'e, 'f>(
            editor: &'e mut DocumentEditor,
            file: &'f FdfFile,
            is_strict: bool,
        ) -> Import<'e, 'f, 'static> {
            Import::new(editor, (file, Others::default()), as_stated, is_strict)
        }
        let place = |page: usize| PagePlace::Page { page, template: 0 };
        let too_much = |page_of_it: usize| unplaced(&page, place(page_of_it), PageError::TooMuch);

        let [one, two] = [1, 2].map(|pages| {
            let file = of(pages);
            let mut editor = document.editor();
            let mut import = import_of(&mut editor, &file, false);
            let stated = import.pages().map(|stated| stated.len());
            assert_eq!((stated, &import.put.applied.unplaced), (Ok(pages), &vec![]));
            limits::MAX_FIELD_BYTES - import.room
        });
        // The template is read once for all the pages that are made of it.
        assert!(two < 2 * one, "{one}, {two}");
        let file = of(2);
        for (room, made) in [(0, 0), (one - 1, 0), (one, 1), (two - 1, 1), (two, 2)] {
            let mut editor = document.editor();
            let mut import = import_of(&mut editor, &file, false);
            import.room = room;
            let stated = import.pages().map(|stated| stated.len());
            assert_eq!(stated, Ok(made), "{room}");
            let lost: Vec<UnplacedPage> = (made..2).map(too_much).collect();
            let applied = &import.put.applied;
            assert_eq!((applied.pages.len(), &applied.unplaced), (made, &lost));
            let mut editor = document.editor();
            let mut import = import_of(&mut editor, &file, true);
            import.room = room;
            let no = import.pages().err();
            let first = lost.into_iter().next().map(FdfRejection::Page);
            assert_eq!(no, first, "{room}");
        }

        let mut editor = document.editor();
        let mut import = import_of(&mut editor, &file, false);
        import.room = 1;
        assert_eq!(import.look_of(&page), Err(PageError::TooMuch));
        assert_eq!(import.room, 0);

        // A name of its own is one that the page brings along: `P1.T_0.a`.
        let mut editor = document.editor();
        let mut import = import_of(&mut editor, &file, false);
        import.left = 8;
        let stated = import.pages().expect("what there is");
        assert_eq!(stated.len(), 1);
        assert_eq!((stated[0].0.as_ref(), import.left), ("P1.T_0.a", 0));
        let no = FillRejection {
            field: "a".to_owned(),
            reason: FillError::ValueRefused,
        };
        assert_eq!(import.put.refused, std::slice::from_ref(&no));
        let mut editor = document.editor();
        let mut import = import_of(&mut editor, &file, true);
        import.left = 8;
        let refused = import.pages().err();
        assert_eq!(refused, Some(FdfRejection::Field(no)));
    }

    /// Which page of a file or which button has not got what it was to have, and why.
    #[test]
    fn a_page_that_is_not_there_is_said() {
        let named = FdfNamedPage::new(b"\xfe\xff\x00\xe9".to_vec());
        let said = |place: &PagePlace, reason: PageError| {
            unplaced(&named, place.clone(), reason).to_string()
        };
        let page = PagePlace::Page {
            page: 1,
            template: 0,
        };
        let button = PagePlace::Button {
            field: "go".to_owned(),
        };
        let file = "b.pdf".to_owned();
        let field = "P2".to_owned();
        for (place, reason, expected) in [
            (
                &page,
                PageError::NoSuchPage,
                "page 2 of the file: the template `\u{e9}` is not in the document",
            ),
            (
                &button,
                PageError::NoSuchFile { file },
                "go: its look, the page `\u{e9}`, is in `b.pdf`, which is not at hand",
            ),
            (
                &page,
                PageError::NameTaken { field },
                "page 2 of the file: the template `\u{e9}` has fields that would be under P2, \
                 one to fill in",
            ),
            (
                &button,
                PageError::TooMuch,
                "go: its look, the page `\u{e9}`, comes to more than there is room for",
            ),
        ] {
            assert_eq!(said(place, reason), expected);
        }
        let no = unplaced(&named, page, PageError::NoSuchPage);
        assert_eq!(FdfRejection::Page(no.clone()).to_string(), no.to_string());
    }

    /// What a field is called on a page: by the name of its own there, where it has one.
    #[test]
    fn a_field_has_the_name_that_it_has_on_the_page() {
        let mut added = AddedTemplate {
            index: 0,
            prefix: "P1.T_0.".to_owned(),
            is_renamed: false,
            moved: BTreeSet::from(["a.b".to_owned()]),
            scripts: 0,
        };
        let names = |added: &AddedTemplate| ["a", "a.b", "a.c"].map(|name| added.field_name(name));
        assert_eq!(names(&added), ["a", "P1.T_0.a.b", "a.c"]);
        added.is_renamed = true;
        assert_eq!(names(&added), ["P1.T_0.a", "P1.T_0.a.b", "P1.T_0.a.c"]);
    }

    /// Of what a file says several times of a name the last of each entry counts, in the place
    /// of the first, and flags are changed by one after the other.
    #[test]
    fn what_is_said_of_a_name_is_said_once() {
        let value = |name: &str, value: &str| FieldData {
            name: name.to_owned(),
            value: match value {
                "" => FieldValue::None,
                value => FieldValue::Text(value.to_owned()),
            },
        };
        let values = [
            value("a", "1"),
            value("b", ""),
            value("a", "2"),
            value("a", ""),
        ];
        let mut fields = [FdfField::new("c"), FdfField::new("a"), FdfField::new("c")];
        fields[0].flags = Some(FlagChange::To(6));
        fields[0].rich_text = Some("first".to_owned());
        fields[2].flags = Some(FlagChange::By { set: 1, clear: 2 });
        let names = Names::of(&values, &fields);
        let said: Vec<&str> = names.said.iter().map(|(name, _)| *name).collect();
        assert_eq!(said, ["a", "c"]);
        assert_eq!(
            names.said[0].1.value,
            Some(&FieldValue::Text("2".to_owned()))
        );
        assert_eq!(names.flags_of("c"), Some(FlagChange::To(5)));
        assert_eq!(names.said[1].1.rich_text, Some("first"));
        assert_eq!((names.flags_of("a"), names.flags_of("b")), (None, None));
    }
}
