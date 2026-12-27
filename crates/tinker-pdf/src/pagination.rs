//! Headers, footers and page numbers.
//!
//! Feature documentation: `docs/features/editing.md`, *Headers and footers*.
//!
//! What stands at the top and the foot of every page is one text with what
//! differs from page to page written as a token: `Page {page} of {pages}`.
//! [`Tokens`] says what each stands for, and [`HeaderFooter::add`] sets the
//! texts on the pages of a document.
//!
//! # They are the page's, not the document's content
//!
//! Each page's header and its footer are a form XObject each, drawn over the
//! page as a pagination artifact (14.8.2.2.2), which is what keeps them out of
//! a tagged document's reading and what a reader that reflows a page leaves
//! out. The form carries what it was made from (`crate::marks`), so the
//! headers and footers of a document can be found again
//! ([`HeaderFooter::recorded`]), and made anew or taken off, which leaves the
//! page as it was.
//!
//! # Headers and footers
//!
//! ```
//! # let japanese = tinker_pdf::CharacterCollection {
//! #     registry: "Adobe".to_owned(),
//! #     ordering: "Japan1".to_owned(),
//! #     supplement: Some(6),
//! # };
//! # let font = tinker_pdf::CjkFont::new("Ryumin-Light", &japanese)?;
//! # let font = tinker_pdf::typeset::TextFont::cjk(font);
//! # let mut builder = tinker_pdf::DocumentBuilder::new();
//! # for _ in 0..3 {
//! #     builder.add_page(300.0, 200.0, |_| {});
//! # }
//! # let document = tinker_pdf::Document::open(builder.finish())?;
//! use tinker_pdf::pagination::{Band, HeaderFooter, Paginated, Tokens};
//! use tinker_pdf::typeset::TextStyle;
//! use tinker_pdf::{Date, Document, WriteOptions};
//!
//! let today = Date { year: 2026, month: 3, day: 9, ..Date::default() };
//! let mut texts = HeaderFooter::new(Tokens::new(today));
//! texts.header = Band { right: "{date:D.M.YYYY}".to_owned(), ..Band::default() };
//! texts.footer.center = "Page {page} of {pages}".to_owned();
//! let mut editor = document.editor();
//! let style = TextStyle::new(&font, 9.0);
//! let put: Paginated = texts.add(&mut editor, &style)?;
//! assert_eq!((put.pages.len(), put.without_room.len()), (3, 0));
//! let said = texts.tokens.expand(&texts.footer.center, 2, 3, &[])?;
//! assert_eq!(said.as_deref(), Some("Page 3 of 3"));
//!
//! // They are no part of what a page says, and nobody who reads its text has them in it.
//! let paged = Document::open(editor.save(&WriteOptions::default()))?;
//! assert_eq!(paged.page(2).ok_or("a page")?.text().plain_text(), "");
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! They are found again in a file that has them, whoever opens it, changed and
//! taken off:
//!
//! ```
//! # let japanese = tinker_pdf::CharacterCollection {
//! #     registry: "Adobe".to_owned(),
//! #     ordering: "Japan1".to_owned(),
//! #     supplement: Some(6),
//! # };
//! # let font = tinker_pdf::CjkFont::new("Ryumin-Light", &japanese)?;
//! # let font = tinker_pdf::typeset::TextFont::cjk(font);
//! # let mut builder = tinker_pdf::DocumentBuilder::new();
//! # for _ in 0..3 {
//! #     builder.add_page(300.0, 200.0, |_| {});
//! # }
//! # let document = tinker_pdf::Document::open(builder.finish())?;
//! use tinker_pdf::pagination::{HeaderFooter, RecordedHeaderFooter, Tokens};
//! use tinker_pdf::typeset::TextStyle;
//! use tinker_pdf::Date;
//!
//! let style = TextStyle::new(&font, 9.0);
//! let mut texts = HeaderFooter::new(Tokens::new(Date::default()));
//! texts.footer.left = "A draft".to_owned();
//! let mut editor = document.editor();
//! texts.add(&mut editor, &style)?;
//!
//! let mut found: Vec<RecordedHeaderFooter> = HeaderFooter::recorded(&editor);
//! let one = found.remove(0);
//! assert_eq!((one.settings.footer.left.as_str(), one.pages.len()), ("A draft", 3));
//! texts.footer.left = "As decided".to_owned();
//! one.replace(&mut editor, &texts, &style)?;
//! let mut found = HeaderFooter::recorded(&editor);
//! assert_eq!(found[0].settings.footer.left, "As decided");
//! found.remove(0).remove(&mut editor);
//! assert!(HeaderFooter::recorded(&editor).is_empty());
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # What the tokens say
//!
//! The left pages of a chapter that begins on the third page of a document,
//! numbered as the chapter is, in small Roman numerals:
//!
//! ```
//! use tinker_pdf::pagination::{PageSet, Parity, Tokens};
//! use tinker_pdf::Date;
//!
//! let mut tokens = Tokens::new(Date::default());
//! tokens.pages = PageSet { first: 2, last: None, parity: Parity::Even };
//! tokens.start = Some(1);
//! assert_eq!(tokens.pages.of(8).collect::<Vec<u32>>(), [3, 5, 7]);
//! assert!(!tokens.pages.contains(1));
//! let said = |index: u32| tokens.expand("{page:i}", index, 8, &[]);
//! assert_eq!((said(5)?.as_deref(), said(4)?), (Some("iv"), None));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! A number that goes on from document to document, which a text asks for in
//! vain where nobody has said what it is:
//!
//! ```
//! # let japanese = tinker_pdf::CharacterCollection {
//! #     registry: "Adobe".to_owned(),
//! #     ordering: "Japan1".to_owned(),
//! #     supplement: Some(6),
//! # };
//! # let font = tinker_pdf::CjkFont::new("Ryumin-Light", &japanese)?;
//! # let font = tinker_pdf::typeset::TextFont::cjk(font);
//! # let mut builder = tinker_pdf::DocumentBuilder::new();
//! # for _ in 0..3 {
//! #     builder.add_page(300.0, 200.0, |_| {});
//! # }
//! # let document = tinker_pdf::Document::open(builder.finish())?;
//! use tinker_pdf::pagination::{BatesCounter, HeaderFooter, PaginationError, Tokens};
//! use tinker_pdf::pagination::{TokenError, TokenProblem};
//! use tinker_pdf::typeset::TextStyle;
//! use tinker_pdf::Date;
//!
//! let style = TextStyle::new(&font, 9.0);
//! let mut texts = HeaderFooter::new(Tokens::new(Date::default()));
//! texts.footer.right = "No. {bates}".to_owned();
//! let refused = texts.add(&mut document.editor(), &style).err().ok_or("there is none")?;
//! let PaginationError::Token { error, .. } = refused else { return Err(refused)? };
//! assert_eq!(error, TokenError { at: 4, problem: TokenProblem::NoCounter });
//!
//! let prefix = "ACME".to_owned();
//! let counter = BatesCounter { prefix, digits: 5, start: 12, ..BatesCounter::default() };
//! // The last of the three pages has this one, and the next document goes on after it.
//! assert_eq!(counter.text(counter.start + 2), "ACME00014");
//! texts.tokens.bates = Some(counter);
//! assert_eq!(texts.add(&mut document.editor(), &style)?.pages.len(), 3);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use std::collections::{BTreeSet, HashMap};

