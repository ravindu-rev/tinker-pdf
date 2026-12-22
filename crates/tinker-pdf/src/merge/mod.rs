//! Merging documents: every page of one put into another, each still naming
//! the pages it named (`docs/design/merge.md`).
//!
//! Feature documentation: `docs/features/editing.md`.
//!
//! Everything of a source goes through one [`GraftMap`] that copies it whole. A
//! reference to a page is then the reference to its copy wherever it stands, so
//! nothing has to be looked for to land where it did; and what has to read
//! otherwise in the joined document is changed in the source's object as the
//! map copies it ([`rewrite`]).

mod rewrite;

use std::collections::HashMap;
use std::fmt;
use std::ops::Range;
use std::sync::{Arc, Mutex, PoisonError};

use tinker_pdf_cos::{
    limits, AuthLevel, CosDocument, DocumentEditor, EditCheckpoint, GraftMap, Name, ObjRef, Object,
    Resolve, SourceMiss,
};

use crate::Document;
use rewrite::{Rewriting, Whose};

/// Documents put into one, each whole.
///
/// It holds the editor of the document they are put into and takes any number
/// of others, each by [`Merge::append`] or at an index by [`Merge::insert`].
/// Nothing of a source is needed once its call returns, so documents can be
/// opened, put in and dropped one after another.
///
/// Every page keeps what it says of others: a link of any document leads to the
/// page of that document it led to, by whatever it says the page, and one that
/// led nowhere leads nowhere. What the pages of one source share is copied once.
///
/// **Nothing is changed until [`Merge::finish`]**: one that is dropped before it
/// leaves the editor as it was.
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, Merge};
/// # fn pages(count: u32) -> Document {
/// #     let mut builder = DocumentBuilder::new();
/// #     for _ in 0..count {
/// #         builder.add_page(200.0, 100.0, |_| {});
/// #     }
/// #     Document::open(builder.finish()).expect("it opens")
/// # }
/// let (report, cover, annex) = (pages(4), pages(1), pages(2));
/// let mut editor = report.editor();
/// let mut merge = Merge::new(&mut editor);
/// merge.insert(&cover, 0)?;
/// assert_eq!(merge.append(&annex)?, 5..7);
/// merge.finish();
/// assert_eq!(editor.page_count(), 7);
/// # Ok::<(), tinker_pdf::MergeError>(())
/// ```
#[must_use = "a merge that is not finished is undone"]
pub struct Merge<'e> {
    editor: &'e mut DocumentEditor,
    /// The editor as it was before the first document was put in, which an
    /// unfinished merge puts back.
    before: Option<EditCheckpoint>,
    /// The document's own pages as the merge found them, by number.
    own_pages: Arc<[ObjRef]>,
    /// The first object number that is not one of the document's own.
    first_new: u32,
    /// Whether the document says its own pages by reference by now.
    by_reference: bool,
    /// What says a page by its number and can say it no other way.
    counting: Vec<Counting>,
}

/// An object that says a page by its number, which is known once every page has
/// come.
struct Counting {
    /// The object, in the joined document.
    holder: ObjRef,
    /// The pages its own document numbers, here.
    pages: Arc<[ObjRef]>,
}

/// Why a document was not put in. Nothing was changed.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum MergeError {
    /// The index is past the end of the document's pages.
    PastLastPage {
        /// The index asked for.
        index: u32,
        /// How many pages the document has.
        pages: u32,
    },
    /// The document put in is encrypted and no password has opened it.
    SourceLocked,
    /// The document put into is encrypted and no password has opened it.
    DocumentLocked,
    /// The document put into has no catalog, or one that names no page tree,
    /// so there is nothing its pages could stand in.
    NoPageTree,
    /// The two have more pages together than a document is read to have.
    TooManyPages {
        /// How many they have.
        pages: u64,
    },
    /// The bytes of a streamed document could not all be supplied: the range
    /// is named, to be fetched before the call is made again.
    SourceUnavailable(SourceMiss),
}

