//! Editing an existing document (phase 10).
//!
//! An editor is an **overlay**, not a mutation: the document it was opened
//! from is never touched, changed objects accumulate in a map, and saving
//! writes either the overlay alone (an incremental update, which keeps the
//! original bytes intact for any signature over them) or the whole graph.
//!
//! That shape is what makes concurrent readers safe — they keep reading the
//! document they already have — and what makes an edit undoable by simply
//! dropping the editor.
//!
//! The editor's state and the primitives every edit is made of live here; the
//! operations are grouped by concern in child modules, each adding its own
//! `impl DocumentEditor` block. A child module sees the private fields, so an
//! operation added later is a new file rather than a longer one.

use std::any::Any;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use crate::appearance::{RichTexts, StandIns};
use crate::doc::{CosDocument, CosError};
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::source::{ReadSince, SourceMiss};
use crate::work::Work;
use crate::write::{self, StreamData, Written};

mod actions;
pub mod annot;
mod annotations;
mod archival;
mod articles;
mod associated;
mod basis;
mod boxes;
mod collection;
mod dests;
mod docops;
mod emptied;
mod external;
mod fields;
mod files;
mod flatten;
mod forms;
mod graft;
mod intents;
mod journal;
mod layers;
mod looks;
mod metadata;
mod overlay;
mod page_ops;
mod painting;
mod part;
mod paths;
mod pictures;
mod removed;
mod renamed;
mod restated;
mod sanitise;
mod save;
mod shared;
#[cfg(feature = "signing")]
mod signing;
mod space;
mod stamp;
mod structure;
mod templates;
#[cfg(test)]
mod tests;
mod threads;
mod to_unicode;
mod trailer;
mod trees;
mod triggers;
mod unsign;
mod unstamp;
mod view;

pub use forms::{
    AddFieldError, AddFieldRejection, ChoiceOption, FillError, FillRejection, Given, NewField,
    NewFieldKind, RadioButton, SkippedWidget, WidgetDefect,
};

pub use actions::{Applied, Performed};
pub use articles::ArticleError;
pub use associated::{AssociateError, FileHolder};
pub use collection::PortfolioError;
pub use docops::{byte_file_name, pdf_date, PageLabelError, PageLabelRange};
#[doc(hidden)]
pub use emptied::{DrawnItem, Holders, Unsaid};
pub use external::InternaliseError;
pub use files::{AttachError, Detached, EmbeddedFile};
pub use flatten::{FlattenPolicy, FlattenUsage, Flattened, KeptAnnotation, WhyKept};
pub use graft::GraftMap;
#[doc(hidden)]
pub use journal::Entered;
pub use journal::{Journal, JournalEntry, JournalError, OpenOperation};
pub use layers::{LayerUsage, PageElement, PrintElement};
pub use metadata::MetadataSync;
pub use paths::{EntryHolder, ObjectPath, ObjectPathError, PathStep};
pub use pictures::PageDrawing;
pub use restated::{Dressing, FieldEvent, FlagChange};
pub use sanitise::{DeletedObject, Removal, RemovedEntry, Sanitise, SanitiseReport};
pub use save::SaveRefusal;
use shared::{Overlay, Shared, SharedSet};
pub use space::PageLayout;
#[doc(hidden)]
pub use stamp::drawn_over;
pub use stamp::{PageForm, StampPlacement, NEUTRAL as NEUTRAL_OPERATORS};
#[doc(hidden)]
pub use templates::{LaidTemplate, MadePage, MadePages, MadeTemplate, TemplateSource, Unlaid};
pub use templates::{SpawnError, SpawnedPage};
pub use to_unicode::{ToUnicodeAdded, ToUnicodeError};
pub use triggers::{actions_at, ActionError, ActionPlace, DocumentEvent, PageEvent};

/// A copy of `dict` with one key gone.
///
/// Removing an entry is rare enough that [`Dict`] has no method for it, and
/// rare enough that rebuilding is cheaper than carrying one.
pub(crate) fn without(dict: &Dict, key: Name) -> Dict {
    let mut out = Dict::with_capacity(dict.len());
    for (name, value) in dict.iter() {
        if *name != key {
            out.insert(*name, value.clone());
        }
    }
    out
}

