//! Making annotations, reading them and changing them over a [`DocumentEditor`] (ISO
//! 32000-1 12.5).
//!
//! Feature documentation: `docs/features/editing.md`.
//!
//! An annotation is an [`Annotation`], the type [`crate::Page::annotations`] answers
//! with: made by the constructor of its subtype, its other entries set through its
//! fields, and written by [`add`] with the appearance its entries describe. [`update`]
//! writes one that was read and changed over the one it was, and [`remove`] takes one
//! away with what is there only for it. A link goes where [`add_link`] and
//! [`set_link_target`] say, and a file that one attaches to its page is put in the document
//! by [`embed`]. What is written is what the tables of 12.5 allow — a number
//! out of its range, a name no table lists, a reference to nothing is an
//! [`AnnotateError`] that names the entry, and then nothing is written at all.
//!
//! An appearance follows its annotation. What these functions change is drawn there and
//! then, and [`refresh`] draws what was changed in any other way, and nothing else.
//! [`set_appearance`] has an annotation shown by a picture instead, for the pointer over
//! it or a button held down too. All of it is the editor's until it is saved: the file
//! that was opened is as it was.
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
//!
//! let mut read = annotate::read(&editor, reference).expect("it was written");
//! assert_eq!(read.contents.as_deref(), Some("Check this figure."));
//! read.contents = Some("Check these figures.".into());
//! read.move_by(0.0, -36.0);
//! annotate::update(&mut editor, reference, &read)?;
//!
//! let answer = annotate::add(&mut editor, 0, &Annotation::reply(reference, "Done."))?;
//! let gone = annotate::remove(&mut editor, reference)?;
//! assert_eq!(gone, [reference, answer]);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use std::borrow::Cow;
use std::collections::BTreeMap;

use tinker_pdf_cos::appearance::{self, AppearanceKind, Turned};
use tinker_pdf_cos::dest::uri_of;
use tinker_pdf_cos::edit::{annot, PageDrawing};
use tinker_pdf_cos::{
    AttachError, Dict, DocumentEditor, EmbeddedFile, Name, ObjRef, Object, Rect, Resolve, Target,
};

use crate::annotations::{
    self, sides, Annotation, AnnotationKind, AnnotationList, FileSpec, RichText, MAX_ANNOTS,
};
use crate::{annots, rich_words, DisplayList, XmlLimits};

/// Why an annotation was not written. Nothing of it was.
///
/// ```
/// # use tinker_pdf::annotate::{self, AnnotateError, Fault};
/// # use tinker_pdf::{Annotation, Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(612.0, 792.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// let mut note = Annotation::text((72.0, 700.0, 92.0, 720.0), "Check this.");
/// note.opacity = Some(50.0); // of a hundred, where 1 is all there is
/// let refused = annotate::add(&mut editor, 0, &note);
/// let fault = Fault::OutOfRange;
/// assert_eq!(refused, Err(AnnotateError::Invalid { key: "CA", fault }));
///
/// note.opacity = Some(0.5);
/// assert_eq!(annotate::add(&mut editor, 1, &note), Err(AnnotateError::NoPage));
/// assert!(annotate::add(&mut editor, 0, &note).is_ok());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum AnnotateError {
    /// The document has no such page.
    ///
    /// Remedy: name a page that the document has. Pages count from 0.
    NoPage,
    /// What is to be changed is no annotation: a reference to nothing, or to something
    /// without a `/Subtype`, which 12.5.2 requires of one.
    ///
    /// Remedy: name an annotation that `Page::annotations` lists.
    NoAnnotation,
    /// What was given was itself read incompletely ([`Annotation::incomplete`]), so
    /// writing it would leave out what the reader did.
    ///
    /// Remedy: change the annotation entry by entry with
    /// `DocumentEditor::set_entry`, or make a new one.
    Incomplete,
    /// [`Annotation::payload`] is not that of [`Annotation::kind`]: the entries of
    /// another subtype.
    ///
    /// Remedy: give the entries of the subtype that the annotation is of.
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
///
/// What somebody is told who gave an annotation a value that no file has:
///
/// ```
/// # use tinker_pdf::annotate::{self, AnnotateError, Fault};
/// # use tinker_pdf::{Annotation, Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(612.0, 792.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// let told = |error: AnnotateError| match error {
///     AnnotateError::Invalid { key, fault: Fault::Missing } => format!("{key} is needed"),
///     AnnotateError::Invalid { key, fault: Fault::NotFinite } => format!("{key} is no number"),
///     other => other.to_string(),
/// };
/// let (from, nowhere) = ((100.0, 100.0), (f64::NAN, 100.0));
/// let refused = annotate::add(&mut editor, 0, &Annotation::line(from, nowhere));
/// assert_eq!(refused.map_err(told), Err("L is no number".to_string()));
/// let refused = annotate::add(&mut editor, 0, &Annotation::ink(&[]));
/// assert_eq!(refused.map_err(told), Err("InkList is needed".to_string()));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Fault {
    /// The table requires the entry and nothing was given for it, or what it refers
    /// to is not in the document.
    ///
    /// Remedy: give the entry.
    Missing,
    /// A number that is infinite or not a number, which no file can state.
    ///
    /// Remedy: give a finite number.
    NotFinite,
    /// A number the entry has no meaning for, or too many or too few of them: an
    /// opacity over one, a colour of two components, a rectangle of no area.
    ///
    /// Remedy: give a value that the entry's table allows, as an opacity from 0
    /// to 1.
    OutOfRange,
    /// A value the table does not define — a name it does not list, a reference to
    /// something of another type — or an entry the subtype's tables do not have.
    ///
    /// Remedy: give a value that the entry's table lists, or leave the entry
    /// out.
    NotAllowed,
    /// Something the model names and does not read: [`crate::Linked::Direct`], an
    /// action. It can be left as it stands in the annotation it was read from, and
    /// written nowhere else.
    ///
    /// Remedy: leave it as it stands in the annotation it was read from, or
    /// give one of your own.
    Unread,
    /// Another object's to say: a pop-up window's text is its parent's, and a
    /// widget's title is the name of its field.
    ///
    /// Remedy: write it where it belongs: on the parent of the pop-up window,
    /// or in the name of the field.
    Elsewhere,
}

