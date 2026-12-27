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
///
/// A text in a narrow column, opened with its lines broken in each way:
///
/// ```
/// use tinker_pdf::{Document, LineBreaking, OpenError, OpenOptions};
///
/// let text = "The old mill at a riverside stood for a hundred years, notwithstanding floods.";
/// let lines = |line_breaking| {
///     let mut options = OpenOptions::at_page(240.0, 300.0);
///     options.typography.line_breaking = line_breaking;
///     let document = Document::open_markdown(text.as_bytes(), &options)?;
///     let read = document.page(0).expect("a page").text().plain_text();
///     Ok::<_, OpenError>(Vec::from_iter(read.lines().map(str::to_owned)))
/// };
/// let [greedy, optimal] = [lines(LineBreaking::Greedy)?, lines(LineBreaking::Optimal)?];
/// assert_eq!(greedy[0], "The old mill at a riverside stood");
/// // A word fewer, so that the lines after it are nearer to it in length.
/// assert_eq!(optimal[0], "The old mill at a riverside");
/// assert_eq!(greedy.len(), optimal.len());
/// # Ok::<(), OpenError>(())
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum LineBreaking {
    /// Line by line, each with as much as it has room for.
    #[default]
    Greedy,
    /// All of its lines at once, so that they are as evenly filled as they can be: the least
    /// total demerits of all the ways to break it (`docs/design/epub-layout.md`).
    Optimal,
}

/// How finely text is set, for a document whose pages its own file does not have.
///
/// ```
/// use tinker_pdf::{Document, DocumentBuilder, FromHtml, LineBreaking, PageBox};
///
/// let text = "The old mill at a riverside stood for a hundred years, notwithstanding floods.";
/// let mut page = PageBox::new(204.0, 200.0).with_margin(24.0);
/// for (breaking, first) in [
///     (LineBreaking::Greedy, "The old mill at a riverside stood"),
///     // A word fewer on it, and the line after it is not so much shorter than it is.
///     (LineBreaking::Optimal, "The old mill at a riverside"),
/// ] {
///     page.typography.line_breaking = breaking;
///     let (builder, _) = DocumentBuilder::from_markdown(text, "body { margin: 0 }", page)?;
///     let document = Document::open(builder.finish())?;
///     let read = document.page(0).ok_or("a page")?.text().plain_text();
///     assert_eq!(read.lines().next(), Some(first));
/// }
/// # Ok::<(), Box<dyn std::error::Error>>(())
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
