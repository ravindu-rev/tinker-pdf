//! Making annotations, reading them and changing them over a [`DocumentEditor`] (ISO
//! 32000-1 12.5).
//!
//! Feature documentation: `docs/features/editing.md`.
//!
//! An annotation is an [`Annotation`], the type [`crate::Page::annotations`] answers
//! with: made by the constructor of its subtype, its other entries set through its
//! fields, and written by [`add`] with the appearance its entries describe. [`update`]
//! writes one that was read and changed over the one it was. What is written is what the
//! tables of 12.5 allow — a number out of its range, a name no table lists, a reference
//! to nothing is an [`AnnotateError`] that names the entry, and then nothing is written
//! at all.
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
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use std::borrow::Cow;

use tinker_pdf_cos::appearance::{self, Turned};
use tinker_pdf_cos::edit::annot;
use tinker_pdf_cos::{Dict, DocumentEditor, Name, ObjRef, Object, Rect, Resolve};

use crate::annotations::{self, sides, Annotation, AnnotationKind, AnnotationList};

/// Why an annotation was not written. Nothing of it was.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum AnnotateError {
    /// The document has no such page.
    NoPage,
    /// What is to be changed is no annotation: a reference to nothing, or to something
    /// without a `/Subtype`, which 12.5.2 requires of one.
    NoAnnotation,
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

/// `/AP`, where an annotation cannot stand turned: what turns one is its appearance's
/// matrix.
fn no_turn(fault: Fault) -> AnnotateError {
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
/// read: it is written with the rectangle round the box as it stands.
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
    whole(annotation)?;
    let (annotation, mut turned) = standing(annotation)?;
    let rect = placed_rect(&annotation)?;

    let mut dict = Dict::new();
    dict.insert(Name::TYPE, Object::Name(editor.intern(b"Annot")));
    dict.insert(editor.intern(b"P"), Object::Ref(place));
    if let Some(rect) = &rect {
        dict.insert(editor.intern(b"Rect"), rect.clone());
    }
    let now = annotations::entries(editor, editor.text_version(), &annotation);
    let (mut dict, apart) = annotations::restated(editor, dict, &[], &now).map_err(invalid)?;
    can_stand(editor, &dict, turned.as_ref())?;
    let given = rect.is_some();
    place_new(editor, &annotation, given, &mut dict, turned.as_mut())?;
    let missing = turned.map_or(AnnotateError::NoPage, |_| no_turn(Fault::Missing));
    let added = editor
        .add_annotation_stated(page, dict, turned)
        .ok_or(missing)?;
    apart.write(editor);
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
        Err(no_turn(Fault::NotAllowed))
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
fn placed_rect(annotation: &Annotation) -> Result<Option<Object>, AnnotateError> {
    let rect = |fault| invalid(("Rect", fault));
    let (x0, y0, x1, y1) = annotation.rect;
    let corners = [x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)];
    if ![x0, y0, x1, y1].iter().all(|side| side.is_finite()) {
        return Err(rect(Fault::NotFinite));
    }
    if corners == [0.0; 4] {
        return if annotation.is_placed_by_points() {
            Ok(None)
        } else {
            Err(rect(Fault::Missing))
        };
    }
    if x0 == x1 || y0 == y1 {
        return Err(rect(Fault::OutOfRange));
    }
    Ok(Some(Object::Array(
        corners.into_iter().map(Object::Real).collect(),
    )))
}

/// Changes the annotation `reference` names to `annotation`: what [`read`] or
/// [`on_page`] answered, with something of it said otherwise. An annotation its page
/// holds in place has no reference until [`reference_of`] gives it one.
///
/// What is the same is left as it stands: an entry the model does not hold, one that
/// could not be read, and one that is wrong and that nobody changed. What is said
/// otherwise is written as [`add`] writes it, and is held to the same tables; and what
/// a table requires cannot be cleared. A markup annotation can be made one of another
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
/// Rich text ([`Annotation::rich_text`]) that says something else than
/// [`Annotation::contents`] is the caller's to change with it, and
/// [`Annotation::modified`] is the caller's to set. No flag refuses a change:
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
    let before = read(editor, reference).filter(|a| a.kind != AnnotationKind::Unnamed);
    let (Some(before), Some(was)) = (before, dictionary_of(editor, reference)) else {
        return Err(AnnotateError::NoAnnotation);
    };
    whole(annotation)?;
    whole(&before)?;
    let another = annotation.kind != before.kind;
    if another && !(annotation.kind.is_markup() && before.kind.is_markup()) {
        return Err(invalid(("Subtype", Fault::NotAllowed)));
    }

    let stood = appearance::turned(editor, &was);
    let as_it_stood = annotation.turned == before.turned;
    // Of one that is turned, zeros give no rectangle either, its box being given.
    let none = stood.is_some() && annotation.rect == (0.0, 0.0, 0.0, 0.0);
    let left_alone = as_it_stood && (none || annotation.rect == before.rect);
    let (annotation, mut turned) = match stood.filter(|_| as_it_stood) {
        Some(stands) if left_alone => (within(annotation, before.rect), Some(stands)),
        Some(stands) => {
            placed_rect(annotation)?;
            let stands = filling(&stands, before.rect, annotation.rect);
            (within(annotation, sides(stands.around())), Some(stands))
        }
        None => standing(annotation)?,
    };
    let rect = if left_alone {
        None
    } else {
        placed_rect(&annotation)?
    };

    let version = editor.text_version();
    let [said, says] = [&before, &*annotation].map(|a| annotations::entries(editor, version, a));
    let (mut dict, apart) =
        annotations::restated(editor, was.clone(), &said, &says).map_err(invalid)?;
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
        return Err(no_turn(Fault::Missing));
    }
    apart.write(editor);
    Ok(())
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
pub fn reference_of(editor: &mut DocumentEditor, page: u32, index: usize) -> Option<ObjRef> {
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
#[must_use]
pub fn on_page(editor: &DocumentEditor, page: u32) -> Option<AnnotationList> {
    let page = editor.page_ref(page)?;
    Some(annotations::of_page(editor, page))
}
