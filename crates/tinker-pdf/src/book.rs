//! What a document that the engine lays out is laid out on, and what laying it out took: the
//! options that a caller has for one, and what a report says of one.
//!
//! [`crate::epub`] has both by their names there. They are apart from what lays a document out
//! so that opening one, and what an open says, are the same in a build that lays out none.

/// The page box a reflowable book is laid out into when the caller states none:
/// **432 × 648 points, six inches by nine.**
///
/// A number has to be chosen and defended, exactly as gap 29 had to defend one
/// image pixel to one PDF point:
///
/// - It is the size the medium is printed at. A trade paperback is 6 × 9
///   inches, and an EPUB is a book rather than a report; US Letter would set
///   ninety-character lines no typographer would.
/// - `Page::size()` then reports a number a host can size a viewport with, and
///   `RenderOptions::default()` at 72 dpi renders it at 432 × 648 pixels.
/// - And it is **stated**, here, with the sentence that has to be said:
///   **for a reflowable book the page count is a function of this number and is
///   not a property of the file.** Two hosts that pass different boxes get
///   different books, on purpose.
pub const DEFAULT_PAGE: (f64, f64) = (432.0, 648.0);

/// The base font size a reflowable book is laid out at, in points, when the
/// caller states none.
///
/// Twelve, which is what `1rem` and an unstyled paragraph resolve to. How many
/// pages a book has goes by it as it does by the page: larger letters break into
/// more lines.
pub const DEFAULT_FONT_SIZE: f64 = 12.0;

/// The largest page side this build will lay a book into, in points.
///
/// PDF 1.7 Annex C.2 fixes the maximum coordinate of a page at 14 400 units —
/// two hundred inches — so a caller asking for more is asking for a page no
/// conforming reader will display. The side is [`DEFAULT_PAGE`]'s then and the
/// book is not refused, because it is the *caller's* number rather than the
/// file's and a host that passes nonsense should still get its book.
pub const MAX_PAGE_SIDE: f64 = 14_400.0;

/// What a reflowable book needs decided before it has any pages.
///
/// Built from [`crate::OpenOptions`] by [`BookLayout::sanitised`], which is
/// where a caller's number stops being arbitrary. It is a plain `Copy` struct
/// and holds no font provider: a provider decides *metrics*, which is milestone
/// 7's business, and keeping it in the facade is what keeps this module off
/// `crate::fonts`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BookLayout {
    /// The page box, in points.
    pub page: (f64, f64),
    /// The base font size, in points.
    pub font_size: f64,
}

impl Default for BookLayout {
    fn default() -> Self {
        BookLayout {
            page: DEFAULT_PAGE,
            font_size: DEFAULT_FONT_SIZE,
        }
    }
}

/// Which of a caller's numbers could not be used.
///
/// Three names and not one, because a caller that passed a bad width and a bad
/// font size has two bugs, and a report that said "the options were unusable"
/// tells it neither.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum BookOptionDefect {
    /// The page width is not finite, is not positive, or is past
    /// [`MAX_PAGE_SIDE`].
    ///
    /// Remedy: give a finite width of more than 0 points.
    PageWidth,
    /// The page height, likewise.
    ///
    /// Remedy: give a finite height of more than 0 points.
    PageHeight,
    /// The base font size is not finite, is not positive, or is larger than the
    /// page it would be set on.
    ///
    /// Remedy: give a finite size of more than 0 points that fits the page.
    FontSize,
    /// The margin a creation call asked for is not finite, is negative, or
    /// leaves the page no content area (`FromHtml`). A book's margin
    /// is `epub::PAGE_MARGIN` and is never the caller's, so no book reports this.
    ///
    /// Remedy: give a margin that leaves room on the page.
    Margin,
    /// [`crate::OpenOptions::address`] is neither a path below the root its
    /// provider serves nor an absolute URL a reference can be resolved
    /// against, so the document was read as lying at the root.
    ///
    /// Remedy: give a path below the root, or an absolute URL.
    Address,
}

