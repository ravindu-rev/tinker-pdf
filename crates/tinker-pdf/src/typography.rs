//! How finely the text of a document that the engine lays out is set.
//!
//! Each of these is a choice that nobody has to make: with none of them a page is laid out as
//! it is without this module. A book, HTML, Markdown, FB2, a plain text and a mail that are
//! opened take theirs from [`crate::OpenOptions::typography`], and what is made of HTML, of
//! Markdown and by the layout API from the page that it is for
//! ([`crate::PageBox::typography`]).
//!
//! Design and measures: `docs/design/epub-layout.md`.

/// How a paragraph is broken into lines ([`Typography::line_breaking`]).
pub use tinker_pdf_layout::LineBreaking;

/// How finely text is set, for a document whose pages its own file does not have.
///
/// ```
/// use tinker_pdf::{DocumentBuilder, FromHtml, LineBreaking, PageBox};
///
/// let mut page = PageBox::new(300.0, 400.0);
/// page.typography.line_breaking = LineBreaking::Optimal;
/// page.typography.optical_margins = true;
/// let (builder, _) =
///     DocumentBuilder::from_markdown("A paragraph of some length.", "p { text-align: justify }", page)?;
/// # let _ = builder;
/// # Ok::<(), tinker_pdf::HtmlError>(())
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Typography {
    /// How a paragraph is broken into lines: each with as much as it has room for, the
    /// default, or all of them together.
    pub line_breaking: LineBreaking,
    /// Whether the marks at the two ends of a line, a full stop or a quotation mark or a
    /// hyphen, and letters whose sides are hollow are a little past the edges of the column,
    /// which looks straighter for it. Off by default. None of them is over anything that is
    /// beside the column, nor past the edge of the page.
    pub optical_margins: bool,
}
