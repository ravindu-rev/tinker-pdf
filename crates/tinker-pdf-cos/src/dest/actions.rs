//! What an action says beside its type (12.6.4, 12.7.5): the entries that the table of each
//! type has, read off its dictionary for [`Action`]'s arms; and what follows an action
//! (12.6.2).
//!
//! Reading an action performs nothing. An entry that is not there, or is not what its table
//! has it be, is the default the table states, and none where it states none.
//!
//! Feature documentation: `docs/features/document-model.md`.

use std::collections::HashSet;
use std::mem::size_of;
use std::sync::Arc;

use super::{Action, Destination, Resolver};
use crate::filespec::{named_file, NamedFile};
use crate::form::Script;
use crate::kids::Walked;
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::resolve::{behind, first_numbers_at, integer, Resolve};
use crate::store::MutexExt;
use crate::text_string::decode_text_string;
use crate::transition::PageTransition;
use crate::warn::WarningKind;

/// What an action is to act on, by the way it says so.
///
/// A field that is hidden, by its name, and what no field is called:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     CosDocument, DocumentBuilder, DocumentEditor, NewField, NewFieldKind, Rect,
/// # };
/// use tinker_pdf_cos::dest::ActionTarget;
/// use tinker_pdf_cos::edit::Performed;
/// use tinker_pdf_cos::Action;
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # let rect = Rect { x0: 20.0, y0: 20.0, x1: 80.0, y1: 40.0 };
/// # let kind = NewFieldKind::Text { page: 0, rect, value: None, max_len: None };
/// # editor.add_field(&NewField::new("total", kind))?;
/// let targets = ["total", "discount"].map(|name| ActionTarget::Field(name.to_string()));
/// let hide = Action::Hide { targets: targets.to_vec(), hide: true };
/// let Performed::Applied(done) = editor.perform(hide) else {
///     return Err("it is no action of a viewer's".into());
/// };
/// assert_eq!(done.changed.len(), 1);
/// assert_eq!(done.missing, [ActionTarget::Field("discount".to_string())]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ActionTarget {
    /// An object of the document: an annotation or a field.
    Object(ObjRef),
    /// The field of this fully qualified name (12.7.3.2).
    Field(String),
}

/// Which fields of the form an action is for (12.7.5.2 Table 236, 12.7.5.3 Table 238).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum FieldSelection {
    /// All of them.
    #[default]
    All,
    /// These, with those beneath them.
    Only(Vec<ActionTarget>),
    /// All but these and those beneath them.
    AllBut(Vec<ActionTarget>),
}

/// What a submit-form action sends, and where (12.7.5.2 Tables 236 and 237).
///
/// A button that sends the form to an address in XML, with the fields that nobody filled in:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::appearance::ButtonFace;
/// # use tinker_pdf_cos::{
/// #     CosDocument, DocumentBuilder, DocumentEditor, NewField, NewFieldKind, Rect,
/// # };
/// use tinker_pdf_cos::dest::{SubmitForm, SubmitFormat};
/// use tinker_pdf_cos::{actions_at, Action, ActionPlace, FieldEvent};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # let rect = Rect { x0: 20.0, y0: 20.0, x1: 80.0, y1: 40.0 };
/// # let kind =
/// #     NewFieldKind::PushButton { page: 0, rect, face: ButtonFace::Caption("Send".into()) };
/// # editor.add_field(&NewField::new("send", kind))?;
/// let send = Action::SubmitForm(SubmitForm {
///     url: Some("https://example.org/orders".to_string()),
///     empty_fields: true,
///     format: SubmitFormat::Xfdf,
///     ..SubmitForm::default()
/// });
/// let pressed = ActionPlace::Field { name: "send".to_string(), event: FieldEvent::Up };
/// editor.set_actions(&pressed, &[send.clone()])?;
/// let doc = editor.view()?;
/// assert_eq!(actions_at(&doc, &pressed), [send]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SubmitForm {
    /// The URL it goes to (`/F`).
    pub url: Option<String>,
    /// The fields whose names and values are sent (`/Fields`, and the Include/Exclude flag).
    pub fields: FieldSelection,
    /// Whether a field that has no value is sent, by its name alone (IncludeNoValueFields).
    pub empty_fields: bool,
    /// Whether a value that is a date is sent as 7.9.4 writes one (CanonicalFormat).
    pub canonical_dates: bool,
    /// The character set that names and values are sent in, as `utf-8` or `Shift-JIS`, where
    /// what they are sent as leaves that open (`/CharSet`, ISO 32000-2).
    pub char_set: Option<String>,
    /// What it is all sent as.
    pub format: SubmitFormat,
}

/// What the data of a form are sent as (12.7.5.2 Table 237), with the flags that count for
/// that format alone.
///
/// What a server gets is said by how the data come, for one that knows no more than what a
/// page of the web sends:
///
/// ```
/// use tinker_pdf_cos::dest::{SentAnnotations, SentFile, SubmitFormat, SubmitMethod};
///
/// let media_type = |format: SubmitFormat| match format {
///     SubmitFormat::Fdf { .. } => "application/vnd.fdf",
///     SubmitFormat::Xfdf => "application/vnd.adobe.xfdf",
///     SubmitFormat::Html { .. } => "application/x-www-form-urlencoded",
///     SubmitFormat::Pdf { .. } => "application/pdf",
///     _ => "application/octet-stream",
/// };
/// let as_the_web = SubmitFormat::Html { method: SubmitMethod::Post, coordinates: false };
/// assert_eq!(media_type(as_the_web), "application/x-www-form-urlencoded");
///
/// // Where an action does not say, it is forms data, and nothing goes along with it.
/// let plain = SubmitFormat::Fdf {
///     updates: false,
///     annotations: SentAnnotations::None,
///     file: SentFile::Named,
/// };
/// assert_eq!(SubmitFormat::default(), plain);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SubmitFormat {
    /// Forms data (12.7.7): the format where no flag asks for another.
    Fdf {
        /// Whether all the updates the document has been saved with go along
        /// (IncludeAppendSaves).
        updates: bool,
        /// Which markup annotations go along (IncludeAnnotations, ExclNonUserAnnots).
        annotations: SentAnnotations,
        /// What the data say of the file they are of (ExclFKey, EmbedForm).
        file: SentFile,
    },
    /// Forms data in XML (XFDF).
    Xfdf,
    /// As an HTML form's are (ExportFormat).
    Html {
        /// How they are sent (GetMethod).
        method: SubmitMethod,
        /// Whether they say where in its widget the button was pressed (SubmitCoordinates).
        coordinates: bool,
    },
    /// The document itself, and no field apart from it (SubmitPDF).
    Pdf {
        /// How it is sent (GetMethod).
        method: SubmitMethod,
    },
}

impl Default for SubmitFormat {
    /// What an action without a flag asks for.
    fn default() -> SubmitFormat {
        SubmitFormat::Fdf {
            updates: false,
            annotations: SentAnnotations::None,
            file: SentFile::Named,
        }
    }
}

/// How the data of a form are sent.
///
/// A search form, whose answers are part of the address that is asked for:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     Action, ActionPlace, CosDocument, DocumentBuilder, DocumentEditor, Object,
/// # };
/// use tinker_pdf_cos::dest::{SubmitForm, SubmitFormat, SubmitMethod};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// let search = SubmitForm {
///     url: Some("https://example.org/search".to_string()),
///     format: SubmitFormat::Html { method: SubmitMethod::Get, coordinates: false },
///     ..SubmitForm::default()
/// };
/// editor.set_actions(&ActionPlace::Open, &[Action::SubmitForm(search)])?;
/// // Table 237: the third flag is for HTML, and the fourth for GET.
/// assert_eq!(editor.object_at("/Root/OpenAction/Flags")?, Object::Int(0b1100));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SubmitMethod {
    /// In the body of an HTTP POST request.
    #[default]
    Post,
    /// In the URL of an HTTP GET request.
    Get,
}