use tinker_pdf_cos::outline;
use tinker_pdf_cos::pages;
use tinker_pdf_cos::{
    ArchivalRefusal, CosDocument, Dict, DocumentBuilder, DocumentEditor, Object, OpenError,
    PageBuilder, StampPlacement,
};

pub use crate::marks::RecordedStyle;
use crate::marks::{self, DrawnBy, Entries, Mark, Said, Set};
use crate::stamps::{as_shown, turned, Laying, Stamps};
use crate::typeset::{TextBox, TextStyle};
use crate::Alignment;

mod tokens;
use tokens::Template;
pub use tokens::{BatesCounter, PageSet, Parity, TokenError, TokenProblem, Tokens};

/// What a set of headers and footers was put there as, which is what its
/// record says it is and what finds it again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Family {
    /// By [`HeaderFooter::add`].
    HeaderFooter,
    /// By [`crate::bates::BatesNumbering::number`].
    Bates,
}

impl Family {
    fn kind(self) -> &'static [u8] {
        match self {
            Family::HeaderFooter => b"HeaderFooter",
            Family::Bates => b"Bates",
        }
    }

    /// Those the pages of `editor`'s document have, in the order of the first
    /// pages they are on.
    pub(crate) fn recorded(self, editor: &DocumentEditor) -> Vec<RecordedHeaderFooter> {
        let sets = marks::sets(editor, self.kind()).into_iter();
        let read = sets.map(|set| {
            let said = Said::of(editor, &set.made);
            RecordedHeaderFooter {
                settings: HeaderFooter::of(&said),
                style: said.style(),
                pages: set.pages(),
                family: self,
                set,
            }
        });
        read.collect()
    }
}