impl fmt::Display for MergeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MergeError::PastLastPage { index, pages } => {
                write!(f, "index {index} is past the end of {pages} pages")
            }
            MergeError::SourceLocked => {
                f.write_str("the document put in is encrypted, and no password has opened it")
            }
            MergeError::DocumentLocked => {
                f.write_str("the document put into is encrypted, and no password has opened it")
            }
            MergeError::NoPageTree => f.write_str("the document put into has no page tree"),
            MergeError::TooManyPages { pages } => {
                write!(f, "{pages} pages, more than the {} read", limits::MAX_PAGES)
            }
            MergeError::SourceUnavailable(miss) => miss.fmt(f),
        }
    }
}

impl std::error::Error for MergeError {}

impl From<SourceMiss> for MergeError {
    fn from(miss: SourceMiss) -> MergeError {
        MergeError::SourceUnavailable(miss)
    }
}

impl<'e> Merge<'e> {
    /// A merge into the document `editor` edits, as the editor has it.
    pub fn new(editor: &'e mut DocumentEditor) -> Merge<'e> {
        Merge {
            own_pages: editor.page_refs().into(),
            first_new: editor.upcoming().num,
            editor,
            before: None,
            by_reference: false,
            counting: Vec::new(),
        }
    }

    /// The editor, with what has been put in so far: for asking
    /// [`DocumentEditor::check_save`] what a save of it would say.
    #[must_use]
    pub fn editor(&self) -> &DocumentEditor {
        self.editor
    }

    /// Puts the whole of `source` after the last page, and returns the indices
    /// its pages have.
    ///
    /// # Errors
    ///
    /// As [`Merge::insert`].
    pub fn append(&mut self, source: &Document) -> Result<Range<u32>, MergeError> {
        self.insert(source, self.editor.page_count())
    }

    /// Puts the whole of `source` before the page at `index`, or after the last
    /// where `index` is the page count, and returns the indices its pages have.
    ///
    /// `source` is read as it was opened. It may be the document the editor
    /// edits, whose pages are then there twice, each copy's links among the
    /// copies.
    ///
    /// # Errors
    ///
    /// [`MergeError`], and then nothing was changed.
    pub fn insert(&mut self, source: &Document, index: u32) -> Result<Range<u32>, MergeError> {
        let theirs = &source.inner;
        let pages = self.pages_of(theirs, index)?;
        if self.before.is_none() {
            self.before = Some(self.editor.checkpoint());
        }
        if index < self.editor.page_count() {
            self.say_own_pages_by_reference();
        }

        let counting: Arc<Mutex<Vec<ObjRef>>> = Arc::default();
        let rewriting = Rewriting::new(&**theirs, Whose::Source, Arc::clone(&pages));
        let mut map = GraftMap::of_whole(Arc::clone(theirs), {
            let counting = Arc::clone(&counting);
            Arc::new(move |source: &CosDocument, r, object: &Object| {
                if let Some(r) = r.filter(|_| rewriting.counts_pages(source, object)) {
                    let mut counting = counting.lock().unwrap_or_else(PoisonError::into_inner);
                    counting.push(r);
                }
                rewriting.object(source, object)
            })
        });

        let mut copies = Vec::with_capacity(pages.len());
        let mut at = index;
        for page in (0..).take(pages.len()) {
            // Every page of the index was read to be in it, and is there.
            if let Some(copy) = self.editor.graft_page(&mut map, page, at) {
                copies.push(copy);
                at += 1;
            }
        }

        let copies: Arc<[ObjRef]> = copies.into();
        let holders = std::mem::take(&mut *counting.lock().unwrap_or_else(PoisonError::into_inner));
        for r in holders {
            if let Object::Ref(holder) = self.editor.graft(&mut map, &Object::Ref(r)) {
                let pages = Arc::clone(&copies);
                self.counting.push(Counting { holder, pages });
            }
        }
        Ok(index..at)
    }

    /// Ends the merge, keeping what it put in.
    pub fn finish(mut self) {
        self.before = None;
        self.count_pages();
    }

    /// The pages of `source`, once nothing keeps it from being put in at
    /// `index`.
    fn pages_of(&self, source: &CosDocument, index: u32) -> Result<Arc<[ObjRef]>, MergeError> {
        let ours = self.editor.document();
        let locked = |doc: &CosDocument| doc.is_encrypted() && doc.auth_level() == AuthLevel::None;
        if locked(ours) {
            return Err(MergeError::DocumentLocked);
        }
        if locked(source) {
            return Err(MergeError::SourceLocked);
        }
        // An object of either that a read missed would be left out of what is
        // joined, or copied as null.
        ours.hold_whole()?;
        source.hold_whole()?;
        let tree = self
            .editor
            .catalog()
            .and_then(|catalog| self.editor.get(catalog.get_ref(Name::PAGES)?));
        if !matches!(tree, Some(Object::Dict(_))) {
            return Err(MergeError::NoPageTree);
        }
        let stands = self.editor.page_count();
        if index > stands {
            return Err(MergeError::PastLastPage {
                index,
                pages: stands,
            });
        }
        let pages = tinker_pdf_cos::pages::references(source);
        let together = u64::from(stands) + pages.len() as u64;
        if together > limits::MAX_PAGES as u64 {
            return Err(MergeError::TooManyPages { pages: together });
        }
        Ok(pages.into())
    }

    /// Has what the document says of its own pages by their numbers say it by
    /// reference, before those numbers change.
    fn say_own_pages_by_reference(&mut self) {
        if std::mem::replace(&mut self.by_reference, true) {
            return;
        }
        let own = Rewriting::new(&*self.editor, Whose::Own, Arc::clone(&self.own_pages));
        for num in self.editor.object_numbers() {
            if num >= self.first_new {
                break;
            }
            let r = ObjRef::new(num, 0);
            let Ok(object) = Resolve::get(&*self.editor, r) else {
                continue;
            };
            if own.counts_pages(&*self.editor, &object) {
                self.counting.push(Counting {
                    holder: r,
                    pages: Arc::clone(&self.own_pages),
                });
            }
            if let Some(object) = own.object(&*self.editor, &object) {
                self.replace(r, object);
            }
        }
    }

    /// Gives what says a page by its number the number the page has now.
    fn count_pages(&mut self) {
        if self.counting.is_empty() {
            return;
        }
        let order = self.editor.page_refs();
        let mut at: HashMap<u32, i64> = HashMap::with_capacity(order.len());
        for (index, page) in (0..).zip(&order) {
            at.entry(page.num).or_insert(index);
        }
        // One that was no page's is still none's.
        let past = order.len() as i64;
        let ours = Rewriting::new(&*self.editor, Whose::Own, Arc::from([]));
        for Counting { holder, pages } in std::mem::take(&mut self.counting) {
            let now = |number: usize| {
                let page = pages.get(number);
                page.and_then(|page| at.get(&page.num))
                    .map_or(past, |at| *at)
            };
            let Ok(object) = Resolve::get(&*self.editor, holder) else {
                continue;
            };
            if let Some(object) = ours.recounted(&*self.editor, &object, &now) {
                self.replace(holder, object);
            }
        }
    }

    /// Puts `object` where `r` stands, whose data, where it is a stream, stays.
    /// Every number in it is one a file states.
    fn replace(&mut self, r: ObjRef, object: Object) {
        match object {
            Object::Dict(dict) => {
                self.editor.put_dict_stated(r, dict);
            }
            object => self.editor.put_stated(r, object),
        }
    }
}

impl Drop for Merge<'_> {
    fn drop(&mut self) {
        if let Some(before) = self.before.take() {
            self.editor.restore(&before);
        }
    }
}