/// Which of the document's markup annotations go along with the data of its form.
///
/// The comments that a reviewer made go along with what they filled in, and nobody else's:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor};
/// use tinker_pdf_cos::dest::{SentAnnotations, SentFile, SubmitForm, SubmitFormat};
/// use tinker_pdf_cos::{actions_at, Action, ActionPlace};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// let format = SubmitFormat::Fdf {
///     updates: false,
///     annotations: SentAnnotations::Own,
///     file: SentFile::Named,
/// };
/// let url = Some("https://example.org/review".to_string());
/// let review = Action::SubmitForm(SubmitForm { url, format, ..SubmitForm::default() });
/// editor.set_actions(&ActionPlace::Open, &[review.clone()])?;
/// let doc = editor.view()?;
/// assert_eq!(actions_at(&doc, &ActionPlace::Open), [review]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SentAnnotations {
    /// None.
    #[default]
    None,
    /// All of them.
    All,
    /// Those whose `/T` is the name of who sends them.
    Own,
}

/// What the data of a form say of the file they are of.
///
/// Data for somebody who has not got the form, so that all of the file goes along:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor};
/// use tinker_pdf_cos::dest::{SentAnnotations, SentFile, SubmitForm, SubmitFormat};
/// use tinker_pdf_cos::{actions_at, Action, ActionPlace};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// let format = SubmitFormat::Fdf {
///     updates: false,
///     annotations: SentAnnotations::None,
///     file: SentFile::Embedded,
/// };
/// let url = Some("https://example.org/archive".to_string());
/// let archive = Action::SubmitForm(SubmitForm { url, format, ..SubmitForm::default() });
/// editor.set_actions(&ActionPlace::Open, &[archive.clone()])?;
/// let doc = editor.view()?;
/// assert_eq!(actions_at(&doc, &ActionPlace::Open), [archive]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SentFile {
    /// Where it is.
    #[default]
    Named,
    /// All of it: the file goes along with them.
    Embedded,
    /// Nothing.
    Unsaid,
}

/// What a set-OCG-state action makes of one layer, an optional content group (12.6.4.12
/// Table 213).
///
/// A button that shows the German text of a page and hides the English one, as the engine
/// does it to the document:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{Action, CosDocument, DocumentBuilder, DocumentEditor, Object};
/// use tinker_pdf_cos::dest::{LayerChange, LayerState};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_layer("English", true);
/// # builder.add_layer("Deutsch", false);
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # let layers = editor.object_at("/Root/OCProperties/OCGs")?;
/// # let layers = layers.as_array().ok_or("no layers")?;
/// # let layer = |at: usize| layers[at].as_objref().ok_or("no layer");
/// let (english, german) = (layer(0)?, layer(1)?);
/// let changes = vec![
///     LayerChange { layer: german, to: LayerState::On },
///     LayerChange { layer: english, to: LayerState::Off },
/// ];
/// editor.perform(Action::SetOcgState { changes, preserve_radio: true });
/// let hidden = editor.object_at("/Root/OCProperties/D/OFF")?;
/// assert_eq!(hidden, Object::Array(vec![Object::Ref(english)]));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LayerChange {
    /// The group.
    pub layer: ObjRef,
    /// What becomes of it.
    pub to: LayerState,
}

/// What a layer is set to.
///
/// A button that turns a layer on, and pressed again turns it off:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{Action, CosDocument, DocumentBuilder, DocumentEditor};
/// use tinker_pdf_cos::dest::{LayerChange, LayerState};
/// use tinker_pdf_cos::edit::Performed;
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_layer("Notes", false);
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # let layer = editor.entry_at("/Root/OCProperties/OCGs/0")?.as_objref().ok_or("no layer")?;
/// let changes = vec![LayerChange { layer, to: LayerState::Toggle }];
/// let press = Action::SetOcgState { changes, preserve_radio: true };
/// for _ in 0..2 {
///     let Performed::Applied(done) = editor.perform(press.clone()) else {
///         return Err("it is no action of a viewer's".into());
///     };
///     assert_eq!(done.changed, [layer]);
/// }
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LayerState {
    /// Shown.
    On,
    /// Hidden.
    Off,
    /// The other of the two than it is.
    Toggle,
}

/// One step of the way that an embedded go-to action takes to the document it is for, from
/// one file to the next (12.6.4.4 Table 202).
///
/// A link to the first page of a document that is attached to this one:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{CosDocument, DestKind, Destination, DocumentBuilder, DocumentEditor};
/// use tinker_pdf_cos::dest::EmbeddedStep;
/// use tinker_pdf_cos::{actions_at, Action, ActionPlace};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # let kind = DestKind::Fit;
/// # let first_page = Destination::Explicit { page_index: Some(0), page_ref: None, kind };
/// let open = Action::GoToE {
///     file: None,
///     dest: Some(first_page),
///     new_window: Some(true),
///     path: vec![EmbeddedStep::Child(b"terms.pdf".to_vec())],
/// };
/// editor.set_actions(&ActionPlace::Open, &[open.clone()])?;
/// let doc = editor.view()?;
/// assert_eq!(actions_at(&doc, &ActionPlace::Open), [open]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EmbeddedStep {
    /// To the file that this one is embedded in.
    Parent,
    /// To a file embedded in this one, by its name in the `/EmbeddedFiles` name tree.
    Child(Vec<u8>),
    /// To the file that an annotation of this one attaches.
    Attached {
        /// The page that has the annotation.
        page: AttachedTo,
        /// Which of the page's annotations it is.
        annotation: AttachedBy,
    },
}

/// The page of the annotation that attaches a file.
///
/// A document that hangs on a page by a paper clip, on the page where the annexes begin:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{CosDocument, Destination, DocumentBuilder, DocumentEditor};
/// use tinker_pdf_cos::dest::{AttachedBy, AttachedTo, EmbeddedStep};
/// use tinker_pdf_cos::{actions_at, Action, ActionPlace};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// let clip = EmbeddedStep::Attached {
///     page: AttachedTo::Destination(b"annexes".to_vec()),
///     annotation: AttachedBy::Index(0),
/// };
/// let open = Action::GoToE {
///     file: None,
///     dest: Some(Destination::Named(b"summary".to_vec())),
///     new_window: None,
///     path: vec![clip],
/// };
/// editor.set_actions(&ActionPlace::Open, &[open.clone()])?;
/// let doc = editor.view()?;
/// assert_eq!(actions_at(&doc, &ActionPlace::Open), [open]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AttachedTo {
    /// The page at this place, from zero.
    Page(u32),
    /// The page of the destination of this name (12.3.2.3).
    Destination(Vec<u8>),
}

/// Which of a page's annotations attaches a file.
///
/// An annotation that has a name is found by it whatever is put before it on its page:
///
/// ```
/// # use tinker_pdf_cos::{Dict, NameTable, Object, PdfString};
/// use tinker_pdf_cos::dest::{AttachedBy, AttachedTo, EmbeddedStep};
///
/// # let names = NameTable::new();
/// # let name = Object::String(PdfString::literal(b"clip".to_vec()));
/// # let other = Object::Dict(Dict::new());
/// # let annotations = [other, Object::Dict(Dict::from_entries([(names.intern(b"NM"), name)]))];
/// let place = |wanted: &AttachedBy| match wanted {
///     AttachedBy::Index(place) => usize::try_from(*place).ok(),
///     AttachedBy::Name(wanted) => annotations.iter().position(|annotation| {
///         let name = annotation.as_dict().and_then(|dict| dict.get_string(names.intern(b"NM")));
///         name.is_some_and(|name| name.bytes == wanted.as_bytes())
///     }),
/// };
/// let step = EmbeddedStep::Attached {
///     page: AttachedTo::Page(2),
///     annotation: AttachedBy::Name("clip".to_string()),
/// };
/// if let EmbeddedStep::Attached { annotation, .. } = &step {
///     assert_eq!(place(annotation), Some(1));
/// }
/// assert_eq!(place(&AttachedBy::Index(0)), Some(0));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AttachedBy {
    /// The one at this place of the page's `/Annots`, from zero.
    Index(u32),
    /// The one with this `/NM`.
    Name(String),
}