/// The texts of a header or a footer, which stand on one line: one at the left
/// side of the page, one in its middle and one at its right side. An empty one
/// is none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Band {
    /// The text at the left.
    pub left: String,
    /// The text in the middle.
    pub center: String,
    /// The text at the right.
    pub right: String,
}

/// What stands at the top and at the foot of a document's pages.
///
/// ```
/// # let japanese = tinker_pdf::CharacterCollection {
/// #     registry: "Adobe".to_owned(),
/// #     ordering: "Japan1".to_owned(),
/// #     supplement: Some(6),
/// # };
/// # let font = tinker_pdf::CjkFont::new("Ryumin-Light", &japanese)?;
/// # let font = tinker_pdf::typeset::TextFont::cjk(font);
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # for _ in 0..3 {
/// #     builder.add_page(300.0, 200.0, |_| {});
/// # }
/// # let document = tinker_pdf::Document::open(builder.finish())?;
/// use tinker_pdf::pagination::{HeaderFooter, Tokens};
/// use tinker_pdf::typeset::TextStyle;
/// use tinker_pdf::{Date, Document, WriteOptions};
///
/// let today = Date { year: 2026, month: 3, day: 9, ..Date::default() };
/// let mut texts = HeaderFooter::new(Tokens::new(today));
/// texts.header.right = "{date:D.M.YYYY}".to_string();
/// texts.footer.center = "Page {page} of {pages}".to_string();
/// let mut editor = document.editor();
/// texts.add(&mut editor, &TextStyle::new(&font, 9.0))?;
///
/// // Whoever opens the file that is saved finds them in it as they were given.
/// let numbered = Document::open(editor.save(&WriteOptions::default()))?;
/// assert_eq!(HeaderFooter::recorded(&numbered.editor())[0].settings, texts);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct HeaderFooter {
    /// What stands at the top of each page.
    pub header: Band,
    /// What stands at the foot of each page.
    pub footer: Band,
    /// Which pages they are on, and what the tokens in them stand for.
    pub tokens: Tokens,
    /// How much of a page is left free around them, in points: at its left
    /// side, its bottom, its right side and its top. A header hangs from the
    /// top one, and a footer stands on the bottom one.
    pub margins: [f64; 4],
    /// The colour of the text, as red, green and blue from zero to one:
    /// `None`, unless it is set, for black.
    pub color: Option<[f64; 3]>,
}

/// What [`HeaderFooter::add`] put on a document's pages.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Paginated {
    /// The pages that have it, by their places.
    pub pages: Vec<u32>,
    /// The pages whose margins leave no room for it, which have none.
    pub without_room: Vec<u32>,
    /// The characters no font of the style has a glyph for, each once: each is
    /// drawn as its font's `.notdef` glyph.
    pub missing: Vec<char>,
}

