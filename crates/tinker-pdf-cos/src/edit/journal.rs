//! What is done with an editor, operation by operation, to be undone and done again.
//!
//! [`DocumentEditor::keep_journal`] begins a journal, and every public operation that
//! changes the editor from then on is an entry of it, under the name it is called by. An
//! entry holds the state the editor was in before the operation, an [`EditCheckpoint`]:
//! undoing the operation puts that back, and keeps the state there was for doing it
//! again. So what is left of an operation that is undone is not worked out from what it
//! did but is the state itself, the number the next object is given and the numbers of
//! looks that are free again included, and a save writes the bytes it wrote before it.
//!
//! **An operation made of others is one entry.** Each begins with
//! [`DocumentEditor::enter`], and one that begins within another is part of that: a
//! transaction, a pass of the facade's over many pages, or what a caller has
//! [`DocumentEditor::operation`] name. One that changes nothing, refused or rolled back,
//! leaves no entry.
//!
//! **What an entry holds is what its operation replaced.** Two states share all that is
//! the same in them (`shared.rs`), so an entry costs the objects its operation wrote over
//! or deleted and the few nodes that lead to them; an object that was the file's, or was
//! not there, costs nothing. What all of them hold is bounded
//! ([`limits::MAX_JOURNAL_BYTES`]), and what is furthest from where the editor stands is
//! let go for it.

mod file;
mod listing;

use std::borrow::Cow;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use super::shared::Part;
use super::{DocumentEditor, EditCheckpoint};
use crate::limits;

pub use file::JournalError;
pub(super) use file::{Reader, Stored, Writer};
pub use listing::{Journal, JournalEntry};

/// What an editor that keeps a journal holds of its operations.
#[derive(Clone)]
pub(super) struct Kept {
    /// Those that stand, the first of them first, each with the state before it.
    done: VecDeque<Entry>,
    /// Those that are undone, the next to be done again last, each with the state after
    /// it.
    undone: VecDeque<Entry>,
    /// The operation that was begun last, with the state before it, until it is known
    /// whether it changed anything.
    begun: Option<(Cow<'static, str>, EditCheckpoint)>,
    /// Whether a checkpoint has been restored since.
    restored: bool,
    /// How many operations, one within another, have begun and not ended.
    within: Arc<AtomicU32>,
    /// How many bytes the entries may hold, and how many they do.
    most: usize,
    held: usize,
    /// How many entries were let go to hold no more.
    forgotten: u64,
}

#[derive(Clone)]
struct Entry {
    name: Cow<'static, str>,
    state: EditCheckpoint,
    /// How many bytes are held for this entry alone.
    weight: usize,
}

impl Entry {
    /// The entry of the operation `name` with `state`, where `next` is the state beside it
    /// on the way to the one the editor is in.
    fn new(name: Cow<'static, str>, state: EditCheckpoint, next: &EditCheckpoint) -> Self {
        let weight = size_of::<Entry>() + name.len() + state.beyond(next);
        Self {
            name,
            state,
            weight,
        }
    }
}

/// An operation that has begun, until it is dropped as that ends.
///
/// Plumbing, hidden as [`DocumentEditor::record_copy`] is and for its reason: the facade's
/// operations over an editor are entries of its journal too.
#[doc(hidden)]
#[must_use]
pub struct Entered(Option<Arc<AtomicU32>>);

/// An operation that [`DocumentEditor::begin_operation`] began, until it is ended or dropped.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, OpenOperation};
/// # let mut builder = DocumentBuilder::new();
/// # for _ in 0..3 {
/// #     builder.add_page(200.0, 100.0, |_| {});
/// # }
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// editor.keep_journal();
/// let turned: OpenOperation = editor.begin_operation("Turn every page");
/// for page in 0..editor.page_count() {
///     editor.rotate_page(page, 90);
/// }
/// turned.end();
/// // Undone as the one thing it was to whoever asked for it.
/// assert_eq!(editor.undo().as_deref(), Some("Turn every page"));
/// assert_eq!(editor.page_rotation(2), Some(0));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[must_use = "the operation ends as this is dropped"]
pub struct OpenOperation(Entered);

impl OpenOperation {
    /// Ends the operation: what was done since it began is one entry of the journal.
    pub fn end(self) {
        drop(self.0);
    }
}

impl Drop for Entered {
    fn drop(&mut self) {
        if let Some(within) = &self.0 {
            within.fetch_sub(1, Ordering::Relaxed);
        }
    }
}

impl Kept {
    fn new() -> Self {
        Self {
            done: VecDeque::new(),
            undone: VecDeque::new(),
            begun: None,
            restored: false,
            within: Arc::default(),
            most: limits::MAX_JOURNAL_BYTES,
            held: 0,
            forgotten: 0,
        }
    }

