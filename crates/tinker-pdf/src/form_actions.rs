//! What the actions of a document say (12.6, 12.7.5): the types that the arms of
//! [`Action`](crate::Action) hold, each with the entries that the table of its type has.
//!
//! An action is read, and nothing is performed by reading it. One may be followed by others,
//! and [`Document::actions_of`](crate::Document::actions_of) has all that activating a link
//! or another annotation sets off, in the order in which it is performed.
//!
//! Those that are on the document alone, which hide annotations, turn layers and reset the
//! form, an editor performs ([`DocumentEditor::perform`](crate::DocumentEditor::perform));
//! any other it hands back, for the host to do or to leave. What a submit-form action is to
//! send, [`submission`] makes for the host to send, and the file that an import-data action
//! names, [`import_data`] puts into the form once the host has read it.
//!
//! ```
//! use tinker_pdf::form_actions::{FieldSelection, Performed};
//! use tinker_pdf::{Action, Document};
//!
//! # let file: &[u8] = b"%PDF-1.7
//! # 1 0 obj
//! # << /Type /Catalog /Pages 2 0 R >>
//! # endobj
//! # 2 0 obj
//! # << /Type /Pages /Kids [3 0 R] /Count 1 >>
//! # endobj
//! # 3 0 obj
//! # << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Annots [4 0 R] >>
//! # endobj
//! # 4 0 obj
//! # << /Type /Annot /Subtype /Link /Rect [20 20 80 40]
//! #    /A << /S /ResetForm /Next << /S /Named /N /FirstPage >> >> >>
//! # endobj
//! # trailer
//! # << /Size 5 /Root 1 0 R >>
//! # %%EOF";
//! let document = Document::open(file)?;
//! let link = document.page(0).expect("a page").links()[0].reference.expect("an object");
//! let actions = document.actions_of(link);
//! assert_eq!(actions[0], Action::ResetForm(FieldSelection::All));
//!
//! let mut editor = document.editor();
//! for action in actions {
//!     match editor.perform(action) {
//!         Performed::Applied(applied) => assert!(applied.missing.is_empty()),
//!         Performed::Request(Action::Named(place)) => assert_eq!(place, b"FirstPage"),
//!         Performed::Request(other) => println!("{:?} is not done", other.subtype()),
//!         _ => {}
//!     }
//! }
//! # Ok::<(), tinker_pdf::OpenError>(())
//! ```
//!
//! Feature documentation: `docs/features/document-model.md`, and `docs/features/forms.md` for
//! what is sent and what is taken in.

mod html;
mod import;
mod submit;

pub use import::{import_data, import_file, import_file_with, ImportedData};
pub use submit::{submission, submission_by, ReadFile, Sender, Submission, SubmitError};
pub use tinker_pdf_cos::dest::{
    ActionTarget, ArtworkView, AttachedBy, AttachedTo, BeadTarget, CommandArgument, EmbeddedStep,
    FieldSelection, LayerChange, LayerState, MovieAction, MovieMode, MovieOperation, MoviePlaying,
    MovieTarget, MovieTime, RenditionAction, RenditionOperation, SentAnnotations, SentFile,
    SubmitForm, SubmitFormat, SubmitMethod, ThreadTarget,
};
/// Where a document has an action and what sets it off, which [`Document::actions_at`] reads and
/// [`crate::DocumentEditor::set_actions`] writes, and why it may not.
pub use tinker_pdf_cos::edit::{ActionError, ActionPlace, DocumentEvent, PageEvent};
pub use tinker_pdf_cos::edit::{Applied, Performed};
pub use tinker_pdf_cos::filespec::{FilePath, NamedFile};
/// Which fields a [`FieldSelection`] is of ([`FieldSelection::among`]).
pub use tinker_pdf_cos::form::Selected;
pub use tinker_pdf_cos::UnwritableAction;

use tinker_pdf_cos::{Action, ObjRef, Object, Resolver};

use crate::Document;