/// Why nothing was put on a document's pages, and nothing of it was changed.
#[derive(Debug)]
#[non_exhaustive]
pub enum PaginationError {
    /// A token in one of the texts stands for nothing.
    Token {
        /// The text it is in.
        text: String,
        /// Which it is, and what is wrong with it.
        error: TokenError,
    },
    /// None of the texts of a Bates numbering has the token `{bates}`.
    ///
    /// Remedy: write `{bates}` where the number is to stand.
    NoNumber,
    /// The style's size or its leading is none text can be set with, or a
    /// document cannot embed one of its fonts.
    ///
    /// Remedy: give a finite size and leading of more than 0, and a font that
    /// may be embedded.
    Style,
    /// The document claims to be PDF/A, and what was to be drawn is not
    /// allowed in one: what the builder refused.
    Refused(Vec<ArchivalRefusal>),
    /// The document as the editor has it could not be read.
    Unreadable(OpenError),
    /// A page could not be drawn on.
    ///
    /// Remedy: repair the document first (`Document::repaired`), or open a
    /// whole copy of it.
    Page,
}

impl core::fmt::Display for PaginationError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            PaginationError::Token { text, error } => write!(f, "in \"{text}\": {error}"),
            PaginationError::NoNumber => {
                f.write_str("none of the texts has a `{bates}` for the page's number")
            }
            PaginationError::Style => {
                f.write_str("the style's size, or one of its fonts, cannot be drawn in")
            }
            PaginationError::Refused(refusals) => {
                f.write_str("the document's archival profile refuses the text")?;
                for refusal in refusals {
                    write!(f, "; {refusal}")?;
                }
                Ok(())
            }
            PaginationError::Unreadable(error) => {
                write!(f, "the document cannot be read: {error}")
            }
            PaginationError::Page => f.write_str("a page cannot be drawn on"),
        }
    }
}

impl std::error::Error for PaginationError {}

/// Headers and footers a document's pages have, as they were put there:
/// [`HeaderFooter::recorded`], and for Bates numbers
/// [`crate::bates::BatesNumbering::recorded`].
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct RecordedHeaderFooter {
    /// What they say, and where.
    pub settings: HeaderFooter,
    /// What they are set in.
    pub style: RecordedStyle,
    /// The pages that have them, by their places when this was read.
    pub pages: Vec<u32>,
    family: Family,
    set: Set,
}

impl HeaderFooter {
    /// Neither a header nor a footer yet, for the pages `tokens` says, in
    /// black, half an inch from each side.
    #[must_use]
    pub fn new(tokens: Tokens) -> HeaderFooter {
        HeaderFooter {
            header: Band::default(),
            footer: Band::default(),
            tokens,
            margins: [36.0; 4],
            color: None,
        }
    }

    /// Sets the header and the footer on the pages of `editor`'s document,
    /// over what they draw, in `style`.
    ///
    /// They stand as the page is shown, whatever its `/Rotate` and its crop box
    /// are. The texts of a band stand on one line; two that are too long to
    /// stand beside each other are broken into lines, each in as much of the
    /// width as it needs, or half of what the two share; and one with
    /// paragraph separators has a line for each.
    ///
    /// A page without room for them between its margins gets neither, and is
    /// named in what this returns.
    ///
    /// # Errors
    ///
    /// [`PaginationError`], and then nothing was changed.
    pub fn add(
        &self,
        editor: &mut DocumentEditor,
        style: &TextStyle,
    ) -> Result<Paginated, PaginationError> {
        let _entry = editor.enter("pagination::HeaderFooter::add");
        self.put(editor, style, Family::HeaderFooter)
    }

    /// The same for either family.
    pub(crate) fn put(
        &self,
        editor: &mut DocumentEditor,
        style: &TextStyle,
        family: Family,
    ) -> Result<Paginated, PaginationError> {
        editor.transaction(|editor| lay(editor, self, style, family, None))
    }

