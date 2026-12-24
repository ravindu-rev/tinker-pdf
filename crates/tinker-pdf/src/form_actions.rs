//! What the actions of a document say (12.6, 12.7.5): the types that the arms of
//! [`Action`](crate::Action) hold, each with the entries that the table of its type has.
//!
//! An action is read, and nothing is performed by reading it.
//!
//! ```
//! use tinker_pdf::form_actions::FieldSelection;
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
//! # << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Annots [<< /Type /Annot /Subtype /Link
//! #    /Rect [20 20 80 40] /A << /S /ResetForm >> >>] >>
//! # endobj
//! # trailer
//! # << /Size 4 /Root 1 0 R >>
//! # %%EOF";
//! let document = Document::open(file)?;
//! let page = document.page(0).expect("a page");
//! for link in page.links() {
//!     if let Some(Action::ResetForm(FieldSelection::All)) = link.target {
//!         println!("clears the form");
//!     }
//! }
//! # Ok::<(), tinker_pdf::OpenError>(())
//! ```
//!
//! Feature documentation: `docs/features/document-model.md`.

pub use tinker_pdf_cos::dest::{
    ActionTarget, ArtworkView, AttachedBy, AttachedTo, BeadTarget, CommandArgument, EmbeddedStep,
    FieldSelection, LayerChange, LayerState, MovieAction, MovieMode, MovieOperation, MoviePlaying,
    MovieTarget, MovieTime, RenditionAction, RenditionOperation, SentAnnotations, SentFile,
    SubmitForm, SubmitFormat, SubmitMethod, ThreadTarget,
};
pub use tinker_pdf_cos::filespec::{FilePath, NamedFile};