/// Edits layered over an open document.
///
/// The document stays as it was opened: what is changed is the editor's, until a save writes
/// the two together.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{pages, CosDocument, DocumentBuilder, DocumentEditor, WriteOptions};
/// # let mut builder = DocumentBuilder::new();
/// # for _ in 0..3 {
/// #     builder.add_page(200.0, 100.0, |_| {});
/// # }
/// let document = CosDocument::open(builder.finish())?;
/// let mut editor = DocumentEditor::new(Arc::new(document));
/// assert!(!editor.is_dirty());
/// editor.delete_page(0);
/// editor.rotate_page(1, 90);
/// assert!(editor.is_dirty());
/// assert_eq!(editor.page_count(), 2);
/// assert_eq!(pages::count(editor.document()), 3);
///
/// let saved = CosDocument::open(editor.save(&WriteOptions::default()))?;
/// assert_eq!(pages::count(&saved), 2);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub struct DocumentEditor {
    doc: Arc<CosDocument>,
    /// Objects this editor has replaced or added.
    overlay: Overlay,
    /// Objects deleted, which are written as null so references to them
    /// resolve to nothing rather than to stale data.
    deleted: SharedSet,
    /// The next unused object number, past every one that something was put under
    /// ([`crate::xref::unused_past`]).
    ///
    /// **Restored by a rollback**, so an abandoned edit hands its numbers
    /// back. The alternative was considered and rejected: numbers allocated
    /// inside a transaction that rolls back are not in the overlay afterwards,
    /// so nothing is ever written at them, and leaving `next` advanced burns a
    /// number per allocation for the life of the editor. A form whose
    /// calculation is attempted and abandoned on every keystroke would climb
    /// through the number space, and each gap splits the appended
    /// cross-reference table into another subsection (7.5.4) and lifts the
    /// trailer's `/Size`, so the file grows on every *failed* edit -- which is
    /// the one edit that is supposed to cost nothing. It also contradicts the
    /// rule the page operations already keep: a refused edit leaves the editor
    /// genuinely unchanged, not merely unchanged in content.
    ///
    /// The cost is that a number **is reused**. An [`ObjRef`] handed out
    /// inside a rolled-back transaction -- by [`DocumentEditor::allocate`],
    /// [`DocumentEditor::insert_page`], [`DocumentEditor::import_page`] or
    /// [`DocumentEditor::add_annotation`] -- is void the moment the rollback
    /// happens, and a later allocation may give the same number to something
    /// else. Holding one across the boundary therefore addresses a different
    /// object rather than nothing. That is the same contract a database gives
    /// for a row id from a rolled-back transaction, and it is stated here
    /// because the alternative failure -- a reference that silently resolves
    /// to nothing -- is not obviously better and costs a file that grows.
    next: u32,
    /// The page order, as references, once it has been disturbed.
    page_order: Option<Arc<Vec<ObjRef>>>,
    /// The pages [`DocumentEditor::delete_page`] and
    /// [`DocumentEditor::keep_pages`] took out of the page order, by their
    /// numbers: what else the document says of them a save leaves out
    /// ([`DocumentEditor::without_removed_pages`]), and they are here until
    /// one does or they are back in the order.
    removed_pages: SharedSet,
    /// Whether a save leaves out what nothing in the document leads to
    /// ([`DocumentEditor::shed_loose`]).
    sheds_loose: bool,
    /// Trailer entries (7.5.5) this editor sets, laid over the document's
    /// own by every save: incremental, rewrite and signed.
    ///
    /// Held here rather than in an [`crate::write::ObjectSet`] trailer hint,
    /// which only the cross-reference-stream path reads; the trailer a save
    /// hands the writer is the one thing all three paths share.
    trailer: Arc<Dict>,
    /// Whether anything was copied in from an encrypted document —
    /// [`DocumentEditor::import_page`], [`DocumentEditor::import_page_as_form`],
    /// or what [`DocumentEditor::note_encrypted_source`] says was — whose
    /// objects arrive as plaintext, since the source was authenticated to read
    /// them. [`DocumentEditor::check_save`] reads it.
    encrypted_source: bool,
    /// The objects this editor wrote as copies of the document's own, each
    /// with the object it copies ([`DocumentEditor::record_copy`]).
    copies: Shared<ObjRef>,
    /// The objects this editor made through a [`GraftMap`], each with the map
    /// it was and the source's number for it: what holds a map to its word
    /// once a copy is deleted, or a rollback hands its number to something
    /// else.
    grafted: Shared<(u64, u32)>,
    /// The objects this editor drew annotations' looks in, for a later look of the same
    /// annotation to be written over.
    drawings: looks::Drawings,
    /// Which page has which annotation, as far as was asked.
    whereabouts: threads::Whereabouts,
    /// The objects this editor wrote segments in that JBIG2 images share
    /// ([`DocumentEditor::add_image`]). A hint of the same kind.
    segments: Vec<u32>,
    /// The tally [`DocumentEditor::count_work`] started, which the editor's
    /// page walks and decodes and every pass over it count into until it is
    /// dropped.
    ///
    /// **Not restored by a rollback**: a rolled-back edit's work was done,
    /// and a count is of work done, not of what was kept.
    work: Option<Arc<Work>>,
    /// Which state of which editor this is ([`DocumentEditor::revision`]).
    ///
    /// **Not restored by a rollback**, which makes a new one: what a caller
    /// worked out from the state rolled back is not to be taken for the
    /// state rolled back to.
    revision: u64,
    /// How many bytes of the file follow the revision this editor was opened
    /// over by [`CosDocument::roll_back`], and `None` where it was not. That
    /// they are left out is a change no edit made, and one an update has
    /// written once it writes the document's bytes.
    left_out: Option<u64>,
    /// The faces an annotation's text is drawn in where no font of the document's has
    /// a glyph for it ([`DocumentEditor::set_stand_ins`]). Not an edit, so a rollback
    /// keeps it.
    stand_ins: Option<Arc<dyn StandIns>>,
    /// Who sets the rich text of what is drawn ([`DocumentEditor::set_rich_texts`]). Not
    /// an edit either.
    rich_texts: Option<Arc<dyn RichTexts>>,
    /// What a pass over this editor left for the next one ([`DocumentEditor::leave_note`]),
    /// and the revision of the state it is of, which is the only one it is handed out in.
    note: Option<(u64, Box<dyn Any + Send + Sync>)>,
    /// What was done with this editor since it was asked to keep that
    /// ([`DocumentEditor::keep_journal`]). Not of the state it is in, so a rollback leaves
    /// it to say what became of what was rolled back.
    journal: Option<Box<journal::Kept>>,
}

/// The next revision any editor's change makes: one count for them all, so
/// that no two states are ever given the same one.
static REVISIONS: AtomicU64 = AtomicU64::new(1);

/// An edit that [`DocumentEditor::begin_attempt`] began, for
/// [`DocumentEditor::end_attempt`] to end.
///
/// A page of a document that is on its way is turned as soon as all that is read for it has
/// come:
///
/// ```
/// # use std::ops::Range;
/// # use std::sync::{Arc, Mutex};
/// # use tinker_pdf_cos::{
/// #     ByteSource, CosDocument, DocumentBuilder, DocumentEditor, SliceSource, SourceMiss,
/// # };
/// # /// A document that is on its way: its end is here from the start.
/// # struct Arriving {
/// #     whole: SliceSource,
/// #     here: Mutex<Vec<Range<u64>>>,
/// # }
/// # impl Arriving {
/// #     fn fetch(&self, range: Range<u64>) {
/// #         self.here.lock().unwrap().push(range);
/// #     }
/// # }
/// # impl ByteSource for Arriving {
/// #     fn len(&self) -> u64 {
/// #         self.whole.len()
/// #     }
/// #     fn read(&self, range: Range<u64>) -> Result<Arc<[u8]>, SourceMiss> {
/// #         let here = self.here.lock().unwrap();
/// #         let is_here = |at| here.iter().any(|one| one.contains(&at));
/// #         if (range.start..range.end.min(self.len())).all(is_here) {
/// #             return self.whole.read(range);
/// #         }
/// #         Err(SourceMiss::at(range))
/// #     }
/// # }
/// # let mut builder = DocumentBuilder::new();
/// # for _ in 0..200 {
/// #     builder.add_page(200.0, 100.0, |page| page.raw(b"0 0 100 50 re f"));
/// # }
/// # let whole = SliceSource::new(builder.finish());
/// # let ends = [0..4096, whole.len() - 24 * 1024..whole.len()];
/// # let source = Arc::new(Arriving { whole, here: Mutex::new(ends.to_vec()) });
/// # let document = Arc::new(CosDocument::open_source(source.clone())?);
/// let mut editor = DocumentEditor::new(document);
/// let turned = loop {
///     let attempt = editor.begin_attempt();
///     let turned = editor.rotate_page(100, 90);
///     match editor.end_attempt(attempt) {
///         Ok(()) => break turned,
///         Err(SourceMiss { needed }) => source.fetch(needed),
///     }
/// };
/// assert!(turned);
/// assert_eq!(editor.page_rotation(100), Some(90));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[must_use = "an attempt that is dropped is not put back"]
pub struct OpenAttempt {
    read: ReadSince,
    /// The state before it, of a document that may lack something.
    saved: Option<EditCheckpoint>,
    _entry: Entered,
}