    /// The headers and footers [`HeaderFooter::add`] has put on the pages of
    /// `editor`'s document, whichever editor's that was: one for each time it
    /// did, in the order of the first pages they are on.
    #[must_use]
    pub fn recorded(editor: &DocumentEditor) -> Vec<RecordedHeaderFooter> {
        Family::HeaderFooter.recorded(editor)
    }

    /// Whether any of the texts has the token `{bates}`, of those that are
    /// texts of tokens at all.
    pub(crate) fn counts(&self) -> bool {
        let texts = self.bands().into_iter().flat_map(|(_, band)| band.texts());
        let read = texts.map(|text| Template::new(text, &self.tokens));
        read.into_iter().any(|read| match read {
            Ok(template) => template.counts(),
            // What is wrong with it is said where it is set.
            Err(_) => true,
        })
    }

    /// What the dictionary of a set says of itself.
    fn made(&self, editor: &DocumentEditor, style: &TextStyle, family: Family) -> Dict {
        let mut made = Entries::new(editor);
        made.name(b"Kind", family.kind());
        for (edge, band) in self.bands() {
            if !band.is_empty() {
                made.texts(edge.name(), band.texts());
            }
        }
        self.tokens.write(&mut made);
        made.numbers(b"Margins", &self.margins);
        if let Some(color) = self.color {
            made.numbers(b"Color", &color);
        }
        made.style(style);
        made.dict
    }

    /// The same read back.
    fn of(said: &Said<'_>) -> HeaderFooter {
        let band = |edge: Edge| {
            let mut texts = said.texts(edge.name()).into_iter();
            let mut next = || texts.next().unwrap_or_default();
            Band {
                left: next(),
                center: next(),
                right: next(),
            }
        };
        let mut settings = HeaderFooter::new(Tokens::read(said));
        settings.header = band(Edge::Top);
        settings.footer = band(Edge::Bottom);
        settings.margins = said.numbers(b"Margins").unwrap_or(settings.margins);
        settings.color = said.numbers(b"Color");
        settings
    }

    fn bands(&self) -> [(Edge, &Band); 2] {
        [(Edge::Top, &self.header), (Edge::Bottom, &self.footer)]
    }
}

impl RecordedHeaderFooter {
    /// Puts what `with` says in their place: on a page that has them, where
    /// they were in the order the page is drawn in, over and under what they
    /// were over and under; on the pages of `with` that had none, as
    /// [`HeaderFooter::add`] does; and on no other page.
    ///
    /// # Errors
    ///
    /// [`PaginationError`], and then nothing was changed.
    pub fn replace(
        self,
        editor: &mut DocumentEditor,
        with: &HeaderFooter,
        style: &TextStyle,
    ) -> Result<Paginated, PaginationError> {
        let _entry = editor.enter("pagination::RecordedHeaderFooter::replace");
        editor.transaction(|editor| lay(editor, with, style, self.family, Some(&self.set)))
    }

    /// Takes them off the pages, which are then what they were without them.
    pub fn remove(self, editor: &mut DocumentEditor) {
        let _entry = editor.enter("pagination::RecordedHeaderFooter::remove");
        self.set.remove(editor);
    }
}

impl Band {
    fn texts(&self) -> [&str; 3] {
        [&self.left, &self.center, &self.right]
    }

    fn is_empty(&self) -> bool {
        self.texts().iter().all(|text| text.is_empty())
    }
}

/// The edge of a page a band is at, as the page is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Edge {
    Top,
    Bottom,
}

impl Edge {
    /// What a band there is: the name of its entry in a set's dictionary, of
    /// its part of the set, and of what kind of pagination artifact it is
    /// (14.8.2.2.2, Table 330).
    fn name(self) -> &'static [u8] {
        match self {
            Edge::Top => b"Header",
            Edge::Bottom => b"Footer",
        }
    }

    /// The same as an artifact's `/Attached` has it.
    fn attached(self) -> &'static [u8] {
        match self {
            Edge::Top => b"Top",
            Edge::Bottom => b"Bottom",
        }
    }
}