/// The article a thread action goes to (12.6.4.6 Table 205).
///
/// A document that opens at the second part of one of its articles:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor};
/// use tinker_pdf_cos::dest::{BeadTarget, ThreadTarget};
/// use tinker_pdf_cos::{actions_at, Action, ActionPlace};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// let read = Action::Thread {
///     file: None,
///     thread: Some(ThreadTarget::Title("Harbours".to_string())),
///     bead: Some(BeadTarget::Index(1)),
/// };
/// editor.set_actions(&ActionPlace::Open, &[read.clone()])?;
/// let doc = editor.view()?;
/// assert_eq!(actions_at(&doc, &ActionPlace::Open), [read]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThreadTarget {
    /// The one of this thread dictionary, in this document.
    Thread(ObjRef),
    /// The one at this place of its document's `/Threads`, from zero.
    Index(u32),
    /// The first that has this title.
    Title(String),
}

/// The bead of an article that a thread action goes to (12.6.4.6 Table 205).
///
/// Where in an article an action goes, for a host that has its beads by their places and by
/// their objects:
///
/// ```
/// # use tinker_pdf_cos::ObjRef;
/// use tinker_pdf_cos::dest::BeadTarget;
///
/// # let beads = [ObjRef::new(10, 0), ObjRef::new(12, 0), ObjRef::new(14, 0)];
/// let place = |bead: Option<BeadTarget>| match bead {
///     Some(BeadTarget::Bead(wanted)) => beads.iter().position(|bead| *bead == wanted),
///     Some(BeadTarget::Index(place)) => usize::try_from(place).ok(),
///     None => Some(0),
/// };
/// assert_eq!(place(Some(BeadTarget::Bead(beads[2]))), Some(2));
/// assert_eq!((place(Some(BeadTarget::Index(1))), place(None)), (Some(1), Some(0)));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BeadTarget {
    /// The one of this bead dictionary, in this document.
    Bead(ObjRef),
    /// The one at this place of its thread, from zero.
    Index(u32),
}

/// What a movie action does (12.6.4.9 Table 209).
///
/// A button that halts the movie of a page, which goes on from there when it is told to:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor};
/// use tinker_pdf_cos::dest::{MovieAction, MovieOperation, MovieTarget};
/// use tinker_pdf_cos::{actions_at, Action, ActionPlace, PageEvent};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// let movie = |operation| {
///     let movie = Some(MovieTarget::Title("Harbour".to_string()));
///     Action::Movie(MovieAction { movie, operation, ..MovieAction::default() })
/// };
/// let on = |event| ActionPlace::Page { page: 0, event };
/// editor.set_actions(&on(PageEvent::Closed), &[movie(MovieOperation::Pause)])?;
/// editor.set_actions(&on(PageEvent::Opened), &[movie(MovieOperation::Resume)])?;
/// let doc = editor.view()?;
/// assert_eq!(actions_at(&doc, &on(PageEvent::Closed)), [movie(MovieOperation::Pause)]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MovieAction {
    /// The movie: the annotation that has it.
    pub movie: Option<MovieTarget>,
    /// What is done with it.
    pub operation: MovieOperation,
    /// How it is played, as far as that is not as the annotation says it is.
    pub playing: MoviePlaying,
}

/// The annotation of a movie that an action plays.
///
/// The movie that an action is about: the annotation itself, or the first with its title.
///
/// ```
/// # use tinker_pdf_cos::ObjRef;
/// use tinker_pdf_cos::dest::MovieTarget;
///
/// # let (harbour, lighthouse) = (ObjRef::new(7, 0), ObjRef::new(9, 0));
/// let movies = [("Harbour", harbour), ("Lighthouse", lighthouse)];
/// let found = |target: &MovieTarget| match target {
///     MovieTarget::Annotation(annotation) => Some(*annotation),
///     MovieTarget::Title(title) => {
///         movies.iter().find(|(own, _)| own == title).map(|(_, annotation)| *annotation)
///     }
/// };
/// assert_eq!(found(&MovieTarget::Title("Lighthouse".to_string())), Some(lighthouse));
/// assert_eq!(found(&MovieTarget::Annotation(harbour)), Some(harbour));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MovieTarget {
    /// This one.
    Annotation(ObjRef),
    /// The one with this title.
    Title(String),
}

/// What an action does with a movie.
///
/// What a player is told by an action that says nothing of it, and by one that does:
///
/// ```
/// use tinker_pdf_cos::dest::{MovieAction, MovieOperation};
///
/// let mut is_playing = false;
/// let mut tell = |action: &MovieAction| {
///     is_playing = matches!(action.operation, MovieOperation::Play | MovieOperation::Resume);
///     is_playing
/// };
/// assert!(tell(&MovieAction::default()));
/// let halt = MovieAction { operation: MovieOperation::Pause, ..MovieAction::default() };
/// assert!(!tell(&halt));
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MovieOperation {
    /// Plays it from where it starts.
    #[default]
    Play,
    /// Stops it.
    Stop,
    /// Halts it where it is.
    Pause,
    /// Goes on with it from there.
    Resume,
}

/// How a movie is played (13.4 Table 296): each entry that says so, and `None` for one that
/// is not there.
///
/// A movie that is played from its third second on, over and over and not loud:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor};
/// use tinker_pdf_cos::dest::{MovieAction, MovieMode, MoviePlaying, MovieTarget, MovieTime};
/// use tinker_pdf_cos::{actions_at, Action, ActionPlace};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// let playing = MoviePlaying {
///     start: Some(MovieTime { units: 90, scale: Some(30) }),
///     mode: Some(MovieMode::Repeat),
///     volume: Some(0.25),
///     ..MoviePlaying::default()
/// };
/// let movie = Some(MovieTarget::Title("Harbour".to_string()));
/// let play = Action::Movie(MovieAction { movie, playing, ..MovieAction::default() });
/// editor.set_actions(&ActionPlace::Open, &[play.clone()])?;
/// let doc = editor.view()?;
/// assert_eq!(actions_at(&doc, &ActionPlace::Open), [play]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MoviePlaying {
    /// Where in the movie it begins.
    pub start: Option<MovieTime>,
    /// How much of the movie is played.
    pub duration: Option<MovieTime>,
    /// How fast, backwards where this is negative.
    pub rate: Option<f64>,
    /// How loud, from -1 to 1, and silent where this is negative.
    pub volume: Option<f64>,
    /// Whether the controls of the player are shown.
    pub controls: Option<bool>,
    /// What comes after the end.
    pub mode: Option<MovieMode>,
    /// Whether nothing else is done until it is over.
    pub synchronous: Option<bool>,
    /// How much larger than it is it is shown, in a window of its own; `None` is in the
    /// rectangle of its annotation.
    pub window_scale: Option<f64>,
    /// Where on the screen that window is, across and down, each from 0 to 1.
    pub window_place: Option<[f64; 2]>,
}

/// A time in a movie, or a length of it.
///
/// In seconds, for a movie whose own scale is of 600 units each:
///
/// ```
/// use tinker_pdf_cos::dest::MovieTime;
///
/// let seconds = |time: MovieTime| time.units as f64 / time.scale.unwrap_or(600) as f64;
/// assert_eq!(seconds(MovieTime { units: 90, scale: Some(30) }), 3.0);
/// assert_eq!(seconds(MovieTime { units: 900, scale: None }), 1.5);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MovieTime {
    /// In units of the scale.
    pub units: i64,
    /// How many units a second has, or `None` for the movie's own scale.
    pub scale: Option<i64>,
}