impl BookLayout {
    /// A usable layout, and what had to be replaced to get one.
    ///
    /// Each field is checked on its own and replaced with its default on its
    /// own, so a caller that passed a good box and a bad font size keeps the
    /// box. Nothing here refuses: a page box is the caller's number and a
    /// refusal would be an `OpenError` about the *file*, which would be a lie.
    #[must_use]
    pub fn sanitised(page: (f64, f64), font_size: f64) -> (BookLayout, Vec<BookOptionDefect>) {
        let usable = |value: f64| value.is_finite() && value > 0.0 && value <= MAX_PAGE_SIDE;
        let mut defects = Vec::new();
        let width = if usable(page.0) {
            page.0
        } else {
            defects.push(BookOptionDefect::PageWidth);
            DEFAULT_PAGE.0
        };
        let height = if usable(page.1) {
            page.1
        } else {
            defects.push(BookOptionDefect::PageHeight);
            DEFAULT_PAGE.1
        };
        // A font larger than the page it is set on paginates into one glyph per
        // page, or into none, and either way it is not a book. The bound is the
        // page rather than a constant, because a 14 400-point page can honestly
        // carry a 400-point heading.
        let font_size = if font_size.is_finite() && font_size > 0.0 && font_size <= height {
            font_size
        } else {
            defects.push(BookOptionDefect::FontSize);
            DEFAULT_FONT_SIZE
        };
        (
            BookLayout {
                page: (width, height),
                font_size,
            },
            defects,
        )
    }
}

/// What one book spent against the caps that bound it (gap 31, milestone 13).
///
/// **A bound nobody can measure is a bound nobody can check**, which is the
/// argument [`crate::cbz::ArchiveReport::synthesised_bytes`] already carries
/// for one cap, generalised to the ten this format's own reading path spends
/// against. Milestone 13's ledger row asks for a **book yardstick** beside gap
/// 29's comic and gap 30's fixed document, and a yardstick written as arithmetic
/// alone is a guess that nothing contradicts: this is what turns it into a
/// figure a test can hold a real book against.
///
/// Every field is a **book total** rather than a per-document one, because
/// `epub::synthesise` makes one CSS budget and one layout budget for
/// the whole spine and never refunds either. The two exceptions carry their own
/// sentence below. The last two count shaping work rather than a cap of this
/// format's: what the book's embedded faces built of their kept plans and
/// indexes, which a face builds once whatever the spine's length.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct BookCost {
    /// Manifest items admitted. See `epub::MAX_EPUB_MANIFEST_ITEMS`.
    pub manifest_items: usize,
    /// Spine `<itemref>`s admitted. See `epub::MAX_EPUB_SPINE_ITEMS`.
    pub spine_items: usize,
    /// CSS tokens charged across the book. See
    /// `tinker_pdf_css::limits::MAX_CSS_TOKENS`.
    pub css_tokens: usize,
    /// Qualified rules admitted. See `tinker_pdf_css::limits::MAX_CSS_RULES`.
    pub css_rules: usize,
    /// Declarations admitted. See
    /// `tinker_pdf_css::limits::MAX_CSS_DECLARATIONS`.
    pub css_declarations: usize,
    /// Compound-against-element tests. See
    /// `tinker_pdf_css::limits::MAX_SELECTOR_MATCHES`.
    pub selector_matches: usize,
    /// Boxes generated. See `tinker_pdf_layout::limits::MAX_BOX_TREE_NODES`.
    pub boxes: usize,
    /// Break opportunities evaluated. See
    /// `tinker_pdf_layout::limits::MAX_LINE_BREAK_WORK`.
    pub break_work: usize,
    /// Float examinations. See
    /// `tinker_pdf_layout::limits::MAX_LAYOUT_WORK`.
    pub layout_work: usize,
    /// Pages the spine fragmented into. See
    /// `tinker_pdf_layout::limits::MAX_LAYOUT_PAGES`.
    ///
    /// **The one figure here that is a function of the caller's page box rather
    /// than of the book**, which is [`DEFAULT_PAGE`]'s own sentence arriving in
    /// a measurement: two hosts that pass different boxes get different numbers
    /// out of the same file, on purpose.
    pub pages: usize,
    /// Shaping plans the book's embedded faces built: one for each distinct
    /// `(table, script, language, features)` a stage of its text asked for,
    /// each built once per face however many runs, lines and pages ask
    /// again (`tinker_pdf_shape::Plans::plans_built`), an instance of a
    /// variable face, and a face the build carries that its text was drawn
    /// in, counting as a face. Bounded per face by
    /// `tinker_pdf_shape::Limits::max_index_bytes`.
    pub shaping_plans: usize,
    /// Lookup coverage indexes the book's embedded faces built: once per
    /// lookup a plan names, per face (`tinker_pdf_shape::Plans::indexes_built`).
    pub shaping_indexes: usize,
}
