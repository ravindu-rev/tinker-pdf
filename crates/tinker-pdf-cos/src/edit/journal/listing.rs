//! What is in a journal, told as a value: each operation by its name, with the objects it
//! touched.

use std::cell::OnceCell;
use std::collections::BTreeSet;
use std::iter::once;

use super::Kept;
use crate::doc::CosDocument;
use crate::edit::{DocumentEditor, EditCheckpoint};
use crate::object::ObjRef;
use crate::pages;
use crate::xref::XrefEntry;

/// What is in the journal of an editor ([`DocumentEditor::journal`]).
///
/// What a program has in its menu, to undo and to do again:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, Journal};
/// # let mut builder = DocumentBuilder::new();
/// # for _ in 0..3 {
/// #     builder.add_page(200.0, 100.0, |_| {});
/// # }
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// editor.keep_journal();
/// editor.rotate_page(0, 90);
/// editor.delete_page(2);
/// editor.undo();
/// let journal: Journal = editor.journal().ok_or("none is kept")?;
/// let undo = journal.done.last().map(|entry| entry.name.as_str());
/// let redo = journal.undone.first().map(|entry| entry.name.as_str());
/// assert_eq!((undo, redo), (Some("rotate_page"), Some("delete_page")));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Journal {
    /// The operations that stand, in the order they were done: the last is what
    /// [`DocumentEditor::undo`] undoes.
    pub done: Vec<JournalEntry>,
    /// Those that are undone, in the order they would be done again: the first is what
    /// [`DocumentEditor::redo`] does.
    pub undone: Vec<JournalEntry>,
    /// How many there were beside these, let go for the journal to hold no more than it may
    /// ([`DocumentEditor::limit_journal`]).
    pub forgotten: u64,
    /// How many bytes the journal holds for these.
    pub bytes: usize,
}

/// One operation of a [`Journal`], and what it did to the document.
///
/// An object is named by its number, with the generation zero, which is all that an editor
/// tells objects by. One that was only given a number ([`DocumentEditor::allocate`]), or that
/// was written and deleted again, is in none of these.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, JournalEntry};
/// # let mut builder = DocumentBuilder::new();
/// # for _ in 0..3 {
/// #     builder.add_page(200.0, 100.0, |_| {});
/// # }
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// editor.keep_journal();
/// let cover = editor.insert_page(0, 200.0, 100.0).ok_or("not inserted")?;
/// editor.rotate_page(1, 90);
/// let done: Vec<JournalEntry> = editor.journal().ok_or("none is kept")?.done;
/// // The first made an object and changed which pages there are, the other neither.
/// assert!(done[0].added.contains(&cover) && done[0].pages);
/// assert!(done[1].added.is_empty() && !done[1].pages);
/// assert_eq!(done[1].changed, [editor.page_refs()[1]]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct JournalEntry {
    /// What it is called: the function that was called, a facade's with its module, or what
    /// a caller named it ([`DocumentEditor::operation`]).
    pub name: String,
    /// The objects it wrote that were not there before, ascending.
    pub added: Vec<ObjRef>,
    /// The objects that were there and that it wrote anew, ascending: whatever it wrote, be
    /// it what stood there.
    pub changed: Vec<ObjRef>,
    /// The objects it deleted, ascending.
    pub deleted: Vec<ObjRef>,
    /// Whether it changed which pages the document has, or their order.
    pub pages: bool,
    /// Whether it changed an entry of the trailer (7.5.5).
    pub trailer: bool,
}

/// The document an editor is over, for what its states say nothing of.
struct Opened<'a> {
    document: &'a CosDocument,
    pages: OnceCell<Vec<ObjRef>>,
}