/// What a movie does at its end.
///
/// Whether a player has anything to do once it is at the end:
///
/// ```
/// use tinker_pdf_cos::dest::{MovieMode, MoviePlaying};
///
/// let goes_on = |playing: &MoviePlaying| {
///     let mode = playing.mode.unwrap_or_default();
///     matches!(mode, MovieMode::Repeat | MovieMode::Palindrome)
/// };
/// assert!(!goes_on(&MoviePlaying::default()));
/// assert!(goes_on(&MoviePlaying { mode: Some(MovieMode::Repeat), ..MoviePlaying::default() }));
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MovieMode {
    /// It stops.
    #[default]
    Once,
    /// It stops, and the controls of its player stay open.
    Open,
    /// It begins again.
    Repeat,
    /// It is played backwards, and forwards again.
    Palindrome,
}

/// What a rendition action does (12.6.4.13 Table 214).
///
/// A clip that begins as its page is opened, or goes on where it was halted:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     parse_object_at, CosDocument, DocumentBuilder, DocumentEditor, WarningSink,
/// # };
/// use tinker_pdf_cos::dest::{RenditionAction, RenditionOperation};
/// use tinker_pdf_cos::{actions_at, Action, ActionPlace, Object, PageEvent};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # let mut add = |text: &[u8]| {
/// #     let r = editor.allocate();
/// #     let names = editor.name_table();
/// #     let object = parse_object_at(text, 0, &names, &mut WarningSink::new()).object;
/// #     editor.put(r, object);
/// #     r
/// # };
/// # let clip = add(b"<< /Type /Rendition /S /MR /N (Harbour) >>");
/// # let screen = add(b"<< /Type /Annot /Subtype /Screen /Rect [20 20 80 60] >>");
/// let play = Action::Rendition(RenditionAction {
///     operation: Some(RenditionOperation::PlayOrResume),
///     rendition: Some(Object::Ref(clip)),
///     annotation: Some(screen),
///     script: None,
/// });
/// let opened = ActionPlace::Page { page: 0, event: PageEvent::Opened };
/// editor.set_actions(&opened, &[play.clone()])?;
/// let doc = editor.view()?;
/// assert_eq!(actions_at(&doc, &opened), [play]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RenditionAction {
    /// What is done with the rendition: instead of the script where there is one, for a host
    /// that runs none.
    pub operation: Option<RenditionOperation>,
    /// The rendition (13.2.3) as the file has it, a reference or the dictionary itself.
    pub rendition: Option<Object>,
    /// The screen annotation it is played on.
    pub annotation: Option<ObjRef>,
    /// The script that says what is done (`/JS`).
    pub script: Option<Script>,
}

/// What an action does with a rendition (12.6.4.13 Table 214).
///
/// An action that plays something has to say what; one that stops what is there has not:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     Action, ActionPlace, CosDocument, DocumentBuilder, DocumentEditor, ObjRef,
/// # };
/// use tinker_pdf_cos::dest::{RenditionAction, RenditionOperation};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # let screen = ObjRef::new(7, 0);
/// let mut set = |operation| {
///     let operation = Some(operation);
///     let action = RenditionAction { operation, annotation: Some(screen), ..Default::default() };
///     editor.set_actions(&ActionPlace::Open, &[Action::Rendition(action)])
/// };
/// assert!(set(RenditionOperation::Stop).is_ok());
/// assert!(set(RenditionOperation::Play).is_err());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RenditionOperation {
    /// Plays the rendition on the annotation, in the place of the one that is on it.
    Play,
    /// Stops the one that is on the annotation, which is on it no longer.
    Stop,
    /// Halts it where it is.
    Pause,
    /// Goes on with it from there.
    Resume,
    /// Goes on with the one that is on the annotation where it is halted, and plays the
    /// rendition on it where there is none.
    PlayOrResume,
}

/// The view that a go-to-3D-view action gives an artwork (12.6.4.15 Table 216).
///
/// A button that turns a model from view to view:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, ObjRef};
/// use tinker_pdf_cos::dest::ArtworkView;
/// use tinker_pdf_cos::{actions_at, Action, ActionPlace};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # let artwork = ObjRef::new(7, 0);
/// let turn = Action::GoTo3dView { annotation: Some(artwork), view: Some(ArtworkView::Next) };
/// editor.set_actions(&ActionPlace::Open, &[turn.clone()])?;
/// let doc = editor.view()?;
/// assert_eq!(actions_at(&doc, &ActionPlace::Open), [turn]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
pub enum ArtworkView {
    /// One of the action's own: a 3D view dictionary (13.6.4) as the file has it, a reference
    /// or the dictionary itself.
    Own(Object),
    /// The one at this place of the artwork's `/VA`, from zero.
    Index(u32),
    /// The one of the artwork's `/VA` with this `/IN`.
    Name(String),
    /// The first of them.
    First,
    /// The last of them.
    Last,
    /// The one after the last that was given, round to the first.
    Next,
    /// The one before the last that was given, round to the last.
    Previous,
    /// The artwork's default.
    Default,
}

/// One argument of a command to a rich media annotation.
///
/// What a player that a page has is told: a name of its own, a time and whether to go on.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, ObjRef};
/// use tinker_pdf_cos::dest::CommandArgument;
/// use tinker_pdf_cos::{actions_at, Action, ActionPlace};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # let player = ObjRef::new(7, 0);
/// let seek = Action::RichMediaExecute {
///     annotation: Some(player),
///     instance: None,
///     command: "seek".to_string(),
///     arguments: vec![CommandArgument::Number(12.5), CommandArgument::Boolean(true)],
/// };
/// editor.set_actions(&ActionPlace::Open, &[seek.clone()])?;
/// let doc = editor.view()?;
/// assert_eq!(actions_at(&doc, &ActionPlace::Open), [seek]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
pub enum CommandArgument {
    /// A text.
    Text(String),
    /// An integer.
    Integer(i64),
    /// Another number.
    Number(f64),
    /// True or false.
    Boolean(bool),
}

impl Action {
    /// The type of the action: its `/S`.
    #[must_use]
    pub fn subtype(&self) -> &[u8] {
        match self {
            Action::GoTo(_) => b"GoTo",
            Action::GoToR { .. } => b"GoToR",
            Action::Uri(_) => b"URI",
            Action::Named(_) => b"Named",
            Action::Launch { .. } => b"Launch",
            Action::GoToE { .. } => b"GoToE",
            Action::GoToDp { .. } => b"GoToDp",
            Action::Thread { .. } => b"Thread",
            Action::Sound { .. } => b"Sound",
            Action::Movie(_) => b"Movie",
            Action::Hide { .. } => b"Hide",
            Action::SetOcgState { .. } => b"SetOCGState",
            Action::Rendition(_) => b"Rendition",
            Action::Trans(_) => b"Trans",
            Action::GoTo3dView { .. } => b"GoTo3DView",
            Action::JavaScript(_) => b"JavaScript",
            Action::SubmitForm(_) => b"SubmitForm",
            Action::ResetForm(_) => b"ResetForm",
            Action::ImportData { .. } => b"ImportData",
            Action::RichMediaExecute { .. } => b"RichMediaExecute",
            Action::Other { subtype } => subtype,
        }
    }
}