impl Document {
    /// What activating the object `holder` sets off, in the order in which it is performed
    /// (12.6.2): the actions of a link, of another annotation or of an entry of the outline,
    /// which is where its `/Dest` says to go, or its `/A` and all that follows that.
    ///
    /// An action that comes round to itself is not performed again from what follows it, and
    /// [`WarningKind::ActionCycle`](crate::WarningKind::ActionCycle) says so of it among
    /// [`Document::warnings`]. Empty where there is no action, and for an object that is
    /// none of these.
    ///
    /// Where the links of a page lead, each with all that following it sets off:
    ///
    /// ```
    /// # use tinker_pdf::{Action, Annotation, Document, DocumentBuilder, Target, annotate};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = Document::open(builder.finish())?.editor();
    /// # let link = Annotation::link((20.0, 20.0, 80.0, 40.0));
    /// # let target = Target::Uri("https://example.com/terms".to_string());
    /// # annotate::add_link(&mut editor, 0, &link, &target)?;
    /// # let document = Document::open(editor.save(&Default::default()))?;
    /// for link in document.page(0).ok_or("no page")?.links() {
    ///     let actions = document.actions_of(link.reference.ok_or("held in the page")?);
    ///     let [Action::Uri(uri)] = &actions[..] else { return Err("something else".into()) };
    ///     assert_eq!(uri, b"https://example.com/terms");
    /// }
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn actions_of(&self, holder: ObjRef) -> Vec<Action> {
        let object = self.inner.get(holder);
        let dict = object.as_ref().ok().and_then(|object| object.as_dict());
        dict.map_or(Vec::new(), |dict| {
            Resolver::new(&self.inner).actions_of(dict)
        })
    }

    /// What `place` sets off, in the order in which it is performed (12.6.2, 12.6.3): as the
    /// document is opened, as something is done to it, to a page, a field or an annotation, or as
    /// an annotation is activated. Nothing, where the document has no such place, or nothing is
    /// done there. [`crate::DocumentEditor::set_actions`] writes it.
    ///
    /// Of a field whose widgets differ in what is done as something is done to each, it is that
    /// of the first that has something done.
    ///
    /// What a document does as it is opened, for somebody to look at before that is done:
    ///
    /// ```
    /// # use tinker_pdf::form_actions::ActionPlace;
    /// # use tinker_pdf::{Action, Document, DocumentBuilder};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = Document::open(builder.finish())?.editor();
    /// let named = Action::Named(b"Print".to_vec());
    /// editor.set_actions(&ActionPlace::Open, &[named.clone()])?;
    /// let document = Document::open(editor.save(&Default::default()))?;
    /// assert_eq!(document.actions_at(&ActionPlace::Open), [named]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn actions_at(&self, place: &ActionPlace) -> Vec<Action> {
        tinker_pdf_cos::actions_at(&self.inner, place)
    }

    /// The actions that the value of an entry sets off, as [`Document::actions_of`] has
    /// those of an annotation: of the catalog's `/OpenAction`, which may be a destination
    /// instead, or of an entry of an `/AA` (12.6.3).
    ///
    /// ```
    /// # use tinker_pdf::form_actions::ActionPlace;
    /// # use tinker_pdf::{Action, Document, DocumentBuilder};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = Document::open(builder.finish())?.editor();
    /// # let named = |name: &[u8]| Action::Named(name.to_vec());
    /// # editor.set_actions(&ActionPlace::Open, &[named(b"LastPage"), named(b"Print")])?;
    /// # let document = Document::open(editor.save(&Default::default()))?;
    /// // The entry of the catalog itself, whose first action has another after it.
    /// let cos = document.cos();
    /// let catalog = cos.catalog().ok_or("no catalog")?;
    /// let entry = cos.resolve_key(&catalog, cos.intern(b"OpenAction"));
    /// let chain = document.action_chain(&entry);
    /// assert_eq!(chain, [Action::Named(b"LastPage".to_vec()), Action::Named(b"Print".to_vec())]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn action_chain(&self, entry: &Object) -> Vec<Action> {
        Resolver::new(&self.inner).chain(entry)
    }
}