impl core::fmt::Display for AnnotateError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            AnnotateError::NoPage => f.write_str("the document has no such page"),
            AnnotateError::NoAnnotation => f.write_str("what is referred to is no annotation"),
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

/// An `/IRT`, a `/Popup` or a `/Parent` that names what it cannot.
fn unfit(key: &'static str) -> AnnotateError {
    invalid((key, Fault::NotAllowed))
}

/// `/AP`, where an annotation cannot have the appearance it is to have, or cannot stand
/// turned: what turns one is its appearance's matrix.
fn no_look(fault: Fault) -> AnnotateError {
    invalid(("AP", fault))
}

/// That `annotation` was read whole and is of one subtype.
fn whole(annotation: &Annotation) -> Result<(), AnnotateError> {
    if annotation.incomplete {
        return Err(AnnotateError::Incomplete);
    }
    if !annotation.payload.is_of(&annotation.kind) {
        return Err(AnnotateError::Payload);
    }
    Ok(())
}

/// `annotation` in the upright rectangle round it where it is turned, and how it then
/// stands.
fn standing(
    annotation: &Annotation,
) -> Result<(Cow<'_, Annotation>, Option<Turned>), AnnotateError> {
    let Some(turned) = annotation.turned else {
        return Ok((Cow::Borrowed(annotation), None));
    };
    let stands = turned.stands().map_err(invalid)?;
    let rect = stands.map_or(turned.rect, |stands| sides(stands.around()));
    Ok((within(annotation, rect), stands))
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
/// callout, with `/RD` as much wider. Of one that is [`Annotation::turned`] it is not
/// read: it is written with the rectangle round the box as it stands. A reply needs none
/// ([`Annotation::reply`]).
///
/// What it says of the page's other annotations they say of it: a window is written as the
/// one its [`Annotation::parent`] has, and is the parent's of an annotation that names
/// it. [`update`] says what it can name.
///
/// A link has to go somewhere, which an [`Annotation`] does not say: it is [`add_link`]
/// that adds one, and here its `/Dest` is missing.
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
    let _entry = editor.enter("annotate::add");
    if annotation.kind == AnnotationKind::Link {
        return Err(invalid(("Dest", Fault::Missing)));
    }
    put_on(editor, page, annotation)
}

fn put_on(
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
    whole(annotation)?;
    let (annotation, mut turned) = standing(annotation)?;
    let rect = placed_rect(editor, &annotation)?;

    let mut dict = Dict::new();
    dict.insert(Name::TYPE, Object::Name(editor.intern(b"Annot")));
    dict.insert(editor.intern(b"P"), Object::Ref(place));
    if let Some(rect) = &rect {
        dict.insert(editor.intern(b"Rect"), rect.clone());
    }
    let now = annotations::entries(editor, editor.text_version(), &annotation);
    let (mut dict, apart) = annotations::restated(editor, dict, &[], &now).map_err(invalid)?;
    if let Some(key) = editor.unfit_tie(place, &dict) {
        return Err(unfit(key));
    }
    can_stand(editor, &dict, turned.as_ref())?;
    let given = rect.is_some();
    place_new(editor, &annotation, given, &mut dict, turned.as_mut())?;
    let missing = turned.map_or(AnnotateError::NoPage, |_| no_look(Fault::Missing));
    let added = editor
        .add_annotation_stated(page, dict, turned)
        .ok_or(missing)?;
    apart.write(editor);
    editor.tie(added, &Dict::new());
    Ok(added)
}

/// That an annotation that is `dict` can stand `turned`: one that its `/Rect` places.
fn can_stand(
    editor: &DocumentEditor,
    dict: &Dict,
    turned: Option<&Turned>,
) -> Result<(), AnnotateError> {
    if turned.is_none_or(|turned| turned.can_stand(editor, dict)) {
        Ok(())
    } else {
        Err(no_look(Fault::NotAllowed))
    }
}

/// Places `dict`, which is what `annotation` says and has the `/Rect` that was `given`.
fn place_new(
    editor: &DocumentEditor,
    annotation: &Annotation,
    given: bool,
    dict: &mut Dict,
    turned: Option<&mut Turned>,
) -> Result<(), AnnotateError> {
    if given && annotation.kind != AnnotationKind::FreeText {
        return Ok(());
    }
    let placed = annot::place(editor, dict, turned);
    if given || placed {
        Ok(())
    } else {
        Err(invalid(("Rect", Fault::Missing)))
    }
}

/// `/Rect` as `annotation` gives it, its corners ordered (7.9.5); `None` for one of
/// zeros, which one that its own points place gives none by.
///
/// A reply is not shown by itself, and may have a rectangle of no width and no height,
/// which has no appearance (12.5.2): one that gives none is at the upper left corner of
/// what it answers.
fn placed_rect(
    editor: &DocumentEditor,
    annotation: &Annotation,
) -> Result<Option<Object>, AnnotateError> {
    let rect = |fault| invalid(("Rect", fault));
    let (x0, y0, x1, y1) = annotation.rect;
    let mut corners = [x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)];
    if ![x0, y0, x1, y1].iter().all(|side| side.is_finite()) {
        return Err(rect(Fault::NotFinite));
    }
    let answered = annotation.replies_to();
    if corners == [0.0; 4] {
        if annotation.is_placed_by_points() {
            return Ok(None);
        }
        let answered = answered.ok_or(rect(Fault::Missing))?;
        if let Some(Annotation { rect, .. }) = read(editor, answered) {
            corners = [rect.0, rect.3, rect.0, rect.3];
        }
    } else if (x0 == x1 || y0 == y1) && !(x0 == x1 && y0 == y1 && answered.is_some()) {
        return Err(rect(Fault::OutOfRange));
    }
    Ok(Some(Object::Array(
        corners.into_iter().map(Object::Real).collect(),
    )))
}

