//! HTML and CSS to PDF as a creation API (tier 5's formats row):
//! [`FromHtml::from_html`], callable as `DocumentBuilder::from_html`.
//!
//! The cascade, the layout engine and the painter were all in the tree and
//! wired only into the EPUB pipeline, so the one way to set a paragraph of HTML
//! onto a page was to pack it into a book. This is the same three passes with
//! the book taken away: the markup is one content document, the stylesheet is
//! an author sheet applied ahead of every sheet the document links, and the
//! page box is the box a reflowable chapter is laid into — so a document made
//! here and the same document as the one chapter of an EPUB are **the same
//! pages**, which `tests/html_creation.rs` holds pixel for pixel.
//!
//! # Why a trait, and why here
//!
//! [`DocumentBuilder`] is `tinker-pdf-cos`'s, and that crate cannot see the
//! layout engine: ruling 8 keeps `tinker-pdf-layout` a leaf with no PDF in it,
//! and the COS writer has no business knowing what CSS is. The join of the two
//! is this facade — the EPUB path already lives here for the same reason — so
//! the constructor is an extension trait the facade implements for the
//! builder. Bring [`FromHtml`] into scope and `DocumentBuilder::from_html`
//! reads as the roadmap row asked for it.
//!
//! # What comes back
//!
//! A builder holding the pages, with every face the layout used registered
//! and the `<title>` as the document's `/Title` — so a caller can set more
//! information, add pages of its own and call `finish` — and an
//! [`HtmlReport`] carrying the same typed warnings a book's report carries
//! ([`ArchiveWarning`]): properties the cascade does not implement, counted by
//! element, pictures that did not reach the page, sheets that did not resolve,
//! characters no face covers. A document the cascade or the layout refuses
//! outright, by one of their caps, is [`HtmlError`] rather than a placeholder
//! page, because a creation call has no page count to keep.
//!
//! References resolve as a loose file's do: RFC 2397's `data:` URLs carry
//! their own bytes, and everything else is asked of the [`Resources`] a caller
//! hands [`FromHtml::from_html_with`] — or is missing, and named, with
//! [`FromHtml::from_html`].

use tinker_pdf_cos::DocumentBuilder;

use crate::cbz::ArchiveWarning;
use crate::epub::read::{NoResources, Resources};
use crate::epub::xhtml::Dom;
use crate::epub::{
    self, BookCost, BookLayout, BookOptionDefect, Loose, SpineDefect, DEFAULT_FONT_SIZE,
    PAGE_MARGIN,
};
use crate::html_tree::HtmlTree;
use crate::standalone::DataUrls;
use crate::typography::Typography;

/// The page a document made by [`FromHtml::from_html`] is laid into.
///
/// A size and a margin inside it, in points. The margin is the reading
/// system's half of the box and is **not** the `<body>`'s: HTML's own
/// `body { margin: 8px }` still applies inside it, and a stylesheet that sets
/// `body { margin: 0 }` puts the text at the margin rather than at the edge.
///
/// Where no rule says anything, the text begins at the margin and is as large
/// as the page says:
///
/// ```
/// use tinker_pdf::{Document, DocumentBuilder, FromHtml, PageBox};
///
/// let page = PageBox::new(300.0, 200.0).with_margin(24.0).with_font_size(9.0);
/// let (builder, _) = DocumentBuilder::from_html("<p>A note.</p>", "body { margin: 0 }", page)?;
/// let document = Document::open(builder.finish())?;
/// let text = document.page(0).ok_or("a page")?.text();
/// let first = &text.lines()[0].chars[0];
/// assert_eq!((first.origin.0, first.size), (24.0, 9.0));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// A quotation mark at the beginning of a line may stand a little out of the
/// column, into the margin:
///
/// ```
/// use tinker_pdf::{Document, DocumentBuilder, FromHtml, PageBox, Typography};
///
/// let mut typography = Typography::default();
/// typography.optical_margins = true;
/// let page = PageBox::new(300.0, 200.0).with_margin(24.0).with_typography(typography);
/// let said = "<p>“It is gone,” he said.</p>";
/// let (builder, _) = DocumentBuilder::from_html(said, "body { margin: 0 }", page)?;
/// let document = Document::open(builder.finish())?;
/// let text = document.page(0).ok_or("a page")?.text();
/// assert!(text.lines()[0].chars[0].origin.0 < 24.0);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct PageBox {
    /// The page's width and height, in points.
    pub size: (f64, f64),
    /// The margin between the page's edge and the content area, in points.
    pub margin: f64,
    /// The size `1rem` and an unstyled paragraph resolve to, in points.
    pub font_size: f64,
    /// How finely the text on it is set.
    pub typography: Typography,
}

