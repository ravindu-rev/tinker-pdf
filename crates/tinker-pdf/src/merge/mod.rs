//! Merging documents: every page of one put into another, each still naming
//! the pages it named, and what the catalog of the one holds joined to what the
//! other's does (`docs/design/merge.md`).
//!
//! Feature documentation: `docs/features/editing.md`.
//!
//! Everything of a source goes through one [`tinker_pdf_cos::GraftMap`] that
//! copies it whole. A reference to a page is then the reference to its copy
//! wherever it stands, so nothing has to be looked for to land where it did;
//! and what has to read otherwise in the joined document is changed in the
//! source's object as the map copies it ([`rewrite`]). What a catalog holds is
//! joined in memory ([`joined`]) and written once.

mod alike;
mod catalog;
mod claims;
mod copying;
mod elements;
mod forms;
mod intents;
mod joined;
mod labels;
mod layers;
mod names;
mod outline;
mod place;
mod report;
mod rest;
mod rewrite;
mod room;
mod scripts;
mod structure;
mod trees;
mod types;

use std::fmt;
use std::ops::Range;
use std::sync::Arc;

use tinker_pdf_cos::edit::Entered;
use tinker_pdf_cos::{
    limits, AuthLevel, CosDocument, DocumentEditor, Name, ObjRef, Object, SourceMiss,
};

use crate::Document;
use joined::Joined;
pub use names::{NameKind, Renamed, Renaming};
pub use outline::OutlineMode;
use report::Report;
pub use report::{MergeWarning, MergeWarningKind, Merged};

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
/// What a document has beside its pages comes with them: its destinations, the
/// files embedded in it, the scripts it opens with, its form, what its pages are
/// tagged with, their labels, its layers, each shown where it was, what its colours
/// are meant for, its article threads, what is done as it is closed, saved or
/// printed, and its outline, as [`MergeOptions::outline`] has it. A name that is
/// taken for something else is renamed, with everything of its document that says
/// it, as [`MergeOptions::renaming`] has it, and [`Merged::renamed`] lists it.
/// What only one document can say of the whole, how it is to be viewed among it, the
/// document they are put into says.
///
/// **A source is any document that is open**, whatever it was read from. An EPUB,
/// an XPS document, a comic archive, an SVG, an HTML page, a Markdown document, an
/// FB2 book or a picture is laid out into a PDF as it is opened, and that is what
/// is put in: its pages draw what they draw in the opened document, and its links
/// lead to its own pages. [`crate::OpenOptions::page`] is how large the pages of
/// one that states no size are, to be those they are to stand between.
///
/// **Nothing is changed until [`Merge::finish`]**: one that is dropped before it
/// leaves the editor as it was.
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, Merge, MergeOptions};
/// # fn pages(count: u32) -> Document {
/// #     let mut builder = DocumentBuilder::new();
/// #     for _ in 0..count {
/// #         builder.add_page(200.0, 100.0, |_| {});
/// #     }
/// #     Document::open(builder.finish()).expect("it opens")
/// # }
/// let (report, cover, annex) = (pages(4), pages(1), pages(2));
/// let mut editor = report.editor();
/// let mut merge = Merge::new(&mut editor, MergeOptions::default());
/// merge.insert(&cover, "cover", 0)?;
/// assert_eq!(merge.append(&annex, "annex")?, 5..7);
/// let merged = merge.finish();
/// assert!(merged.warnings.is_empty());
/// assert_eq!(editor.page_count(), 7);
/// # Ok::<(), tinker_pdf::MergeError>(())
/// ```
#[must_use = "a merge that is not finished is undone"]
pub struct Merge<'e> {
    /// The merge as one entry of the editor's journal, from here to its end.
    _entry: Entered,
    editor: &'e mut DocumentEditor,
    options: MergeOptions,
    /// What is known of the document, from the first that is put in it on.
    joined: Option<Joined>,
    /// How many were put in.
    documents: usize,
    merged: Merged,
}

/// How documents are put into one.
///
/// Chapters that several people wrote, each with an outline and with names of its own:
///
/// ```
/// # use tinker_pdf::bookmarks::{self, OutlineFormat};
/// # use tinker_pdf::{Document, DocumentBuilder, Merge, MergeOptions, OutlineMode, Renaming};
/// # let chapter = |outline: &str| -> Result<Document, Box<dyn std::error::Error>> {
/// #     let mut builder = DocumentBuilder::new();
/// #     builder.add_page(200.0, 100.0, |_| {});
/// #     builder.set_outline(bookmarks::import(outline, OutlineFormat::Text)?);
/// #     Ok(Document::open(builder.finish())?)
/// # };
/// # let (first, second) = (chapter("Rivers\tpage 1")?, chapter("Lakes\tpage 1")?);
/// let options = MergeOptions {
///     renaming: Renaming::Named,
///     outline: OutlineMode::PerDocument { first: "Chapter 1".to_string() },
/// };
/// let mut editor = first.editor();
/// let mut merge = Merge::new(&mut editor, options);
/// merge.append(&second, "Chapter 2")?;
/// merge.finish();
/// let book = Document::open(editor.save(&Default::default()))?;
/// let titles: Vec<String> = book.outline().into_iter().map(|item| item.title).collect();
/// assert_eq!(titles, ["Chapter 1", "Chapter 2"]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MergeOptions {
    /// What a name is called that something else in the joined document has.
    pub renaming: Renaming,
    /// What becomes of their outlines.
    pub outline: OutlineMode,
}

