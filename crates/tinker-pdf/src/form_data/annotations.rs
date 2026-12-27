//! The annotations of a document in a file of form data, and those of a file in a document
//! (12.7.7.3.4).
//!
//! Feature documentation: `docs/features/forms.md`, *Exchanging annotations*.
//!
//! There is one model, [`AnnotationData`], and it is a file: one that [`mod@write`] made,
//! whichever way its annotations came. [`gather`] says which go along, of a document or of a file
//! that somebody else wrote, and [`source`] what they do not take with them; so nothing that a
//! file is not to have gets into one, and nothing gets out of one that was put there all the
//! same. [`delta`] says which of a document are not as an earlier revision has them, and
//! [`import`] puts those of a file into a document. A whole file ([`super::FdfFile`]) has them
//! as this model too.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use tinker_pdf_cos::{
    CosDocument, DocumentEditor, ObjRef, Object, OpenError, Resolve, RevisionError,
};

use self::delta::Delta;
use self::gather::{Gathered, Which};
use self::source::Source;
use self::write::Written;
use super::encrypted::opened;
use super::{Beside, FormData, FormDataError, MAX_FORM_DATA_BYTES};
use crate::annotations::{self, Annotation, AnnotationKind, Annots, Read, MAX_ANNOTATION_BYTES};
use crate::glyph_match::locked;

mod delta;
mod gather;
mod import;
mod names;
mod source;
mod write;

pub use self::import::{
    import_annotations, AnnotationImport, ImportOutcome, ImportedAnnotation, KnownAnnotations,
};

/// What each entry of a list of annotations costs that is gone through, whatever it is.
const LISTED: usize = 1 << 4;

/// What each object costs that is looked at to say what another is called.
const LOOKED_AT: usize = size_of::<Object>();

/// Annotations as a file of form data has them: those of a document that
/// [`export_annotations`] took out of it, or those of a file that [`read_fdf_annotations`]
/// read.
///
/// An FDF file may have the annotations of Table 169 but links, movies, widgets, printer's
/// marks, screens and trap networks, so there is none of those here. Each has with it all that
/// it reaches: what it looks like, the pop-up window it is read in, a file, a sound, a picture,
/// the layer it is on. It has nothing of the pages, the fields and the structure tree of its
/// document.
///
/// The comments of a file, read before any of them is put anywhere:
///
/// ```
/// # use tinker_pdf::form_data::{self, AnnotationData, AnnotationExport};
/// # use tinker_pdf::{Annotation, Document, DocumentBuilder, annotate};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let original = Document::open(builder.finish())?;
/// # let mut reviewed = original.editor();
/// # let place = (20.0, 60.0, 40.0, 80.0);
/// # let note = annotate::add(&mut reviewed, 0, &Annotation::text(place, "Is this so?"))?;
/// # annotate::add(&mut reviewed, 1, &Annotation::stamp(place, "Draft"))?;
/// # let exported = form_data::export_annotations(&reviewed, &AnnotationExport::default())?;
/// let file: Vec<u8> = exported.data.to_fdf();
/// let mut data: AnnotationData = form_data::read_fdf_annotations(&file)?;
/// assert_eq!((data.len(), data.is_empty(), data.refused().len()), (2, false, 0));
/// let said: Vec<_> = data.annotations().map(|one| (one.page, one.annotation.contents)).collect();
/// assert_eq!(said[0], (0, Some("Is this so?".to_string())));
/// // Of a file that came from somebody else, without what any of them would do.
/// data.remove_actions();
/// assert!(data.annotations().all(|one| !one.acts));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone)]
pub struct AnnotationData {
    /// The file that [`mod@write`] made of them.
    file: Arc<CosDocument>,
    items: Vec<Kept>,
    refused: Vec<RefusedAnnotation>,
    /// The numbers of the objects that lead to a page by its number, each with the place of the
    /// first annotation that reaches it.
    paged: BTreeMap<u32, usize>,
    layers: Vec<ObjRef>,
}

/// An annotation of a file.
#[derive(Clone, Debug)]
struct Kept {
    /// The object that it is there.
    own: ObjRef,
    page: u32,
    /// Its place in the list that it was read from, or `None` for a window that was on none.
    index: Option<usize>,
    kind: AnnotationKind,
    /// The place among them all of the annotation that a window is of.
    owner: Option<usize>,
    /// Whether anything that another reaches names it.
    is_named: bool,
    is_cut: bool,
    acts: bool,
}