impl Default for PageBox {
    /// [`PageBox::new`] of the size a book is laid out at
    /// ([`crate::epub::DEFAULT_PAGE`]).
    fn default() -> PageBox {
        let (width, height) = epub::DEFAULT_PAGE;
        PageBox::new(width, height)
    }
}

impl PageBox {
    /// A page of `width` × `height` points, with
    /// [`crate::epub::PAGE_MARGIN`]'s half inch inside it and a twelve-point
    /// base size — what a book is laid out at.
    #[must_use]
    pub fn new(width: f64, height: f64) -> PageBox {
        PageBox {
            size: (width, height),
            margin: PAGE_MARGIN,
            font_size: DEFAULT_FONT_SIZE,
            typography: Typography::default(),
        }
    }

    /// The same page with a different margin, in points.
    #[must_use]
    pub fn with_margin(mut self, margin: f64) -> PageBox {
        self.margin = margin;
        self
    }

    /// The same page with a different base font size, in points.
    #[must_use]
    pub fn with_font_size(mut self, font_size: f64) -> PageBox {
        self.font_size = font_size;
        self
    }

    /// The same page with its text set so finely ([`PageBox::typography`]).
    #[must_use]
    pub fn with_typography(mut self, typography: Typography) -> PageBox {
        self.typography = typography;
        self
    }
}

/// What making a document from HTML tolerated, and what it cost.
///
/// A picture that nobody has, and a margin that leaves the page no room:
///
/// ```
/// use tinker_pdf::cbz::ImageDefect;
/// use tinker_pdf::epub::BookOptionDefect;
/// use tinker_pdf::{ArchiveWarning, DocumentBuilder, FromHtml, PageBox};
///
/// let markup = r#"<html xmlns="http://www.w3.org/1999/xhtml">
///   <body><p>A note.</p><img src="seal.png"/></body></html>"#;
/// let page = PageBox::new(300.0, 200.0).with_margin(150.0).with_font_size(10.0);
/// let (_, report) = DocumentBuilder::from_html(markup, "", page)?;
/// let [margin, picture] = report.warnings() else {
///     return Err("two warnings".into());
/// };
/// assert_eq!(*margin, ArchiveWarning::UnusableOption(BookOptionDefect::Margin));
/// let missing = ImageDefect::Unresolved;
/// assert!(matches!(picture, ArchiveWarning::ImageNotDrawn { defect, .. } if *defect == missing));
/// // It was laid out on what the report says, and came to one page.
/// assert_eq!((report.margin(), report.layout().font_size), (36.0, 10.0));
/// assert_eq!((report.pages(), report.cost().pages), (1, 1));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug)]
pub struct HtmlReport {
    warnings: Vec<ArchiveWarning>,
    pages: usize,
    layout: BookLayout,
    margin: f64,
    cost: BookCost,
}

impl HtmlReport {
    /// What laying one document out on `sheet` came to: how many pages it has, what
    /// was tolerated and what it cost.
    pub(crate) fn of(
        pages: usize,
        warnings: Vec<ArchiveWarning>,
        cost: BookCost,
        sheet: &epub::Sheet<'_>,
    ) -> HtmlReport {
        HtmlReport {
            warnings,
            pages,
            layout: sheet.layout,
            margin: sheet.margin,
            cost,
        }
    }

    /// Everything tolerated, in the order it happened — the vocabulary a
    /// book's [`crate::ArchiveReport`] speaks, because it is the same reader.
    #[must_use]
    pub fn warnings(&self) -> &[ArchiveWarning] {
        &self.warnings
    }

    /// How many pages the markup took.
    #[must_use]
    pub fn pages(&self) -> usize {
        self.pages
    }

    /// The page box and base font size the document was laid out at, after
    /// any number that could not be used was replaced.
    #[must_use]
    pub fn layout(&self) -> BookLayout {
        self.layout
    }

    /// The margin the document was laid out with, after the same check.
    #[must_use]
    pub fn margin(&self) -> f64 {
        self.margin
    }

    /// What the document spent against the cascade's and the layout's caps.
    #[must_use]
    pub fn cost(&self) -> BookCost {
        self.cost
    }
}

/// Why markup did not become a document.
///
/// A style sheet that is longer than one may be is not left out, but refused:
///
/// ```
/// use tinker_pdf::{CssLimits, DocumentBuilder, FromHtml, HtmlError, PageBox};
///
/// let sheet = " ".repeat(CssLimits::DEFAULT.max_bytes + 1);
/// let refused = DocumentBuilder::from_html("<p>A note.</p>", &sheet, PageBox::default());
/// assert_eq!(refused.err(), Some(HtmlError::StyleRefused));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum HtmlError {
    /// The cascade refused the document: one of `tinker-pdf-css`'s caps —
    /// elements, rules, declarations, selector matches, a sheet's length — was
    /// spent, by the markup and its own sheets or by the stylesheet the caller
    /// handed over, which is never dropped silently.
    ///
    /// Remedy: write fewer style rules, or simpler ones, or split the text.
    StyleRefused,
    /// Layout or fragmentation refused it: one of `tinker-pdf-layout`'s caps
    /// was spent.
    ///
    /// Remedy: split the text, or give it a page that has room.
    LayoutRefused,
}