/// Why a document was not put in. Nothing was changed.
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, Merge, MergeError, MergeOptions};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let document = Document::open(builder.finish())?;
/// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/encrypted-aes256.pdf");
/// # let locked = Document::open(std::fs::read(file)?)?;
/// let mut editor = document.editor();
/// let mut merge = Merge::new(&mut editor, MergeOptions::default());
/// let past = merge.insert(&document, "", 2);
/// assert_eq!(past, Err(MergeError::PastLastPage { index: 2, pages: 1 }));
/// // A document that no password has opened yet, and then one has.
/// assert_eq!(merge.append(&locked, ""), Err(MergeError::SourceLocked));
/// locked.authenticate("open-sesame")?;
/// assert!(merge.append(&locked, "").is_ok());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum MergeError {
    /// The index is past the end of the document's pages.
    ///
    /// Remedy: give an index up to the number of pages, which puts the document
    /// at the end.
    PastLastPage {
        /// The index asked for.
        index: u32,
        /// How many pages the document has.
        pages: u32,
    },
    /// The document put in is encrypted and no password has opened it.
    ///
    /// Remedy: authenticate the document that is put in first
    /// (`Document::authenticate`).
    SourceLocked,
    /// The document put into is encrypted and no password has opened it.
    ///
    /// Remedy: authenticate the document that it is put into first
    /// (`Document::authenticate`).
    DocumentLocked,
    /// The document put into has no catalog, or one that names no page tree,
    /// so there is nothing its pages could stand in.
    ///
    /// Remedy: repair the document first (`Document::repaired`), or open a
    /// whole copy of it.
    NoPageTree,
    /// The two have more pages together than a document is read to have.
    ///
    /// Remedy: join fewer documents into one.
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
    pub fn new(editor: &'e mut DocumentEditor, options: MergeOptions) -> Merge<'e> {
        Merge {
            _entry: editor.enter("merge::Merge"),
            editor,
            options,
            joined: None,
            documents: 0,
            merged: Merged::default(),
        }
    }

    /// The editor, with the pages put in so far: for asking
    /// [`DocumentEditor::check_save`] what a save of it would say.
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder, Merge, MergeOptions};
    /// # let document = |pages: u32| {
    /// #     let mut builder = DocumentBuilder::new();
    /// #     for _ in 0..pages {
    /// #         builder.add_page(200.0, 100.0, |_| {});
    /// #     }
    /// #     Document::open(builder.finish())
    /// # };
    /// # let (letters, first, second) = (document(1)?, document(3)?, document(4)?);
    /// // Letters are put together until there are more than five pages, and then no more.
    /// let mut editor = letters.editor();
    /// let mut merge = Merge::new(&mut editor, MergeOptions::default());
    /// for letter in [&first, &second, &first] {
    ///     if merge.editor().page_count() > 5 {
    ///         break;
    ///     }
    ///     merge.append(letter, "")?;
    /// }
    /// merge.finish();
    /// assert_eq!(editor.page_count(), 8);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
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
    pub fn append(&mut self, source: &Document, name: &str) -> Result<Range<u32>, MergeError> {
        self.insert(source, name, self.editor.page_count())
    }

    /// Puts the whole of `source` before the page at `index`, or after the last
    /// where `index` is the page count, and returns the indices its pages have.
    ///
    /// `source` is read as it was opened. It may be the document the editor
    /// edits, whose pages are then there twice, each copy's links among the
    /// copies.
    ///
    /// `name` is what the document is called where something here is called
    /// after it ([`Renaming::Named`], [`OutlineMode::PerDocument`]); it may be
    /// empty.
    ///
    /// # Errors
    ///
    /// [`MergeError`], and then nothing was changed.
    pub fn insert(
        &mut self,
        source: &Document,
        name: &str,
        index: u32,
    ) -> Result<Range<u32>, MergeError> {
        let source: &Arc<CosDocument> = &source.inner;
        let pages = self.pages_of(source, index)?;
        self.documents += 1;
        let editor = &mut *self.editor;
        let joined = self.joined.get_or_insert_with(|| Joined::of(editor));
        let mut report = Report {
            merged: &mut self.merged,
            document: self.documents,
        };
        let source = (source, pages);
        Ok(joined.put_in(editor, source, (name, index), &self.options, &mut report))
    }

    /// Ends the merge, keeping what it put in, and says what became of it.
    pub fn finish(mut self) -> Merged {
        if let Some(joined) = self.joined.take() {
            joined.write(self.editor, &mut self.merged);
        }
        std::mem::take(&mut self.merged)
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
}