impl Resolver<'_> {
    /// The action of type `subtype` that `dict` is, where that is one of those that say more
    /// than where to go; `None` for any other, and for one that cannot be performed as it
    /// says.
    pub(super) fn typed(&self, subtype: &[u8], dict: &Dict) -> Option<Action> {
        let says = Entries {
            resolver: self,
            dict,
        };
        Some(match subtype {
            b"GoToE" => Action::GoToE {
                file: says.file(b"F"),
                dest: says.destination(b"D"),
                new_window: says.is(b"NewWindow"),
                path: says.embedded_path()?,
            },
            b"GoToDp" => Action::GoToDp {
                part: says.reference(b"Dp"),
            },
            b"Thread" => Action::Thread {
                file: says.file(b"F"),
                thread: says.which(b"D").map(|thread| match thread {
                    Which::Object(thread) => ThreadTarget::Thread(thread),
                    Which::Index(at) => ThreadTarget::Index(at),
                    Which::Name(title) => ThreadTarget::Title(decode_text_string(&title)),
                }),
                bead: says.which(b"B").and_then(|bead| match bead {
                    Which::Object(bead) => Some(BeadTarget::Bead(bead)),
                    Which::Index(at) => Some(BeadTarget::Index(at)),
                    Which::Name(_) => None,
                }),
            },
            b"Sound" => {
                let repeat = says.is(b"Repeat");
                let synchronous = says.is(b"Synchronous").filter(|_| repeat.is_none());
                Action::Sound {
                    sound: says.stream(b"Sound"),
                    volume: says.volume().unwrap_or(1.0),
                    synchronous: synchronous.unwrap_or(false),
                    repeat: repeat.unwrap_or(false),
                    mix: says.is(b"Mix").unwrap_or(false),
                }
            }
            b"Movie" => Action::Movie(says.movie()),
            b"Hide" => Action::Hide {
                targets: says.targets(b"T").unwrap_or_default(),
                hide: says.is(b"H").unwrap_or(true),
            },
            b"SetOCGState" => Action::SetOcgState {
                changes: says.layer_changes(),
                preserve_radio: says.is(b"PreserveRB").unwrap_or(true),
            },
            b"Rendition" => Action::Rendition(RenditionAction {
                operation: match says.integer(b"OP") {
                    Some(0) => Some(RenditionOperation::Play),
                    Some(1) => Some(RenditionOperation::Stop),
                    Some(2) => Some(RenditionOperation::Pause),
                    Some(3) => Some(RenditionOperation::Resume),
                    Some(4) => Some(RenditionOperation::PlayOrResume),
                    _ => None,
                },
                rendition: says.object(b"R"),
                annotation: says.reference(b"AN"),
                script: self.script_of(dict),
            }),
            b"Trans" => {
                let transition = says.read(b"Trans", |transition| {
                    Some(PageTransition::read(self.doc, transition.as_dict()?))
                });
                Action::Trans(transition.unwrap_or_default())
            }
            b"GoTo3DView" => Action::GoTo3dView {
                annotation: says.reference(b"TA"),
                view: says.artwork_view(),
            },
            b"JavaScript" => {
                let script = self.script_of(dict);
                Action::JavaScript(script.unwrap_or(Script::Source(String::new())))
            }
            b"SubmitForm" => Action::SubmitForm(says.submit_form()),
            b"ResetForm" => Action::ResetForm(says.fields()),
            b"ImportData" => Action::ImportData {
                file: says.file(b"F"),
            },
            b"RichMediaExecute" => {
                let command = says.read(b"CMD", |command| {
                    let says = Entries {
                        resolver: self,
                        dict: command.as_dict()?,
                    };
                    Some((says.text(b"C").unwrap_or_default(), says.arguments()))
                });
                let (command, arguments) = command.unwrap_or_default();
                Action::RichMediaExecute {
                    annotation: says.reference(b"TA"),
                    instance: says.reference(b"TI"),
                    command,
                    arguments,
                }
            }
            _ => return None,
        })
    }

    /// The script that the action `dict` has, within what is left for all those this
    /// resolver reads.
    fn script_of(&self, dict: &Dict) -> Option<Script> {
        let mut scripts = self.scripts.lock_safe();
        let (budget, streams) = &mut *scripts;
        streams.of_action(self.doc, dict, budget)
    }

    /// The actions that activating what `dict` is sets off, in the order in which they are
    /// performed: a link's, another annotation's or an outline entry's (12.5.6.5, 12.3.3).
    /// The one that goes where its `/Dest` says, or its `/A` with what follows that
    /// ([`Resolver::chain`]).
    #[must_use]
    pub fn actions_of(&self, dict: &Dict) -> Vec<Action> {
        if let Some(dest) = dict.get(self.dest) {
            if let Some(goes) = self.destination(dest) {
                return vec![Action::GoTo(goes)];
            }
        }
        let is_action = |action: &&Object| self.doc.resolve(action).as_dict().is_some();
        let action = dict.get(self.a).filter(is_action);
        action.map_or(Vec::new(), |action| self.chain(action))
    }

    /// How a movie is played by the activation dictionary `dict`, a movie annotation's `/A`
    /// (13.4 Table 296), whose entries a movie action has too.
    ///
    /// Plumbing, for what hands a movie annotation to a host.
    #[doc(hidden)]
    #[must_use]
    pub fn movie_playing(&self, dict: &Dict) -> MoviePlaying {
        let says = Entries {
            resolver: self,
            dict,
        };
        says.playing()
    }

    /// The actions that one sets off, in the order in which they are performed (12.6.2):
    /// `first` itself, and after each what its `/Next` has, one action or an array of them,
    /// with what follows each of those before the one beside it.
    ///
    /// `first` is the value of an entry that has an action, an annotation's `/A`, the
    /// catalog's `/OpenAction` or one of an `/AA`, a reference or the dictionary itself. A
    /// destination, which `/OpenAction` may be instead, is the action that goes there. An
    /// action that has no type is not among the answers, and what follows it is.
    ///
    /// One that comes round to itself is not performed again from what follows it, and
    /// [`WarningKind::ActionCycle`] says so of it. How much there may be of them is bounded:
    /// what they say as [`Resolver::action`] has it, and how often one that several name is
    /// followed by what the document is held to, [`crate::limits::MAX_KIDS_FOLLOWED_AGAIN`]
    /// where nobody set it. Past either
    /// [`WarningKind::ActionsTruncated`] says that there are more.
    #[must_use]
    pub fn chain(&self, first: &Object) -> Vec<Action> {
        /// What is done next, and the object it is written in.
        enum Step {
            Perform(Object, ObjRef),
            /// All that follows this one is done.
            Leave(ObjRef),
        }

        if self.doc.resolve(first).as_dict().is_none() {
            let goes = self.destination(first).map(Action::GoTo);
            return goes.into_iter().collect();
        }
        let next = self.doc.intern(b"Next");
        let mut walked = Walked::of(self.doc);
        let mut out = Vec::new();
        // The last is the one to go on with. Who asks has the first in no object of theirs.
        let mut steps = vec![Step::Perform(first.clone(), ObjRef::new(0, 0))];
        while let Some(step) = steps.pop() {
            let (item, within) = match step {
                Step::Perform(item, within) => (item, within),
                Step::Leave(action) => {
                    walked.leave(action);
                    continue;
                }
            };
            let object = self.doc.resolve(&item);
            let Some(dict) = object.as_dict() else {
                continue;
            };
            let own = self.doc.object_named(&item);
            if let Some(action) = own {
                if !walked.enter(action) {
                    continue;
                }
                steps.push(Step::Leave(action));
            }
            if !self.takes(size_of::<Action>()) {
                break;
            }
            out.extend(self.action(dict));
            let Some(following) = dict.get(next) else {
                continue;
            };
            let within = own.unwrap_or(within);
            let following_it = self.doc.resolve(following);
            let (list, items) = match following_it.as_ref() {
                Object::Array(items) => {
                    let list = self.doc.object_named(following);
                    (list.unwrap_or(within), items.as_slice())
                }
                Object::Dict(_) => (within, std::slice::from_ref(following)),
                _ => continue,
            };
            if walked.follow(list, items.len()) {
                let items = items.iter().rev().cloned();
                steps.extend(items.map(|item| Step::Perform(item, list)));
            }
        }
        for action in walked.rounds() {
            self.doc.warn_once(Some(*action), WarningKind::ActionCycle);
        }
        if walked.is_cut() {
            self.cut();
        }
        out
    }
}

/// One of several things, by the way an entry says which it is.
enum Which {
    Object(ObjRef),
    Index(u32),
    Name(Vec<u8>),
}

/// The entries of a dictionary, each read wherever it stands (7.3.10). What of them is copied
/// is taken of what there is room for ([`Resolver::takes`]), and an entry there is no room
/// for is as one that is not there.
struct Entries<'r> {
    resolver: &'r Resolver<'r>,
    dict: &'r Dict,
}

