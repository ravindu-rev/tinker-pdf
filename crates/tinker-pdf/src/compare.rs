//! Two documents compared (`docs/features/content-and-text.md`, "Comparing
//! two documents"): [`Document::compare_text`], a word-level diff of their
//! text in reading order.
//!
//! [`read`] reads each document into words, in three flows, [`text`] compares
//! them, and what they answer with is made here. [`report`] writes that out,
//! and [`marks`] puts it on the pages of one of the two. [`visual`] compares
//! pages by their pictures.

use tinker_pdf_content::Quad;

use crate::{Document, DocumentError};

mod diff;
pub(crate) mod follow;
mod formats;
mod furniture;
mod margins;
mod marks;
mod moves;
pub(crate) mod read;
mod report;
mod text;
mod visual;

pub use marks::ChangeMark;
pub use report::{ComparisonFormat, COMPARISON_FORMAT_VERSION};
pub use visual::{
    IgnoredRegion, OverlayColours, VisualComparison, VisualObject, VisualObjectChange,
    VisualObjectKind, VisualObjectPlace, VisualObjects, VisualOptions, VisualPage, VisualPair,
    VisualRegion, VisualSide, VISUAL_COMPARISON_FORMAT_VERSION,
};

/// The most words deleted and inserted that the search for the fewest goes
/// through at once ([`Document::compare_text`]).
///
/// Two texts further apart are cut first where a stretch of eight words
/// stands once in each, and a part still further apart where the search had
/// come furthest, so that comparing two texts costs a bounded number of steps
/// for each of their words however little they share. Only the second is
/// reported ([`CompareWarning::NotTheFewest`]).
///
/// Two texts that have no word in common, each of as many as are gone through at once:
///
/// ```
/// # use tinker_pdf::{CompareWarning, Document, DocumentBuilder, MAX_EDITS_SEARCHED};
/// # let document = |letter: char| {
/// #     let words = (0..MAX_EDITS_SEARCHED).map(|at| format!("{letter}{at}"));
/// #     let words: Vec<String> = words.collect();
/// #     let mut builder = DocumentBuilder::new();
/// #     builder.add_base_font(b"F", b"Helvetica");
/// #     builder.add_page(600.0, 800.0, |page| {
/// #         for (line, words) in words.chunks(16).enumerate() {
/// #             page.text(b"F", 8.0, 20.0, 780.0 - 10.0 * line as f64, &words.join(" "));
/// #         }
/// #     });
/// #     Document::open(builder.finish())
/// # };
/// # let (old, new) = (document('a')?, document('b')?);
/// let words = |document: &Document| {
///     document.pages()[0].text().plain_text().split_whitespace().count()
/// };
/// assert_eq!((words(&old), words(&new)), (MAX_EDITS_SEARCHED, MAX_EDITS_SEARCHED));
/// // There are changes, and it is not said that there are no fewer.
/// let comparison = old.compare_text(&new)?;
/// assert!(!comparison.changes.is_empty());
/// assert!(matches!(comparison.warnings[..], [CompareWarning::NotTheFewest { .. }]));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub const MAX_EDITS_SEARCHED: usize = 1024;

/// The most words of a document a comparison reads: the pages after the one
/// it is reached on are not read, which is reported
/// ([`CompareWarning::TooManyWords`]).
///
/// ```
/// # use tinker_pdf::MAX_COMPARED_WORDS;
/// // Into how many parts a long document is split for each of them to be compared whole.
/// let parts = |words: usize| words.div_ceil(MAX_COMPARED_WORDS);
/// assert_eq!(parts(120_000), 1, "a book");
/// assert_eq!(parts(9_000_000), 3, "the minutes of a parliament");
/// ```
pub const MAX_COMPARED_WORDS: usize = 1 << 22;

/// How many words in a row stand once in each of two texts for the texts to
/// be held equal there before anything is searched.
const ANCHOR_WORDS: usize = 8;

