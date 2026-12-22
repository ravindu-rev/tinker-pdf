//! Making annotations and reading them back over a [`DocumentEditor`] (ISO 32000-1
//! 12.5).
//!
//! Feature documentation: `docs/features/editing.md`.
//!
//! An annotation is an [`Annotation`], the type [`crate::Page::annotations`] answers
//! with: made by the constructor of its subtype, its other entries set through its
//! fields, and written by [`add`] with the appearance its entries describe. What is
//! written is what the tables of 12.5 allow — a number out of its range, a name no
//! table lists, a reference to nothing is an [`AnnotateError`] that names the entry,
//! and then nothing is written at all.
//!
//! ```
//! use tinker_pdf::{annotate, Annotation, Document, DocumentBuilder};
//!
//! let mut builder = DocumentBuilder::new();
//! builder.add_page(612.0, 792.0, |_| {});
//! let doc = Document::open(builder.finish())?;
//!
//! let mut editor = doc.editor();
//! let mut note = Annotation::text((72.0, 700.0, 92.0, 720.0), "Check this figure.");
//! note.title = Some("Reviewer".into());
//! let reference = annotate::add(&mut editor, 0, &note)?;
//! let read = annotate::read(&editor, reference).expect("it was written");
//! assert_eq!(read.contents.as_deref(), Some("Check this figure."));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use tinker_pdf_cos::edit::annot;
use tinker_pdf_cos::{Dict, DocumentEditor, Name, ObjRef, Object};

use crate::annotations::{self, Annotation, AnnotationKind, AnnotationList};

/// Why an annotation was not written. Nothing of it was.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum AnnotateError {
    /// The document has no such page.
    NoPage,
    /// What was given was itself read incompletely ([`Annotation::incomplete`]), so
    /// writing it would leave out what the reader did.
    Incomplete,
    /// [`Annotation::payload`] is not that of [`Annotation::kind`]: the entries of
    /// another subtype.
    Payload,
    /// An entry's value is one its table does not allow.
    Invalid {
        /// The entry's key, as the table names it. A value inside a dictionary — a
        /// border's width, a file's name — is named by the key of the dictionary.
        key: &'static str,
        /// What is wrong with it.
        fault: Fault,
    },
}

/// What is wrong with a value [`AnnotateError::Invalid`] names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Fault {
    /// The table requires the entry and nothing was given for it, or what it refers
    /// to is not in the document.
    Missing,
    /// A number that is infinite or not a number, which no file can state.
    NotFinite,
    /// A number the entry has no meaning for, or too many or too few of them: an
    /// opacity over one, a colour of two components, a rectangle of no area.
    OutOfRange,
    /// A value the table does not define — a name it does not list, a reference to
    /// something of another type — or an entry the subtype's tables do not have.
    NotAllowed,
    /// Something the model names and does not read: [`crate::Linked::Direct`], an
    /// action. It can be left as it stands in the annotation it was read from, and
    /// written nowhere else.
    Unread,
    /// Another object's to say: a pop-up window's text is its parent's, and a
    /// widget's title is the name of its field.
    Elsewhere,
}

impl core::fmt::Display for AnnotateError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            AnnotateError::NoPage => f.write_str("the document has no such page"),
            AnnotateError::Incomplete => {
                f.write_str("what was given had been read incompletely, and would lose the rest")
            }
            AnnotateError::Payload => {
                f.write_str("the annotation holds the entries of another subtype")
            }
            AnnotateError::Invalid { key, fault } => {
                let what = match fault {
                    Fault::Missing => "is required, and was not given or names nothing",
                    Fault::NotFinite => "holds a number that is not finite",
                    Fault::OutOfRange => {
                        "holds a number, or a count of them, it has no meaning for"
                    }
                    Fault::NotAllowed => "holds a value its table does not define",
                    Fault::Unread => "was read as being there and not for what it holds",
                    Fault::Elsewhere => "is another object's to say",
                };
                write!(f, "/{key} {what}")
            }
        }
    }
}