/// An annotation that did not go along, and why not.
///
/// ```
/// # use tinker_pdf::form_data::{self, AnnotationRefusal, RefusedAnnotation};
/// # use tinker_pdf::AnnotationKind;
/// // A file that has a comment on no page.
/// let file = b"%FDF-1.2
/// 1 0 obj
/// << /FDF << /Annots [<< /Subtype /Text /Rect [0 0 20 20] /Contents (Where?) >>] >> >>
/// endobj
/// trailer
/// << /Root 1 0 R >>
/// %%EOF";
/// let data = form_data::read_fdf_annotations(file)?;
/// let refused: &RefusedAnnotation = &data.refused()[0];
/// assert_eq!((refused.index, refused.page), (0, None));
/// assert_eq!((&refused.kind, refused.why), (&AnnotationKind::Text, AnnotationRefusal::NoPage));
/// # Ok::<(), form_data::FormDataError>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct RefusedAnnotation {
    /// Its page, counted from zero: the document's, or the one that its file says (Table 251),
    /// `None` where that says none.
    pub page: Option<u32>,
    /// Its place in the list of its page, or in the one of its file.
    pub index: usize,
    /// What it is.
    pub kind: AnnotationKind,
    /// Why it did not go along.
    pub why: AnnotationRefusal,
}

/// Why an annotation is not in the file that is written of a document, or did not get out of a
/// file and into one.
///
/// ```
/// # use tinker_pdf::form_data::{self, AnnotationExport, AnnotationRefusal};
/// # use tinker_pdf::{Annotation, Document, DocumentBuilder, Target, annotate};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let original = Document::open(builder.finish())?;
/// # let mut reviewed = original.editor();
/// # let place = (20.0, 60.0, 40.0, 80.0);
/// # let note = annotate::add(&mut reviewed, 0, &Annotation::text(place, "Is this so?"))?;
/// # annotate::add(&mut reviewed, 1, &Annotation::stamp(place, "Draft"))?;
/// # let target = Target::Uri("https://example.com/".to_string());
/// # annotate::add_link(&mut reviewed, 0, &Annotation::link(place), &target)?;
/// // A page has a link too, of which no such file may have any.
/// let left = form_data::export_annotations(&reviewed, &AnnotationExport::default())?.left;
/// let why: Vec<AnnotationRefusal> = left.iter().map(|one| one.why).collect();
/// assert_eq!(why, [AnnotationRefusal::Subtype]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum AnnotationRefusal {
    /// There is none at the place that was asked for.
    ///
    /// Remedy: ask for an annotation that `Page::annotations` lists.
    NotThere,
    /// What the list has in its place is no dictionary.
    ///
    /// Remedy: repair the document first (`Document::repaired`), or leave that
    /// one out.
    Unreadable,
    /// An FDF file may have none of its kind (Table 243).
    ///
    /// Remedy: leave it out: no FDF file has one. Take it along with its page,
    /// by `DocumentEditor::import_page`.
    Subtype,
    /// It was listed before: an annotation is on one page (12.5.2), and there once.
    ///
    /// Remedy: none is needed: it is in the file once.
    Listed,
    /// It is a pop-up window of nothing, or of an annotation that did not go along, and does not
    /// appear alone (12.5.6.14).
    ///
    /// Remedy: take the annotation along that the window is of.
    Window,
    /// The file does not say which page it is on.
    ///
    /// Remedy: have the program that made the file say the page.
    NoPage,
    /// The document does not have the page that it is on, or that this goes to.
    ///
    /// Remedy: put the annotation on a page that the document has with
    /// `form_data::AnnotationImport::pages`.
    NoSuchPage,
    /// The page that it is on goes nowhere in the document ([`AnnotationImport::pages`]).
    ///
    /// Remedy: name a page for it in `form_data::AnnotationImport::pages`.
    Nowhere,
}