/// What two documents differ in: the answer of [`Document::compare_text`].
///
/// ```
/// # use tinker_pdf::{Comparison, Document, DocumentBuilder};
/// # let draft = |lines: &[&str]| {
/// #     let mut builder = DocumentBuilder::new();
/// #     builder.add_base_font(b"F", b"Helvetica");
/// #     builder.add_page(400.0, 400.0, |page| {
/// #         for (line, y) in lines.iter().zip((1..).map(|line| 380.0 - 20.0 * f64::from(line))) {
/// #             page.text(b"F", 12.0, 20.0, y, line);
/// #         }
/// #     });
/// #     Document::open(builder.finish())
/// # };
/// # let old = draft(&["The rent is 900 a month."])?;
/// # let new = draft(&["The rent is 950 a month."])?;
/// let Comparison { changes, warnings } = old.compare_text(&new)?;
/// assert_eq!((changes.len(), warnings.len()), (1, 0));
/// assert_eq!((changes[0].old.text.as_str(), changes[0].new.text.as_str()), ("900", "950"));
/// // A document has no change from itself.
/// assert_eq!(old.compare_text(&old)?, Comparison::default());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Comparison {
    /// The changes, in the new document's reading order: those of its text
    /// first, then those of the notes at the foot of its pages, then those of
    /// the lines that stand on its pages and run through neither, what is only
    /// set another way in them last. Empty for two documents whose text is
    /// the same, set the same way.
    pub changes: Vec<ComparisonChange>,
    /// What the comparison had to leave out or could not promise.
    pub warnings: Vec<CompareWarning>,
}

/// One change between two documents.
///
/// A line for each change, as a program puts them into a table:
///
/// ```
/// # use tinker_pdf::{ChangeClass, ComparisonChange, Document, DocumentBuilder};
/// # let draft = |lines: &[&str]| {
/// #     let mut builder = DocumentBuilder::new();
/// #     builder.add_base_font(b"F", b"Helvetica");
/// #     builder.add_page(400.0, 400.0, |page| {
/// #         for (line, y) in lines.iter().zip((1..).map(|line| 380.0 - 20.0 * f64::from(line))) {
/// #             page.text(b"F", 12.0, 20.0, y, line);
/// #         }
/// #     });
/// #     Document::open(builder.finish())
/// # };
/// # let old = draft(&["The rent is 900 a month.", "No dogs."])?;
/// # let new = draft(&["The rent is 950 a month.", "No dogs. No cats."])?;
/// let line = |change: &ComparisonChange| match change.class {
///     ChangeClass::Replace => format!("{} is {}", change.old.text, change.new.text),
///     ChangeClass::Insert => format!("{} is new", change.new.text),
///     ChangeClass::Delete => format!("{} is gone", change.old.text),
///     _ => format!("{} is elsewhere, or looks otherwise", change.new.text),
/// };
/// let lines: Vec<String> = old.compare_text(&new)?.changes.iter().map(line).collect();
/// assert_eq!(lines, ["900 is 950", "No cats. is new"]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct ComparisonChange {
    /// What kind of change it is.
    pub class: ChangeClass,
    /// What it is in the old document.
    pub old: ChangeSide,
    /// What it is in the new one.
    pub new: ChangeSide,
}

/// What kind of change a [`ComparisonChange`] is.
///
/// ```
/// # use tinker_pdf::{ChangeClass, Document, DocumentBuilder};
/// # let draft = |lines: &[&str]| {
/// #     let mut builder = DocumentBuilder::new();
/// #     builder.add_base_font(b"F", b"Helvetica");
/// #     builder.add_page(400.0, 400.0, |page| {
/// #         for (line, y) in lines.iter().zip((1..).map(|line| 380.0 - 20.0 * f64::from(line))) {
/// #             page.text(b"F", 12.0, 20.0, y, line);
/// #         }
/// #     });
/// #     Document::open(builder.finish())
/// # };
/// # let old = draft(&["No dogs.", "The rent is 900 a month."])?;
/// # let new = draft(&["The rent is 900 a month.", "No cats."])?;
/// // How many places of a contract are new, and how many are gone.
/// let changes = old.compare_text(&new)?.changes;
/// let count = |class: ChangeClass| changes.iter().filter(|change| change.class == class).count();
/// assert_eq!((count(ChangeClass::Insert), count(ChangeClass::Delete)), (1, 1));
/// assert_eq!(count(ChangeClass::Move), 0);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ChangeClass {
    /// The new document has it and the old does not.
    Insert,
    /// The old document has it and the new does not.
    Delete,
    /// The new document has the one where the old has the other.
    Replace,
    /// The two documents have it in different places: a block, or a sentence
    /// or more of one. Its sides are the whole of it as each has it, and what
    /// was changed in it is a change of its own.
    Move,
    /// The two documents have the same words set in another font, another size
    /// or another colour ([`ChangeSide::format`]).
    Format,
}

