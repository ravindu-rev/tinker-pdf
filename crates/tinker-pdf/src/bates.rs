//! Bates numbers.
//!
//! Feature documentation: `docs/features/editing.md`, *Bates numbers*.
//!
//! Documents that are handed over together, to a court or to an auditor, have
//! a number on every page, and the numbers run on from one document to the
//! next: whatever file a page is in, its number is no other page's.
//! [`BatesNumbering`] sets them, a document at a time, and says which numbers
//! each document got.
//!
//! A number is a token of a header or a footer (`crate::pagination`), so it
//! stands, is recorded, is found again and is taken off as they are. What says
//! that a set of them is Bates numbers is its record: a document's headers
//! and its Bates numbers are told apart, and either is taken off without the
//! other.

use core::ops::Range;

use tinker_pdf_cos::{Date, DocumentEditor};

use crate::pagination::{
    BatesCounter, Family, HeaderFooter, Paginated, PaginationError, RecordedHeaderFooter, Tokens,
};
use crate::typeset::TextStyle;

/// The Bates numbers of a set of documents, as far as they have come.
///
/// ```
/// use tinker_pdf::bates::BatesNumbering;
/// use tinker_pdf::pagination::BatesCounter;
/// use tinker_pdf::typeset::{TextFont, TextStyle};
/// use tinker_pdf::{Date, Document, WriteOptions};
///
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// # let japanese = tinker_pdf::CharacterCollection {
/// #     registry: "Adobe".to_owned(),
/// #     ordering: "Japan1".to_owned(),
/// #     supplement: Some(6),
/// # };
/// # let font = TextFont::cjk(tinker_pdf::CjkFont::new("Ryumin-Light", &japanese)?);
/// # let document = |pages: u32| {
/// #     let mut builder = tinker_pdf::DocumentBuilder::new();
/// #     for _ in 0..pages {
/// #         builder.add_page(300.0, 200.0, |_| {});
/// #     }
/// #     Document::open(builder.finish())
/// # };
/// # let (contract, letters) = (document(2)?, document(1)?);
/// let style = TextStyle::new(&font, 9.0);
/// let today = Date { year: 2026, month: 3, day: 9, ..Date::default() };
///
/// let counter = BatesCounter { prefix: "ACME".to_string(), ..BatesCounter::default() };
/// let mut numbering = BatesNumbering::new(counter, today);
/// // One of two pages, and then one of a page.
/// for (document, last) in [(contract, "ACME000002"), (letters, "ACME000003")] {
///     let mut editor = document.editor();
///     let range = numbering.number(&mut editor, &style)?;
///     assert_eq!(range.last, last);
///     let numbered = editor.save(&WriteOptions::default());
///     # assert!(Document::open(numbered).is_ok());
/// }
/// # Ok(())
/// # }
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct BatesNumbering {
    /// How a number is written, and the number the next page gets.
    pub counter: BatesCounter,
    /// Where on a page the number stands: at the token `{bates}`, with
    /// whatever else is to stand at the top and the foot of the pages. The
    /// tokens' own counter is [`BatesNumbering::counter`], whatever is set
    /// here, and their pages are those that are numbered, in each document.
    pub texts: HeaderFooter,
}

/// The numbers one document got.
///
/// ```
/// # use tinker_pdf::bates::{BatesNumbering, BatesRange};
/// # use tinker_pdf::pagination::BatesCounter;
/// # use tinker_pdf::typeset::{TextFont, TextStyle};
/// # use tinker_pdf::{Date, Document, DocumentBuilder};
/// # let japanese = tinker_pdf::CharacterCollection {
/// #     registry: "Adobe".to_owned(),
/// #     ordering: "Japan1".to_owned(),
/// #     supplement: Some(6),
/// # };
/// # let font = TextFont::cjk(tinker_pdf::CjkFont::new("Ryumin-Light", &japanese)?);
/// # let style = TextStyle::new(&font, 9.0);
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(300.0, 200.0, |_| {});
/// # builder.add_page(300.0, 20.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// // Of two pages the second is too low for a number at its foot.
/// let counter = BatesCounter { digits: 4, start: 17, ..BatesCounter::default() };
/// let mut numbering = BatesNumbering::new(counter, Date::default());
/// let range: BatesRange = numbering.number(&mut editor, &style)?;
/// assert_eq!(range.numbers, 17..19);
/// assert_eq!((range.first.as_str(), range.last.as_str()), ("0017", "0018"));
/// assert_eq!((range.laid.pages, range.laid.without_room), (vec![0], vec![1]));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct BatesRange {
    /// The numbers, from the first page's to the one after the last page's:
    /// none where the document has none of the pages that are numbered.
    pub numbers: Range<u64>,
    /// The first page's number as it stands there, or nothing where there are
    /// none.
    pub first: String,
    /// The last page's.
    pub last: String,
    /// The pages that have their number, those without room for it, and what
    /// no font has a glyph for. A page without room has a number kept for it
    /// that no other page gets, and does not bear it.
    pub laid: Paginated,
}