impl core::fmt::Display for AnnotationRefusal {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            AnnotationRefusal::NotThere => "there is no such annotation",
            AnnotationRefusal::Unreadable => "it is no dictionary",
            AnnotationRefusal::Subtype => "an FDF file may have none of its kind",
            AnnotationRefusal::Listed => "it is listed before",
            AnnotationRefusal::Window => "it is a window of no annotation that goes along",
            AnnotationRefusal::NoPage => "the file does not say which page it is on",
            AnnotationRefusal::NoSuchPage => "the document has no such page",
            AnnotationRefusal::Nowhere => "the page it is on goes nowhere",
        })
    }
}

/// Which annotations [`export_annotations`] takes out of a document: all of them, unless a field
/// says otherwise.
///
/// ```
/// # use std::collections::BTreeMap;
/// # use tinker_pdf::form_data::{self, AnnotationExport};
/// # use tinker_pdf::{Annotation, Document, DocumentBuilder, annotate};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let original = Document::open(builder.finish())?;
/// # let mut reviewed = original.editor();
/// # let place = (20.0, 60.0, 40.0, 80.0);
/// # let note = annotate::add(&mut reviewed, 0, &Annotation::text(place, "Is this so?"))?;
/// # annotate::add(&mut reviewed, 1, &Annotation::stamp(place, "Draft"))?;
/// // The first comment on the second page, and nothing else.
/// let places = Some(BTreeMap::from([(1, vec![0])]));
/// let one = AnnotationExport { places, ..AnnotationExport::default() };
/// let exported = form_data::export_annotations(&reviewed, &one)?;
/// assert_eq!(exported.data.annotations().map(|one| one.page).collect::<Vec<_>>(), [1]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AnnotationExport {
    /// Those at these places of the lists of these pages, both counted from zero.
    pub places: Option<BTreeMap<u32, Vec<usize>>>,
    /// Those that this revision of the document does not have, or has otherwise, and what answers
    /// one that is gone since, which leaves with that. It is numbered as
    /// [`crate::Document::at_revision`] has it, and what an editor has not saved yet came after
    /// them all.
    pub since: Option<u32>,
}

/// The annotations that [`export_annotations`] took out of a document.
///
/// What became of the comments since a document was last saved, for somebody who has it as it was:
///
/// ```
/// # use tinker_pdf::form_data::{self, AnnotationExport, ExportedAnnotations};
/// # use tinker_pdf::{Annotation, Document, DocumentBuilder, WriteMode, WriteOptions, annotate};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let original = Document::open(builder.finish())?;
/// # let mut reviewed = original.editor();
/// # let place = (20.0, 60.0, 40.0, 80.0);
/// # let note = annotate::add(&mut reviewed, 0, &Annotation::text(place, "Is this so?"))?;
/// # annotate::add(&mut reviewed, 1, &Annotation::stamp(place, "Draft"))?;
/// # let saved = Document::open(reviewed.save(&WriteOptions::default()))?;
/// # let mut editor = saved.editor();
/// # let note = saved.pages()[0].annotations()[0].reference.ok_or("held in the page")?;
/// annotate::remove(&mut editor, note)?;
/// annotate::add(&mut editor, 1, &Annotation::text(place, "And this?"))?;
/// let since = AnnotationExport { since: Some(1), ..AnnotationExport::default() };
/// let ExportedAnnotations { data, removed, .. } =
///     form_data::export_annotations(&editor, &since)?;
/// assert_eq!(data.len(), 1);
/// assert_eq!(removed[&0], [0], "the first of the first page is gone, which no file says");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct ExportedAnnotations {
    /// They as a file has them.
    pub data: AnnotationData,
    /// Those that were asked for and are not among them.
    pub left: Vec<RefusedAnnotation>,
    /// Those that name something of their document which the file does not say, by their pages
    /// and places: an action that is about an annotation that stayed behind, a reply to nothing.
    pub cut: Vec<(u32, usize)>,
    /// Those that are gone since [`AnnotationExport::since`], which no file can say, by the pages
    /// of that revision and their places there: what [`crate::annotate::remove_from`] takes off
    /// it. There are only such as a file may have, and among them those that an import would take
    /// for others now, by their names, their kinds, who made them or when, which are new as well.
    pub removed: BTreeMap<u32, Vec<usize>>,
}