/// A band drawn on a page: what [`Stamps`] has a drawing of.
struct Piece {
    /// The place of the page.
    index: u32,
    edge: Edge,
    /// What kind of pagination artifact it is.
    subtype: &'static [u8],
    /// The box its lines are in, in the page's own space: its left, bottom,
    /// right and top.
    bounds: [f64; 4],
}

/// Sets `settings` on the pages of `editor`'s document as a set of `family`,
/// in the place of `had`, an older one.
fn lay(
    editor: &mut DocumentEditor,
    settings: &HeaderFooter,
    style: &TextStyle,
    family: Family,
    had: Option<&Set>,
) -> Result<Paginated, PaginationError> {
    let sizes = [style.size, style.leading.unwrap_or(style.size)];
    if !(style.size > 0.0 && sizes.iter().all(|size| size.is_finite())) {
        return Err(PaginationError::Style);
    }
    let mut bands = Vec::new();
    for (edge, band) in settings.bands() {
        if !band.is_empty() {
            let [left, center, right] = band.texts().map(|text| settings.template(text));
            bands.push((edge, [left?, center?, right?]));
        }
    }
    let mut stamps = Stamps::new(editor).map_err(PaginationError::Unreadable)?;
    // PDF 2.0 has a kind of artifact for Bates numbers (ISO 32000-2,
    // 14.8.2.2.2), which are an ordinary header or footer before it.
    let later = major_version(stamps.view()) >= 2;
    let numbered = bands
        .iter()
        .filter(|(_, texts)| later && texts.iter().any(Template::counts));
    let numbered: Vec<Edge> = numbered.map(|(edge, _)| *edge).collect();
    let count = pages::count(stamps.view());
    let labels = outline::page_labels(stamps.view(), count);

    let mut laid = Paginated::default();
    let mut missing = BTreeSet::new();
    let mut pieces: Vec<Piece> = Vec::new();
    for index in settings.tokens.pages.of(count) {
        let Some(page) = pages::at(stamps.view(), index) else {
            continue;
        };
        let filled = bands.iter().map(|(edge, templates)| {
            let fill = |of: &Template| of.fill(&settings.tokens, index, count, &labels);
            (*edge, templates.each_ref().map(fill))
        });
        let filled: Vec<(Edge, [String; 3])> = filled.collect();
        let Some(rows) = settings.rows(&filled, style, page.size()) else {
            laid.without_room.push(index);
            continue;
        };
        for (edge, row) in rows {
            missing.extend(row.boxes.iter().flat_map(|placed| placed.text.missing()));
            let mut drawn = false;
            stamps.draw(index, StampPlacement::Over, |builder, page| {
                drawn = row.draw(builder, page, settings.color);
            });
            if !drawn {
                return Err(match stamps.builder().refusals() {
                    [] => PaginationError::Style,
                    refusals => PaginationError::Refused(refusals.to_vec()),
                });
            }
            pieces.push(Piece {
                index,
                edge,
                subtype: match numbered.contains(&edge) {
                    true => b"Bates",
                    false => edge.name(),
                },
                bounds: turned(row.bounds(), as_shown(&page)),
            });
        }
        if !filled.is_empty() {
            laid.pages.push(index);
        }
    }
    laid.missing = missing.into_iter().collect();

    let set = editor.allocate();
    let mut rest: Vec<Mark> = Vec::new();
    let how = |editor: &DocumentEditor| -> Vec<Laying> {
        // Each piece, and the stamp it is drawn in the place of: the first,
        // where another writer has made two of one.
        let of = pieces.iter().map(|piece| (piece.index, piece.edge));
        let mut over: HashMap<(u32, Edge), Option<Vec<u8>>> = of.map(|of| (of, None)).collect();
        for mark in had.map(|had| had.again(editor)).unwrap_or_default() {
            let mut edges = [Edge::Top, Edge::Bottom].into_iter();
            let edge = edges.find(|edge| edge.name() == mark.part);
            let over = edge.and_then(|edge| over.get_mut(&(mark.index, edge)));
            match (over, &mark.by) {
                (Some(over @ None), DrawnBy::Content(name)) => *over = Some(name.clone()),
                _ => rest.push(mark),
            }
        }
        let laying = pieces.iter().map(|piece| Laying {
            entries: marks::record(editor, set, piece.edge.name(), settings.tokens.date),
            artifact: Some(piece.artifact(editor)),
            over: over.remove(&(piece.index, piece.edge)).flatten(),
        });
        laying.collect()
    };
    let mut gone = stamps.lay(editor, how).ok_or(PaginationError::Page)?;
    if !pieces.is_empty() {
        let made = settings.made(editor, style, family);
        editor.put(set, Object::Dict(made));
    }
    gone.extend(marks::lift(editor, &rest));
    editor.delete_unreached(&gone);
    Ok(laid)
}