    /// Takes note that a checkpoint has been restored.
    pub(super) fn restored(&mut self) {
        self.restored = true;
    }

    /// Whether an operation has begun and not ended.
    fn is_within(&self) -> bool {
        self.within.load(Ordering::Relaxed) > 0
    }

    /// Enters the operation that was begun last among those that stand, where it changed
    /// what the editor was, which is `now` what it left.
    fn settle(&mut self, now: &EditCheckpoint) {
        let restored = std::mem::take(&mut self.restored);
        let Some((name, before)) = self.begun.take() else {
            return;
        };
        if before.is_same(now) {
            return;
        }
        self.held -= weights(self.undone.drain(..));
        // A checkpoint that is restored takes back what was done since, as a transaction
        // that is rolled back does.
        if restored {
            let stood = |entry: &Entry| entry.state.is_same(now);
            if let Some(back) = self.done.iter().rposition(stood) {
                self.held -= weights(self.done.drain(back..));
                return;
            }
        }
        self.stand(Entry::new(name, before, now));
    }

    fn stand(&mut self, entry: Entry) {
        self.held += entry.weight;
        self.done.push_back(entry);
        self.let_go_of_oldest();
    }

    /// Lets go of the operations done first, until the rest hold no more than they may.
    fn let_go_of_oldest(&mut self) {
        while self.held > self.most {
            let first = self.done.pop_front();
            let Some(gone) = first.or_else(|| self.undone.pop_front()) else {
                return;
            };
            self.held -= gone.weight;
            self.forgotten += 1;
        }
    }

    /// Lets go of the operations that would be done again last, until the rest hold no
    /// more than they may.
    fn let_go_of_newest(&mut self) {
        while self.held > self.most {
            let Some(gone) = self.undone.pop_front() else {
                return;
            };
            self.held -= gone.weight;
            self.forgotten += 1;
        }
    }

    /// Undoes the last operation that stands, whose name is returned with the state it was
    /// begun in, from the state the editor is in `now`.
    fn back(&mut self, now: EditCheckpoint) -> Option<(String, EditCheckpoint)> {
        let Entry {
            name,
            state,
            weight,
        } = self.done.pop_back()?;
        let said = name.to_string();
        let undone = Entry::new(name, now, &state);
        self.held = self.held - weight + undone.weight;
        self.undone.push_back(undone);
        // The entries that stand held no more than they may before, and hold less now.
        self.let_go_of_newest();
        Some((said, state))
    }

    /// Does again the last operation that was undone, as [`Kept::back`] undoes one.
    fn forth(&mut self, now: EditCheckpoint) -> Option<(String, EditCheckpoint)> {
        let Entry {
            name,
            state,
            weight,
        } = self.undone.pop_back()?;
        let said = name.to_string();
        self.held -= weight;
        self.stand(Entry::new(name, now, &state));
        Some((said, state))
    }
}

/// How many bytes `entries` were held for.
fn weights(entries: impl Iterator<Item = Entry>) -> usize {
    entries.map(|entry| entry.weight).sum()
}

/// A way through a journal: [`Kept::back`] or [`Kept::forth`].
type Way = fn(&mut Kept, EditCheckpoint) -> Option<(String, EditCheckpoint)>;

impl DocumentEditor {
    /// Keeps a journal from now on: every operation that changes this editor is an entry
    /// of it, which [`DocumentEditor::undo`] undoes and [`DocumentEditor::redo`] does
    /// again. An editor that keeps one already goes on with that.
    ///
    /// An operation is a public one that takes the editor to change it, this crate's or
    /// the engine's, and one entry however many others it is made of: a
    /// [`DocumentEditor::transaction`] is one, and [`DocumentEditor::operation`] makes one
    /// of whatever its caller does. One that is refused, or that a transaction rolls back,
    /// is none. Restoring a checkpoint ([`DocumentEditor::restore`]) takes back the entries
    /// since it was taken with what they did, where the journal has the state it is of.
    ///
    /// **What the journal holds is bounded.** An entry holds what its operation replaced
    /// or deleted of this editor's own, and nothing of the file's: beside the document and
    /// its edits they hold no more than [`limits::MAX_JOURNAL_BYTES`] between them, or what
    /// [`DocumentEditor::limit_journal`] says. The oldest are let go first, and can be
    /// undone no more; one that is too large by itself cannot be undone at all. What the
    /// last operation replaced is counted as the next one begins.
    ///
    /// What a sanitised or redacted document held is in its journal like anything else that
    /// was replaced: [`DocumentEditor::end_journal`] lets go of it.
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
    /// editor.keep_journal();
    /// editor.rotate_page(0, 90);
    /// editor.delete_page(2);
    /// assert_eq!(editor.undo().as_deref(), Some("delete_page"));
    /// assert_eq!(editor.undo().as_deref(), Some("rotate_page"));
    /// assert_eq!(editor.undo(), None);
    ///
    /// assert_eq!(editor.redo().as_deref(), Some("rotate_page"));
    /// assert_eq!((editor.page_rotation(0), editor.page_count()), (Some(90), 3));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn keep_journal(&mut self) {
        self.journal.get_or_insert_with(|| Box::new(Kept::new()));
    }