/// What a change is in one of the two documents.
///
/// Where the words are that a change is of, and where the other document would have them:
///
/// ```
/// # use tinker_pdf::{ChangeSide, Document, DocumentBuilder};
/// # let draft = |lines: &[&str]| {
/// #     let mut builder = DocumentBuilder::new();
/// #     builder.add_base_font(b"F", b"Helvetica");
/// #     builder.add_page(400.0, 400.0, |page| {
/// #         for (line, y) in lines.iter().zip((1..).map(|line| 380.0 - 20.0 * f64::from(line))) {
/// #             page.text(b"F", 12.0, 20.0, y, line);
/// #         }
/// #     });
/// #     Document::open(builder.finish())
/// # };
/// # let old = draft(&["No dogs."])?;
/// # let new = draft(&["No dogs. No cats."])?;
/// let change = old.compare_text(&new)?.changes.remove(0);
/// let ChangeSide { text, regions, .. } = &change.new;
/// assert_eq!((text.as_str(), regions.len()), ("No cats.", 1));
/// let place = change.old.place.ok_or("nowhere")?;
/// assert_eq!(place.page, 0);
/// assert!(place.quad.ul.0 > 20.0, "after the dogs");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChangeSide {
    /// The words, as the document reads them: in logical order, one space
    /// between two that a space, a gap or a line's end sets apart, a word a
    /// line's end cuts at a hyphen whole. Empty on the side that has none.
    pub text: String,
    /// Where they are drawn, in reading order: a quad for each stretch of
    /// them along a line that has no other word inside it, and, for a running
    /// head or another line that stands on many pages, on every page it is
    /// changed on. Empty too for words that draw nothing: an
    /// `/ActualText` that stands for a picture.
    pub regions: Vec<ChangeRegion>,
    /// On the side that has no words, where they would stand: a quad of no
    /// width at the end of the word before them, or at the start of the word
    /// after them where none is before; for a whole line that runs through no
    /// text, where the other document draws it, on a page that has its page's
    /// text. `None` on a side that has words, and where the document has
    /// nothing to stand beside.
    pub place: Option<ChangeRegion>,
    /// On a change of format, how the words are set in the document, the same
    /// for all of them; where only a part of a word is set another way, how
    /// the first letter of that is. `None` on every other change.
    pub format: Option<ChangeFormat>,
}

/// How words are set, as far as a comparison compares it.
///
/// Words that say what they said and are set larger now:
///
/// ```
/// # use tinker_pdf::{ChangeClass, ChangeFormat, Document, DocumentBuilder};
/// # let page = |size: f64| {
/// #     let mut builder = DocumentBuilder::new();
/// #     builder.add_base_font(b"F", b"Helvetica");
/// #     builder.add_page(400.0, 400.0, |page| page.text(b"F", size, 20.0, 300.0, "Important"));
/// #     Document::open(builder.finish())
/// # };
/// # let (old, new) = (page(12.0)?, page(18.0)?);
/// let change = old.compare_text(&new)?.changes.remove(0);
/// assert_eq!(change.class, ChangeClass::Format);
/// let format: &ChangeFormat = change.new.format.as_ref().ok_or("no format")?;
/// assert_eq!((format.font.as_deref(), format.size), (Some("Helvetica"), 18.0));
/// assert_eq!(change.old.format.as_ref().map(|format| format.size), Some(12.0));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct ChangeFormat {
    /// The font's name: its `/BaseFont` without the tag of a subset (9.6.4),
    /// or `None` for a font with no name.
    pub font: Option<String>,
    /// The size of its em in the page's default user space, to a thousandth.
    pub size: f64,
    /// The colour, as the red, the green and the blue the engine paints it
    /// in. `None` for words of no one colour, painted with a pattern, and for
    /// words that are not painted at all.
    pub color: Option<[u8; 3]>,
}

/// A part of a page.
///
/// ```
/// # use tinker_pdf::{ChangeRegion, Document, DocumentBuilder};
/// # let draft = |lines: &[&str]| {
/// #     let mut builder = DocumentBuilder::new();
/// #     builder.add_base_font(b"F", b"Helvetica");
/// #     builder.add_page(400.0, 400.0, |page| {
/// #         for (line, y) in lines.iter().zip((1..).map(|line| 380.0 - 20.0 * f64::from(line))) {
/// #             page.text(b"F", 12.0, 20.0, y, line);
/// #         }
/// #     });
/// #     Document::open(builder.finish())
/// # };
/// # let old = draft(&["The rent is 900 a month."])?;
/// # let new = draft(&["The rent is 950 a month."])?;
/// // The rectangle that a viewer turns to for each change, on which page.
/// let changes = old.compare_text(&new)?.changes;
/// let regions = changes.iter().flat_map(|change| &change.new.regions);
/// let regions: Vec<&ChangeRegion> = regions.collect();
/// let (x0, y0, x1, y1) = regions[0].quad.bounds();
/// assert_eq!((regions.len(), regions[0].page), (1, 0));
/// assert!(x0 > 20.0 && x1 < 200.0 && y0 < 360.0 && y1 > 360.0);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChangeRegion {
    /// The page, counted from 0.
    pub page: u32,
    /// The part, in the page's default user space, `/Rotate` not applied.
    pub quad: Quad,
}