/// An annotation that a file has: what [`AnnotationData::annotations`] goes through.
///
/// ```
/// # use tinker_pdf::form_data::{self, AnnotationExport, ExchangedAnnotation};
/// # use tinker_pdf::{Annotation, Document, DocumentBuilder, annotate};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let original = Document::open(builder.finish())?;
/// # let mut reviewed = original.editor();
/// # let place = (20.0, 60.0, 40.0, 80.0);
/// # let note = annotate::add(&mut reviewed, 0, &Annotation::text(place, "Is this so?"))?;
/// # annotate::add(&mut reviewed, 1, &Annotation::stamp(place, "Draft"))?;
/// # let mut asked = annotate::read(&reviewed, note).ok_or("no note")?;
/// # asked.unique_name = Some("q1".to_string());
/// # annotate::update(&mut reviewed, note, &asked)?;
/// # annotate::add(&mut reviewed, 0, &Annotation::reply(note, "It is."))?;
/// # let exported = form_data::export_annotations(&reviewed, &AnnotationExport::default())?;
/// // A file says what a comment answers by the name of that.
/// let answers: Vec<ExchangedAnnotation> =
///     exported.data.annotations().filter(|one| one.answers.is_some()).collect();
/// assert_eq!(answers[0].answers.as_deref(), Some("q1"));
/// assert_eq!((answers[0].page, answers[0].acts), (0, false));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct ExchangedAnnotation {
    /// Its place in the list of the file, or `None` for a pop-up window that the file has and does
    /// not list.
    pub index: Option<usize>,
    /// The page it is on, counted from zero.
    pub page: u32,
    /// What it says. What it refers to is of the file that [`AnnotationData::to_fdf`] writes.
    pub annotation: Annotation,
    /// The name of the annotation that it answers, which an FDF file has in the place of a
    /// reference (Table 170).
    pub answers: Option<String>,
    /// Whether it named something that is not to be had out of a file, and does no more.
    pub is_cut: bool,
    /// Whether it does something: it has an action, or artwork that a script is run for.
    /// [`AnnotationData::remove_actions`] has it do nothing.
    pub acts: bool,
}

/// Takes annotations out of the document that `editor` has, as it is now, for a file of form data
/// (12.7.7).
///
/// Each keeps what it says, entry by entry, and takes along all that it reaches. Its page is said
/// by number and what it answers by name, as a file has them; and so is what its actions are
/// about: the page that one leads to, the fields that one sends, resets or hides, an article, a
/// movie. What has no such name there is left out ([`ExportedAnnotations::cut`]).
///
/// The document is read as it is opened, so the file of an encrypted one has its annotations in
/// the clear.
///
/// With [`AnnotationExport::since`] a file has what became of the annotations since a revision of
/// the document: those that are new, and those of which anything was changed, their looks, their
/// windows and all else that they reach among it. What was taken out is told
/// ([`ExportedAnnotations::removed`]). Once that is taken out of that revision as well,
/// [`import_annotations`] with [`KnownAnnotations::Replace`] makes the annotations of it those of
/// the document. An annotation is the one that the revision has by the same name, if the same user
/// made it at the same time, and where it has no name the same object, or one that says the same.
///
/// ```
/// # use tinker_pdf::{annotate, Annotation, Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let pdf = builder.finish();
/// use tinker_pdf::form_data::{self, AnnotationExport, AnnotationImport};
///
/// let mut reviewed = Document::open(pdf.clone())?.editor();
/// annotate::add(&mut reviewed, 0, &Annotation::text((20.0, 60.0, 40.0, 80.0), "Is this so?"))?;
/// let exported = form_data::export_annotations(&reviewed, &AnnotationExport::default())?;
/// let file = exported.data.to_fdf();
///
/// let mut original = Document::open(pdf)?.editor();
/// let data = form_data::read_fdf_annotations(&file)?;
/// form_data::import_annotations(&mut original, &data, &AnnotationImport::default())?;
/// let page = annotate::on_page(&original, 0).ok_or("the page is there")?;
/// assert_eq!(page.annotations[0].contents.as_deref(), Some("Is this so?"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Errors
///
/// [`FormDataError::Locked`] for a document that no password has opened,
/// [`FormDataError::Unreadable`] for one that something of has not arrived,
/// [`FormDataError::NoSuchRevision`], and [`FormDataError::TooLarge`] where the lists of its pages
/// and the names in them come to more than [`MAX_FORM_DATA_BYTES`], or where its annotations lead
/// to the same objects so often that they cannot all be compared with those of the revision.
pub fn export_annotations(
    editor: &DocumentEditor,
    which: &AnnotationExport,
) -> Result<ExportedAnnotations, FormDataError> {
    let mut beside = Beside::default();
    let delta = which.since.map(|since| changes_since(editor, since));
    let mut delta = delta.transpose()?;
    let places = delta.as_ref().map(|it| it.places(which.places.as_ref()));
    let places = places.as_ref().or(which.places.as_ref());
    let places = places.map_or(Which::All, Which::At);
    let called = (delta.as_mut()).map(|delta| std::mem::take(&mut delta.called));
    let called = called.unwrap_or_default();
    let (gathered, written) = write_annotations(editor, places, called, &mut beside)?;
    let items = gathered.items.iter().zip(&written.items);
    let cut = items.filter(|(_, written)| written.is_cut);
    let cut = cut.filter_map(|(item, _)| {
        let owner = item.owner.and_then(|owner| gathered.items.get(owner));
        Some((item.page, item.index.or_else(|| owner?.index)?))
    });
    let cut = cut.collect();
    let mut data = AnnotationData::of(&gathered, &written, beside)?;
    // As whoever reads the file finds them.
    for (index, item) in data.items.iter_mut().enumerate() {
        item.index = Some(index);
    }
    Ok(ExportedAnnotations {
        data,
        left: gathered.left,
        cut,
        removed: delta.unwrap_or_default().removed,
    })
}