/// Puts `file` in the document (7.11.4), for an annotation to attach to its page: what it
/// answers with is what [`Annotation::file_attachment`] takes, and what the
/// [`crate::AnnotationPayload::FileAttachment`] of one that is to have another file is given.
///
/// [`EmbeddedFile::name`] is what the document's own files are filed by, which this one is
/// not among ([`DocumentEditor::attach_file`]), and is not read. A file that no annotation is
/// then given is nobody's, and a save that collects garbage leaves it out.
///
/// ```
/// use tinker_pdf::{annotate, Annotation, AnnotationPayload, Document, DocumentBuilder};
/// use tinker_pdf::{EmbeddedFile, FileChecksum, WriteOptions};
///
/// let mut builder = DocumentBuilder::new();
/// builder.add_page(612.0, 792.0, |_| {});
/// let mut editor = Document::open(builder.finish())?.editor();
///
/// let file = annotate::embed(
///     &mut editor,
///     &EmbeddedFile {
///         filename: "readings.csv".into(),
///         mime_type: Some("text/csv".into()),
///         data: b"day,level\n1,4.2\n".to_vec(),
///         ..EmbeddedFile::default()
///     },
/// )?;
/// let attached = Annotation::file_attachment((540.0, 700.0, 554.0, 720.0), file);
/// annotate::add(&mut editor, 0, &attached)?;
///
/// // And out of the file again.
/// let doc = Document::open(editor.save(&WriteOptions::default()))?;
/// let read = doc.page(0).expect("its page").annotations().remove(0);
/// let AnnotationPayload::FileAttachment { file: Some(file), .. } = read.payload else {
///     panic!("it attaches a file");
/// };
/// let stream = file.embedded.expect("the document carries it");
/// let read = doc.embedded_file_data(stream)?;
/// assert_eq!(read.data, b"day,level\n1,4.2\n");
/// assert_eq!(read.checksum, FileChecksum::Matches);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Errors
///
/// [`AttachError::MimeType`] and [`AttachError::Date`], and then nothing was written.
pub fn embed(editor: &mut DocumentEditor, file: &EmbeddedFile) -> Result<FileSpec, AttachError> {
    let _entry = editor.enter("annotate::embed");
    let stream = editor.embed_file(file)?;
    Ok(FileSpec {
        name: Some(file.filename.clone()),
        description: file.description.clone(),
        embedded: Some(stream),
    })
}

/// Changes the annotation `reference` names to `annotation`: what [`read`] or
/// [`on_page`] answered, with something of it said otherwise. An annotation its page
/// holds in place has no reference until [`reference_of`] gives it one.
///
/// What is the same is left as it stands: an entry the model does not hold, one that
/// could not be read, and one that is wrong and that nobody changed. What is said
/// otherwise is written as [`add`] writes it, and is held to the same tables; and what
/// a table requires cannot be cleared. What it is compared with is the annotation as this
/// editor has it now: one that was read before another edit of it — before it was given a
/// window, say — takes that back. A markup annotation can be made one of another
/// subtype by its [`Annotation::kind`] and [`Annotation::payload`], and then loses the
/// entries that were the old one's.
///
/// A [`Annotation::rect`] that is left alone is worked out again where the points, the
/// border, the endings, the caption or the callout change how far what is drawn goes, and
/// one of zeros as in [`add`]. One that is given to an annotation that is
/// [`Annotation::turned`] is filled as far as its box goes in it, turned as it is and in
/// the proportions it has.
///
/// The appearance is drawn again where something changed that it shows, and is what it
/// was where nothing did: an annotation that is moved whole ([`Annotation::move_by`]) is
/// drawn where it is by the one it had. A picture — of a stamp or a poster whoever made
/// the file drew — stays the picture it was, wherever the annotation goes and however
/// large it is, until a stamp is given another name. A widget's is of its field's value,
/// and stays too.
///
/// A window and the annotation it is of name each other. One that is given a window
/// ([`Annotation::popup`]) is written as that window's `/Parent`, and the other way
/// about; what is named has to be a window that is nobody else's, or a markup annotation
/// that has no other, on the same page. A window that nobody has any more goes, since one
/// "shall not appear alone" (12.5.6.14). What an annotation is said to answer
/// ([`Annotation::in_reply_to`]) is on its page, and is not itself nor what answers it;
/// and what it is grouped with answers nothing, since that is the primary of the group
/// (12.5.6.2). A group is not changed as one: whoever takes a user's move of any of it
/// moves each. A reply that is made a comment of its own is given a rectangle, if it had
/// none.
///
/// A file an annotation attaches is given another name, or another file's place ([`embed`]),
/// by a file specification of the annotation's own, which has what else the one before said
/// of the file, but for what was of its bytes. The one before, and the file, stay where
/// something else in the document has them, and are deleted where nothing has.
///
/// Rich text ([`Annotation::rich_text`]) that is left as it was where
/// [`Annotation::contents`] is given other words is of these too: each line of them is a
/// paragraph of it, in its default style. [`Annotation::modified`] is the caller's to set.
/// No flag refuses a change:
/// [`crate::AnnotationFlags::locked`] and the like are for whoever takes a user's.
///
/// # Errors
///
/// [`AnnotateError`], and then nothing was written.
pub fn update(
    editor: &mut DocumentEditor,
    reference: ObjRef,
    annotation: &Annotation,
) -> Result<(), AnnotateError> {
    let _entry = editor.enter("annotate::update");
    let before = there(editor, reference)?;
    let was = dictionary_of(editor, reference).ok_or(AnnotateError::NoAnnotation)?;
    whole(annotation)?;
    whole(&before)?;
    let annotation = &*reworded(editor, &before, annotation);
    let another = annotation.kind != before.kind;
    if another && !(annotation.kind.is_markup() && before.kind.is_markup()) {
        return Err(invalid(("Subtype", Fault::NotAllowed)));
    }

    let stood = appearance::turned(editor, &was);
    let as_it_stood = annotation.turned == before.turned;
    // Of one that is turned, zeros give no rectangle either, its box being given.
    let none = stood.is_some() && annotation.rect == (0.0, 0.0, 0.0, 0.0);
    // What was shown only with what it answered, and is now to be shown by itself.
    let (x0, y0, x1, y1) = annotation.rect;
    let nowhere =
        (x0, y0) == (x1, y1) && before.replies_to().is_some() && annotation.replies_to().is_none();
    let left_alone = as_it_stood && !nowhere && (none || annotation.rect == before.rect);
    let (annotation, mut turned) = match stood.filter(|_| as_it_stood) {
        Some(stands) if left_alone => (within(annotation, before.rect), Some(stands)),
        Some(stands) => {
            placed_rect(editor, annotation)?;
            let stands = filling(&stands, before.rect, annotation.rect);
            (within(annotation, sides(stands.around())), Some(stands))
        }
        None => standing(annotation)?,
    };
    let rect = if left_alone {
        None
    } else {
        placed_rect(editor, &annotation)?
    };

    let version = editor.text_version();
    let [said, says] = [&before, &*annotation].map(|a| annotations::entries(editor, version, a));
    let (mut dict, apart) =
        annotations::restated(editor, was.clone(), &said, &says).map_err(invalid)?;
    if let Some(key) = editor.unfit_change(reference, &was, &dict) {
        return Err(unfit(key));
    }
    // What a line or a polygon measures by is an entry no other kind has.
    let measures = matches!(
        annotation.kind,
        AnnotationKind::Line | AnnotationKind::Polygon | AnnotationKind::PolyLine
    );
    if another && !measures {
        annotations::remove(&mut dict, editor.intern(b"Measure"));
    }
    can_stand(editor, &dict, turned.as_ref())?;
    if left_alone {
        annot::place_again(editor, &was, stood.as_ref(), &mut dict, turned.as_mut());
    } else {
        let given = rect.is_some();
        if let Some(rect) = rect {
            dict.insert(editor.intern(b"Rect"), rect);
        }
        place_new(editor, &annotation, given, &mut dict, turned.as_mut())?;
    }
    if !editor.update_annotation(reference, dict, turned) {
        return Err(no_look(Fault::Missing));
    }
    apart.write(editor);
    editor.tie(reference, &was);
    editor.leave_files(reference, &was);
    Ok(())
}