impl HeaderFooter {
    fn template(&self, text: &str) -> Result<Template, PaginationError> {
        Template::new(text, &self.tokens).map_err(|error| PaginationError::Token {
            text: text.to_owned(),
            error,
        })
    }

    /// The bands of a page of `size`, or `None` where its margins leave no
    /// room for them.
    fn rows(
        &self,
        bands: &[(Edge, [String; 3])],
        style: &TextStyle,
        size: (f64, f64),
    ) -> Option<Vec<(Edge, Row)>> {
        let [left, bottom, right, top] = self.margins;
        let width = size.0 - left - right;
        let mut free = size.1 - top - bottom;
        // A size or a margin that is no number leaves no room either.
        if !(width > 0.0 && free > 0.0 && width.is_finite() && free.is_finite()) {
            return None;
        }
        let mut rows = Vec::with_capacity(bands.len());
        for (edge, texts) in bands {
            let mut row = Row::of(texts, style, width, *edge)?;
            free -= row.height;
            row.put(match edge {
                Edge::Top => (left, size.1 - top),
                Edge::Bottom => (left, bottom + row.height),
            });
            rows.push((*edge, row));
        }
        (free >= -ROUNDING).then_some(rows)
    }
}

/// How far over the room it has a band may come and still have it, in points:
/// what sums of advances and margins are off by.
const ROUNDING: f64 = 1e-6;

/// The texts of a band laid for a page.
struct Row {
    boxes: Vec<PlacedBox>,
    height: f64,
}

/// A text of a band, and where on the page as it is shown the box it is in
/// hangs from: the left side of it, and the top.
struct PlacedBox {
    text: TextBox,
    x: f64,
    top: f64,
}

impl Row {
    /// `texts` beside one another in `width` points, the first lines of a
    /// header and the last lines of a footer on one baseline. The band's top
    /// left corner is the origin. `None` where a character has no room.
    fn of(texts: &[String; 3], style: &TextStyle, width: f64, edge: Edge) -> Option<Row> {
        let widths = widths(texts, style, width);
        let mut boxes = Vec::with_capacity(3);
        let sides = [Alignment::Left, Alignment::Center, Alignment::Right];
        for ((text, room), alignment) in texts.iter().zip(widths).zip(sides) {
            if text.is_empty() {
                continue;
            }
            let filled = style.fill(text, room, f64::INFINITY, alignment);
            if filled.overflow().is_some() {
                return None;
            }
            let x = match alignment {
                Alignment::Left | Alignment::Justify => 0.0,
                Alignment::Center => (width - room) / 2.0,
                Alignment::Right => width - room,
            };
            boxes.push(PlacedBox {
                text: filled,
                x,
                top: 0.0,
            });
        }
        // How far the line they share is from the edge of its box that is
        // nearer to the page's.
        let reach = |of: &TextBox| match edge {
            Edge::Top => of.lines().first().map_or(0.0, |line| line.baseline()),
            Edge::Bottom => {
                let last = of.lines().last().map_or(0.0, |line| line.baseline());
                of.height() - last
            }
        };
        let most = boxes.iter().map(|placed| reach(&placed.text));
        let most = most.fold(0.0, f64::max);
        let far = |of: &TextBox| most - reach(of) + of.height();
        let height = boxes.iter().map(|placed| far(&placed.text));
        let height = height.fold(0.0, f64::max);
        for placed in &mut boxes {
            placed.top = match edge {
                Edge::Top => -(most - reach(&placed.text)),
                Edge::Bottom => far(&placed.text) - height,
            };
        }
        Some(Row { boxes, height })
    }