/// Writes the markup annotations (12.5.6.2) of the document that `editor` has into `beside`, as
/// [`export_annotations`] takes them out of it, or those of them that the user called `by` made.
pub(crate) fn write_markup(
    editor: &DocumentEditor,
    by: Option<&str>,
    beside: &mut Beside,
) -> Result<(), FormDataError> {
    let before = beside.entries.len();
    let (gathered, _) = write_annotations(editor, Which::Markup(by), HashMap::new(), beside)?;
    if gathered.items.is_empty() {
        // An empty list says what none does.
        beside.entries.truncate(before);
    }
    Ok(())
}

/// Whether [`write_markup`] has anything to write of the document that `editor` has.
pub(crate) fn has_markup(editor: &DocumentEditor) -> Result<bool, FormDataError> {
    read_whole(editor, || {
        let mut source = Source::document(editor);
        let gathered = Gathered::of_document(&mut source, Which::Markup(None))?;
        Ok(!gathered.items.is_empty())
    })
}

/// Writes the annotations of the document that `editor` has which `which` means into `beside`.
/// Those that `called` has are called that there, by their pages and places.
fn write_annotations(
    editor: &DocumentEditor,
    which: Which<'_>,
    called: HashMap<(u32, usize), String>,
    beside: &mut Beside,
) -> Result<(Gathered, Written), FormDataError> {
    read_whole(editor, || {
        let mut source = Source::document(editor);
        source.called = called;
        let gathered = Gathered::of_document(&mut source, which)?;
        let written = write::write(&mut source, &gathered, beside)?;
        Ok((gathered, written))
    })
}

/// What became of the annotations of the document that `editor` has since the revision `since` of
/// it.
fn changes_since(editor: &DocumentEditor, since: u32) -> Result<Delta, FormDataError> {
    read_whole(editor, || {
        let base = editor.document().at_revision(since);
        let base = base.map_err(|error| match error {
            RevisionError::Locked => FormDataError::Locked,
            RevisionError::NoObjects => FormDataError::Unreadable(OpenError::NoObjects),
            RevisionError::SourceUnavailable(miss) => {
                FormDataError::Unreadable(OpenError::SourceUnavailable(miss))
            }
            _ => FormDataError::NoSuchRevision,
        })?;
        let base = DocumentEditor::new(Arc::new(base));
        read_whole(&base, || Delta::of(editor, &base))
    })
}

/// What `read` makes of the document that `editor` has, where that is open and nothing that it
/// asked for of it is missing.
fn read_whole<T>(
    editor: &DocumentEditor,
    read: impl FnOnce() -> Result<T, FormDataError>,
) -> Result<T, FormDataError> {
    if locked(editor.document()) {
        return Err(FormDataError::Locked);
    }
    let since = editor.document().misses().from_now();
    let read = read();
    match since.missed() {
        Some(miss) => Err(FormDataError::Unreadable(OpenError::SourceUnavailable(
            miss,
        ))),
        None => read,
    }
}