/// Draws again each appearance of page `page`'s annotations that is out of date, and no
/// other, and returns the annotations they are of, in the order the page has them.
///
/// Everything in this module that changes an annotation sees to its appearance there and
/// then. One is out of date where the annotation has been changed by whoever writes its
/// objects ([`DocumentEditor::put`]) — its dictionary, or a border style, a colour or a
/// file it refers to — or was added so: where it asks for another appearance than the one
/// it has was drawn for, or was given for. What becomes of it is what [`update`] has
/// become of it: a picture that is still one of it stands. An annotation the file has
/// without an appearance has none after this either, until it is to show something else;
/// [`redraw`] gives it one. A second call draws nothing.
///
/// ```
/// # use tinker_pdf::{annotate, Annotation, Document, DocumentBuilder, Object};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(612.0, 792.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # annotate::add(&mut editor, 0, &Annotation::square((72.0, 500.0, 172.0, 600.0)))?;
/// # let circle = Annotation::circle((272.0, 500.0, 372.0, 600.0));
/// # let circle = annotate::add(&mut editor, 0, &circle)?;
/// // The circle on a page of two annotations is made red, entry by entry.
/// let red = Object::Array(vec![Object::Int(1), Object::Int(0), Object::Int(0)]);
/// editor.set_entry("/Root/Pages/Kids/0/Annots/1/C", red)?;
/// assert_eq!(annotate::refresh(&mut editor, 0)?, [circle]);
/// assert_eq!(annotate::refresh(&mut editor, 0)?, []);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Errors
///
/// [`AnnotateError::NoPage`].
pub fn refresh(editor: &mut DocumentEditor, page: u32) -> Result<Vec<ObjRef>, AnnotateError> {
    let _entry = editor.enter("annotate::refresh");
    editor
        .refresh_annotations(page)
        .ok_or(AnnotateError::NoPage)
}

/// Draws the appearance of the annotation `reference` names as [`add`] draws one, whether
/// or not the one it has is out of date, in the place of every one it has. It stands
/// turned as it did.
///
/// An annotation of a file whose maker left it to each reader how it looks:
///
/// ```
/// # use tinker_pdf::{annotate, Annotation, Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(612.0, 792.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # let mut square = Annotation::square((72.0, 500.0, 172.0, 600.0));
/// # square.colour = Some(vec![1.0, 0.0, 0.0]);
/// # let square = annotate::add(&mut editor, 0, &square)?;
/// # editor.remove_entry("/Root/Pages/Kids/0/Annots/0/AP")?;
/// let is_drawn = |editor: &_| {
///     annotate::read(editor, square).is_some_and(|square| square.has_appearance)
/// };
/// assert!(!is_drawn(&editor));
/// annotate::redraw(&mut editor, square)?;
/// assert!(is_drawn(&editor));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Errors
///
/// [`AnnotateError::NoAnnotation`]; and by `/AP` and [`Fault::Missing`] one that nothing
/// is drawn of: a widget, a link, a window, and one whose entries are malformed or leave
/// nothing to be seen. Then nothing was changed.
pub fn redraw(editor: &mut DocumentEditor, reference: ObjRef) -> Result<(), AnnotateError> {
    let _entry = editor.enter("annotate::redraw");
    there(editor, reference)?;
    if editor.redraw_annotation(reference) {
        Ok(())
    } else {
        Err(no_look(Fault::Missing))
    }
}