impl std::error::Error for AnnotateError {}

fn invalid((key, fault): (&'static str, Fault)) -> AnnotateError {
    AnnotateError::Invalid { key, fault }
}

/// Adds `annotation` to the end of page `page`'s annotations, and returns it.
///
/// It is given the appearance its entries describe, where 12.5.6's tables and
/// `docs/design/annotation-looks.md` give it one; [`read`] says whether it has. An
/// entry at its table's default is not written, a line feed in its `/Contents` is
/// written as the carriage return 12.5.6.2 separates paragraphs by, and `/P` names
/// the page.
///
/// A [`Annotation::rect`] of zeros is worked out for an annotation that its own
/// points place, to hold what is drawn of it with a unit to spare on every side. One
/// that is given is written as it is, but that a text box's is widened to hold its
/// callout, with `/RD` as much wider.
///
/// [`Annotation::reference`], [`Annotation::has_appearance`], and the two dates read
/// off the text beside them are not entries, and are not read.
///
/// # Errors
///
/// [`AnnotateError`], and then nothing was written.
pub fn add(
    editor: &mut DocumentEditor,
    page: u32,
    annotation: &Annotation,
) -> Result<ObjRef, AnnotateError> {
    let place = editor.page_ref(page).ok_or(AnnotateError::NoPage)?;
    if editor
        .get(place)
        .is_none_or(|page| page.as_dict().is_none())
    {
        return Err(AnnotateError::NoPage);
    }
    if annotation.incomplete {
        return Err(AnnotateError::Incomplete);
    }
    if !annotation.payload.is_of(&annotation.kind) {
        return Err(AnnotateError::Payload);
    }

    let mut dict = Dict::new();
    dict.insert(Name::TYPE, Object::Name(editor.intern(b"Annot")));
    dict.insert(editor.intern(b"P"), Object::Ref(place));
    let rect = rect_of(annotation).map_err(|fault| invalid(("Rect", fault)))?;
    if let Some(rect) = &rect {
        dict.insert(editor.intern(b"Rect"), rect.clone());
    }
    let now = annotations::entries(editor, editor.text_version(), annotation);
    let mut dict = annotations::restated(editor, dict, &[], &now).map_err(invalid)?;
    if rect.is_none() || annotation.kind == AnnotationKind::FreeText {
        let placed = annot::place(editor, &mut dict);
        if rect.is_none() && !placed {
            return Err(invalid(("Rect", Fault::Missing)));
        }
    }
    editor
        .add_annotation_stated(page, dict)
        .ok_or(AnnotateError::NoPage)
}

/// `/Rect` as `annotation` gives it, its corners ordered (7.9.5); `None` for one of
/// zeros, which it gives none by.
fn rect_of(annotation: &Annotation) -> Result<Option<Object>, Fault> {
    let (x0, y0, x1, y1) = annotation.rect;
    let corners = [x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)];
    if ![x0, y0, x1, y1].iter().all(|side| side.is_finite()) {
        return Err(Fault::NotFinite);
    }
    if corners == [0.0; 4] {
        return Ok(None);
    }
    if x0 == x1 || y0 == y1 {
        return Err(Fault::OutOfRange);
    }
    Ok(Some(Object::Array(
        corners.into_iter().map(Object::Real).collect(),
    )))
}

/// The annotation `reference` names, as this editor has it, or `None` where it names
/// no dictionary.
#[must_use]
pub fn read(editor: &DocumentEditor, reference: ObjRef) -> Option<Annotation> {
    annotations::of_reference(editor, reference)
}

/// The annotations of page `page`, as this editor has them, in the order they are
/// painted: [`crate::Page::annotation_list`] of a document that is being edited.
/// `None` where there is no such page.
#[must_use]
pub fn on_page(editor: &DocumentEditor, page: u32) -> Option<AnnotationList> {
    let page = editor.page_ref(page)?;
    Some(annotations::of_page(editor, page))
}