/// Reads the annotations of an FDF file, which [`super::read_fdf`] names in its warnings.
///
/// Whatever the file has more than annotations is left alone, and an annotation that no such file
/// may have, or that says too little, is told of ([`AnnotationData::refused`]). A file that was
/// written by somebody else may have anything in it: what is read is written anew, without what
/// would lead out of it, and bounded by the file's own size and [`MAX_FORM_DATA_BYTES`].
///
/// ```
/// # use tinker_pdf::form_data::{self, AnnotationExport};
/// # use tinker_pdf::{Annotation, Document, DocumentBuilder, annotate};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let original = Document::open(builder.finish())?;
/// # let mut reviewed = original.editor();
/// # let place = (20.0, 60.0, 40.0, 80.0);
/// # let note = annotate::add(&mut reviewed, 0, &Annotation::text(place, "Is this so?"))?;
/// # annotate::add(&mut reviewed, 1, &Annotation::stamp(place, "Draft"))?;
/// # let exported = form_data::export_annotations(&reviewed, &AnnotationExport::default())?;
/// let file = exported.data.to_fdf();
/// let data = form_data::read_fdf_annotations(&file)?;
/// assert!(data.annotations().eq(exported.data.annotations()));
/// // The reader of values says that there are comments, and has none of them.
/// assert_eq!(form_data::read_fdf(&file)?.warnings.len(), 1);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Errors
///
/// [`FormDataError::NotFdf`], [`FormDataError::NoFdfDictionary`] and
/// [`FormDataError::Encrypted`], as [`super::read_fdf`] has them, and
/// [`FormDataError::TooLarge`].
pub fn read_fdf_annotations(bytes: &[u8]) -> Result<AnnotationData, FormDataError> {
    of_file(&Arc::new(opened(bytes, None)?))
}

/// [`read_fdf_annotations`] of a file that is encrypted, with a password of it, its user's or its
/// owner's. One that opens without is read whatever the password is.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf::form_data::{self, AnnotationExport, FormDataError};
/// # use tinker_pdf::{
/// #     Annotation, CosDocument, Document, DocumentBuilder, DocumentEditor, Encryption,
/// #     WriteOptions, annotate,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let original = Document::open(builder.finish())?;
/// # let mut reviewed = original.editor();
/// # let place = (20.0, 60.0, 40.0, 80.0);
/// # let note = annotate::add(&mut reviewed, 0, &Annotation::text(place, "Is this so?"))?;
/// # annotate::add(&mut reviewed, 1, &Annotation::stamp(place, "Draft"))?;
/// # let exported = form_data::export_annotations(&reviewed, &AnnotationExport::default())?;
/// # let encryption = Encryption {
/// #     user_password: "open".into(),
/// #     owner_password: "own".into(),
/// #     permissions: -1,
/// #     entropy: [7; 48],
/// # };
/// # let editor = DocumentEditor::new(Arc::new(CosDocument::open(exported.data.to_fdf())?));
/// # let encryption = Some(encryption);
/// # let sealed = editor.save(&WriteOptions { encryption, ..WriteOptions::default() });
/// assert!(matches!(form_data::read_fdf_annotations(&sealed), Err(FormDataError::Encrypted)));
/// let data = form_data::read_fdf_annotations_with_password(&sealed, "open")?;
/// assert_eq!(data.len(), 2);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Errors
///
/// As [`read_fdf_annotations`], and [`FormDataError::WrongPassword`] and
/// [`FormDataError::UnsupportedEncryption`].
pub fn read_fdf_annotations_with_password(
    bytes: &[u8],
    password: &str,
) -> Result<AnnotationData, FormDataError> {
    of_file(&Arc::new(opened(bytes, Some(password))?))
}