impl BatesNumbering {
    /// Numbers written as `counter` says and starting from its first, at the
    /// right side of the foot of every page.
    ///
    /// `date` is the day they are put there: the record of them says it, and
    /// so does the token `{date}`.
    #[must_use]
    pub fn new(counter: BatesCounter, date: Date) -> BatesNumbering {
        let mut texts = HeaderFooter::new(Tokens::new(date));
        texts.footer.right = "{bates}".to_owned();
        BatesNumbering { counter, texts }
    }

    /// Numbers the pages of `editor`'s document, in `style`, and has the
    /// counter go on from there: the next document's first page gets the
    /// number after this one's last.
    ///
    /// The numbers stand as headers and footers do ([`HeaderFooter::add`]).
    /// A document that has Bates numbers keeps them, under these: take them
    /// off first to number it anew ([`BatesNumbering::recorded`]).
    ///
    /// # Errors
    ///
    /// [`PaginationError`], one of them for texts without the token
    /// `{bates}`, and then nothing was changed: neither the document nor the
    /// counter.
    pub fn number(
        &mut self,
        editor: &mut DocumentEditor,
        style: &TextStyle,
    ) -> Result<BatesRange, PaginationError> {
        let _entry = editor.enter("bates::BatesNumbering::number");
        let mut texts = self.texts.clone();
        texts.tokens.bates = Some(self.counter.clone());
        if !texts.counts() {
            return Err(PaginationError::NoNumber);
        }
        let mut numbered = texts.tokens.pages.of(editor.page_count());
        let first = numbered.next();
        let last = numbered.last().or(first);
        let laid = texts.put(editor, style, Family::Bates)?;

        let number = |page: Option<u32>| texts.tokens.bates(page?);
        let mut range = BatesRange {
            laid,
            ..BatesRange::default()
        };
        if let (Some(first), Some(last)) = (number(first), number(last)) {
            range.numbers = first..last.saturating_add(1);
            range.first = self.counter.text(first);
            range.last = self.counter.text(last);
            self.counter.start = range.numbers.end;
        }
        Ok(range)
    }

    /// The Bates numbers [`BatesNumbering::number`] has put on the pages of
    /// `editor`'s document, whichever editor's that was: one for each time it
    /// did, whose tokens have the counter as it was before it.
    ///
    /// ```
    /// # use tinker_pdf::bates::BatesNumbering;
    /// # use tinker_pdf::pagination::BatesCounter;
    /// # use tinker_pdf::typeset::{TextFont, TextStyle};
    /// # use tinker_pdf::{Date, Document, DocumentBuilder};
    /// # let japanese = tinker_pdf::CharacterCollection {
    /// #     registry: "Adobe".to_owned(),
    /// #     ordering: "Japan1".to_owned(),
    /// #     supplement: Some(6),
    /// # };
    /// # let font = TextFont::cjk(tinker_pdf::CjkFont::new("Ryumin-Light", &japanese)?);
    /// # let style = TextStyle::new(&font, 9.0);
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(300.0, 200.0, |_| {});
    /// # let mut editor = Document::open(builder.finish())?.editor();
    /// # let counter = BatesCounter::default();
    /// # BatesNumbering::new(counter.clone(), Date::default()).number(&mut editor, &style)?;
    /// // The numbers of a document are taken off, and it is numbered anew from 500 on.
    /// for numbers in BatesNumbering::recorded(&editor) {
    ///     numbers.remove(&mut editor);
    /// }
    /// let counter = BatesCounter { start: 500, ..counter };
    /// let range = BatesNumbering::new(counter, Date::default()).number(&mut editor, &style)?;
    /// assert_eq!(range.first, "000500");
    /// assert_eq!(BatesNumbering::recorded(&editor).len(), 1);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn recorded(editor: &DocumentEditor) -> Vec<RecordedHeaderFooter> {
        Family::Bates.recorded(editor)
    }
}