    /// Ends the journal this editor keeps, and lets go of what is in it. The document stays
    /// as it stands.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, Sanitise};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.set_info(b"Author", "A. Clerk");
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// editor.keep_journal();
    /// editor.sanitise(&Sanitise::ALL);
    /// // Nobody is to have back what was taken out.
    /// editor.end_journal();
    /// assert!(editor.journal().is_none());
    /// assert_eq!(editor.undo(), None);
    /// assert!(editor.object_at("/Info/Author").is_err());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn end_journal(&mut self) {
        self.journal = None;
    }

    /// Has the journal this editor keeps hold `most` bytes at most, and lets go of what is
    /// more than that, the oldest first.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// editor.keep_journal();
    /// editor.limit_journal(64 * 1024);
    /// // The content of the page is written over and over, a little more each time.
    /// for _ in 0..200 {
    ///     editor.append_content(0, &b"0 0 m 100 50 l S\n".repeat(100));
    /// }
    /// let journal = editor.journal().ok_or("none is kept")?;
    /// assert!(journal.bytes <= 64 * 1024);
    /// assert!(journal.forgotten > 0 && !journal.done.is_empty());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn limit_journal(&mut self, most: usize) {
        self.settled();
        if let Some(journal) = &mut self.journal {
            journal.most = most;
            journal.let_go_of_oldest();
        }
    }

    /// Undoes the last operation in the journal that stands, and returns its name. A save
    /// then writes what it wrote before it, byte for byte.
    ///
    /// `None`, changing nothing, where nothing is left to be undone: no journal is kept
    /// ([`DocumentEditor::keep_journal`]), all that is in it is undone, or this is called
    /// within an operation, which is undone whole once it has ended.
    ///
    /// A number handed out by what is undone is void, as one out of a transaction that is
    /// rolled back is, and is handed out again.
    pub fn undo(&mut self) -> Option<String> {
        self.go(Kept::back)
    }

    /// Does again the last operation that was undone, and returns its name. A save then
    /// writes what it wrote after it, byte for byte.
    ///
    /// `None`, changing nothing, where nothing is undone, and within an operation. Any
    /// operation that changes something makes what was undone before it impossible to do
    /// again.
    pub fn redo(&mut self) -> Option<String> {
        self.go(Kept::forth)
    }

    fn go(&mut self, way: Way) -> Option<String> {
        let now = self.settled()?;
        let (name, state) = way(self.journal.as_mut()?, now)?;
        self.put_back(&state);
        Some(name)
    }

    /// The state this editor is in, with every operation that has ended in its journal;
    /// `None` where it keeps none, or an operation has not ended.
    fn settled(&mut self) -> Option<EditCheckpoint> {
        if self.journal.as_ref()?.is_within() {
            return None;
        }
        let now = self.checkpoint();
        self.journal.as_mut()?.settle(&now);
        Some(now)
    }

    /// Runs `body` as one operation, whose entry in the journal is called `name`: undone
    /// and done again whole, whatever it is made of. Within another it is part of that, and
    /// an editor that keeps no journal just runs it.
    ///
    /// Unlike [`DocumentEditor::transaction`] it takes nothing back: what `body` did stays
    /// done, whatever it returns. A name is kept to [`limits::MAX_OPERATION_NAME`] bytes.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor};
    /// # let mut builder = DocumentBuilder::new();
    /// # for _ in 0..4 {
    /// #     builder.add_page(200.0, 100.0, |_| {});
    /// # }
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// editor.keep_journal();
    /// let count = editor.operation("Put the pages back to front", |editor| {
    ///     let count = editor.page_count();
    ///     for page in 0..count {
    ///         editor.move_page(page, 0);
    ///     }
    ///     count
    /// });
    /// assert_eq!(count, 4);
    /// let journal = editor.journal().ok_or("none is kept")?;
    /// assert_eq!(journal.done.len(), 1);
    /// assert_eq!(journal.done[0].name, "Put the pages back to front");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn operation<T>(&mut self, name: &str, body: impl FnOnce(&mut DocumentEditor) -> T) -> T {
        let _entry = self.begin(|| Cow::Owned(cut(name).to_owned()));
        body(self)
    }

    /// Begins one operation, whose entry in the journal is called `name`, which lasts until
    /// what this returns is ended or dropped: [`DocumentEditor::operation`], for a caller
    /// whose operation is not shaped like a closure.
    ///
    /// Until then nothing that is done is an entry of its own, and nothing is undone or done
    /// again.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// editor.keep_journal();
    /// let edit = editor.begin_operation("Add a cover");
    /// editor.insert_page(0, 200.0, 100.0).ok_or("not inserted")?;
    /// editor.append_content(0, b"0.2 0.3 0.6 rg 0 60 200 20 re f");
    /// assert_eq!(editor.undo(), None, "not while it is under way");
    /// edit.end();
    /// assert_eq!(editor.undo().as_deref(), Some("Add a cover"));
    /// assert_eq!(editor.page_count(), 1);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn begin_operation(&mut self, name: &str) -> OpenOperation {
        OpenOperation(self.begin(|| Cow::Owned(cut(name).to_owned())))
    }

    /// Begins an operation called `name`, which lasts until what this returns is dropped.
    /// It is the first thing each public operation over an editor does.
    ///
    /// Plumbing, hidden as [`DocumentEditor::record_copy`] is and for its reason.
    #[doc(hidden)]
    pub fn enter(&mut self, name: &'static str) -> Entered {
        self.begin(|| Cow::Borrowed(name))
    }

    fn begin(&mut self, name: impl FnOnce() -> Cow<'static, str>) -> Entered {
        let Some(journal) = &self.journal else {
            return Entered(None);
        };
        let within = Arc::clone(&journal.within);
        if let Some(now) = self.settled() {
            if let Some(journal) = &mut self.journal {
                journal.begun = Some((name(), now));
            }
        }
        within.fetch_add(1, Ordering::Relaxed);
        Entered(Some(within))
    }
}