/// A document that [`merge_documents`] puts into another.
///
/// A cover before a report, and what belongs to it after:
///
/// ```
/// # use tinker_pdf::{merge_documents, Document, DocumentBuilder, MergeOptions, MergeSource};
/// # let document = |pages: u32| {
/// #     let mut builder = DocumentBuilder::new();
/// #     for _ in 0..pages {
/// #         builder.add_page(200.0, 100.0, |_| {});
/// #     }
/// #     Document::open(builder.finish())
/// # };
/// # let (report, cover, annex) = (document(4)?, document(1)?, document(2)?);
/// let sources = [
///     MergeSource { document: cover, name: "cover".to_string(), index: Some(0) },
///     MergeSource { document: annex, name: "annex".to_string(), index: None },
/// ];
/// let mut editor = report.editor();
/// let made = merge_documents(&mut editor, &sources, MergeOptions::default())?;
/// assert_eq!(made.pages, [0..1, 5..7]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone)]
pub struct MergeSource {
    /// The document, read as it was opened.
    pub document: Document,
    /// What it is called where something is called after it, as [`Merge::insert`]
    /// takes it; it may be empty.
    pub name: String,
    /// The page it goes in before, among those there are by then, or `None` for
    /// after the last.
    pub index: Option<u32>,
}

/// What [`merge_documents`] made.
///
/// ```
/// # use tinker_pdf::{merge_documents, Document, DocumentBuilder, MergeSource, MergedDocuments};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let document = Document::open(builder.finish())?;
/// # let mut editor = document.editor();
/// # let sources = [MergeSource { document, name: String::new(), index: None }];
/// let made: MergedDocuments = merge_documents(&mut editor, &sources, Default::default())?;
/// // Where each document is, and what one of them had that the whole has not.
/// assert_eq!(made.pages.len(), sources.len());
/// assert!(made.merged.warnings.is_empty() && made.merged.renamed.is_empty());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MergedDocuments {
    /// The indices the pages of each document had once it was in, before those
    /// after it were: what [`Merge::insert`] answers for each.
    pub pages: Vec<Range<u32>>,
    /// What became of them.
    pub merged: Merged,
}

/// Which document was not put in, and why. None was.
///
/// ```
/// # use tinker_pdf::{merge_documents, Document, DocumentBuilder, MergeError, MergeRefusal};
/// # use tinker_pdf::MergeSource;
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let document = Document::open(builder.finish())?;
/// # let source = MergeSource { document: document.clone(), name: String::new(), index: None };
/// # let mut editor = document.editor();
/// // The second is to go before a page that there is not, and then neither is put in.
/// let sources = [source.clone(), MergeSource { index: Some(9), ..source }];
/// let refused = merge_documents(&mut editor, &sources, Default::default());
/// let error = MergeError::PastLastPage { index: 9, pages: 2 };
/// assert_eq!(refused, Err(MergeRefusal { source: 1, error }));
/// assert_eq!(editor.page_count(), 1);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergeRefusal {
    /// Its place among those given.
    pub source: usize,
    /// Why it was not.
    pub error: MergeError,
}

impl fmt::Display for MergeRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "document {}: {}", self.source, self.error)
    }
}

impl std::error::Error for MergeRefusal {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.error)
    }
}

/// Puts each of `sources` into the document `editor` edits, one after another,
/// in one merge: [`Merge`], for a caller who knows them all.
///
/// Everything that a folder has, whatever each file is, as one document:
///
/// ```
/// # use tinker_pdf::{merge_documents, Document, DocumentBuilder, MergeSource};
/// # let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata");
/// # let files = ["simple-text.pdf", "formats/picture.png", "formats/drawing.svg"];
/// # let mut editor = Document::open(DocumentBuilder::new().finish())?.editor();
/// let mut sources = Vec::new();
/// for name in files {
///     let document = Document::open(std::fs::read(format!("{folder}/{name}"))?)?;
///     sources.push(MergeSource { document, name: name.to_string(), index: None });
/// }
/// let made = merge_documents(&mut editor, &sources, Default::default())?;
/// assert_eq!(made.pages.len(), 3);
/// assert_eq!(made.pages[2].end, editor.page_count());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Errors
///
/// [`MergeRefusal`], and then nothing was changed.
pub fn merge_documents(
    editor: &mut DocumentEditor,
    sources: &[MergeSource],
    options: MergeOptions,
) -> Result<MergedDocuments, MergeRefusal> {
    let _entry = editor.enter("merge::merge_documents");
    let mut merge = Merge::new(editor, options);
    let mut pages = Vec::with_capacity(sources.len());
    for (source, each) in sources.iter().enumerate() {
        let index = each.index.unwrap_or_else(|| merge.editor().page_count());
        let put_in = merge.insert(&each.document, &each.name, index);
        pages.push(put_in.map_err(|error| MergeRefusal { source, error })?);
    }
    let merged = merge.finish();
    Ok(MergedDocuments { pages, merged })
}

impl Drop for Merge<'_> {
    fn drop(&mut self) {
        if let Some(joined) = self.joined.take() {
            self.editor.restore(&joined.before);
        }
    }
}