/// One of the two documents a comparison is of.
///
/// ```
/// # use tinker_pdf::{CompareError, ComparedDocument, Document, DocumentBuilder};
/// # let draft = |lines: &[&str]| {
/// #     let mut builder = DocumentBuilder::new();
/// #     builder.add_base_font(b"F", b"Helvetica");
/// #     builder.add_page(400.0, 400.0, |page| {
/// #         for (line, y) in lines.iter().zip((1..).map(|line| 380.0 - 20.0 * f64::from(line))) {
/// #             page.text(b"F", 12.0, 20.0, y, line);
/// #         }
/// #     });
/// #     Document::open(builder.finish())
/// # };
/// # let old = draft(&["The rent is 900 a month."])?;
/// # let new = draft(&["The rent is 950 a month."])?;
/// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/encrypted-aes256.pdf");
/// # let locked = Document::open(std::fs::read(file)?)?;
/// // Which of two documents somebody is asked a password for.
/// let CompareError::Unreadable { document, .. } = old.compare_text(&locked).unwrap_err() else {
///     return Err("something else".into());
/// };
/// assert_eq!(document, ComparedDocument::New);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ComparedDocument {
    /// The one the changes are from.
    Old,
    /// The one they are to.
    New,
}

/// What a comparison had to leave out or could not promise.
///
/// ```
/// # use tinker_pdf::{CompareWarning, Document, DocumentBuilder};
/// # let document = |letter: char| {
/// #     let words: Vec<String> = (0..1100).map(|at| format!("{letter}{at}")).collect();
/// #     let mut builder = DocumentBuilder::new();
/// #     builder.add_base_font(b"F", b"Helvetica");
/// #     builder.add_page(600.0, 800.0, |page| {
/// #         for (line, words) in words.chunks(16).enumerate() {
/// #             page.text(b"F", 8.0, 20.0, 780.0 - 10.0 * line as f64, &words.join(" "));
/// #         }
/// #     });
/// #     Document::open(builder.finish())
/// # };
/// # let (old, new) = (document('a')?, document('b')?);
/// // Whether two documents were read to their ends, of two that have nothing in common.
/// let warnings = old.compare_text(&new)?.warnings;
/// let is_cut = |warning: &CompareWarning| matches!(warning, CompareWarning::TooManyWords { .. });
/// assert!(!warnings.iter().any(is_cut));
/// assert!(matches!(warnings[..], [CompareWarning::NotTheFewest { cuts }] if cuts > 0));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CompareWarning {
    /// Parts of the two texts are more than [`MAX_EDITS_SEARCHED`] edits
    /// apart. Each was cut where the search for the fewest had come furthest:
    /// the changes are changes between the two texts still, and there may be
    /// more of them than the fewest.
    ///
    /// Remedy: none is needed: every change is there. Compare a few pages at a
    /// time to have fewer.
    NotTheFewest {
        /// How many times a part was cut.
        cuts: usize,
    },
    /// A document has more than [`MAX_COMPARED_WORDS`] words, and its pages
    /// from `page` on were not read.
    ///
    /// Remedy: split both documents there, and compare the parts that are left
    /// by themselves. `search.max_compared_words`, of `OpenOptions::limits`,
    /// goes no higher than it is by itself.
    TooManyWords {
        /// Which of the two.
        document: ComparedDocument,
        /// The first page not read, counted from 0.
        page: u32,
    },
}

impl std::fmt::Display for CompareWarning {
    /// What [`ComparisonFormat::Text`] says of it, its page counted from 1.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CompareWarning::NotTheFewest { cuts } => write!(
                f,
                "there may be fewer changes: the texts are too far apart to look for the \
                 fewest, and were cut in {cuts} place{}",
                if *cuts == 1 { "" } else { "s" }
            ),
            CompareWarning::TooManyWords { document, page } => write!(
                f,
                "the {} document has more words than are compared, and was not read from page {} \
                 on",
                report::which(*document),
                u64::from(*page) + 1
            ),
        }
    }
}