/// `name`, or as much of it as an entry keeps.
fn cut(name: &str) -> &str {
    let mut end = name.len().min(limits::MAX_OPERATION_NAME);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    &name[..end]
}

impl EditCheckpoint {
    /// Whether this is the state `other` is: nothing was written in one that is not in the
    /// other. What the editor has worked out of the looks it met is no difference.
    fn is_same(&self, other: &Self) -> bool {
        let EditCheckpoint {
            overlay,
            deleted,
            next,
            page_order,
            removed_pages,
            sheds_loose,
            trailer,
            encrypted_source,
            copies,
            grafted,
            drawings,
        } = self;
        *next == other.next
            && *sheds_loose == other.sheds_loose
            && *encrypted_source == other.encrypted_source
            && overlay.map().is_same(other.overlay.map())
            && deleted.is_same(&other.deleted)
            && page_order.is_same(&other.page_order)
            && removed_pages.is_same(&other.removed_pages)
            && trailer.is_same(&other.trailer)
            && copies.is_same(&other.copies)
            && grafted.is_same(&other.grafted)
            && drawings.is_same(&other.drawings)
    }

    /// How many bytes this holds that `other` does not hold with it.
    fn beyond(&self, other: &Self) -> usize {
        let EditCheckpoint {
            overlay,
            deleted,
            next: _,
            page_order,
            removed_pages,
            sheds_loose: _,
            trailer,
            encrypted_source: _,
            copies,
            grafted,
            drawings,
        } = self;
        overlay.map().beyond(Some(other.overlay.map()))
            + deleted.beyond(Some(&other.deleted))
            + page_order.beyond(Some(&other.page_order))
            + removed_pages.beyond(Some(&other.removed_pages))
            + trailer.beyond(Some(&other.trailer))
            + copies.beyond(Some(&other.copies))
            + grafted.beyond(Some(&other.grafted))
            + drawings.beyond(Some(&other.drawings))
    }
}