/// Everything a rollback restores: an editor's state, taken as a value.
///
/// One checkpoint undoes any number of attempts: here, how many bytes each page takes in a file
/// of its own.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, WriteOptions};
/// # let mut builder = DocumentBuilder::new();
/// # for lines in [1, 200] {
/// #     let content = b"0 0 m 100 50 l S\n".repeat(lines);
/// #     builder.add_page(200.0, 100.0, |page| page.raw(&content));
/// # }
/// # let document = Arc::new(CosDocument::open(builder.finish())?);
/// let mut editor = DocumentEditor::new(document);
/// let options = WriteOptions {
///     garbage_collect: true,
///     ..WriteOptions::default()
/// };
/// let whole = editor.checkpoint();
/// let mut sizes = Vec::new();
/// for page in 0..editor.page_count() {
///     editor.keep_pages(&[page]);
///     sizes.push(editor.save(&options).len());
///     editor.restore(&whole);
/// }
/// assert!(sizes[0] < sizes[1]);
/// assert_eq!(editor.page_count(), 2);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// Exhaustive by construction: [`DocumentEditor`] holds these eleven fields and
/// others -- the `Arc<CosDocument>` it overlays, which is immutable and
/// therefore has nothing to restore; how much of the file that document leaves
/// out, which is as fixed as it is; the tally
/// [`DocumentEditor::count_work`] starts, which a rollback keeps because the
/// work it counted was done; the revision, which a rollback advances as any
/// change does; the faces [`DocumentEditor::set_stand_ins`] gave it and who
/// [`DocumentEditor::set_rich_texts`] has set its rich text, which are no edit;
/// where it last found each annotation, which is looked at again before
/// it is used; what a pass noted for the next, which holds for one revision
/// alone; and the journal, whose entries are such states themselves. A field added
/// to the editor without being added here is a silent
/// hole in every transaction, which is why the two declarations sit next to each
/// other.
///
/// **A value, not an open transaction.** This is what
/// [`DocumentEditor::transaction`] uses internally, made public so the same
/// semantics can be had without a closure -- which is what a foreign-function
/// boundary needs, because closures do not cross one (ruling 11:
/// `docs/design/bindings-write.md`). The distinction that keeps that safe is
/// that there is no *state* here to misuse. Taking one changes nothing;
/// dropping one commits nothing, because nothing was pending;
/// [`DocumentEditor::restore`] is idempotent, so restoring twice is restoring
/// once. The failure a `begin`/`commit`/`rollback` triple has -- an editor
/// left in a condition a later reader cannot classify -- has no spelling here.
///
/// The fields stay private. A checkpoint is meaningful only to the editor it
/// came from, and this crate does not promise which things an editor keeps.
///
/// It holds with the editor, and with every other checkpoint, whatever none of
/// them has written since: taking one copies nothing, and what is edited after
/// it costs a checkpoint that is held the objects that are replaced.
///
/// Restoring a checkpoint into a *different* editor is not checked and not
/// meaningful: object numbers are relative to the document, so the result is
/// an overlay addressing objects of another file. Nothing panics -- ruling 1
/// binds this crate -- and nothing else is promised.
#[derive(Clone)]
pub struct EditCheckpoint {
    overlay: Overlay,
    deleted: SharedSet,
    next: u32,
    page_order: Option<Arc<Vec<ObjRef>>>,
    removed_pages: SharedSet,
    sheds_loose: bool,
    trailer: Arc<Dict>,
    encrypted_source: bool,
    copies: Shared<ObjRef>,
    grafted: Shared<(u64, u32)>,
    drawings: looks::Drawings,
}

impl core::fmt::Debug for EditCheckpoint {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        // The overlay's contents are a document's objects, which is not what
        // a caller printing a checkpoint wants to see; the sizes are.
        f.debug_struct("EditCheckpoint")
            .field("written", &self.overlay.len())
            .field("deleted", &self.deleted.len())
            .field("next", &self.next)
            .field("page_order_disturbed", &self.page_order.is_some())
            .field("removed_pages", &self.removed_pages.len())
            .field("trailer_entries", &self.trailer.len())
            .field("copies", &self.copies.len())
            .field("grafted", &self.grafted.len())
            .field("drawings", &self.drawings.len())
            .finish()
    }
}

impl DocumentEditor {
    /// Begins editing. A document that was opened under less than the engine's own
    /// caps is read by those here ([`DocumentEditor::document`]), so that an edit
    /// misses nothing of it that another reader is shown.
    #[must_use]
    pub fn new(doc: Arc<CosDocument>) -> DocumentEditor {
        let doc = doc.as_edited();
        // New objects start past everything the document already uses.
        let next = doc.unused_number();
        DocumentEditor {
            doc,
            overlay: Overlay::default(),
            deleted: SharedSet::default(),
            next,
            page_order: None,
            removed_pages: SharedSet::default(),
            sheds_loose: false,
            trailer: Arc::default(),
            encrypted_source: false,
            copies: Shared::default(),
            grafted: Shared::default(),
            drawings: looks::Drawings::default(),
            whereabouts: threads::Whereabouts::default(),
            segments: Vec::new(),
            work: None,
            revision: 0,
            left_out: None,
            stand_ins: None,
            rich_texts: None,
            note: None,
            journal: None,
        }
    }

    /// Begins editing `doc`, an earlier revision of a file `left_out` bytes
    /// longer ([`CosDocument::roll_back`]).
    pub(crate) fn rolled_back(doc: Arc<CosDocument>, left_out: u64) -> DocumentEditor {
        DocumentEditor {
            left_out: Some(left_out),
            ..DocumentEditor::new(doc)
        }
    }

    /// Which state this editor is in: 0 until something is changed, and from
    /// then on a number no other state of this editor or of any other has had.
    ///
    /// For something worked out from what an editor holds — which streams its
    /// pages share, say — to be kept while the editor holds it: the same number
    /// is the same objects and the same page order, and any other says to work
    /// it out again. A rollback is a change like any other.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor};
    /// # let mut builder = DocumentBuilder::new();
    /// # for _ in 0..3 {
    /// #     builder.add_page(200.0, 100.0, |_| {});
    /// # }
    /// # let document = Arc::new(CosDocument::open(builder.finish())?);
    /// let mut editor = DocumentEditor::new(document);
    /// let mut known = (editor.revision(), editor.page_refs());
    /// editor.delete_page(1);
    /// if editor.revision() != known.0 {
    ///     known = (editor.revision(), editor.page_refs());
    /// }
    /// assert_eq!(known.1.len(), 2);
    /// // Reading changes nothing.
    /// assert_eq!(editor.revision(), known.0);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Notes that what this editor holds is about to be other than it was.
    fn changes(&mut self) {
        self.revision = REVISIONS.fetch_add(1, Ordering::Relaxed);
    }

    /// Leaves `note`, what a pass over this editor worked out of the document as it
    /// stands now, for the next pass that asks for one of its type
    /// ([`DocumentEditor::take_note`]).
    ///
    /// For an edit that is made page by page and has to know something of the whole
    /// document at each, what its pages share, say: worked out once, and brought up
    /// to date by each page with what it changed, it costs a document of many pages
    /// what it has pages. One is held, the last, and any change of the document
    /// between makes it void.
    ///
    /// Plumbing, hidden as [`DocumentEditor::record_copy`] is and for its reason.
    #[doc(hidden)]
    pub fn leave_note<T: Any + Send + Sync>(&mut self, note: T) {
        self.note = Some((self.revision, Box::new(note)));
    }

    /// The note of type `T` a pass left of the document as it stands now, taken out;
    /// `None` where none was left, or something was changed since.
    #[doc(hidden)]
    #[must_use]
    pub fn take_note<T: Any>(&mut self) -> Option<T> {
        let (revision, note) = self.note.take()?;
        if revision != self.revision {
            return None;
        }
        note.downcast::<T>().ok().map(|note| *note)
    }