impl core::fmt::Display for HtmlError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            HtmlError::StyleRefused => "the cascade refused the document at one of its caps",
            HtmlError::LayoutRefused => "layout refused the document at one of its caps",
        })
    }
}

impl std::error::Error for HtmlError {}

/// What a creation call answers for a document that is a placeholder page
/// instead of itself.
pub(crate) fn refused(defect: Option<SpineDefect>) -> Result<(), HtmlError> {
    defect.map_or(Ok(()), |defect| Err(error_of(defect)))
}

/// What it answers where this is why there is no page.
pub(crate) fn error_of(defect: SpineDefect) -> HtmlError {
    match defect {
        SpineDefect::NotStyled => HtmlError::StyleRefused,
        _ => HtmlError::LayoutRefused,
    }
}

/// Markup and a stylesheet, laid out into pages (tier 5's formats row).
///
/// Implemented for [`DocumentBuilder`], so that with this trait in scope
/// `DocumentBuilder::from_html(markup, stylesheet, page)` is the call.
///
/// ```
/// use tinker_pdf::{DocumentBuilder, FromHtml, PageBox};
///
/// let markup = r#"<html xmlns="http://www.w3.org/1999/xhtml"><head><title>Note</title></head>
///   <body><h1>A heading</h1><p>A paragraph.</p></body></html>"#;
/// let (builder, report) =
///     DocumentBuilder::from_html(markup, "h1 { font-size: 20pt }", PageBox::new(612.0, 792.0))?;
/// assert_eq!(report.pages(), 1);
/// let pdf = builder.finish();
/// # let _ = pdf;
/// # Ok::<(), tinker_pdf::HtmlError>(())
/// ```
pub trait FromHtml: Sized {
    /// A builder holding `markup` laid out into pages of `page`, with
    /// `stylesheet` applied as an author sheet ahead of every sheet the
    /// markup links.
    ///
    /// `markup` is read as XML first — XHTML, or HTML that is well-formed XML
    /// — and, when it is not XML, by HTML's own parser (WHATWG §13.2), which
    /// reads tag soup to its end; [`ArchiveWarning::Markup`] says which with
    /// `MarkupDefect::NotXml`. A reference to anything but a `data:` URL is
    /// missing and named; [`FromHtml::from_html_with`] is where a caller says
    /// what one means.
    ///
    /// # Errors
    /// [`HtmlError`]: a cap the cascade or the layout enforces.
    fn from_html(
        markup: impl AsRef<[u8]>,
        stylesheet: &str,
        page: PageBox,
    ) -> Result<(Self, HtmlReport), HtmlError> {
        Self::from_html_with(markup, stylesheet, page, &mut NoResources)
    }

    /// [`FromHtml::from_html`], with `resources` answering every reference the
    /// markup and its sheets make — a `<link href>`, an `@import`, an
    /// `<img src>`, an `@font-face` `url()` — that is not a `data:` URL.
    ///
    /// The markup's own address is the empty string, so a reference it makes
    /// reaches `resources` as it was written, and one made inside a sheet
    /// `resources` handed back is asked against the path that sheet came
    /// back with. What a `<base href>` in the markup names is told to
    /// [`Resources::rebase`] before anything is asked for.
    ///
    /// [`crate::HostResources`] is `resources` for a host that answers by
    /// name, as [`crate::OpenOptions::resources`] is for a file opened.
    ///
    /// # Errors
    /// The same as [`FromHtml::from_html`].
    fn from_html_with<R: Resources>(
        markup: impl AsRef<[u8]>,
        stylesheet: &str,
        page: PageBox,
        resources: &mut R,
    ) -> Result<(Self, HtmlReport), HtmlError>;

    /// [`FromHtml::from_html`] of a tree that markup was read into, or that was made
    /// with none, as it is now: the pages are those of the markup that spells it.
    ///
    /// # Errors
    /// The same as [`FromHtml::from_html`].
    fn from_html_tree(
        tree: &HtmlTree,
        stylesheet: &str,
        page: PageBox,
    ) -> Result<(Self, HtmlReport), HtmlError> {
        Self::from_html_tree_with(tree, stylesheet, page, &mut NoResources)
    }

    /// [`FromHtml::from_html_tree`], with `resources` answering every reference the
    /// tree and its sheets make, as [`FromHtml::from_html_with`] says.
    ///
    /// # Errors
    /// The same as [`FromHtml::from_html`].
    fn from_html_tree_with<R: Resources>(
        tree: &HtmlTree,
        stylesheet: &str,
        page: PageBox,
        resources: &mut R,
    ) -> Result<(Self, HtmlReport), HtmlError>;