/// Has the annotation `reference` names shown by what `drawing` is of, as its appearance
/// of `kind`: always, or while it is in the state `state` ([`Annotation::appearance_state`])
/// where that is given.
///
/// `drawing` is a page of any document, this one's among them, and the picture is that
/// page as the list was recorded ([`crate::Page::display_list_with`]): its content, and
/// over it the annotations and with it the layers that are shown under the list's usage and
/// configuration, upright as the page is. It is text and paths where the page is, not
/// pixels, so a 3D annotation among them is shown by its normal appearance, without the
/// markups made for a view of it (13.6.6), as [`DocumentEditor::flatten_annotations`] has
/// it. 12.5.5 fits it to the annotation's rectangle, so one that is to keep the page's
/// proportions has a [`Annotation::rect`] of them, and turned as the annotation is turned.
/// A layer the list does not show is no part of the picture, and is in the file all the
/// same, in a layer nobody is shown ([`DocumentEditor::set_annotation_drawing`]).
///
/// It takes the place of the one there was; and one for a state that of one for every
/// state, and the other way about. An annotation that is in no state is put in the first
/// one it is given. The rollover and the down appearance stand beside a normal one, which
/// is drawn for an annotation that has none.
///
/// The picture stands for as long as it can be one of the annotation, as [`update`] says:
/// a square that is given another colour is drawn as a square again. A stamp's
/// ([`Annotation::stamp`]) stands whatever happens to it but another name.
///
/// A stamp that looks as a page of another document does, and otherwise while it is pointed at:
///
/// ```
/// # use tinker_pdf::{annotate, Annotation, AppearanceKind, Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(612.0, 792.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(120.0, 40.0, |page| page.fill_rect(0.0, 0.0, 120.0, 40.0, 0.5));
/// # builder.add_page(120.0, 40.0, |page| page.fill_rect(0.0, 0.0, 120.0, 40.0, 0.0));
/// # let seals = Document::open(builder.finish())?;
/// let stamp = Annotation::stamp((72.0, 700.0, 192.0, 740.0), "OurSeal");
/// let stamp = annotate::add(&mut editor, 0, &stamp)?;
/// for (page, kind) in [(0, AppearanceKind::Normal), (1, AppearanceKind::Rollover)] {
///     let drawing = seals.page(page).ok_or("no such seal")?.display_list();
///     annotate::set_appearance(&mut editor, stamp, kind, None, &drawing)?;
/// }
/// let read = annotate::read(&editor, stamp).ok_or("no stamp")?;
/// assert_eq!(read.appearances.len(), 2);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Errors
///
/// [`AnnotateError::NoAnnotation`]; `/Rect` of one that has no area; and by `/AP`, a
/// window, which has none (12.5.6.14), or a `state` that is no name
/// ([`Fault::NotAllowed`]), and a `kind` beside the normal one where there is none and
/// none is drawn, or a page of which something has not arrived ([`Fault::Missing`]). Then
/// nothing was changed.
pub fn set_appearance(
    editor: &mut DocumentEditor,
    reference: ObjRef,
    kind: AppearanceKind,
    state: Option<&str>,
    drawing: &DisplayList,
) -> Result<(), AnnotateError> {
    let _entry = editor.enter("annotate::set_appearance");
    let annotation = there(editor, reference)?;
    if annotation.kind == AnnotationKind::Popup {
        return Err(no_look(Fault::NotAllowed));
    }
    let (x0, y0, x1, y1) = annotation.rect;
    if x0 == x1 || y0 == y1 {
        return Err(invalid(("Rect", Fault::OutOfRange)));
    }
    let state = state_name(editor, reference, state)?;

    let page = drawing.page();
    let drawn = editor.if_whole(&page.doc, |editor| {
        let (usage, layers) = (drawing.usage(), drawing.layers());
        let op = page.operation(None, usage, layers, drawing.magnification());
        let layers = op.optional(&page.doc);
        let picture = PageDrawing {
            source: &page.doc,
            page: &page.inner,
            annotations: &annots::shown(&page.doc, &page.inner, &op),
            shows: &|object| layers.shows(&page.doc, object),
        };
        page.is_whole && editor.set_annotation_drawing(reference, kind, state.as_deref(), &picture)
    });
    match drawn {
        Ok(true) => Ok(()),
        _ => Err(no_look(Fault::Missing)),
    }
}

/// Takes from the annotation `reference` names its appearance of `kind`: the one for
/// `state`, or, for `None`, whatever it has of that kind. It is then shown by its normal
/// one while the pointer is over it, or presses it.
///
/// ```
/// # use tinker_pdf::annotate::{self, AnnotateError, Fault};
/// # use tinker_pdf::{Annotation, AppearanceKind, Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(120.0, 40.0, |page| page.fill_rect(0.0, 0.0, 120.0, 40.0, 0.5));
/// # let document = Document::open(builder.finish())?;
/// # let mut editor = document.editor();
/// # let stamp = Annotation::stamp((10.0, 10.0, 60.0, 30.0), "Approved");
/// # let stamp = annotate::add(&mut editor, 0, &stamp)?;
/// # let drawing = document.page(0).ok_or("no page")?.display_list();
/// # annotate::set_appearance(&mut editor, stamp, AppearanceKind::Rollover, None, &drawing)?;
/// // A stamp that looks otherwise while the pointer is over it is to do so no more.
/// annotate::remove_appearance(&mut editor, stamp, AppearanceKind::Rollover, None)?;
/// let read = annotate::read(&editor, stamp).ok_or("no stamp")?;
/// assert_eq!(read.appearances.len(), 1);
///
/// // The one that it is always shown by stays, since the table has it be there.
/// let last = annotate::remove_appearance(&mut editor, stamp, AppearanceKind::Normal, None);
/// assert_eq!(last, Err(AnnotateError::Invalid { key: "AP", fault: Fault::Missing }));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Errors
///
/// [`AnnotateError::NoAnnotation`]; and by `/AP`, a `state` that is no name
/// ([`Fault::NotAllowed`]), one the annotation does not have, and the last normal one,
/// which Table 168 requires ([`Fault::Missing`]): [`redraw`] draws another in its place.
/// Then nothing was changed.
pub fn remove_appearance(
    editor: &mut DocumentEditor,
    reference: ObjRef,
    kind: AppearanceKind,
    state: Option<&str>,
) -> Result<(), AnnotateError> {
    let _entry = editor.enter("annotate::remove_appearance");
    there(editor, reference)?;
    let state = state_name(editor, reference, state)?;
    if editor.remove_annotation_appearance(reference, kind, state.as_deref()) {
        Ok(())
    } else {
        Err(no_look(Fault::Missing))
    }
}