/// Why two documents were not compared.
///
/// ```
/// # use tinker_pdf::{CompareError, Document, DocumentBuilder};
/// # let draft = |lines: &[&str]| {
/// #     let mut builder = DocumentBuilder::new();
/// #     builder.add_base_font(b"F", b"Helvetica");
/// #     builder.add_page(400.0, 400.0, |page| {
/// #         for (line, y) in lines.iter().zip((1..).map(|line| 380.0 - 20.0 * f64::from(line))) {
/// #             page.text(b"F", 12.0, 20.0, y, line);
/// #         }
/// #     });
/// #     Document::open(builder.finish())
/// # };
/// # let old = draft(&["The rent is 900 a month."])?;
/// # let new = draft(&["The rent is 950 a month."])?;
/// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/encrypted-aes256.pdf");
/// # let locked = Document::open(std::fs::read(file)?)?;
/// let refused = locked.compare_text(&new);
/// assert!(matches!(refused, Err(CompareError::Unreadable { .. })));
/// locked.authenticate("open-sesame")?;
/// assert!(locked.compare_text(&new).is_ok());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CompareError {
    /// One of them cannot be read: it is encrypted, and no password has opened
    /// it or no handler of this build does.
    Unreadable {
        /// Which of the two.
        document: ComparedDocument,
        /// Why, as [`Document::readable`] says it.
        error: DocumentError,
    },
}

impl std::fmt::Display for CompareError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let CompareError::Unreadable { document, error } = self;
        let which = report::which(*document);
        write!(f, "the {which} document cannot be read: {error}")
    }
}

impl std::error::Error for CompareError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        let CompareError::Unreadable { error, .. } = self;
        Some(error)
    }
}

impl Document {
    /// What changed in the text from this document to `new`, word by word.
    ///
    /// Each document is read in reading order: a tagged one in its structure
    /// tree's, and an untagged one in the order inferred from its pages
    /// ([`Document::inferred_pages`]). Text that runs on from page to page is
    /// compared as it runs, so words that are only set on another line or
    /// another page are no change, and the notes at the foot of the pages are
    /// compared apart from it. A running head, a page number or another line
    /// that stands on a page and runs through no text is compared with those
    /// of the pages that have its page's text, one change for all the pages it
    /// is changed on; a page's number itself is its page's, and no change.
    ///
    /// A word is what UAX #29 finds between two word boundaries and is not
    /// white space, a mark of punctuation a word of its own. Two words are
    /// the same where they are spelled the same, case and accents counted:
    /// a ligature is its letters, canonically equivalent spellings are one,
    /// and a word cut at a line's end by a hyphen is the word without it,
    /// unless either document has it with the hyphen inside a line. The
    /// feature documentation states the rule in full.
    ///
    /// The changes are the fewest words deleted and inserted that make the
    /// one text of the other, as far as [`MAX_EDITS_SEARCHED`] goes: a word
    /// deleted where another is inserted is replaced by it. A block or a
    /// sentence deleted in one place and inserted in another is moved, and
    /// compared with itself there; and words that are the same but for their
    /// font, their size or their colour are a change of format.
    ///
    /// ```
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// use tinker_pdf::{ChangeClass, Document};
    /// # use tinker_pdf::DocumentBuilder;
    /// # let draft = |lines: &[&str]| {
    /// #     let mut builder = DocumentBuilder::new();
    /// #     builder.add_base_font(b"F", b"Helvetica");
    /// #     builder.add_page(400.0, 400.0, |page| {
    /// #         for (line, at) in lines.iter().zip(1..) {
    /// #             page.text(b"F", 12.0, 20.0, 380.0 - 20.0 * f64::from(at), line);
    /// #         }
    /// #     });
    /// #     Document::open(builder.finish())
    /// # };
    /// # let old = draft(&["The rent is 900 a month."])?;
    /// # let new = draft(&["The rent is 950 a month."])?;
    /// // A lease, and what it is to be from next year on.
    /// for change in old.compare_text(&new)?.changes {
    ///     assert_eq!(change.class, ChangeClass::Replace);
    ///     assert_eq!((change.old.text.as_str(), change.new.text.as_str()), ("900", "950"));
    /// }
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Errors
    /// [`CompareError::Unreadable`] when one of the two is encrypted and
    /// [`Document::readable`] refuses it.
    pub fn compare_text(&self, new: &Document) -> Result<Comparison, CompareError> {
        both_readable(self, new)?;
        let (lexicon, old, new) = read::both(self, new);
        let (changes, cuts) = text::changes(&lexicon, &old, &new);
        let warnings = text::warnings([&old, &new], cuts);
        Ok(Comparison { changes, warnings })
    }
}

/// That both of two documents can be read.
pub(crate) fn both_readable(old: &Document, new: &Document) -> Result<(), CompareError> {
    for (read, document) in [(old, ComparedDocument::Old), (new, ComparedDocument::New)] {
        read.readable()
            .map_err(|error| CompareError::Unreadable { document, error })?;
    }
    Ok(())
}