    /// [`FromHtml::from_html`] for **Markdown** (CommonMark 0.31.2, tier 5's
    /// formats row): `text` is translated by [`crate::markdown`] into an XHTML
    /// document and laid out exactly as that document would be, the
    /// stylesheet applied ahead of it. What the translation had to do — raw
    /// HTML other than a `<math>` set as text, containers past
    /// [`crate::markdown::MAX_MARKDOWN_NESTING`] — comes first in the report,
    /// as [`ArchiveWarning::Translation`].
    ///
    /// # Errors
    /// The same as [`FromHtml::from_html`].
    #[cfg(feature = "markdown")]
    fn from_markdown(
        text: &str,
        stylesheet: &str,
        page: PageBox,
    ) -> Result<(Self, HtmlReport), HtmlError> {
        Self::from_markdown_with(text, stylesheet, page, &mut NoResources)
    }

    /// [`FromHtml::from_markdown`], with `resources` answering for the
    /// pictures the text and the stylesheet name, as
    /// [`FromHtml::from_html_with`] says.
    ///
    /// # Errors
    /// The same as [`FromHtml::from_html`].
    #[cfg(feature = "markdown")]
    fn from_markdown_with<R: Resources>(
        text: &str,
        stylesheet: &str,
        page: PageBox,
        resources: &mut R,
    ) -> Result<(Self, HtmlReport), HtmlError> {
        let (xhtml, defects) = crate::markdown::to_xhtml(text);
        let (built, mut report) = Self::from_html_with(xhtml, stylesheet, page, resources)?;
        let translation = defects
            .into_iter()
            .map(|(defect, count)| ArchiveWarning::Translation {
                item: String::new(),
                defect,
                count,
            });
        report.warnings.splice(0..0, translation);
        Ok((built, report))
    }
}

impl FromHtml for DocumentBuilder {
    fn from_html_with<R: Resources>(
        markup: impl AsRef<[u8]>,
        stylesheet: &str,
        page: PageBox,
        resources: &mut R,
    ) -> Result<(DocumentBuilder, HtmlReport), HtmlError> {
        let limits = epub::Limits::DEFAULT;
        let dom = epub::xhtml::read_markup_or_html(markup.as_ref(), &limits.xml);
        pages_of(dom, stylesheet, page, resources)
    }

    fn from_html_tree_with<R: Resources>(
        tree: &HtmlTree,
        stylesheet: &str,
        page: PageBox,
        resources: &mut R,
    ) -> Result<(DocumentBuilder, HtmlReport), HtmlError> {
        pages_of(tree.dom(), stylesheet, page, resources)
    }
}

/// What a document under `stylesheet` is laid out on into pages of `page`, and what of
/// that no page can have, for which there is something else.
pub(crate) fn sheet_of(
    stylesheet: &str,
    page: PageBox,
) -> (epub::Sheet<'_>, impl Iterator<Item = ArchiveWarning>) {
    let (layout, mut unusable) = BookLayout::sanitised(page.size, page.font_size);
    // A margin that leaves no content area is the caller's number and not a
    // claim about the markup, so it is replaced and named rather than
    // refused — the reasoning `BookLayout::sanitised` gives for the box.
    let shortest = layout.page.0.min(layout.page.1);
    let margin = if page.margin.is_finite() && page.margin >= 0.0 && page.margin * 2.0 < shortest {
        page.margin
    } else {
        unusable.push(BookOptionDefect::Margin);
        PAGE_MARGIN.min(shortest / 4.0)
    };
    let sheet = epub::Sheet {
        author: stylesheet,
        layout,
        typography: page.typography,
        margin,
        paginated: true,
    };
    let unusable = unusable.into_iter();
    (sheet, unusable.map(ArchiveWarning::UnusableOption))
}

/// A builder holding the pages that a content document is laid out into.
pub(crate) fn pages_of<R: Resources>(
    dom: Dom,
    stylesheet: &str,
    page: PageBox,
    resources: &mut R,
) -> Result<(DocumentBuilder, HtmlReport), HtmlError> {
    let limits = epub::Limits::DEFAULT;
    let mut builder = epub::builder_for([&dom]);
    if let Some(title) = dom.title() {
        builder.set_info(b"Title", &title);
    }
    let (sheet, unusable) = sheet_of(stylesheet, page);
    let laid = epub::lay_out_one(
        &mut DataUrls(resources),
        &mut builder,
        "",
        Loose::Markup(dom),
        &sheet,
        &limits,
    );
    refused(laid.defect)?;
    let mut warnings = laid.warnings;
    warnings.splice(0..0, unusable);
    let report = HtmlReport::of(laid.pages.len(), warnings, laid.cost, &sheet);
    Ok((builder, report))
}