/// The annotations of `file`, an FDF file that is open.
pub(super) fn of_file(file: &Arc<CosDocument>) -> Result<AnnotationData, FormDataError> {
    let editor = DocumentEditor::new(Arc::clone(file));
    let annots = Annots::within(&editor, fdf_of(&editor)?);
    let mut source = Source::file(&editor);
    let gathered = Gathered::of_file(&mut source, &annots, None)?;
    let mut beside = Beside::within(file.bytes().len().saturating_add(MAX_FORM_DATA_BYTES));
    let written = write::write(&mut source, &gathered, &mut beside)?;
    let mut data = AnnotationData::of(&gathered, &written, beside)?;
    data.refused = gathered.left;
    Ok(data)
}

/// The FDF dictionary of the file that `editor` has (12.7.7.3.1).
fn fdf_of(editor: &DocumentEditor) -> Result<Arc<Object>, FormDataError> {
    let doc: &dyn Resolve = editor;
    let fdf = doc
        .catalog()
        .map(|root| doc.resolve_key(&root, doc.intern(b"FDF")));
    fdf.filter(|fdf| fdf.as_dict().is_some())
        .ok_or(FormDataError::NoFdfDictionary)
}

impl AnnotationData {
    /// Those that `gathered` has, as they were `written` into `beside`.
    fn of(
        gathered: &Gathered,
        written: &Written,
        beside: Beside,
    ) -> Result<AnnotationData, FormDataError> {
        let file = FormData::default().to_fdf_with(beside);
        let file = CosDocument::open(file).map_err(|_| FormDataError::NotFdf)?;
        let at = |number: &u32| ObjRef::new(*number, 0);
        let items = gathered.items.iter().zip(&written.items);
        let items = items.map(|(item, written)| Kept {
            own: at(&written.number),
            page: item.page,
            index: item.index,
            kind: item.kind.clone(),
            owner: item.owner,
            is_named: written.is_named,
            is_cut: written.is_cut,
            acts: written.acts,
        });
        Ok(AnnotationData {
            file: Arc::new(file),
            items: items.collect(),
            refused: Vec::new(),
            paged: written.paged.clone(),
            layers: written.layers.iter().map(at).collect(),
        })
    }

    /// Those of them at `places`, which has the owner of each window that it has. What names
    /// another no longer does.
    fn only(&self, places: &BTreeSet<usize>) -> Result<AnnotationData, FormDataError> {
        let editor = DocumentEditor::new(Arc::clone(&self.file));
        self.again(&mut Source::file(&editor), Some(places))
    }

    /// Takes out what would have a document do something: the actions of the annotations and
    /// those of their windows, whatever sets them off (12.6.2, 12.6.3), and the scripts that are
    /// run for the artwork of a 3D annotation (13.6.3).
    ///
    /// A program that does not know who wrote a file does this before it puts what is in it into
    /// a document: that has them as its own then.
    pub fn remove_actions(&mut self) {
        let editor = DocumentEditor::new(Arc::clone(&self.file));
        match self.again(&mut Source::idle(&editor), None) {
            Ok(idle) => {
                let refused = std::mem::take(&mut self.refused);
                *self = AnnotationData { refused, ..idle };
            }
            // What is read is what was written here, and has all the room it asks for; and none
            // of them is better than what was to be taken out.
            Err(_) => self.items.clear(),
        }
    }

    /// Those of them at `places`, or all of them, written again as `source`, their file, has them.
    fn again(
        &self,
        source: &mut Source<'_>,
        places: Option<&BTreeSet<usize>>,
    ) -> Result<AnnotationData, FormDataError> {
        let annots = Annots::within(source.editor, fdf_of(source.editor)?);
        let gathered = Gathered::of_file(source, &annots, places)?;
        let mut beside = Beside::default();
        let written = write::write(source, &gathered, &mut beside)?;
        let mut data = AnnotationData::of(&gathered, &written, beside)?;
        for item in &mut data.items {
            // Its place in the file is its place among these.
            if let Some(was) = item.index.and_then(|at| self.items.get(at)) {
                item.index = was.index;
                item.is_cut |= was.is_cut;
            }
        }
        Ok(data)
    }

    /// How many annotations there are, pop-up windows among them.
    #[must_use]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Whether there is none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Those that the file they were read from has and that are not here. There are none of what
    /// was taken out of a document, whose export says so itself
    /// ([`ExportedAnnotations::left`]).
    #[must_use]
    pub fn refused(&self) -> &[RefusedAnnotation] {
        &self.refused
    }