    /// Moves the band's top left corner from the origin to `to`.
    fn put(&mut self, (x, top): (f64, f64)) {
        for placed in &mut self.boxes {
            placed.x += x;
            placed.top += top;
        }
    }

    /// Draws it. Returns false where the builder refuses the colour or a
    /// text.
    fn draw(
        &self,
        builder: &mut DocumentBuilder,
        page: &mut PageBuilder,
        color: Option<[f64; 3]>,
    ) -> bool {
        color.is_none_or(|[r, g, b]| page.set_fill_rgb(r, g, b))
            && self.boxes.iter().all(|placed| {
                let at = [1.0, 0.0, 0.0, 1.0, placed.x, placed.top];
                placed.text.draw(builder, page, at)
            })
    }

    /// The box around its lines: its left, bottom, right and top.
    fn bounds(&self) -> [f64; 4] {
        let mut bounds = [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ];
        for placed in &self.boxes {
            for line in placed.text.lines() {
                let x = placed.x + line.x();
                let baseline = placed.top - line.baseline();
                let [left, bottom, right, top] = bounds;
                bounds = [
                    left.min(x),
                    bottom.min(baseline - line.line().descent()),
                    right.max(x + line.width()),
                    top.max(baseline + line.line().ascent()),
                ];
            }
        }
        bounds
    }
}

/// How much of `width` each of `texts` has: as much as it needs, and where
/// there is not enough for all, a part that is no smaller than another's that
/// needs more. The one in the middle stands in the middle, so the two beside
/// it have as much as each other.
fn widths(texts: &[String; 3], style: &TextStyle, width: f64) -> [f64; 3] {
    let needs = texts.each_ref().map(|text| {
        let endless = f64::INFINITY;
        style.fill(text, endless, endless, Alignment::Left).width()
    });
    // An em at the least between two texts.
    let apart = style.size;
    match (needs, texts.each_ref().map(|text| text.is_empty())) {
        (_, [true, false, true] | [false, true, true] | [true, true, _]) => [width; 3],
        ([left, _, right], [false, true, false]) => {
            let (left, right) = shared(left, right, width - apart);
            [left, 0.0, right]
        }
        ([left, center, right], _) => {
            let beside = 2.0 * (left.max(right) + apart);
            let (center, beside) = shared(center, beside, width);
            let side = beside / 2.0 - apart;
            [side, center, side]
        }
    }
}

/// How much of `room` each of two has that need `a` and `b`.
fn shared(a: f64, b: f64, room: f64) -> (f64, f64) {
    if a + b <= room {
        return (a, b);
    }
    let a = a.min((room - b).max(room / 2.0));
    (a, room - a)
}

impl Piece {
    /// The property list of the artifact it is (14.8.2.2.2).
    fn artifact(&self, editor: &DocumentEditor) -> Dict {
        let mut list = Entries::new(editor);
        list.name(b"Type", b"Pagination");
        list.name(b"Subtype", self.subtype);
        let edge = Object::Name(editor.intern(self.edge.attached()));
        list.put(b"Attached", Object::Array(vec![edge]));
        list.numbers(b"BBox", &self.bounds);
        list.dict
    }
}

/// The number before the point in the version `document` says it is.
fn major_version(document: &CosDocument) -> u32 {
    let version = outline::version_string(document);
    let digits = version.trim_start_matches(|c: char| !c.is_ascii_digit());
    let major = digits.split('.').next().unwrap_or_default();
    major.parse().unwrap_or_default()
}