impl<'r> Entries<'r> {
    fn get(&self, key: &[u8]) -> Option<&'r Object> {
        self.dict.get(self.resolver.doc.intern(key))
    }

    /// What `read` makes of the value of an entry.
    fn read<T>(&self, key: &[u8], read: impl FnOnce(&Object) -> Option<T>) -> Option<T> {
        behind(self.resolver.doc, self.get(key)?, read)
    }

    fn is(&self, key: &[u8]) -> Option<bool> {
        self.read(key, Object::as_bool)
    }

    fn integer(&self, key: &[u8]) -> Option<i64> {
        self.read(key, Object::as_int)
    }

    fn number(&self, key: &[u8]) -> Option<f64> {
        self.read(key, Object::as_number)
    }

    fn name(&self, key: &[u8]) -> Option<Arc<[u8]>> {
        let name = self.read(key, Object::as_name)?;
        self.resolver.doc.name_bytes(name)
    }

    /// The one of `all` that the name an entry has is said to mean.
    fn one_of<T: Clone>(&self, key: &[u8], all: &[(&[u8], T)]) -> Option<T> {
        let name = self.name(key)?;
        let mut all = all.iter();
        Some(all.find(|(is, _)| *is == &*name)?.1.clone())
    }

    /// The object of its own that an entry refers to.
    fn reference(&self, key: &[u8]) -> Option<ObjRef> {
        self.resolver.doc.object_named(self.get(key)?)
    }

    fn stream(&self, key: &[u8]) -> Option<ObjRef> {
        self.resolver.doc.stream_named(self.get(key)?)
    }

    fn destination(&self, key: &[u8]) -> Option<Destination> {
        self.resolver.destination(self.get(key)?)
    }

    /// The file that a file specification names.
    fn file(&self, key: &[u8]) -> Option<NamedFile> {
        let file = named_file(self.resolver.doc, self.get(key)?)?;
        let bytes = match &file {
            NamedFile::Url(url) => url.len(),
            NamedFile::Path(path) => {
                let names = path.names.iter();
                names.map(|name| size_of::<String>() + name.len()).sum()
            }
        };
        self.resolver.takes(bytes).then_some(file)
    }

    fn bytes(&self, key: &[u8]) -> Option<Vec<u8>> {
        self.read(key, |value| self.copied(value))
    }

    fn text(&self, key: &[u8]) -> Option<String> {
        Some(decode_text_string(&self.bytes(key)?))
    }

    /// The bytes of a string.
    fn copied(&self, value: &Object) -> Option<Vec<u8>> {
        let bytes = &value.as_string()?.bytes;
        self.resolver.takes(bytes.len()).then(|| bytes.clone())
    }

    /// The value of an entry as the file has it.
    fn object(&self, key: &[u8]) -> Option<Object> {
        let object = self.get(key).filter(|object| !object.is_null())?;
        self.resolver.takes(weight(object)).then(|| object.clone())
    }

    /// Which thing an entry says: an object of its own that is a dictionary, a place, or a
    /// name or title.
    fn which(&self, key: &[u8]) -> Option<Which> {
        self.read(key, |value| match value {
            Object::Dict(_) => self.reference(key).map(Which::Object),
            Object::Int(at) => u32::try_from(*at).ok().map(Which::Index),
            Object::String(_) => self.copied(value).map(Which::Name),
            _ => None,
        })
    }

    /// How loud something is played, from -1 to 1.
    fn volume(&self) -> Option<f64> {
        Some(self.number(b"Volume")?.clamp(-1.0, 1.0))
    }

    /// The fields or annotations that an entry has, one or an array of them, each a reference
    /// or a name; `None` where it has nothing.
    fn targets(&self, key: &[u8]) -> Option<Vec<ActionTarget>> {
        let doc = self.resolver.doc;
        let target = |value: &Object| {
            let target = behind(doc, value, |held| match held {
                Object::Dict(_) => doc.object_named(value).map(ActionTarget::Object),
                name => {
                    let name = decode_text_string(&self.copied(name)?);
                    Some(ActionTarget::Field(name))
                }
            })?;
            let has_room = self.resolver.takes(size_of::<ActionTarget>());
            has_room.then_some(target)
        };
        let value = self.get(key)?;
        behind(doc, value, |held| match held {
            Object::Null => None,
            Object::Array(items) => {
                let items = items.iter().take_while(|_| !self.resolver.is_full());
                Some(items.filter_map(target).collect())
            }
            _ => Some(target(value).into_iter().collect()),
        })
    }

    /// The fields a form action is for: `/Fields`, and the first flag of `/Flags`, which says
    /// nothing where there are none.
    fn fields(&self) -> FieldSelection {
        let is_without = self.integer(b"Flags").unwrap_or(0) & 1 == 1;
        match self.targets(b"Fields") {
            None => FieldSelection::All,
            Some(fields) if is_without => FieldSelection::AllBut(fields),
            Some(fields) => FieldSelection::Only(fields),
        }
    }

    fn submit_form(&self) -> SubmitForm {
        let flags = self.integer(b"Flags").unwrap_or(0);
        // Bits are numbered from one (12.7.5.2).
        let has = |bit: u32| flags >> (bit - 1) & 1 == 1;
        let method = if has(4) {
            SubmitMethod::Get
        } else {
            SubmitMethod::Post
        };
        let format = if has(9) {
            SubmitFormat::Pdf { method }
        } else if has(6) {
            SubmitFormat::Xfdf
        } else if has(3) {
            SubmitFormat::Html {
                method,
                coordinates: has(5),
            }
        } else {
            SubmitFormat::Fdf {
                updates: has(7),
                annotations: match (has(8), has(11)) {
                    (false, _) => SentAnnotations::None,
                    (true, false) => SentAnnotations::All,
                    (true, true) => SentAnnotations::Own,
                },
                file: match (has(12), has(14)) {
                    (true, _) => SentFile::Unsaid,
                    (false, true) => SentFile::Embedded,
                    (false, false) => SentFile::Named,
                },
            }
        };
        // The specification has to be one of a URL (7.11.5), and is read as one where it does
        // not say that it is.
        let url = match self.file(b"F") {
            Some(NamedFile::Url(url)) => Some(url),
            Some(NamedFile::Path(_)) => self.read(b"F", |file| match file.as_dict() {
                Some(file) => crate::embedded::file_name(self.resolver.doc, file),
                None => Some(decode_text_string(&file.as_string()?.bytes)),
            }),
            None => None,
        };
        SubmitForm {
            url,
            fields: self.fields(),
            empty_fields: has(2),
            canonical_dates: has(10),
            char_set: self.text(b"CharSet"),
            format,
        }
    }

    /// `/State`: groups, each with the last name before it, and none that have no name.
    fn layer_changes(&self) -> Vec<LayerChange> {
        let doc = self.resolver.doc;
        let changes = self.read(b"State", |list| {
            let mut to = None;
            let mut changes = Vec::new();
            for item in list.as_array()? {
                behind(doc, item, |value| match value {
                    Object::Name(name) => {
                        to = match doc.name_bytes(*name).as_deref() {
                            Some(b"ON") => Some(LayerState::On),
                            Some(b"OFF") => Some(LayerState::Off),
                            Some(b"Toggle") => Some(LayerState::Toggle),
                            _ => None,
                        }
                    }
                    Object::Dict(_) => {
                        let change = doc.object_named(item).zip(to);
                        let change = change.map(|(layer, to)| LayerChange { layer, to });
                        let size = size_of::<LayerChange>();
                        changes.extend(change.filter(|_| self.resolver.takes(size)));
                    }
                    _ => {}
                });
                if self.resolver.is_full() {
                    break;
                }
            }
            Some(changes)
        });
        changes.unwrap_or_default()
    }

    /// The steps of `/T`, a target dictionary with the next step in it: `None` where one of
    /// them leads nowhere, or they come round, which is an error of the file's for which an
    /// action is not performed (12.6.4.4).
    fn embedded_path(&self) -> Option<Vec<EmbeddedStep>> {
        let doc = self.resolver.doc;
        let key = doc.intern(b"T");
        let mut path = Vec::new();
        let mut been = HashSet::new();
        let mut next = self.dict.get(key).cloned();
        while let Some(target) = next {
            let named = doc.object_named(&target);
            if named.is_some_and(|target| !been.insert(target)) {
                doc.warn_once(named, WarningKind::ActionCycle);
                return None;
            }
            let target = doc.resolve(&target);
            let Some(dict) = target.as_dict() else {
                break;
            };
            let says = Entries {
                resolver: self.resolver,
                dict,
            };
            let step = says.embedded_step()?;
            if !self.resolver.takes(size_of::<EmbeddedStep>()) {
                return None;
            }
            path.push(step);
            next = dict.get(key).cloned();
        }
        Some(path)
    }

    fn embedded_step(&self) -> Option<EmbeddedStep> {
        match &*self.name(b"R")? {
            b"P" => Some(EmbeddedStep::Parent),
            b"C" => match self.bytes(b"N") {
                Some(name) => Some(EmbeddedStep::Child(name)),
                None => Some(EmbeddedStep::Attached {
                    page: match self.which(b"P")? {
                        Which::Index(at) => AttachedTo::Page(at),
                        Which::Name(name) => AttachedTo::Destination(name),
                        Which::Object(_) => return None,
                    },
                    annotation: match self.which(b"A")? {
                        Which::Index(at) => AttachedBy::Index(at),
                        Which::Name(name) => AttachedBy::Name(decode_text_string(&name)),
                        Which::Object(_) => return None,
                    },
                }),
            },
            _ => None,
        }
    }

    fn movie(&self) -> MovieAction {
        let annotation = self.reference(b"Annotation").map(MovieTarget::Annotation);
        let operations = [
            (&b"Play"[..], MovieOperation::Play),
            (b"Stop", MovieOperation::Stop),
            (b"Pause", MovieOperation::Pause),
            (b"Resume", MovieOperation::Resume),
        ];
        MovieAction {
            movie: annotation.or_else(|| self.text(b"T").map(MovieTarget::Title)),
            operation: self.one_of(b"Operation", &operations).unwrap_or_default(),
            playing: self.playing(),
        }
    }

    /// The entries of a movie activation dictionary (13.4 Table 296).
    fn playing(&self) -> MoviePlaying {
        let modes = [
            (&b"Once"[..], MovieMode::Once),
            (b"Open", MovieMode::Open),
            (b"Repeat", MovieMode::Repeat),
            (b"Palindrome", MovieMode::Palindrome),
        ];
        let doc = self.resolver.doc;
        let pair = |key: &[u8]| first_numbers_at::<2, _>(doc, self.dict, doc.intern(key));
        let scale = pair(b"FWScale").filter(|scale| scale.iter().all(|n| *n > 0.0));
        MoviePlaying {
            start: self.time(b"Start"),
            duration: self.time(b"Duration"),
            rate: self.number(b"Rate"),
            volume: self.volume(),
            controls: self.is(b"ShowControls"),
            mode: self.one_of(b"Mode", &modes),
            synchronous: self.is(b"Synchronous"),
            window_scale: scale.map(|[numerator, denominator]| numerator / denominator),
            window_place: pair(b"FWPosition").map(|place| place.map(|at| at.clamp(0.0, 1.0))),
        }
    }

    /// A time of a movie's: an integer, or a string of eight bytes that are one, by itself or
    /// before the scale it is in.
    fn time(&self, key: &[u8]) -> Option<MovieTime> {
        let doc = self.resolver.doc;
        let units = |value: &Object| match value {
            Object::Int(units) => Some(*units),
            Object::String(text) => {
                let bytes = <[u8; 8]>::try_from(text.bytes.as_slice()).ok()?;
                Some(i64::from_be_bytes(bytes))
            }
            _ => None,
        };
        self.read(key, |value| {
            let (units, scale) = match value {
                Object::Array(items) => {
                    let scale = items.get(1).and_then(|scale| integer(doc, scale));
                    (behind(doc, items.first()?, units)?, scale)
                }
                own => (units(own)?, None),
            };
            Some(MovieTime { units, scale })
        })
    }

    fn artwork_view(&self) -> Option<ArtworkView> {
        let names = [
            (&b"F"[..], ArtworkView::First),
            (b"L", ArtworkView::Last),
            (b"N", ArtworkView::Next),
            (b"P", ArtworkView::Previous),
            (b"D", ArtworkView::Default),
        ];
        self.read(b"V", |view| match view {
            Object::Name(_) => self.one_of(b"V", &names),
            Object::Dict(_) => self.object(b"V").map(ArtworkView::Own),
            Object::Int(at) => u32::try_from(*at).ok().map(ArtworkView::Index),
            Object::String(_) => {
                let name = self.copied(view)?;
                Some(ArtworkView::Name(decode_text_string(&name)))
            }
            _ => None,
        })
    }

    /// `/A` of a command: one argument, or an array of them.
    fn arguments(&self) -> Vec<CommandArgument> {
        let argument = |value: &Object| match value {
            Object::String(_) => {
                let text = self.copied(value)?;
                Some(CommandArgument::Text(decode_text_string(&text)))
            }
            Object::Int(n) => Some(CommandArgument::Integer(*n)),
            Object::Real(n) => Some(CommandArgument::Number(*n)),
            Object::Bool(is) => Some(CommandArgument::Boolean(*is)),
            _ => None,
        };
        let arguments = self.read(b"A", |value| match value {
            Object::Array(items) => {
                let items = items.iter().take_while(|_| {
                    let size = size_of::<CommandArgument>();
                    self.resolver.takes(size)
                });
                let doc = self.resolver.doc;
                Some(
                    items
                        .filter_map(|item| behind(doc, item, argument))
                        .collect(),
                )
            }
            one => Some(argument(one).into_iter().collect()),
        });
        arguments.unwrap_or_default()
    }
}