    /// The annotations, in the order of the file, each read as it is asked for. What all of them
    /// say is read within [`MAX_ANNOTATION_BYTES`], and one that this does not do for is
    /// [`Annotation::incomplete`].
    pub fn annotations(&self) -> impl Iterator<Item = ExchangedAnnotation> + '_ {
        let doc: &dyn Resolve = &*self.file;
        let mut read = Read::new(doc, MAX_ANNOTATION_BYTES);
        self.items.iter().map(move |item| {
            let entry = Object::Ref(item.own);
            let annotation = annotations::read_one(&mut read, &entry);
            let object = doc.resolve(&entry);
            let answers = object.as_dict().and_then(|dict| read.text(dict, b"IRT"));
            ExchangedAnnotation {
                index: item.index,
                page: item.page,
                annotation,
                answers,
                is_cut: item.is_cut,
                acts: item.acts,
            }
        })
    }

    /// The annotations as an FDF file.
    #[must_use]
    pub fn to_fdf(&self) -> Vec<u8> {
        self.file.bytes().to_vec()
    }

    /// The annotations in one FDF file with `fields`, which [`super::read_fdf`] reads out of it,
    /// and [`read_fdf_annotations`] these.
    ///
    /// The comments and the values of a form in one file:
    ///
    /// ```
    /// # use tinker_pdf::form_data::{self, AnnotationExport, FormData};
    /// # use tinker_pdf::{Annotation, Document, annotate};
    /// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/form-fields.pdf");
    /// # let form = Document::open(std::fs::read(file)?)?;
    /// let mut editor = form.editor();
    /// editor.fill_field("notes", "By post")?;
    /// annotate::add(&mut editor, 0, &Annotation::text((20.0, 20.0, 40.0, 40.0), "In time?"))?;
    /// let comments = form_data::export_annotations(&editor, &AnnotationExport::default())?.data;
    /// let file = comments.to_fdf_with(&FormData::from_fields(&editor.fields()));
    /// assert_eq!(form_data::read_fdf_annotations(&file)?.len(), comments.len());
    /// let values = form_data::read_fdf(&file)?.fields;
    /// assert!(values.iter().any(|field| field.value.as_text() == "By post"));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn to_fdf_with(&self, fields: &FormData) -> Vec<u8> {
        let mut beside = Beside::default();
        let entry = self.entry(&mut beside);
        beside.entries.extend(entry);
        fields.to_fdf_with(beside)
    }

    /// The entry of an FDF dictionary that lists them (Table 243), copied into `beside`.
    pub(super) fn entry(&self, beside: &mut Beside) -> Vec<u8> {
        let editor = DocumentEditor::new(Arc::clone(&self.file));
        let list = beside.copied(&editor, &self.list());
        [&b" /Annots "[..], &list].concat()
    }

    /// The list of them, which is of their file.
    fn list(&self) -> Object {
        let list = self.items.iter().map(|item| Object::Ref(item.own));
        Object::Array(list.collect())
    }
}

/// They are equal where they say the same in the same order, with all that they reach
/// ([`CosDocument::difference`]), whatever else was in the files that they are from.
impl PartialEq for AnnotationData {
    fn eq(&self, other: &AnnotationData) -> bool {
        let (ours, theirs) = (self.list(), other.list());
        let is_one = Arc::ptr_eq(&self.file, &other.file) && ours == theirs;
        is_one || (self.file.difference(&ours, &other.file, &theirs)).is_none()
    }
}

impl core::fmt::Debug for AnnotationData {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("AnnotationData")
            .field("annotations", &self.items.len())
            .field("refused", &self.refused)
            .finish_non_exhaustive()
    }
}

/// Whether an FDF file may have annotations of `kind`: what is a standard type of Table 169 but
/// for the six that Table 243 has none of. Of what a later edition added, it says nothing.
fn is_in_files(kind: &AnnotationKind) -> bool {
    let is_none_there = matches!(
        kind,
        AnnotationKind::Link
            | AnnotationKind::Movie
            | AnnotationKind::PrinterMark
            | AnnotationKind::Projection
            | AnnotationKind::RichMedia
            | AnnotationKind::Screen
            | AnnotationKind::TrapNet
            | AnnotationKind::Widget
    );
    kind.is_covered() && !is_none_there
}