/// The annotation `reference` names.
fn there(editor: &DocumentEditor, reference: ObjRef) -> Result<Annotation, AnnotateError> {
    read(editor, reference)
        .filter(|annotation| annotation.kind != AnnotationKind::Unnamed)
        .ok_or(AnnotateError::NoAnnotation)
}

/// The name of the state `state` of the annotation `reference`: the one it has that reads
/// so ([`crate::AnnotationAppearance::state`]), whatever a producer spelled it in, and
/// else its characters in UTF-8 (7.3.5).
fn state_name(
    editor: &DocumentEditor,
    reference: ObjRef,
    state: Option<&str>,
) -> Result<Option<Vec<u8>>, AnnotateError> {
    let Some(state) = state else {
        return Ok(None);
    };
    if state.is_empty() || state.contains('\0') {
        return Err(no_look(Fault::NotAllowed));
    }
    let annotation = dictionary_of(editor, reference).unwrap_or_default();
    let appearances = editor.resolve_key(&annotation, editor.intern(b"AP"));
    for kind in AppearanceKind::ALL {
        let entry = appearances
            .as_dict()
            .and_then(|appearances| appearances.get(editor.intern(kind.key())))
            .filter(|entry| editor.stream_named(entry).is_none());
        let states = entry.map(|entry| editor.resolve(entry));
        let states = states.as_deref().and_then(Object::as_dict);
        for (name, _) in states.into_iter().flat_map(Dict::iter) {
            let name = editor.name_bytes(*name).unwrap_or_default();
            if String::from_utf8_lossy(&name) == state {
                return Ok(Some(name.to_vec()));
            }
        }
    }
    Ok(Some(state.as_bytes().to_vec()))
}

/// Removes the annotation `reference` names from its page and from the document, and with
/// it what is there only for it: the replies to it and the annotations grouped with it,
/// what answers those, and each one's pop-up window. Returns the objects they were, the
/// one that was asked for first; one that the page held in place goes with them, and was
/// none.
///
/// A reply, or a subordinate of a group, that is removed by itself leaves what it answered
/// and the others that do; a window leaves its annotation, which then has none. So whoever
/// takes a user's cut of any of a group removes its primary, which takes the rest with it.
/// A tagged document's structure tree loses its reference to each, and a file that only one
/// of them attached goes with it ([`crate::DocumentEditor::remove_annotation`]).
///
/// An annotation on another page that says it answers one of them, which Table 170 does
/// not have it do, is left as it is: what it refers to is then nothing, and it reads as a
/// comment of its own ([`Annotation::in_reply_to`]).
///
/// # Errors
///
/// [`AnnotateError::NoAnnotation`] where no page has it, and, for a form's widget, which
/// is its field's, `/Subtype` and [`Fault::Elsewhere`]; and then nothing was removed.
pub fn remove(
    editor: &mut DocumentEditor,
    reference: ObjRef,
) -> Result<Vec<ObjRef>, AnnotateError> {
    let _entry = editor.enter("annotate::remove");
    if read(editor, reference).is_some_and(|a| a.kind == AnnotationKind::Widget) {
        return Err(invalid(("Subtype", Fault::Elsewhere)));
    }
    editor
        .remove_annotation(reference)
        .ok_or(AnnotateError::NoAnnotation)
}

/// Removes annotations of several pages, or several of one: those at the places of its list
/// that `which` has for each page, counted as [`on_page`] counts them, each as [`remove`]
/// does. One that a page holds in place goes too, and an entry of a list that is no
/// annotation, which is only taken off it. A page, and the document, are read once however
/// many they are. Returns the places, in order, of all that left the list of each page:
/// those asked for, and what went with them.
///
/// Every note is taken off a document, and what people drew on it stays:
///
/// ```
/// # use std::collections::BTreeMap;
/// # use tinker_pdf::{annotate, Annotation, AnnotationKind, Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(612.0, 792.0, |_| {});
/// # builder.add_page(612.0, 792.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # let area = (72.0, 700.0, 92.0, 720.0);
/// # annotate::add(&mut editor, 0, &Annotation::square(area))?;
/// # let note = annotate::add(&mut editor, 0, &Annotation::text(area, "Check this."))?;
/// # annotate::add(&mut editor, 0, &Annotation::reply(note, "Done."))?;
/// # annotate::add(&mut editor, 1, &Annotation::text(area, "And this."))?;
/// let mut notes: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
/// for page in 0..editor.page_count() {
///     let list = annotate::on_page(&editor, page).ok_or("no page")?;
///     let is_note = |one: &Annotation| {
///         one.kind == AnnotationKind::Text && one.in_reply_to.is_none()
///     };
///     let places = list.annotations.iter().enumerate();
///     let of_notes = places.filter(|(_, one)| is_note(one)).map(|(place, _)| place);
///     notes.insert(page, of_notes.collect());
/// }
/// let gone = annotate::remove_from(&mut editor, &notes)?;
/// assert_eq!(gone[&0], [1, 2], "the answer went with what it answered");
/// assert_eq!(gone[&1], [0]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Errors
///
/// [`AnnotateError::NoPage`]; [`AnnotateError::NoAnnotation`] for a place a list does not
/// have; and, where one of them is a form's widget, `/Subtype` and [`Fault::Elsewhere`]. Then
/// nothing was removed.
pub fn remove_from(
    editor: &mut DocumentEditor,
    which: &BTreeMap<u32, Vec<usize>>,
) -> Result<BTreeMap<u32, Vec<usize>>, AnnotateError> {
    let _entry = editor.enter("annotate::remove_from");
    if let Some(gone) = editor.remove_annotations(which) {
        return Ok(gone);
    }
    let mut why = AnnotateError::NoAnnotation;
    for (page, places) in which {
        let page = editor.page_ref(*page).ok_or(AnnotateError::NoPage)?;
        let is_widget = |at: &usize| {
            let asked = annotations::of_page(editor, page, *at, 1).annotations;
            asked.iter().any(|one| one.kind == AnnotationKind::Widget)
        };
        if places.iter().any(is_widget) {
            why = invalid(("Subtype", Fault::Elsewhere));
        }
    }
    Err(why)
}