/// How many bytes a copy of `object` comes to.
fn weight(object: &Object) -> usize {
    let within: usize = match object {
        Object::String(text) => text.bytes.len(),
        Object::Array(items) => items.iter().map(weight).sum(),
        Object::Dict(dict) => {
            let values = dict.iter().map(|(_, value)| value);
            values.map(|value| size_of::<Name>() + weight(value)).sum()
        }
        _ => 0,
    };
    size_of::<Object>() + within
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::appearance::tests::{form_doc, parsed};
    use crate::doc::CosDocument;
    use crate::limits;

    fn read(doc: &CosDocument, action: &str) -> Option<Action> {
        Resolver::new(doc).action(&parsed(doc, action))
    }

    fn told(doc: &CosDocument, kind: WarningKind) -> Vec<Option<ObjRef>> {
        let warnings = doc.warnings();
        let told = warnings.iter().filter(|warning| warning.kind == kind);
        told.map(|warning| warning.object).collect()
    }

    /// 7.3.10: whatever an action says may be said by objects of their own, down to an item of
    /// an array; and what is not of the type its table has for it is as if it were not there.
    #[test]
    fn an_action_is_read_wherever_it_says_what_it_does() {
        let doc = form_doc(
            "",
            &[
                "/Hide",
                "[6 0 R 7 0 R 8 0 R]",
                "(group.name)",
                "<< /Type /Annot /Subtype /Widget /Rect [0 0 1 1] >>",
                "42",
                "false",
                "[10 0 R 11 0 R 12 0 R 11 0 R]",
                "/OFF",
                "<< /Type /OCG /Name (Layer) >>",
                "/Toggle",
                "[8 0 R 15 0 R]",
                "600",
            ],
        );
        assert_eq!(
            read(&doc, "<< /S 4 0 R /T 5 0 R /H 9 0 R >>"),
            Some(Action::Hide {
                targets: vec![
                    ActionTarget::Field("group.name".to_owned()),
                    ActionTarget::Object(ObjRef::new(7, 0)),
                ],
                hide: false,
            })
        );
        // Without a name before it, a group is told nothing.
        let layer = ObjRef::new(12, 0);
        let state = "<< /S /SetOCGState /State [12 0 R 11 0 R 12 0 R 13 0 R 12 0 R /On 12 0 R] >>";
        assert_eq!(
            read(&doc, state),
            Some(Action::SetOcgState {
                changes: vec![
                    LayerChange {
                        layer,
                        to: LayerState::Off,
                    },
                    LayerChange {
                        layer,
                        to: LayerState::Toggle,
                    },
                ],
                preserve_radio: true,
            })
        );
        let movie = "<< /S /Movie /Start 14 0 R /Duration (12345678) /Volume 4 /FWScale [1 0] \
                     /Mode /Whenever /T 6 0 R >>";
        let time = |units, scale| Some(MovieTime { units, scale });
        assert_eq!(
            read(&doc, movie),
            Some(Action::Movie(MovieAction {
                movie: Some(MovieTarget::Title("group.name".to_owned())),
                operation: MovieOperation::Play,
                playing: MoviePlaying {
                    start: time(42, Some(600)),
                    duration: time(i64::from_be_bytes(*b"12345678"), None),
                    volume: Some(1.0),
                    ..MoviePlaying::default()
                },
            }))
        );
        assert_eq!(
            read(&doc, "<< /S /Sound /Sound 7 0 R /Volume (loud) >>"),
            Some(Action::Sound {
                sound: None,
                volume: 1.0,
                synchronous: false,
                repeat: false,
                mix: false,
            })
        );
    }

    /// 12.6.4.4: each step of the way to an embedded file is written in the one before it. One
    /// that leads nowhere, or back into the way, is no action to perform, and that they come
    /// round is said of the step they come round to.
    #[test]
    fn a_way_to_an_embedded_file_ends() {
        let doc = form_doc(
            "",
            &[
                "<< /R /C /N (one.pdf) /T 5 0 R >>",
                "<< /R /P /T 4 0 R >>",
                "<< /R /C /P 0 /A 1 /T << /R /P >> >>",
            ],
        );
        let nowhere = Action::Other {
            subtype: b"GoToE".to_vec(),
        };
        let to = |target: &str| read(&doc, &format!("<< /S /GoToE /T {target} >>"));
        assert_eq!(to("<< /R /C >>"), Some(nowhere.clone()));
        assert_eq!(to("<< /R /N /N (one.pdf) >>"), Some(nowhere.clone()));
        assert_eq!(to("<< /R /P /T << /R /C /P 0 >> >>"), Some(nowhere.clone()));
        assert_eq!(told(&doc, WarningKind::ActionCycle), []);
        assert_eq!(to("4 0 R"), Some(nowhere));
        let first = Some(ObjRef::new(4, 0));
        assert_eq!(told(&doc, WarningKind::ActionCycle), [first]);

        let path = vec![
            EmbeddedStep::Attached {
                page: AttachedTo::Page(0),
                annotation: AttachedBy::Index(1),
            },
            EmbeddedStep::Parent,
        ];
        assert_eq!(
            to("6 0 R"),
            Some(Action::GoToE {
                file: None,
                dest: None,
                new_window: None,
                path,
            })
        );
    }

    /// 12.7.5.2 Table 237: a flag counts where the format it is of is the one that is asked
    /// for, and the document itself is asked for before XFDF, and that before an HTML form.
    #[test]
    fn the_flags_of_a_submission_are_its_format() {
        let doc = form_doc("", &[]);
        let sent = |bits: &[u32]| {
            let flags: u32 = bits.iter().map(|bit| 1 << (bit - 1)).sum();
            let action = format!("<< /S /SubmitForm /F (https://example.org) /Flags {flags} >>");
            match read(&doc, &action) {
                Some(Action::SubmitForm(sent)) => sent,
                other => panic!("{other:?}"),
            }
        };
        let fdf = |updates, annotations, file| SubmitFormat::Fdf {
            updates,
            annotations,
            file,
        };
        let plain = sent(&[]);
        assert_eq!(plain.url.as_deref(), Some("https://example.org"));
        assert_eq!(plain.format, SubmitFormat::default());
        assert!(!plain.empty_fields && !plain.canonical_dates);
        assert_eq!(plain.char_set, None);
        // Without `/Fields` the first flag says nothing.
        assert_eq!(sent(&[1]), plain);
        assert!(sent(&[2]).empty_fields && sent(&[10]).canonical_dates);

        let (get, post) = (SubmitMethod::Get, SubmitMethod::Post);
        let html = |method, coordinates| SubmitFormat::Html {
            method,
            coordinates,
        };
        for (bits, format) in [
            (&[4, 5][..], SubmitFormat::default()),
            (&[7], fdf(true, SentAnnotations::None, SentFile::Named)),
            (&[8], fdf(false, SentAnnotations::All, SentFile::Named)),
            (&[8, 11], fdf(false, SentAnnotations::Own, SentFile::Named)),
            (&[11], SubmitFormat::default()),
            (
                &[12, 14],
                fdf(false, SentAnnotations::None, SentFile::Unsaid),
            ),
            (&[14], fdf(false, SentAnnotations::None, SentFile::Embedded)),
            (&[3], html(post, false)),
            (&[3, 4, 5, 7, 8], html(get, true)),
            (&[6, 3, 4], SubmitFormat::Xfdf),
            (&[9, 6, 3], SubmitFormat::Pdf { method: post }),
            (&[9, 4], SubmitFormat::Pdf { method: get }),
        ] {
            assert_eq!(sent(bits).format, format, "{bits:?}");
        }
    }

    /// A list that is empty is one that has no field in it, and is not one that is not there
    /// (12.7.5.3 Table 238).
    #[test]
    fn an_empty_list_of_fields_is_a_list() {
        let doc = form_doc("", &["[]"]);
        for (entries, fields) in [
            ("", FieldSelection::All),
            ("/Fields null /Flags 1", FieldSelection::All),
            ("/Fields 4 0 R", FieldSelection::Only(Vec::new())),
            ("/Fields [] /Flags 1", FieldSelection::AllBut(Vec::new())),
            (
                "/Fields [(a) (b.c)] /Flags 1",
                FieldSelection::AllBut(vec![
                    ActionTarget::Field("a".to_owned()),
                    ActionTarget::Field("b.c".to_owned()),
                ]),
            ),
        ] {
            let read = read(&doc, &format!("<< /S /ResetForm {entries} >>"));
            assert_eq!(read, Some(Action::ResetForm(fields)), "{entries}");
        }
    }

    /// Any number of annotations may name one action, and what one resolver copies of it for
    /// them is bounded: past that an action is told by its type, and that it is so once.
    #[test]
    fn what_the_actions_say_is_copied_as_far_as_it_is_let() {
        let uri = "u".repeat(1 << 20);
        let doc = form_doc("", &[&format!("<< /S /URI /URI ({uri}) >>")]);
        let resolver = Resolver::new(&doc);
        let action = doc.get(ObjRef::new(4, 0)).expect("an action");
        let action = action.as_dict().expect("a dictionary");
        for _ in 0..limits::MAX_ACTION_BYTES / uri.len() {
            let read = resolver.action(action);
            assert!(matches!(read, Some(Action::Uri(read)) if read.len() == uri.len()));
        }
        assert_eq!(told(&doc, WarningKind::ActionsTruncated), []);
        assert!(!resolver.is_cut());
        for _ in 0..2 {
            let subtype = b"URI".to_vec();
            assert_eq!(resolver.action(action), Some(Action::Other { subtype }));
        }
        assert_eq!(told(&doc, WarningKind::ActionsTruncated), [None]);
        assert!(resolver.is_cut());
        // What is read by itself has the room to itself.
        assert!(matches!(
            read(&doc, "<< /S /Named /N /Print >>"),
            Some(Action::Named(_))
        ));
    }
}