    /// Gives this editor faces for the text of an annotation it draws that no font of
    /// the document's, and none of the fourteen every reader has, holds a glyph for:
    /// what is drawn in one is embedded with it, cut down to its glyphs. Without them
    /// such an annotation is left with no appearance.
    ///
    /// A note in letters that no standard font has, without a face for them and with one:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::appearance::{StandIn, StandInAsked};
    /// # use tinker_pdf_cos::{
    /// #     encode_text_string, CosDocument, Dict, DocumentBuilder, DocumentEditor, Name, Object,
    /// # };
    /// # // A face of two letters, as a bare CFF.
    /// # let program = Arc::new(
    /// #     b"\x01\0\x04\x01\0\x01\x01\x01\x05Lent\0\x01\x01\x01\x14\x1d\0\0\0;\x0f\x1d\0\0\0@\
    /// #       \x11\x8d\x1d\0\0\0f\x12\0\x02\x01\x01\x08\x0funi0416uni0436\0\0\0\x01\x87\x01\x88\
    /// #       \0\x03\x01\x01\x02\x11 \x0e\xfa\x18\xef\x8b\x15\xf9P\x06\xf9P\x07\xfdP\x06\x0e\
    /// #       \xf8\xec\xef\x8b\x15\xf8$\x06\xf9P\x07\xfc$\x06\x0e\x8b\x15"
    /// #         .to_vec(),
    /// # );
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let document = Arc::new(CosDocument::open(builder.finish())?);
    /// let mut editor = DocumentEditor::new(document);
    /// # let text = |text: &str| Object::String(encode_text_string(text, editor.text_version()));
    /// # let note = Dict::from_entries([
    /// #     (Name::SUBTYPE, Object::Name(editor.intern(b"FreeText"))),
    /// #     (editor.intern(b"Rect"), Object::Array([20, 20, 180, 60].map(Object::Int).to_vec())),
    /// #     (Name::CONTENTS, text("\u{416}\u{436}")),
    /// #     (editor.intern(b"DA"), text("/Helv 12 Tf 0 g")),
    /// # ]);
    /// editor.add_annotation(0, note.clone()).ok_or("no page")?;
    /// let lent = move |_asked: &StandInAsked<'_>| {
    ///     let program = Arc::clone(&program);
    ///     Some(StandIn { base_font: "Lent".to_string(), program })
    /// };
    /// editor.set_stand_ins(Arc::new(lent));
    /// editor.add_annotation(0, note).ok_or("no page")?;
    /// assert!(editor.object_at("/Root/Pages/Kids/0/Annots/0/AP").is_err());
    /// assert!(editor.object_at("/Root/Pages/Kids/0/Annots/1/AP").is_ok());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn set_stand_ins(&mut self, faces: Arc<dyn StandIns>) {
        self.stand_ins = Some(faces);
    }

    /// Has the rich text (12.7.3.4) of what this editor draws, a free text annotation's
    /// `/RC` and a rich-text field's `/RV`, be set by `setter`: this crate reads no
    /// markup. Without one the plain text beside it is drawn.
    ///
    /// Plumbing, hidden as [`DocumentEditor::record_copy`] is and for its reason.
    #[doc(hidden)]
    pub fn set_rich_texts(&mut self, setter: Arc<dyn RichTexts>) {
        self.rich_texts = Some(setter);
    }

    /// Counts the work done over this editor from now until it is dropped,
    /// into one tally: its own page operations' walks of a page tree — its
    /// page order, read until an edit first changes it, and an import's walk
    /// of its source — the streams it decodes ([`DocumentEditor::stream_bytes`]
    /// and the serializer's deduplication), and what the passes the facade
    /// runs over it count, a save's image and font passes and its pages read
    /// into objects and edited; a save asked for its stats hands it back
    /// whole.
    ///
    /// For an operation made of several calls on one editor, a merge's
    /// imports and its save: called before the first, the save reports
    /// everything counted since. Calling it again keeps the tally it has. A
    /// count changes nothing an edit or a save produces.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor};
    /// # let mut builder = DocumentBuilder::new();
    /// # for _ in 0..3 {
    /// #     builder.add_page(200.0, 100.0, |page| page.raw(b"0 0 100 50 re f"));
    /// # }
    /// # let document = Arc::new(CosDocument::open(builder.finish())?);
    /// let mut editor = DocumentEditor::new(document);
    /// editor.count_work();
    /// for page in editor.page_refs() {
    ///     for content in editor.page_contents(page) {
    ///         editor.stream_bytes(content).ok_or("content that does not decode")?;
    ///     }
    /// }
    /// let stats = editor.work().ok_or("nobody counts")?.stats();
    /// assert_eq!((stats.page_walks, stats.streams_decoded), (1, 3));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn count_work(&mut self) {
        if self.work.is_none() {
            self.work = Some(Arc::new(Work::new()));
        }
    }

    /// The tally this editor counts into, from [`DocumentEditor::count_work`]
    /// on; `None` when nobody asked it to count.
    ///
    /// For a pass over the editor to count into the same tally as the
    /// editor's own work, as the facade's save passes do.
    #[must_use]
    pub fn work(&self) -> Option<&Arc<Work>> {
        self.work.as_ref()
    }

    /// The document being edited.
    #[must_use]
    pub fn document(&self) -> &CosDocument {
        &self.doc
    }

    /// The document being edited, as the shared handle it was opened with.
    ///
    /// For a caller that must build something *over* the document while
    /// holding the editor — a page's resources, an interpretation of a content
    /// stream — where a borrow of [`DocumentEditor::document`] would pin the
    /// editor for as long as that thing lived.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{pages, CosDocument, DocumentBuilder, DocumentEditor};
    /// # let mut builder = DocumentBuilder::new();
    /// # for width in [200.0, 600.0, 200.0] {
    /// #     builder.add_page(width, 400.0, |_| {});
    /// # }
    /// # let document = Arc::new(CosDocument::open(builder.finish())?);
    /// let mut editor = DocumentEditor::new(document);
    /// let opened = editor.shared_document();
    /// // The pages that are wider than they are high are turned, as the document has them.
    /// for (page, at) in pages::collect(&opened).iter().zip(0..) {
    ///     let (width, height) = page.display_size();
    ///     if width > height {
    ///         editor.rotate_page(at, 90);
    ///     }
    /// }
    /// assert_eq!(editor.page_rotation(1), Some(90));
    /// assert_eq!(editor.page_rotation(2), Some(0));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn shared_document(&self) -> Arc<CosDocument> {
        Arc::clone(&self.doc)
    }

    /// The decoded bytes of a stream **as this editor now has it**.
    ///
    /// The editor's own overlay first, the document underneath. That order is
    /// the whole point: a caller reading a content stream it has already
    /// rewritten must see the rewrite, and [`CosDocument::stream_decoded`]
    /// cannot show it one — it reads the file, which still says what it said
    /// before the edit. A pass that rewrites content and then walks it (the
    /// glyph-usage walk font subsetting does after a redaction) reads the
    /// *original* text through the document and would put back exactly what
    /// the redaction removed.
    ///
    /// `None` when the object is neither an overlay stream nor a decodable
    /// stream in the file — including one this editor has deleted.
    ///
    /// On an editor asked to count, each run of a filter chain here counts
    /// into its tally: an overlay stream's that has a `/Filter`, and the
    /// file's.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, StreamData};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |page| page.raw(b"0 0 100 50 re f"));
    /// # let document = Arc::new(CosDocument::open(builder.finish())?);
    /// let mut editor = DocumentEditor::new(document);
    /// let page = editor.page_ref(0).ok_or("no page")?;
    /// let content = editor.page_contents(page)[0];
    /// let mut operators = editor.stream_bytes(content).ok_or("no content")?;
    /// operators.extend(b"\n50 50 100 50 re f");
    /// editor.put_stream(content, StreamData { dict: Default::default(), data: operators });
    ///
    /// let now = editor.stream_bytes(content).ok_or("no content")?;
    /// assert!(now.ends_with(b"50 50 100 50 re f"));
    /// let before = editor.document().stream_decoded(content)?;
    /// assert!(!before.ends_with(b"50 50 100 50 re f"));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn stream_bytes(&self, r: ObjRef) -> Option<Vec<u8>> {
        self.stream_bytes_counted(r, self.work.as_deref())
    }

    /// [`DocumentEditor::stream_bytes`], counting each run of a filter chain
    /// into `work` instead of the editor's own tally: for a pass whose
    /// operation carries the tally, which is the editor's when it is
    /// counting and the operation's own when it is not — a save asked for its
    /// stats over an editor nobody asked to count.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, Work};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |page| page.raw(b"0 0 100 50 re f"));
    /// # let editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// # let page = editor.page_ref(0).ok_or("no page")?;
    /// let work = Work::new();
    /// let mut length = 0;
    /// for content in editor.page_contents(page) {
    ///     let operators = editor.stream_bytes_counted(content, Some(&work)).unwrap_or_default();
    ///     length += operators.len();
    /// }
    /// assert_eq!(work.stats().streams_decoded, 1);
    /// assert_eq!(work.stats().bytes_decoded, length as u64);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn stream_bytes_counted(&self, r: ObjRef, work: Option<&Work>) -> Option<Vec<u8>> {
        self.stream_bytes_judged(r, work).map(|(data, _)| data)
    }

    /// [`DocumentEditor::stream_bytes_counted`], and whether that is all there is to
    /// read of the stream: `false` where one of its filters is none this build has, or
    /// tolerated something of what it was run on, so that another reader may have the
    /// stream hold something else.
    ///
    /// Plumbing, for what writes a stream anew that nobody asked to change.
    #[doc(hidden)]
    #[must_use]
    pub fn stream_bytes_judged(&self, r: ObjRef, work: Option<&Work>) -> Option<(Vec<u8>, bool)> {
        if self.deleted.contains(&r.num) {
            return None;
        }
        match self.overlay.get(&r.num) {
            // A stream written here is normally plain; one copied in from a
            // file (`import_page`) keeps the bytes and the `/Filter` the file
            // stored, and is decoded as the file's own would be. Handing back
            // the stored bytes spliced deflate output into a page as
            // operators the first time `append_content` met an imported page.
            Some(Written::Stream(stream)) if stream.dict.get(Name::FILTER).is_some() => {
                let mut sink = self.doc.sink();
                sink.set_context(Some(r));
                let read = self.doc.misses().from_now();
                let dict = self.with_direct_filters(&stream.dict);
                if !read.is_whole() {
                    // What its filters are is not here: without them what is
                    // stored would be taken for what the stream holds.
                    return Some((Vec::new(), false));
                }
                let decoded = self.doc.decode_with(&stream.data, &dict, r.num, &mut sink);
                let is_whole = sink.unsettled().next().is_none();
                self.doc.absorb(sink);
                crate::streams::count_run(work, r, &decoded);
                decoded.ok().map(|data| (data, is_whole))
            }
            Some(Written::Stream(stream)) => Some((stream.data.clone(), true)),
            // An overlay entry that is not a stream replaced the stream with
            // something else, and the file's bytes are no longer what this
            // object is.
            Some(Written::Object(_)) => None,
            None => self.doc.stream_decoded_judged(r, work).ok(),
        }
    }

    /// Whether this editor has written object `r` or deleted it, so that what
    /// `r` is now is this editor's and no longer the file's.
    ///
    /// For a pass that keeps what it decodes until it ends: a stream this
    /// answers `false` for is the file's, so a decode of it the pass kept —
    /// through [`DocumentEditor::view`], whose untouched objects are the
    /// file's — is what [`DocumentEditor::stream_bytes`] reads now, and a
    /// stream it answers `true` for is read from the editor.
    #[must_use]
    pub fn has_changed(&self, r: ObjRef) -> bool {
        self.overlay.contains_key(&r.num) || self.deleted.contains(&r.num)
    }

    /// Whether anything has been changed: something edited, or what a roll
    /// back left out ([`CosDocument::roll_back`]).
    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.is_edited() || self.left_out.is_some_and(|bytes| bytes > 0)
    }

    /// Whether anything has been edited since the editor was opened.
    fn is_edited(&self) -> bool {
        !self.overlay.is_empty()
            || !self.deleted.is_empty()
            || self.page_order.is_some()
            || !self.trailer.is_empty()
    }

    /// Allocates an unused object number.
    ///
    /// A page is given metadata of its own (14.3.2), an object that it names:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     CosDocument, Dict, DocumentBuilder, DocumentEditor, Name, Object, StreamData,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let document = Arc::new(CosDocument::open(builder.finish())?);
    /// # let xmp = b"<x:xmpmeta xmlns:x='adobe:ns:meta/'/>".to_vec();
    /// let mut editor = DocumentEditor::new(document);
    /// let mut dict = Dict::new();
    /// dict.insert(Name::TYPE, Object::Name(editor.intern(b"Metadata")));
    /// dict.insert(Name::SUBTYPE, Object::Name(editor.intern(b"XML")));
    /// let metadata = editor.allocate();
    /// editor.put_stream(metadata, StreamData { dict, data: xmp.clone() });
    ///
    /// let page = editor.page_ref(0).ok_or("no page")?;
    /// let Some(Object::Dict(mut entries)) = editor.get(page) else {
    ///     return Err("a page is a dictionary".into());
    /// };
    /// entries.insert(editor.intern(b"Metadata"), Object::Ref(metadata));
    /// editor.put(page, Object::Dict(entries));
    /// assert_eq!(editor.stream_bytes(metadata), Some(xmp));
    /// assert!(editor.has_changed(page));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn allocate(&mut self) -> ObjRef {
        let _entry = self.enter("allocate");
        let r = self.upcoming();
        self.next = self.next.saturating_add(1);
        r
    }

    /// The object number [`DocumentEditor::allocate`] hands out next, and leaves
    /// to hand out: for naming an object in what is worked out before anything
    /// is changed. The ones after it are the numbers after this.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, Dict, DocumentBuilder, DocumentEditor, ObjRef, Object};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let document = Arc::new(CosDocument::open(builder.finish())?);
    /// # let mut editor = DocumentEditor::new(document);
    /// // Two dictionaries that name each other, worked out before either is put.
    /// let first = editor.upcoming();
    /// let second = ObjRef::new(first.num + 1, 0);
    /// let naming = |other| Dict::from_entries([(editor.intern(b"Other"), Object::Ref(other))]);
    /// let pair = [naming(second), naming(first)];
    /// assert!(!editor.is_dirty());
    /// for dict in pair {
    ///     let own = editor.allocate();
    ///     editor.put(own, Object::Dict(dict));
    /// }
    /// assert!(editor.has_changed(first) && editor.has_changed(second));
    /// assert_eq!(editor.upcoming().num, second.num + 1);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn upcoming(&self) -> ObjRef {
        ObjRef::new(self.next, 0)
    }

    /// Records that `copy`, an object this editor writes, is a copy of
    /// `source`, an object of the document it edits: the provenance a save's
    /// reader needs to tell an object carried twice from one made twice.
    ///
    /// An edit that copies an object owes what its source owes, no more and
    /// no less: a copy carries its source's dictionary, so whatever the
    /// source says wrongly of itself, the copy says too. The validate-on-save
    /// helper reads these records to count a defect a copy carries as its
    /// source's, once (`docs/design/validate-on-save.md`). Every writer here
    /// that copies one of the document's objects records it: the
    /// redactor's copy of a form for a placement (the facade's `redact`);
    /// [`DocumentEditor::import_page`], the page and every object it reaches,
    /// and [`DocumentEditor::import_page_as_form`], every object the page's
    /// resources and its `/Group` reach, when the page comes from the document
    /// itself.
    ///
    /// Nothing a save writes depends on it. A copy of a copy names its own
    /// source, the copy, and a reader follows the chain. A rollback forgets
    /// what it recorded, as it forgets the objects. An object recorded as a
    /// copy of itself is no copy, and is not recorded.
    ///
    /// **Plumbing, not the surface.** It exists so the save path and the
    /// helper's readings can attribute copies, and the facade's redactor is
    /// in another crate, so it cannot be restricted; it is hidden instead,
    /// which the bindings coverage check reads as no part of the facade
    /// (`docs/features/bindings.md`).
    #[doc(hidden)]
    pub fn record_copy(&mut self, copy: ObjRef, source: ObjRef) {
        let _entry = self.enter("record_copy");
        if copy.num != source.num {
            self.copies.insert(copy.num, source);
        }
    }

    /// Every copy [`DocumentEditor::record_copy`] recorded, by ascending
    /// object number, each with the object it copies.
    ///
    /// The numbers are this editor's, which every save writes as they are
    /// but a linearized one, which renumbers its objects into its layout.
    ///
    /// Plumbing, hidden as [`DocumentEditor::record_copy`] is: what the
    /// helper's tests hand `rewritten`, in the cos crate's tests and the
    /// facade's alike.
    #[doc(hidden)]
    #[must_use]
    pub fn copies(&self) -> Vec<(ObjRef, ObjRef)> {
        self.copies
            .iter()
            .map(|(copy, &source)| (ObjRef::new(copy, 0), source))
            .collect()
    }

    /// Runs `body` as one edit: everything it changes lands together, or
    /// nothing does.
    ///
    /// `Err` out of `body` rolls the editor back to exactly what it was before
    /// the call -- objects written, objects deleted, the page order, the
    /// trailer entries, and the object-number counter (see
    /// [`DocumentEditor`]'s `next` for why that last one is restored and what
    /// it costs). `Ok` keeps everything, and the
    /// error type is the caller's, so a transaction composes with whatever
    /// result the work already produces.
    ///
    /// A closure rather than a `begin`/`commit`/`rollback` triple, because
    /// this API's whole problem is silent misuse. There is no way to leave
    /// this scope without either committing or rolling back: no forgotten
    /// `commit`, no `?` that returns past a `rollback`, and no editor left in
    /// a state where a later reader cannot tell whether a transaction is open.
    /// The one thing a manual triple buys -- a transaction whose lifetime
    /// crosses a function boundary -- is not something a document edit needs,
    /// and is exactly the shape that leaves an edit half applied.
    ///
    /// **This is sugar over [`DocumentEditor::checkpoint`] and
    /// [`DocumentEditor::restore`]**, and the two forms run the same two
    /// functions -- so the contract in the paragraph above is inherited by
    /// the pair rather than re-proven for it. The pair exists because a
    /// closure does not cross a foreign-function boundary and this is the API
    /// every binding must project (ruling 11). It is *not* the triple this
    /// paragraph rejects: a checkpoint is a value, so there is no open state
    /// to forget to close. What a caller of the pair gives up is the
    /// guarantee that it is called at all, which is why the managed bindings
    /// ship the closure sugar in their own languages and this stays the Rust
    /// one.
    ///
    /// Nesting works and means what it says: an inner rollback restores the
    /// inner start, an outer one restores the outer start.
    ///
    /// The snapshot is of this editor's changes, not of the document -- the
    /// document is immutable and shared behind an `Arc` -- and shares them with
    /// the editor ([`EditCheckpoint`]). So a transaction costs what `body`
    /// changes, never what has been edited so far or what is being edited.
    ///
    /// A **panic** out of `body` is not a rollback. Nothing in this crate
    /// panics on document bytes (ruling 1), so this only arises from a
    /// caller's own closure; if one catches an unwind here it must drop the
    /// editor rather than keep using it.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let document = Arc::new(CosDocument::open(builder.finish())?);
    /// let mut editor = DocumentEditor::new(document);
    /// let turned = editor.transaction(|editor| {
    ///     for page in [0, 1, 7] {
    ///         if !editor.rotate_page(page, 90) {
    ///             return Err(format!("there is no page {}", page + 1));
    ///         }
    ///     }
    ///     Ok(())
    /// });
    /// assert_eq!(turned, Err("there is no page 8".to_string()));
    /// // The two that were turned are as they were.
    /// assert_eq!(editor.page_rotation(0), Some(0));
    /// assert!(!editor.is_dirty());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn transaction<T, E>(
        &mut self,
        body: impl FnOnce(&mut DocumentEditor) -> Result<T, E>,
    ) -> Result<T, E> {
        let _entry = self.enter("transaction");
        let saved = self.checkpoint();
        match body(self) {
            Ok(value) => Ok(value),
            Err(error) => {
                self.put_back(&saved);
                Err(error)
            }
        }
    }

    /// Runs `edit`, one operation or several, over a document of which something may not
    /// have arrived ([`CosDocument::open_source`]), and answers what it does; or, where
    /// it read something that had not, puts this editor back to its state before and
    /// answers what was missing.
    ///
    /// What has not arrived reads as if it were not in the document, so an edit made then
    /// is made of what was there: a page's number leaves out what another one says, and a
    /// page that is trimmed keeps what a form of it draws beside it. Made again once that
    /// has come, it is made of all there is. A save is no edit and is asked for in here all
    /// the same: [`DocumentEditor::save`] has no other way to say that it lacked something.
    /// The operations that copy out of a document, and those whose whole point is that
    /// nothing is left, see to it themselves ([`DocumentEditor::graft`]).
    ///
    /// ```
    /// # use tinker_pdf_cos::{DocumentBuilder, DocumentEditor, CosDocument, SourceMiss};
    /// # use std::sync::Arc;
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let document = CosDocument::open(builder.finish()).unwrap();
    /// # let mut editor = DocumentEditor::new(Arc::new(document));
    /// match editor.if_arrived(|editor| editor.rotate_page(0, 90)) {
    ///     Ok(turned) => assert!(turned, "there is a page"),
    ///     Err(SourceMiss { needed }) => println!("{needed:?} first, and then again"),
    /// }
    /// ```
    ///
    /// A document whose bytes are in hand has all of them, and pays nothing for this. One
    /// that something else reads at the same time may be said to lack what only that asked
    /// for.
    ///
    /// # Errors
    ///
    /// The range that had not arrived, or the last of several.
    pub fn if_arrived<T>(
        &mut self,
        edit: impl FnOnce(&mut DocumentEditor) -> T,
    ) -> Result<T, SourceMiss> {
        let _entry = self.enter("if_arrived");
        let doc = Arc::clone(&self.doc);
        self.if_whole(&doc, edit)
    }

    /// Begins an edit, one operation or several, over a document of which something may not
    /// have arrived, until [`DocumentEditor::end_attempt`] says whether all it read had:
    /// [`DocumentEditor::if_arrived`], for a caller whose edit is not shaped like a closure.
    ///
    /// In a journal it is one entry, under that call's name. One that is dropped and not
    /// ended ends there, with what was done as it is.
    ///
    /// ```
    /// # use std::ops::Range;
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     ByteSource, CosDocument, DocumentBuilder, DocumentEditor, SourceMiss,
    /// # };
    /// # /// A document whose end has arrived, and none of the rest but its first bytes.
    /// # struct Partly(Vec<u8>);
    /// # impl ByteSource for Partly {
    /// #     fn len(&self) -> u64 {
    /// #         self.0.len() as u64
    /// #     }
    /// #     fn read(&self, range: Range<u64>) -> Result<Arc<[u8]>, SourceMiss> {
    /// #         if range.end > 4096 && range.start < self.len() - 24 * 1024 {
    /// #             return Err(SourceMiss::at(range));
    /// #         }
    /// #         let end = range.end.min(self.len());
    /// #         Ok(self.0[range.start as usize..end as usize].into())
    /// #     }
    /// # }
    /// # let mut builder = DocumentBuilder::new();
    /// # for _ in 0..200 {
    /// #     builder.add_page(200.0, 100.0, |page| page.raw(b"0 0 100 50 re f"));
    /// # }
    /// # let source = Arc::new(Partly(builder.finish()));
    /// // A document whose middle has not arrived.
    /// let mut editor = DocumentEditor::new(Arc::new(CosDocument::open_source(source)?));
    /// let attempt = editor.begin_attempt();
    /// editor.keep_pages(&[0]);
    /// let kept = editor.end_attempt(attempt);
    /// // What is missing is said, and nothing was changed.
    /// assert!(kept.is_err_and(|miss| !miss.needed.is_empty()));
    /// assert!(!editor.is_dirty());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn begin_attempt(&mut self) -> OpenAttempt {
        let entry = self.enter("if_arrived");
        let read = self.doc.misses().from_now();
        let saved = self.doc.is_streamed().then(|| self.checkpoint());
        OpenAttempt {
            read,
            saved,
            _entry: entry,
        }
    }

    /// Ends an edit that [`DocumentEditor::begin_attempt`] of this editor began: keeps it,
    /// or, where it read something that had not arrived, puts the editor back to its state
    /// before.
    ///
    /// # Errors
    ///
    /// The range that had not arrived, or the last of several.
    pub fn end_attempt(&mut self, attempt: OpenAttempt) -> Result<(), SourceMiss> {
        let Some(miss) = attempt.read.missed() else {
            return Ok(());
        };
        if let Some(saved) = &attempt.saved {
            self.put_back(saved);
        }
        Err(miss)
    }

    /// Takes this editor's state as a value, for
    /// [`DocumentEditor::restore`] to put back.
    ///
    /// The closure-free half of [`DocumentEditor::transaction`], which is
    /// nothing but `checkpoint` -> body -> `restore` on `Err`. Taking one
    /// changes nothing about the editor, and holding one across any number of
    /// further edits is fine -- it is a value, not a borrow.
    ///
    /// It shares this editor's changes with it, and the document is immutable
    /// and shared behind an `Arc`. So taking one costs neither what has been
    /// edited so far nor what is being edited -- which is why taking one per
    /// keystroke in a form is affordable and taking one per page of a
    /// hundred-megabyte file is too -- and holding one costs what the edits
    /// after it replace.
    ///
    /// See [`EditCheckpoint`] for why this is a value rather than an open
    /// transaction.
    #[must_use]
    pub fn checkpoint(&self) -> EditCheckpoint {
        EditCheckpoint {
            overlay: self.overlay.clone(),
            deleted: self.deleted.clone(),
            next: self.next,
            page_order: self.page_order.clone(),
            removed_pages: self.removed_pages.clone(),
            sheds_loose: self.sheds_loose,
            trailer: self.trailer.clone(),
            encrypted_source: self.encrypted_source,
            copies: self.copies.clone(),
            grafted: self.grafted.clone(),
            drawings: self.drawings.clone(),
        }
    }

    /// Puts this editor back to what a checkpoint recorded.
    ///
    /// Restores exactly what a rolled-back [`DocumentEditor::transaction`]
    /// restores, because it is the same function: objects written, objects
    /// deleted, the page order and which pages were taken out of it, whether
    /// a save leaves out what nothing leads to, the trailer entries, and the
    /// object-number counter (see
    /// [`DocumentEditor`]'s `next` for why that last one, and what it costs),
    /// the copies recorded, and which objects are the looks this editor drew.
    ///
    /// **Idempotent.** Restoring the same checkpoint twice leaves the editor
    /// where restoring it once did, so a caller that cannot tell whether it
    /// already restored may simply restore. That is what makes this safe to
    /// project across a foreign-function boundary where the caller's own
    /// error handling may run twice.
    ///
    /// The checkpoint is borrowed rather than consumed, so one checkpoint can
    /// undo several attempts -- the retry loop a closure cannot express.
    ///
    /// In a journal ([`DocumentEditor::keep_journal`]) it takes back the entries since the
    /// checkpoint, as a transaction that is rolled back leaves none.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let document = Arc::new(CosDocument::open(builder.finish())?);
    /// let mut editor = DocumentEditor::new(document);
    /// let before = editor.checkpoint();
    /// let is_done = editor.move_page(1, 0) && editor.rotate_page(7, 90);
    /// if !is_done {
    ///     editor.restore(&before);
    /// }
    /// assert!(!editor.is_dirty(), "the page that was moved is back in its place");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn restore(&mut self, saved: &EditCheckpoint) {
        let _entry = self.enter("restore");
        self.put_back(saved);
        if let Some(journal) = &mut self.journal {
            journal.restored();
        }
    }

    /// [`DocumentEditor::restore`], of which a journal is told nothing.
    fn put_back(&mut self, saved: &EditCheckpoint) {
        self.changes();
        self.overlay = saved.overlay.clone();
        self.deleted = saved.deleted.clone();
        self.next = saved.next;
        self.page_order = saved.page_order.clone();
        self.removed_pages = saved.removed_pages.clone();
        self.sheds_loose = saved.sheds_loose;
        self.trailer = saved.trailer.clone();
        self.encrypted_source = saved.encrypted_source;
        self.copies = saved.copies.clone();
        self.grafted = saved.grafted.clone();
        self.drawings = saved.drawings.clone();
    }

    /// [`DocumentEditor::if_arrived`] of an edit that copies out of `source`, which may lack
    /// something as well as this editor's own document may (`docs/design/streaming-open.md`,
    /// *An edit*): a page would be without the font whose bytes were on their way, for good.
    ///
    /// Plumbing, hidden as [`DocumentEditor::record_copy`] is and for its reason: some of
    /// what copies is the facade's. An operation that calls this has begun already.
    ///
    /// # Errors
    ///
    /// The range, or the last of several.
    #[doc(hidden)]
    pub fn if_whole<T>(
        &mut self,
        source: &CosDocument,
        edit: impl FnOnce(&mut DocumentEditor) -> T,
    ) -> Result<T, SourceMiss> {
        let read = [source, &*self.doc].map(|doc| doc.misses().from_now());
        let is_streamed = source.is_streamed() || self.doc.is_streamed();
        let saved = is_streamed.then(|| self.checkpoint());
        let edited = edit(self);
        let Some(miss) = read.iter().find_map(ReadSince::missed) else {
            return Ok(edited);
        };
        if let Some(saved) = &saved {
            self.put_back(saved);
        }
        Err(miss)
    }

    /// Reads an object, seeing this editor's changes.
    #[must_use]
    pub fn get(&self, r: ObjRef) -> Option<Object> {
        if self.deleted.contains(&r.num) {
            return Some(Object::Null);
        }
        match self.overlay.get(&r.num) {
            Some(Written::Object(object)) => Some(object.clone()),
            Some(Written::Stream(stream)) => Some(Object::Dict(stream.dict.clone())),
            None => self.doc.get(r).ok().map(|o| (*o).clone()),
        }
    }

    /// Replaces an object.
    ///
    /// A real the object already holds, or the object it is a copy of does
    /// ([`DocumentEditor::record_copy`]), stays the number the file states;
    /// any other is one an edit worked out, and is taken to six decimals.
    pub fn put(&mut self, r: ObjRef, object: Object) {
        let _entry = self.enter("put");
        self.put_among(r, object, Vec::new());
    }

    /// [`DocumentEditor::put`] for an object that takes in part of another,
    /// whose reals six decimals do not state are `stated`
    /// ([`write::long_reals`]).
    pub(super) fn put_among(&mut self, r: ObjRef, mut object: Object, stated: Vec<u64>) {
        let long = |found: &mut Vec<u64>| write::long_reals(&object, found);
        if let Some(stated) = self.stated_reals(r, long, stated) {
            write::round_reals(&mut object, &stated);
        }
        self.put_stated(r, object);
    }

    /// Replaces or adds a stream, the reals of its dictionary taken as
    /// [`DocumentEditor::put`] takes an object's.
    pub fn put_stream(&mut self, r: ObjRef, mut stream: StreamData) {
        let _entry = self.enter("put_stream");
        let long = |found: &mut Vec<u64>| {
            for (_, value) in stream.dict.iter() {
                write::long_reals(value, found);
            }
        };
        if let Some(stated) = self.stated_reals(r, long, Vec::new()) {
            for value in stream.dict.values_mut() {
                write::round_reals(value, &stated);
            }
        }
        self.put_stream_stated(r, stream);
    }

    /// [`DocumentEditor::put`] for an object whose every number a file or a
    /// caller states: each keeps the fifteen significant digits a save writes,
    /// and does so through later edits of the object. An object copied from
    /// another document is one, and one that holds geographic positions is
    /// another: a latitude's sixth decimal is a tenth of a metre.
    ///
    /// Plumbing, hidden as [`DocumentEditor::record_copy`] is and for its
    /// reason.
    #[doc(hidden)]
    pub fn put_stated(&mut self, r: ObjRef, object: Object) {
        let _entry = self.enter("put_stated");
        self.wrote(r.num, Written::Object(object));
    }

    /// [`DocumentEditor::put_stream`], as [`DocumentEditor::put_stated`] is
    /// [`DocumentEditor::put`].
    #[doc(hidden)]
    pub fn put_stream_stated(&mut self, r: ObjRef, stream: StreamData) {
        let _entry = self.enter("put_stream_stated");
        self.wrote(r.num, Written::Stream(stream));
    }

    /// Object `num` of the document is `entry` from now on.
    fn wrote(&mut self, num: u32, entry: Written) {
        self.changes();
        self.deleted.remove(&num);
        self.overlay.insert(num, entry);
        self.next = crate::xref::unused_past(num, self.next);
        self.drawings.wrote(num, &self.overlay);
    }

    /// [`DocumentEditor::put_stated`] for the dictionary of `r` alone: where
    /// `r` is a stream, its data stays as it stands, still encoded as the
    /// `/Filter` in `dict` has to say.
    ///
    /// False, putting nothing, for a stream whose data cannot be read.
    #[doc(hidden)]
    pub fn put_dict_stated(&mut self, r: ObjRef, dict: Dict) -> bool {
        let _entry = self.enter("put_dict_stated");
        match self.stored_data(r) {
            Ok(Some(data)) => self.put_stream_stated(r, StreamData { dict, data }),
            Ok(None) => self.put_stated(r, Object::Dict(dict)),
            Err(_) => return false,
        }
        true
    }

    /// The stream that `r` is as it stands, its data still encoded; `None` where
    /// `r` is no stream that reads.
    ///
    /// Plumbing, for a pass of a save that measures what it saves
    /// ([`DocumentEditor::as_written`]).
    #[doc(hidden)]
    #[must_use]
    pub fn stored_stream(&self, r: ObjRef) -> Option<StreamData> {
        let data = self.stored_data(r).ok()??;
        let dict = self.get(r)?.as_dict()?.clone();
        Some(StreamData { dict, data })
    }

    /// The data of `r` as it stands, where `r` is a stream: this editor's own,
    /// or the file's as stored (decrypted, still encoded).
    ///
    /// Plumbing, hidden as [`DocumentEditor::record_copy`] is and for its
    /// reason.
    #[doc(hidden)]
    pub fn stored_data(&self, r: ObjRef) -> Result<Option<Vec<u8>>, CosError> {
        match self.overlay.get(&r.num) {
            Some(Written::Stream(stream)) => Ok(Some(stream.data.clone())),
            Some(Written::Object(_)) => Ok(None),
            None => match self.doc.get(r) {
                Ok(object) if object.as_stream().is_some() => self.doc.stream_raw(r).map(Some),
                _ => Ok(None),
            },
        }
    }

    /// The reals six decimals do not state of `r` as it stands and of the
    /// object it is a copy of, with those already in `found`, sorted by their
    /// bits; `None` where `long`, which finds those of what is to replace
    /// `r`, finds none, and nothing needs asking.
    fn stated_reals(
        &self,
        r: ObjRef,
        long: impl Fn(&mut Vec<u64>),
        mut found: Vec<u64>,
    ) -> Option<Vec<u64>> {
        let mut asked = Vec::new();
        long(&mut asked);
        if asked.is_empty() {
            return None;
        }
        for r in [Some(r), self.copies.get(&r.num).copied()]
            .into_iter()
            .flatten()
        {
            match self.overlay.get(&r.num) {
                Some(Written::Object(object)) => write::long_reals(object, &mut found),
                Some(Written::Stream(stream)) => {
                    for (_, value) in stream.dict.iter() {
                        write::long_reals(value, &mut found);
                    }
                }
                None if self.deleted.contains(&r.num) => {}
                None => {
                    if let Ok(object) = self.doc.get(r) {
                        write::long_reals(&object, &mut found);
                    }
                }
            }
        }
        found.sort_unstable();
        Some(found)
    }

    /// Deletes an object.
    ///
    /// Written as null rather than omitted: a reference to a removed object
    /// must resolve to nothing, and leaving the old bytes reachable through an
    /// earlier revision is exactly the mistake that makes "deleted" content
    /// recoverable.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, Object, WriteOptions};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |page| page.raw(b"(secret) pop"));
    /// # let document = Arc::new(CosDocument::open(builder.finish())?);
    /// let mut editor = DocumentEditor::new(document);
    /// let page = editor.page_ref(0).ok_or("no page")?;
    /// let content = editor.page_contents(page)[0];
    /// editor.delete(content);
    /// assert_eq!(editor.get(content), Some(Object::Null));
    ///
    /// let saved = editor.save(&WriteOptions::default());
    /// assert!(!saved.windows(6).any(|bytes| bytes == b"secret"));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn delete(&mut self, r: ObjRef) {
        let _entry = self.enter("delete");
        self.changes();
        self.overlay.remove(&r.num);
        self.deleted.insert(r.num);
        // A map that copied something here is to copy it again.
        self.grafted.remove(&r.num);
        self.drawings.wrote(r.num, &self.overlay);
    }

    /// Interns a name in the document's table.
    pub fn intern(&self, bytes: &[u8]) -> Name {
        self.doc.intern(bytes)
    }

    /// The table a [`Name`] of this editor is a number of, which a projection
    /// of the facade spells names by.
    #[doc(hidden)]
    pub fn name_table(&self) -> Arc<crate::NameTable> {
        self.doc.name_table()
    }
}