/// Adds `link` ([`Annotation::link`]) to page `page` as [`add`] does, going to `target`
/// as [`set_link_target`] has it, and returns it.
///
/// ```
/// # use tinker_pdf::{annotate, Annotation, DestKind, Document, DocumentBuilder, Target};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(612.0, 792.0, |_| {});
/// # builder.add_page(612.0, 792.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// // A line of a list of contents goes to the page it names.
/// let line = Annotation::link((72.0, 700.0, 540.0, 716.0));
/// annotate::add_link(&mut editor, 0, &line, &Target::Page { index: 1, view: DestKind::Fit })?;
/// let document = Document::open(editor.save(&Default::default()))?;
/// let links = document.page(0).ok_or("no page")?.links();
/// assert_eq!(links.len(), 1);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Errors
///
/// As [`add`] and [`set_link_target`], and then nothing was written.
pub fn add_link(
    editor: &mut DocumentEditor,
    page: u32,
    link: &Annotation,
    target: &Target,
) -> Result<ObjRef, AnnotateError> {
    let _entry = editor.enter("annotate::add_link");
    if link.kind != AnnotationKind::Link {
        return Err(unfit("Subtype"));
    }
    reached(editor, target)?;
    let added = put_on(editor, page, link)?;
    editor.set_link_target(added, target);
    Ok(added)
}

/// Has the link `reference` names go to `target` and nowhere else (12.5.6.5): a page and
/// a view of it, counted as this editor has the pages, a destination of the document's by
/// its name, or a URI, an IRI's the URI it stands for ([`uri_of`]). [`crate::Page::links`]
/// says where each goes. Everything else of a link — what it is over, its highlight, its
/// border — is [`update`]'s, and [`remove`] takes it away.
///
/// Every link of a page to a place that has moved goes to where it is now:
///
/// ```
/// # use tinker_pdf::{annotate, Annotation, AnnotationKind, Document, DocumentBuilder, Target};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(612.0, 792.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # let old = Target::Uri("http://old.example.com/terms".to_string());
/// # annotate::add_link(&mut editor, 0, &Annotation::link((72.0, 700.0, 172.0, 716.0)), &old)?;
/// let now = Target::Uri("https://example.com/terms".to_string());
/// for link in annotate::on_page(&editor, 0).ok_or("no page")?.annotations {
///     if let (AnnotationKind::Link, Some(reference)) = (&link.kind, link.reference) {
///         annotate::set_link_target(&mut editor, reference, &now)?;
///     }
/// }
/// let saved = editor.save(&Default::default());
/// assert!(saved.windows(25).any(|bytes| bytes == b"https://example.com/terms"));
/// assert!(!saved.windows(15).any(|bytes| bytes == b"old.example.com"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Errors
///
/// [`AnnotateError::NoAnnotation`]; [`AnnotateError::NoPage`] for a page there is not; and
/// by its entry what is no link (`/Subtype`), a view that is none or a name that no
/// destination has (`/Dest`), and what no URI stands for (`/A`). Then nothing was written.
pub fn set_link_target(
    editor: &mut DocumentEditor,
    reference: ObjRef,
    target: &Target,
) -> Result<(), AnnotateError> {
    let _entry = editor.enter("annotate::set_link_target");
    if there(editor, reference)?.kind != AnnotationKind::Link {
        return Err(unfit("Subtype"));
    }
    reached(editor, target)?;
    if editor.set_link_target(reference, target) {
        Ok(())
    } else {
        Err(AnnotateError::NoAnnotation)
    }
}

/// That `target` can be written and is somewhere.
fn reached(editor: &DocumentEditor, target: &Target) -> Result<(), AnnotateError> {
    match target {
        Target::Page { index, .. } if *index >= editor.page_count() => Err(AnnotateError::NoPage),
        Target::Page { view, .. } if !view.is_writable() => {
            Err(invalid(("Dest", Fault::OutOfRange)))
        }
        Target::Named(name) if !editor.has_named_destination(name) => {
            Err(invalid(("Dest", Fault::Missing)))
        }
        Target::Uri(iri) if uri_of(iri).is_none() => Err(unfit("A")),
        _ => Ok(()),
    }
}

/// `annotation` as it is to be written over the one that was `before`: with a rich text of its
/// contents (12.7.3.4), where they are given other words than the one it is left with has.
fn reworded<'a>(
    editor: &DocumentEditor,
    before: &Annotation,
    annotation: &'a Annotation,
) -> Cow<'a, Annotation> {
    let is_left =
        annotation.contents != before.contents && annotation.rich_text == before.rich_text;
    let markup = match annotation.rich_text.as_ref().filter(|_| is_left) {
        None => return Cow::Borrowed(annotation),
        Some(RichText::Text(markup)) => Cow::Borrowed(markup),
        Some(RichText::Stream(stream)) => {
            let text = editor.stream_decoded(*stream).unwrap_or_default();
            Cow::Owned(tinker_pdf_cos::decode_text_string(&text))
        }
    };
    let contents = annotation.contents.as_deref().unwrap_or_default();
    let has_them = {
        let said = rich_words::plain_text(&markup, &XmlLimits::DEFAULT);
        said.split_whitespace().eq(contents.split_whitespace())
    };
    if has_them {
        return Cow::Borrowed(annotation);
    }
    let anew = appearance::rich_text_of(contents, editor.text_version());
    Cow::Owned(Annotation {
        rich_text: (!contents.is_empty()).then_some(RichText::Text(anew)),
        ..annotation.clone()
    })
}