impl Opened<'_> {
    /// Whether the editor has an object of this number in `state`.
    fn has(&self, number: u32, state: &EditCheckpoint) -> bool {
        let is_the_files = || {
            let entry = self.document.xref().get(number);
            entry.is_some_and(|entry| !matches!(entry, XrefEntry::Free { .. }))
        };
        state.overlay.contains_key(&number) || !state.deleted.contains(&number) && is_the_files()
    }

    /// The pages the editor has in `state`, in their order.
    fn pages<'a>(&'a self, state: &'a EditCheckpoint) -> &'a [ObjRef] {
        match &state.page_order {
            Some(order) => order,
            None => self.pages.get_or_init(|| pages::references(self.document)),
        }
    }

    /// The operation `name`, which made `after` of `before`.
    fn told(&self, name: &str, before: &EditCheckpoint, after: &EditCheckpoint) -> JournalEntry {
        let mut touched = BTreeSet::new();
        let (was, is) = (before.overlay.map(), after.overlay.map());
        was.differ(is, |number, _, _| {
            touched.insert(number);
        });
        let (was, is) = (before.deleted.map(), after.deleted.map());
        was.differ(is, |number, _, _| {
            touched.insert(number);
        });
        let (mut added, mut changed, mut deleted) = (Vec::new(), Vec::new(), Vec::new());
        for number in touched {
            let list = match (self.has(number, before), self.has(number, after)) {
                (true, false) => &mut deleted,
                (true, true) => &mut changed,
                (false, true) => &mut added,
                (false, false) => continue,
            };
            list.push(ObjRef::new(number, 0));
        }
        JournalEntry {
            name: name.to_owned(),
            added,
            changed,
            deleted,
            pages: self.pages(before) != self.pages(after),
            trailer: before.trailer != after.trailer,
        }
    }
}

impl Kept {
    /// What is in this journal, whose operations made `now` of what there was.
    fn told(&self, now: &EditCheckpoint, opened: &Opened<'_>) -> Journal {
        // An entry that stands has the state before it, and leads to the next one's.
        let after = self.done.iter().skip(1).map(|entry| &entry.state);
        let done = self.done.iter().zip(after.chain(once(now)));
        let done = done.map(|(entry, after)| opened.told(&entry.name, &entry.state, after));
        // One that is undone has the state after it.
        let undone = self.undone.iter().rev();
        let before = once(now).chain(undone.clone().map(|entry| &entry.state));
        let undone = undone.zip(before);
        let undone = undone.map(|(entry, before)| opened.told(&entry.name, before, &entry.state));
        Journal {
            done: done.collect(),
            undone: undone.collect(),
            forgotten: self.forgotten,
            bytes: self.held,
        }
    }

    /// This journal as it is with every operation that has ended in it, and the state the
    /// last of them left, where the editor is in `now`.
    pub(super) fn as_settled(&self, now: EditCheckpoint) -> (Self, EditCheckpoint) {
        let mut settled = self.clone();
        // One that has not ended is not in it yet, and what it has done so far is of no
        // entry.
        if let Some((_, before)) = self.begun.as_ref().filter(|_| self.is_within()) {
            return (settled, before.clone());
        }
        settled.settle(&now);
        (settled, now)
    }
}

impl DocumentEditor {
    /// What is in the journal this editor keeps: the operations that stand and those that
    /// are undone, each by its name and with the objects it touched. `None` where it keeps
    /// none ([`DocumentEditor::keep_journal`]).
    ///
    /// Within an operation it has those that had ended before that began.
    ///
    /// **A save is no operation**: [`DocumentEditor::save`] writes the document as it stands
    /// and leaves the journal as it is, so whatever is saved on the way, undoing goes back
    /// to where the journal begins.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// assert!(editor.journal().is_none(), "none is kept yet");
    /// editor.keep_journal();
    /// editor.rotate_page(0, 90);
    /// editor.rotate_page(0, 45); // which is no turn, and does nothing
    /// let journal = editor.journal().ok_or("none is kept")?;
    /// assert_eq!(journal.done.len(), 1);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn journal(&self) -> Option<Journal> {
        let (kept, now) = self.journal.as_ref()?.as_settled(self.checkpoint());
        let opened = Opened {
            document: &self.doc,
            pages: OnceCell::new(),
        };
        Some(kept.told(&now, &opened))
    }
}