/// `annotation` in `rect`.
fn within(annotation: &Annotation, rect: (f64, f64, f64, f64)) -> Cow<'_, Annotation> {
    Cow::Owned(Annotation {
        rect,
        ..annotation.clone()
    })
}

/// The box of what `stands` turned in the rectangle `was` where that is to be `rect`: in
/// the middle of it, and as large as it goes in it turned as it is, in its own
/// proportions.
fn filling(stands: &Turned, was: (f64, f64, f64, f64), rect: (f64, f64, f64, f64)) -> Turned {
    let size = |(x0, y0, x1, y1): (f64, f64, f64, f64)| ((x1 - x0).abs(), (y1 - y0).abs());
    let ((from_wide, from_high), (wide, high)) = (size(was), size(rect));
    let scale = (wide / from_wide).min(high / from_high);
    // One that is moved is as large as it was, whatever subtracting its sides rounds to.
    let scale = if (scale - 1.0).abs() < 1e-9 {
        1.0
    } else {
        scale
    };
    let (x, y) = ((rect.0 + rect.2) / 2.0, (rect.1 + rect.3) / 2.0);
    let across = stands.rect.width() * scale / 2.0;
    let up = stands.rect.height() * scale / 2.0;
    Turned {
        rect: Rect {
            x0: x - across,
            y0: y - up,
            x1: x + across,
            y1: y + up,
        },
        ..*stands
    }
}

/// The dictionary `reference` names, or refers to one that does.
fn dictionary_of(editor: &DocumentEditor, reference: ObjRef) -> Option<Dict> {
    let object = Object::Ref(reference);
    if editor.stream_named(&object).is_some() {
        return None;
    }
    editor.resolve(&object).as_dict().cloned()
}

/// What refers to annotation `index` of page `page`, counted as [`on_page`] lists them,
/// so that it can be changed: its [`Annotation::reference`], or for one the page holds
/// in place an object it is made here (7.3.10), which changes nothing it says.
///
/// `None`, with nothing changed, for a page or an annotation there is not, and for an
/// entry of the list that is no dictionary.
///
/// An annotation that its page holds in place, which is changed all the same:
///
/// ```
/// # use tinker_pdf::{annotate, Annotation, Dict, Document, DocumentBuilder, Name, Object};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(612.0, 792.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # let area = [72, 700, 92, 720].map(Object::Int).to_vec();
/// # let entries = [
/// #     (Name::SUBTYPE, Object::Name(editor.intern(b"Text"))),
/// #     (editor.intern(b"Rect"), Object::Array(area)),
/// # ];
/// # let held = Object::Array(vec![Object::Dict(Dict::from_entries(entries))]);
/// # editor.set_entry("/Root/Pages/Kids/0/Annots", held)?;
/// let mut note = annotate::on_page(&editor, 0).ok_or("no page")?.annotations.remove(0);
/// assert_eq!(note.reference, None);
/// let reference = annotate::reference_of(&mut editor, 0, 0).ok_or("no note")?;
/// note.contents = Some("Check this.".to_string());
/// annotate::update(&mut editor, reference, &note)?;
/// let read = annotate::on_page(&editor, 0).ok_or("no page")?.annotations.remove(0);
/// assert_eq!((read.reference, read.contents), (Some(reference), note.contents));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn reference_of(editor: &mut DocumentEditor, page: u32, index: usize) -> Option<ObjRef> {
    let _entry = editor.enter("annotate::reference_of");
    editor.annotation_object(page, index)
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
///
/// ```
/// # use tinker_pdf::{annotate, Annotation, Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(612.0, 792.0, |_| {});
/// # let document = Document::open(builder.finish())?;
/// let mut editor = document.editor();
/// let note = Annotation::text((72.0, 700.0, 92.0, 720.0), "Check this.");
/// annotate::add(&mut editor, 0, &note)?;
/// // The editor has it; the document that is being edited is as it was.
/// let list = annotate::on_page(&editor, 0).ok_or("no page")?;
/// assert_eq!(list.annotations[0].contents.as_deref(), Some("Check this."));
/// assert!(document.page(0).ok_or("no page")?.annotations().is_empty());
/// assert!(annotate::on_page(&editor, 1).is_none());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[must_use]
pub fn on_page(editor: &DocumentEditor, page: u32) -> Option<AnnotationList> {
    on_page_from(editor, page, 0)
}

/// [`on_page`] from the annotation at `first` of the page's list on, counted from zero:
/// [`crate::Page::annotations_from`] of a document that is being edited.
///
/// ```
/// # use tinker_pdf::{annotate, Annotation, Document, DocumentBuilder, Object};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(612.0, 792.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # let note = Annotation::text((72.0, 700.0, 92.0, 720.0), "Check this.");
/// # let note = annotate::add(&mut editor, 0, &note)?;
/// # editor.set_entry("/Root/Pages/Kids/0/Annots", Object::Array(vec![Object::Ref(note); 4100]))?;
/// // The four that are past what one listing reads.
/// let list = annotate::on_page(&editor, 0).ok_or("no page")?;
/// assert_eq!(list.dropped, 4);
/// let rest = annotate::on_page_from(&editor, 0, list.annotations.len()).ok_or("no page")?;
/// assert_eq!((rest.annotations.len(), rest.dropped), (4, 0));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[must_use]
pub fn on_page_from(editor: &DocumentEditor, page: u32, first: usize) -> Option<AnnotationList> {
    let page = editor.page_ref(page)?;
    Some(annotations::of_page(editor, page, first, MAX_ANNOTS))
}
