//! How an element of a layout looks: declarations of CSS, by name or by a method.

use core::fmt::{self, Display};
use std::borrow::Cow;

use tinker_pdf_css::parser::{component_values, ComponentValue};
use tinker_pdf_css::property::{parse_declaration, Parsed};
use tinker_pdf_css::tokenizer::{tokenize, Token};

use super::{LayoutError, Marker};
use crate::Color;

/// How an element looks: declarations of CSS, each made by a method or, for any
/// property that has none here, by [`Style::declare`].
///
/// Where two are of one property the later one holds, as in a `style` attribute. What
/// none is of is as the style sheet of the layout has it
/// ([`Layout::stylesheet`](super::Layout::stylesheet)), as HTML has it, or, for the text
/// of the element, as it is round it.
///
/// ```
/// use tinker_pdf::layout_api::{Edges, Layout, Paragraph, Rule, Style};
/// use tinker_pdf::{Color, Document, PageBox};
///
/// let red = Color::rgb(160, 32, 32);
/// let note = Style::new()
///     .font_size(9.0)
///     .color(red)
///     .padding(Edges::sides(3.0, 6.0))
///     .border(Rule::solid(0.5).color(red))
///     .declare("text-transform", "uppercase");
/// let note = Paragraph::new("Overdue").style(note);
/// let (builder, _) = Layout::new().add(note).pages(PageBox::new(300.0, 200.0))?;
/// let document = Document::open(builder.finish())?;
/// assert_eq!(document.page(0).ok_or("a page")?.text().plain_text(), "OVERDUE\n");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Style {
    declarations: Vec<Declaration>,
    /// The first that CSS has no such thing as.
    fault: Option<Box<Declaration>>,
}

/// A property and its value, as CSS writes the two.
type Declaration = (Cow<'static, str>, String);

/// Makes the methods that give one property one length.
macro_rules! lengths {
    ($($(#[$doc:meta])* $method:ident: $property:literal;)*) => {$(
        $(#[$doc])*
        #[must_use]
        pub fn $method(self, length: impl Into<Length>) -> Style {
            self.with($property, length.into())
        }
    )*};
}

/// Makes the methods that give a side of the box its rule.
macro_rules! rules {
    ($($(#[$doc:meta])* $method:ident: $property:literal;)*) => {$(
        $(#[$doc])*
        #[must_use]
        pub fn $method(self, rule: Rule) -> Style {
            self.with($property, rule)
        }
    )*};
}

impl Style {
    /// A style that says nothing.
    #[must_use]
    pub fn new() -> Style {
        Style::default()
    }

    /// Declares `property` to be `value`, both as a style sheet has them:
    /// `declare("text-transform", "uppercase")`.
    ///
    /// What CSS has no such thing as, a property of another name or a value that the
    /// property does not take, is [`LayoutError::Style`] when the layout is laid out.
    /// What CSS has and this engine does not is passed over and counted in the report,
    /// as it is in markup. A size that is worked out by `calc()` is not read, and is that
    /// error as well.
    #[must_use]
    pub fn declare(self, property: &str, value: &str) -> Style {
        let property = property.trim().to_ascii_lowercase();
        self.declared(Cow::Owned(property), value.to_owned())
    }

    /// The declarations of this style, and those of `more` after them.
    ///
    /// What two kinds of text have in common is said once:
    ///
    /// ```
    /// use tinker_pdf::layout_api::Style;
    ///
    /// let text = Style::new().font_size(10.0).line_height(1.4);
    /// let strong = text.clone().and(Style::new().bold().font_size(12.0));
    /// // Of its two sizes the later one holds.
    /// let whole = Style::new().font_size(10.0).line_height(1.4).bold().font_size(12.0);
    /// assert_eq!(strong, whole);
    /// ```
    #[must_use]
    pub fn and(mut self, more: Style) -> Style {
        self.join(more);
        self
    }

    /// The fonts that the text is set in, as CSS lists them: a name in quotes, or one
    /// of its own such as `serif`, and after a comma the next one, for the characters
    /// that the ones before it do not have. `"\"House Sans\", sans-serif"`.
    ///
    /// A listing, in letters that are all as wide and with its lines as they stand:
    ///
    /// ```
    /// use tinker_pdf::layout_api::{Layout, Paragraph, Style};
    /// use tinker_pdf::{Document, PageBox};
    ///
    /// let listing = Style::new().font_family("monospace").keep_white_space();
    /// let program = Paragraph::new("fn main() {\n    run();\n}").style(listing);
    /// let (builder, _) = Layout::new().add(program).pages(PageBox::new(300.0, 200.0))?;
    /// let document = Document::open(builder.finish())?;
    /// let text = document.page(0).ok_or("a page")?.text().plain_text();
    /// assert_eq!(text, "fn main() {\n    run();\n}\n");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn font_family(self, families: &str) -> Style {
        self.with("font-family", families)
    }

    lengths! {
        /// How large the text is, from one line to the next where they are set solid.
        font_size: "font-size";
        /// How much further apart letters are than their font has them.
        letter_spacing: "letter-spacing";
        /// How much further in the first line of a paragraph begins; the others do,
        /// where it is less than nothing and the paragraph is as much further in.
        indent: "text-indent";
        /// How wide what is in the box is, without its padding and its border. A
        /// [`Table`](super::Table) is as wide as this with the two.
        width: "width";
        /// How high what is in the box is, and how high a table is with its padding and
        /// its border. What is higher goes on past the box's edge.
        height: "height";
        /// How wide what is in the box is at the most.
        max_width: "max-width";
        /// How high what is in the box is at the least.
        min_height: "min-height";
        /// How far the box is from what is above it. Of two that meet the larger is
        /// the distance.
        margin_top: "margin-top";
        /// How far the box is from what is to the right of it.
        margin_right: "margin-right";
        /// How far the box is from what is below it. Of two that meet the larger is
        /// the distance.
        margin_bottom: "margin-bottom";
        /// How far the box is from what is to the left of it.
        margin_left: "margin-left";
        /// How far round the corners of the box are.
        rounded: "border-radius";
    }

    /// The letters bold.
    #[must_use]
    pub fn bold(self) -> Style {
        self.with("font-weight", "bold")
    }

    /// How bold the letters are, from 1 to 1000: 400 is regular and 700 is bold.
    ///
    /// A word that a contract explains, set apart from the same word where it is
    /// used:
    ///
    /// ```
    /// use tinker_pdf::layout_api::{Layout, Paragraph, Span, Style};
    /// use tinker_pdf::HtmlBox;
    ///
    /// let explained = Style::new().weight(600).italic().underline().letter_spacing(1.5);
    /// let text = Paragraph::new(Span::new("Agent").style(explained))
    ///     .add(" is who acts for the owner. The ")
    ///     .add(Span::new("Agent"));
    /// let laid = Layout::new().add(text).in_box(&HtmlBox::new([0.0, 0.0, 300.0, 100.0]))?;
    /// let words = laid.placed().into_iter().filter(|one| one.name == "span");
    /// let widths: Vec<f64> = words.map(|word| word.rects[0][2] - word.rects[0][0]).collect();
    /// // Five letters are each a point and a half further from the next.
    /// assert!(widths[0] > widths[1] + 5.0);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn weight(self, weight: u16) -> Style {
        self.with("font-weight", weight)
    }

    /// The letters in the family's italic.
    #[must_use]
    pub fn italic(self) -> Style {
        self.with("font-style", "italic")
    }

    /// A line under the text.
    #[must_use]
    pub fn underline(self) -> Style {
        self.with("text-decoration", "underline")
    }

    /// What colour the text is, and the borders that name none.
    #[must_use]
    pub fn color(self, color: Color) -> Style {
        self.with("color", Hex(color))
    }

    /// What colour the ground of the box is, its padding with it.
    #[must_use]
    pub fn background(self, color: Color) -> Style {
        self.with("background-color", Hex(color))
    }

    /// How far it is from one line to the next, in font sizes: `1.5` for half a line of
    /// room between two.
    #[must_use]
    pub fn line_height(self, times: f64) -> Style {
        self.with("line-height", times)
    }

    /// Which edge the lines are set to.
    #[must_use]
    pub fn align(self, align: Align) -> Style {
        self.with("text-align", align.keyword())
    }

    /// Where a word may be broken over two lines, with a hyphen on the first.
    #[must_use]
    pub fn hyphens(self, hyphens: Hyphens) -> Style {
        self.with("hyphens", hyphens.keyword())
    }

    /// How high the text or the picture is in its line, and for a cell of a table, how high
    /// what is in it is in the cell.
    #[must_use]
    pub fn vertical_align(self, align: VerticalAlign) -> Style {
        self.with("vertical-align", align)
    }

    /// Every space and every line break of the text as it stands, where one space is
    /// what any number of them are otherwise. A line that is too long is still broken.
    #[must_use]
    pub fn keep_white_space(self) -> Style {
        self.with("white-space", "pre-wrap")
    }

    /// Lines broken where they are told to be and nowhere else.
    ///
    /// The title of a list that goes on past the edge of its box and is no
    /// second line there:
    ///
    /// ```
    /// use tinker_pdf::layout_api::{Layout, Paragraph, Style};
    /// use tinker_pdf::HtmlBox;
    ///
    /// let title = Style::new().no_wrap().height(15.0);
    /// let title = Paragraph::new("What was sold in the first ten days of March").style(title);
    /// let laid = Layout::new().add(title).in_box(&HtmlBox::new([0.0, 0.0, 90.0, 60.0]))?;
    /// let [_, bottom, right, _] = laid.overflow();
    /// assert!(right > 60.0 && bottom == 0.0);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn no_wrap(self) -> Style {
        self.with("white-space", "nowrap")
    }

    /// Text that begins at the right, as Arabic and Hebrew do: the lines of the box,
    /// its columns and the start of it that an [`Align::Start`] is.
    ///
    /// A paragraph of Hebrew, whose first word is at the right edge:
    ///
    /// ```
    /// use tinker_pdf::layout_api::{Layout, Paragraph, Span, Style};
    /// use tinker_pdf::HtmlBox;
    ///
    /// let greeting = Paragraph::new(Span::new("שלום"))
    ///     .add(" 12")
    ///     .language("he")
    ///     .style(Style::new().right_to_left());
    /// let laid = Layout::new().add(greeting).in_box(&HtmlBox::new([0.0, 0.0, 180.0, 90.0]))?;
    /// let placed = laid.placed();
    /// let first = placed.iter().find(|one| one.name == "span").ok_or("a word")?;
    /// assert_eq!(first.rects[0][2], 180.0);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn right_to_left(self) -> Style {
        self.with("direction", "rtl")
            .with("unicode-bidi", "isolate")
    }

    /// How far the box is from what is round it.
    ///
    /// Two notes, the second of them further in. How far it is from the first
    /// is the larger of the margins that meet there, and not both:
    ///
    /// ```
    /// use tinker_pdf::layout_api::{Layout, Paragraph, Rule, Style};
    /// use tinker_pdf::HtmlBox;
    ///
    /// let note = Style::new().margin(0.0).height(15.0);
    /// let first =
    ///     note.clone().margin_bottom(12.0).max_width(120.0).border_right(Rule::solid(1.5));
    /// let second = note.margin_top(18.0).margin_left(24.0);
    /// let laid = Layout::new()
    ///     .add(Paragraph::new("Paid").style(first))
    ///     .add(Paragraph::new("Sent").style(second))
    ///     .in_box(&HtmlBox::new([0.0, 0.0, 180.0, 90.0]))?;
    /// let notes = laid.placed().into_iter().filter(|one| one.name == "p");
    /// let places: Vec<[f64; 4]> = notes.map(|note| note.rects[0]).collect();
    /// assert_eq!(places, [[0.0, 75.0, 121.5, 90.0], [24.0, 42.0, 180.0, 57.0]]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn margin(self, edges: impl Into<Edges>) -> Style {
        self.with("margin", edges.into())
    }

    /// The box in the middle of what it is in, where it is less wide than that.
    #[must_use]
    pub fn centered(self) -> Style {
        self.with("margin-left", "auto")
            .with("margin-right", "auto")
    }

    /// How far what is in the box is from its border.
    #[must_use]
    pub fn padding(self, edges: impl Into<Edges>) -> Style {
        self.with("padding", edges.into())
    }

    /// The box at one side of what it is in, no wider than it needs where its width is
    /// not stated, and what comes after it beside it: the lines of a paragraph, and
    /// another such box where there is room for one. What is to be under it, however far
    /// down it reaches, is told so by [`Style::clear`].
    #[must_use]
    pub fn float(self, side: Side) -> Style {
        self.with("float", side.keyword())
    }

    /// The box under those that are at a side before it, by [`Style::float`], and not beside
    /// them.
    #[must_use]
    pub fn clear(self) -> Style {
        self.with("clear", "both")
    }

    /// What is in the box in so many columns beside each other, from 1. They are as high as
    /// each other, or as nearly as their lines have it, and where the box is higher than
    /// the page they go on in as many on the next.
    ///
    /// News in two columns with a line between them, under a title that is over both:
    ///
    /// ```
    /// use tinker_pdf::layout_api::{Division, Layout, Paragraph, Rule, Style};
    /// use tinker_pdf::HtmlBox;
    ///
    /// let news = Style::new().columns(2).column_gap(18.0).column_rule(Rule::solid(0.75));
    /// let title = Paragraph::new("The week").style(Style::new().span_columns());
    /// let news = Division::new()
    ///     .style(news)
    ///     .add(title)
    ///     .add_all(["Monday", "Tuesday", "Wednesday", "Thursday"].map(Paragraph::new));
    /// let laid = Layout::new()
    ///     .stylesheet("p { margin: 0; height: 15pt }")
    ///     .add(news)
    ///     .in_box(&HtmlBox::new([0.0, 0.0, 198.0, 90.0]))?;
    /// let paragraphs = laid.placed().into_iter().filter(|one| one.name == "p");
    /// let sides: Vec<_> = paragraphs.map(|one| (one.rects[0][0], one.rects[0][2])).collect();
    /// let [left, right] = [(0.0, 90.0), (108.0, 198.0)];
    /// assert_eq!(sides, [(0.0, 198.0), left, left, right, right]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn columns(self, columns: u16) -> Style {
        self.with("column-count", columns)
    }

    /// What is in the box in as many columns as there is room for, each as wide as this at
    /// the least; and with [`Style::columns`] in no more than those.
    #[must_use]
    pub fn column_width(self, width: impl Into<Length>) -> Style {
        self.with("column-width", width.into())
    }

    /// How far its columns are from each other: one font size, where nothing is said.
    #[must_use]
    pub fn column_gap(self, gap: impl Into<Length>) -> Style {
        self.with("column-gap", gap.into())
    }

    /// A line between its columns, in the middle of the gap.
    #[must_use]
    pub fn column_rule(self, rule: Rule) -> Style {
        self.with("column-rule", rule)
    }

    /// Its columns one after another, each to its end before the next is begun, where how
    /// high the box is is stated: [`Style::height`].
    ///
    /// Three lines in columns of two, as many beside each other as there is room for:
    ///
    /// ```
    /// use tinker_pdf::layout_api::{Division, Layout, Paragraph, Style};
    /// use tinker_pdf::HtmlBox;
    ///
    /// let columns = Style::new().column_width(60.0).column_gap(18.0).height(30.0).fill_columns();
    /// let words = Division::new().style(columns).add_all(["a", "b", "c"].map(Paragraph::new));
    /// let laid = Layout::new()
    ///     .stylesheet("p { margin: 0; height: 15pt }")
    ///     .add(words)
    ///     .in_box(&HtmlBox::new([0.0, 0.0, 216.0, 90.0]))?;
    /// let paragraphs = laid.placed().into_iter().filter(|one| one.name == "p");
    /// let lefts: Vec<f64> = paragraphs.map(|one| one.rects[0][0]).collect();
    /// // Three columns have room, and nothing is left for the third.
    /// assert_eq!(lefts, [0.0, 0.0, 78.0]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn fill_columns(self) -> Style {
        self.with("column-fill", "auto")
    }

    /// The box over all the columns that it is in, as a heading of two of them is: they end
    /// above it and begin again below.
    #[must_use]
    pub fn span_columns(self) -> Style {
        self.with("column-span", "all")
    }

    /// What stands beside the items of a list, or beside this item of one.
    ///
    /// A list with letters in its lines, and an item of it that has none:
    ///
    /// ```
    /// use tinker_pdf::layout_api::{Item, Layout, List, Marker, Style};
    /// use tinker_pdf::{Document, InferenceOptions, PageBox};
    ///
    /// let letters = Style::new().marker(Marker::LowerAlpha).marker_inside();
    /// let list = List::numbered()
    ///     .style(letters)
    ///     .items(["Paper", "Ink"])
    ///     .item(Item::new("and nothing else").style(Style::new().marker(Marker::None)));
    /// let (builder, _) = Layout::new().add(list).pages(PageBox::new(300.0, 200.0))?;
    /// let document = Document::open(builder.finish())?;
    /// let page = document.page(0).ok_or("a page")?;
    /// let drawn = page.inferred_order(&InferenceOptions { hide_structure: true });
    /// let lines = drawn.blocks.iter().flat_map(|block| &block.lines).map(|line| line.text.trim());
    /// assert_eq!(lines.collect::<Vec<_>>(), ["a.", "Paper", "b.", "Ink", "and nothing else"]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn marker(self, marker: Marker) -> Style {
        self.with("list-style-type", marker.keyword())
    }

    /// The marker of an item in its first line, and not to the left of it.
    #[must_use]
    pub fn marker_inside(self) -> Style {
        self.with("list-style-position", "inside")
    }

    /// How far the cells of a table are from each other and from its edge.
    #[must_use]
    pub fn cell_spacing(self, spacing: impl Into<Length>) -> Style {
        self.with("border-spacing", spacing.into())
    }

    /// The borders of a table's cells and its own that meet as one, the widest of them,
    /// and nothing between the cells.
    ///
    /// Two cells with a border round each, once as they are and once with nothing
    /// between them:
    ///
    /// ```
    /// use tinker_pdf::layout_api::{Layout, Row, Style, Table};
    /// use tinker_pdf::HtmlBox;
    ///
    /// for (style, expected) in [
    ///     (Style::new().cell_spacing(6.0), [(6.0, 66.0), (72.0, 132.0)]),
    ///     (Style::new().collapsed_borders(), [(0.0, 60.0), (60.0, 120.0)]),
    /// ] {
    ///     let table = Table::new().columns([60.0, 60.0]).row(Row::new(["Paper", "4.20"]));
    ///     let laid = Layout::new()
    ///         .stylesheet("td { border: 1.5pt solid }")
    ///         .add(table.style(style))
    ///         .in_box(&HtmlBox::new([0.0, 0.0, 180.0, 90.0]))?;
    ///     let cells = laid.placed().into_iter().filter(|one| one.name == "td");
    ///     let sides: Vec<_> = cells.map(|cell| (cell.rects[0][0], cell.rects[0][2])).collect();
    ///     assert_eq!(sides, expected);
    /// }
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn collapsed_borders(self) -> Style {
        self.with("border-collapse", "collapse")
    }

    /// The whole box on one page, where a page has room for it: with less room left on
    /// one, it is on the next. Of the rows of a [`RowGroup`](super::RowGroup) as well.
    #[must_use]
    pub fn keep_together(self) -> Style {
        self.with("break-inside", "avoid")
    }

    /// The end of the box on one page with the beginning of what comes after it, as a
    /// heading is over its text.
    ///
    /// A heading goes to the page of its text, a table is on one page as a whole, and
    /// a name goes with the letter that it is under:
    ///
    /// ```
    /// use tinker_pdf::layout_api::{Division, Layout, Paragraph, Style};
    /// use tinker_pdf::{Document, PageBox};
    ///
    /// let lines = |count: usize| vec![Paragraph::new("A line of the text."); count];
    /// let heading = Paragraph::new("The mill").style(Style::new().keep_with_next());
    /// let whole = Division::new().style(Style::new().keep_together()).add_all(lines(3));
    /// let name = Paragraph::new("J. Marsh").style(Style::new().keep_with_previous());
    /// let text = Layout::new()
    ///     .stylesheet("p { margin: 0; height: 15pt }")
    ///     .add_all(lines(7))
    ///     .add(heading)
    ///     .add_all(lines(6))
    ///     .add(whole)
    ///     .add_all(lines(5))
    ///     .add(name);
    /// // Eight lines on each page.
    /// let (builder, _) = text.pages(PageBox::new(192.0, 192.0))?;
    /// let document = Document::open(builder.finish())?;
    /// let lines =
    ///     document.pages().into_iter().map(|page| page.text().plain_text().lines().count());
    /// assert_eq!(lines.collect::<Vec<_>>(), [7, 7, 7, 2]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn keep_with_next(self) -> Style {
        self.with("break-after", "avoid")
    }

    /// The beginning of the box on one page with the end of what comes before it.
    #[must_use]
    pub fn keep_with_previous(self) -> Style {
        self.with("break-before", "avoid")
    }

    /// The box at the top of a page, whatever room is left on the one before.
    ///
    /// A title that has a page for itself, and an index that begins on one:
    ///
    /// ```
    /// use tinker_pdf::layout_api::{Layout, Paragraph, Style};
    /// use tinker_pdf::PageBox;
    ///
    /// let book = Layout::new()
    ///     .add(Paragraph::new("The mill").style(Style::new().break_after()))
    ///     .add("It stood by the river.")
    ///     .add(Paragraph::new("Index").style(Style::new().break_before()));
    /// let (_, report) = book.pages(PageBox::default())?;
    /// assert_eq!(report.pages(), 3);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn break_before(self) -> Style {
        self.with("break-before", "page")
    }

    /// What comes after the box at the top of a page.
    #[must_use]
    pub fn break_after(self) -> Style {
        self.with("break-after", "page")
    }

    /// How many lines of a paragraph that goes on to the next page are on this one at the
    /// least, from 1: with less room the paragraph begins on the next. Two, where nothing
    /// is said.
    ///
    /// A paragraph of five lines where there is room for two on the first page: with no
    /// fewer than three at the end of a page it begins on the next:
    ///
    /// ```
    /// use tinker_pdf::layout_api::{Inline, Layout, Paragraph, Style};
    /// use tinker_pdf::{Document, PageBox};
    ///
    /// for (style, expected) in [
    ///     (Style::new().orphans(2).widows(2), [8, 3]),
    ///     (Style::new().orphans(3).widows(2), [6, 5]),
    /// ] {
    ///     let mut text = Paragraph::new("One line of five.").style(style);
    ///     for _ in 1..5 {
    ///         text = text.add(Inline::line_break()).add("One line of five.");
    ///     }
    ///     let (builder, _) = Layout::new()
    ///         .stylesheet("p { margin: 0; line-height: 15pt }")
    ///         .add_all(vec![Paragraph::new("Above it"); 6])
    ///         .add(text)
    ///         .pages(PageBox::new(192.0, 192.0))?;
    ///     let document = Document::open(builder.finish())?;
    ///     let pages = document.pages().into_iter();
    ///     let lines: Vec<_> =
    ///         pages.map(|page| page.text().plain_text().lines().count()).collect();
    ///     assert_eq!(lines, expected);
    /// }
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn orphans(self, lines: u16) -> Style {
        self.with("orphans", lines)
    }

    /// How many lines of a paragraph that goes on to the next page are on that one at the
    /// least, from 1. Two, where nothing is said.
    #[must_use]
    pub fn widows(self, lines: u16) -> Style {
        self.with("widows", lines)
    }

    rules! {
        /// The border round the box.
        border: "border";
        /// The border above the box.
        border_top: "border-top";
        /// The border to the right of the box.
        border_right: "border-right";
        /// The border below the box.
        border_bottom: "border-bottom";
        /// The border to the left of the box.
        border_left: "border-left";
    }

    pub(super) fn with(self, property: &'static str, value: impl Value) -> Style {
        let (property, text) = (Cow::Borrowed(property), value.to_string());
        match value.is_finite() {
            true => self.declared(property, text),
            false => self.failed(property, text),
        }
    }

    fn declared(mut self, property: Cow<'static, str>, value: String) -> Style {
        if !is_declaration(&property, &value) {
            return self.failed(property, value);
        }
        self.declarations.push((property, value));
        self
    }

    fn failed(mut self, property: Cow<'static, str>, value: String) -> Style {
        self.fault = self.fault.or(Some(Box::new((property, value))));
        self
    }

    pub(super) fn join(&mut self, more: Style) {
        self.declarations.extend(more.declarations);
        self.fault = self.fault.take().or(more.fault);
    }

    /// The same declarations after those of `less`, which hold where these say nothing.
    pub(super) fn over(&mut self, less: Style) {
        let more = std::mem::replace(self, less);
        self.join(more);
    }

    /// What a `style` attribute says for it: `None` where it says nothing.
    ///
    /// # Errors
    ///
    /// [`LayoutError::Style`], for the first of it that CSS does not have.
    pub(super) fn attribute(&self) -> Result<Option<String>, LayoutError> {
        if let Some(fault) = &self.fault {
            return Err(LayoutError::Style {
                property: fault.0.clone().into_owned(),
                value: fault.1.clone(),
            });
        }
        let one = |(property, value): &Declaration| format!("{property}: {value}");
        let all: Vec<String> = self.declarations.iter().map(one).collect();
        Ok((!all.is_empty()).then(|| all.join("; ")))
    }
}

/// Whether CSS has the property, and it takes the value: what the reader of a style
/// sheet passes over without a word is neither.
fn is_declaration(property: &str, value: &str) -> bool {
    // The end of it is written too: a string, a comment or a bracket that is left open
    // takes that in, and would take in the declaration after it.
    let mut values = component_values(tokenize(&format!("{value};")));
    let end = |value: &ComponentValue| matches!(value.token(), Some(Token::Semicolon));
    values.pop().as_ref().is_some_and(end)
        && !values.iter().any(end)
        && !matches!(
            parse_declaration(property, &values),
            Parsed::Invalid | Parsed::Unknown
        )
}

/// What a method gives its property, in CSS's words.
pub(super) trait Value: Display {
    /// Whether each number in it is one, and not what CSS would read as a word.
    fn is_finite(&self) -> bool {
        true
    }
}

impl Value for &str {}

impl Value for u16 {}

impl Value for f64 {
    fn is_finite(&self) -> bool {
        f64::is_finite(*self)
    }
}

/// How long something is. A number is a length in points.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum Length {
    /// So many points, of which an inch has 72.
    Points(f64),
    /// So many hundredths of what the property is measured against: for a width, a
    /// margin and a padding, how wide what the element is in is.
    Percent(f64),
    /// So many font sizes of the element; for its font size, of what it is in.
    Em(f64),
}

impl From<f64> for Length {
    fn from(points: f64) -> Length {
        Length::Points(points)
    }
}

impl Display for Length {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Length::Points(points) => write!(f, "{points}pt"),
            Length::Percent(hundredths) => write!(f, "{hundredths}%"),
            Length::Em(sizes) => write!(f, "{sizes}em"),
        }
    }
}

impl Value for Length {
    fn is_finite(&self) -> bool {
        let (Length::Points(size) | Length::Percent(size) | Length::Em(size)) = self;
        size.is_finite()
    }
}

/// A length for each side of a box. One length, or a number of points, is the same on
/// all four.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edges {
    /// Above it.
    pub top: Length,
    /// To the right of it.
    pub right: Length,
    /// Below it.
    pub bottom: Length,
    /// To the left of it.
    pub left: Length,
}

impl Edges {
    /// The same on every side.
    #[must_use]
    pub fn all(length: impl Into<Length>) -> Edges {
        let length = length.into();
        Edges {
            top: length,
            right: length,
            bottom: length,
            left: length,
        }
    }

    /// One above and below, and another to the left and the right.
    #[must_use]
    pub fn sides(vertical: impl Into<Length>, horizontal: impl Into<Length>) -> Edges {
        let (vertical, horizontal) = (vertical.into(), horizontal.into());
        Edges {
            top: vertical,
            right: horizontal,
            bottom: vertical,
            left: horizontal,
        }
    }
}

impl<L: Into<Length>> From<L> for Edges {
    fn from(length: L) -> Edges {
        Edges::all(length)
    }
}

impl Display for Edges {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Edges {
            top,
            right,
            bottom,
            left,
        } = self;
        write!(f, "{top} {right} {bottom} {left}")
    }
}

impl Value for Edges {
    fn is_finite(&self) -> bool {
        let sides = [self.top, self.right, self.bottom, self.left];
        sides.iter().all(Value::is_finite)
    }
}

/// A line along a side of a box, or between two columns.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rule {
    /// How wide it is.
    pub width: Length,
    /// What it is made of.
    pub line: Line,
    /// What colour it is, or `None` for the colour of the text.
    pub color: Option<Color>,
}

/// What a [`Rule`] is made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Line {
    /// One line with no gaps.
    Solid,
    /// Dashes.
    Dashed,
    /// Dots.
    Dotted,
    /// Two lines, each a third as wide as the rule, with as much between them.
    Double,
}

impl Rule {
    /// A line with no gaps, in the colour of the text.
    #[must_use]
    pub fn solid(width: impl Into<Length>) -> Rule {
        Rule::of(Line::Solid, width)
    }

    /// A line of so many points made of `line`, in the colour of the text.
    #[must_use]
    pub fn of(line: Line, width: impl Into<Length>) -> Rule {
        Rule {
            width: width.into(),
            line,
            color: None,
        }
    }

    /// The same line in a colour of its own.
    #[must_use]
    pub fn color(mut self, color: Color) -> Rule {
        self.color = Some(color);
        self
    }
}

impl Display for Rule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let line = match self.line {
            Line::Solid => "solid",
            Line::Dashed => "dashed",
            Line::Dotted => "dotted",
            Line::Double => "double",
        };
        write!(f, "{} {line}", self.width)?;
        match self.color {
            Some(color) => write!(f, " {}", Hex(color)),
            None => Ok(()),
        }
    }
}

impl Value for Rule {
    fn is_finite(&self) -> bool {
        self.width.is_finite()
    }
}

/// Which edge the lines of a text are set to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Align {
    /// The one that they begin at, which is the left but for text that begins at the
    /// right.
    Start,
    /// The one that they end at.
    End,
    /// The left.
    Left,
    /// The right.
    Right,
    /// Neither: each is in the middle.
    Center,
    /// Both: the room that a line leaves is between its words, or in the joins of a script
    /// whose letters are joined. The last line of a paragraph, and one that is broken by
    /// itself, is set at the start.
    Justify,
}

impl Align {
    fn keyword(self) -> &'static str {
        match self {
            Align::Start => "start",
            Align::End => "end",
            Align::Left => "left",
            Align::Right => "right",
            Align::Center => "center",
            Align::Justify => "justify",
        }
    }
}

/// Where a word may be broken over two lines, by [`Style::hyphens`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Hyphens {
    /// Nowhere, not at a soft hyphen in it either.
    None,
    /// At a soft hyphen (U+00AD) in it, which is not seen anywhere else. So it is where
    /// nothing is said.
    Manual,
    /// There, and in a word with none where its language has it broken: that of the
    /// element, or of the layout ([`Layout::language`](super::Layout::language)), if it is
    /// one of the eight that a build with the `hyphenation` feature knows. The report says
    /// of how many elements it is not.
    Auto,
}

impl Hyphens {
    fn keyword(self) -> &'static str {
        match self {
            Hyphens::None => "none",
            Hyphens::Manual => "manual",
            Hyphens::Auto => "auto",
        }
    }
}

/// A side of what a box is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Side {
    /// The left.
    Left,
    /// The right.
    Right,
}

impl Side {
    fn keyword(self) -> &'static str {
        match self {
            Side::Left => "left",
            Side::Right => "right",
        }
    }
}

/// Where something is across its line, or what is in a cell up and down it.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum VerticalAlign {
    /// On the line that the letters stand on. In the cells of a row, their first lines on
    /// one.
    Baseline,
    /// So much above it, or below where it is less than nothing.
    Raised(Length),
    /// Below it as an index is. It is no smaller for that.
    Sub,
    /// Above it as an exponent is. It is no smaller for that.
    Super,
    /// At the top of the line, or of the cell.
    Top,
    /// Its middle as high as that of a small letter, or in the middle of the cell.
    Middle,
    /// At the bottom of the line, or of the cell.
    Bottom,
}

impl Display for VerticalAlign {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            VerticalAlign::Baseline => "baseline",
            VerticalAlign::Raised(by) => return by.fmt(f),
            VerticalAlign::Sub => "sub",
            VerticalAlign::Super => "super",
            VerticalAlign::Top => "top",
            VerticalAlign::Middle => "middle",
            VerticalAlign::Bottom => "bottom",
        })
    }
}

impl Value for VerticalAlign {
    fn is_finite(&self) -> bool {
        match self {
            VerticalAlign::Raised(by) => by.is_finite(),
            _ => true,
        }
    }
}

/// A colour as CSS writes one.
struct Hex(Color);

impl Display for Hex {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Color { r, g, b, a } = self.0;
        write!(f, "#{r:02x}{g:02x}{b:02x}")?;
        match a {
            u8::MAX => Ok(()),
            _ => write!(f, "{a:02x}"),
        }
    }
}

impl Value for Hex {}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(style: &Style) -> String {
        let said = style.attribute().expect("CSS has all of it");
        said.unwrap_or_default()
    }

    /// Each method writes CSS's own words for what it is named for.
    #[test]
    fn a_style_is_the_declarations_it_was_told() {
        let red = Color::rgb(255, 0, 16);
        for (style, expected) in [
            (Style::new(), ""),
            (Style::new().font_size(9.5), "font-size: 9.5pt"),
            (
                Style::new()
                    .indent(Length::Em(-1.5))
                    .width(Length::Percent(50.0)),
                "text-indent: -1.5em; width: 50%",
            ),
            (Style::new().padding(4.0), "padding: 4pt 4pt 4pt 4pt"),
            (
                Style::new().margin(Edges {
                    left: Length::Em(2.0),
                    ..Edges::sides(1.0, 3.0)
                }),
                "margin: 1pt 3pt 1pt 2em",
            ),
            (Style::new().color(red), "color: #ff0010"),
            (
                Style::new().background(Color { a: 128, ..red }),
                "background-color: #ff001080",
            ),
            (
                Style::new()
                    .vertical_align(VerticalAlign::Raised(Length::Em(0.3)))
                    .vertical_align(VerticalAlign::Middle),
                "vertical-align: 0.3em; vertical-align: middle",
            ),
            (
                Style::new().marker(Marker::UpperRoman).marker_inside(),
                "list-style-type: upper-roman; list-style-position: inside",
            ),
            (
                Style::new().cell_spacing(2.0).collapsed_borders(),
                "border-spacing: 2pt; border-collapse: collapse",
            ),
            (
                Style::new()
                    .keep_together()
                    .keep_with_next()
                    .keep_with_previous(),
                "break-inside: avoid; break-after: avoid; break-before: avoid",
            ),
            (
                Style::new().break_before().break_after(),
                "break-before: page; break-after: page",
            ),
            (Style::new().orphans(3).widows(1), "orphans: 3; widows: 1"),
            (
                Style::new().float(Side::Left).float(Side::Right).clear(),
                "float: left; float: right; clear: both",
            ),
            (
                Style::new()
                    .columns(3)
                    .column_width(80.0)
                    .column_gap(Length::Em(1.5))
                    .column_rule(Rule::of(Line::Dotted, 1.0)),
                "column-count: 3; column-width: 80pt; column-gap: 1.5em; \
                 column-rule: 1pt dotted",
            ),
            (
                Style::new().fill_columns().span_columns(),
                "column-fill: auto; column-span: all",
            ),
            (
                Style::new().align(Align::Justify).hyphens(Hyphens::Auto),
                "text-align: justify; hyphens: auto",
            ),
            (
                Style::new()
                    .border(Rule::solid(0.5))
                    .border_top(Rule::of(Line::Double, 3.0).color(red)),
                "border: 0.5pt solid; border-top: 3pt double #ff0010",
            ),
            (
                Style::new()
                    .bold()
                    .and(Style::new().weight(350))
                    .line_height(1.25),
                "font-weight: bold; font-weight: 350; line-height: 1.25",
            ),
            (
                Style::new().declare(" Text-Transform ", "uppercase"),
                "text-transform: uppercase",
            ),
            (
                Style::new()
                    .font_family("\"A; B\", serif")
                    .align(Align::End),
                "font-family: \"A; B\", serif; text-align: end",
            ),
        ] {
            assert_eq!(said(&style), expected);
        }
        let mut style = Style::new().bold();
        style.over(Style::new().italic());
        assert_eq!(said(&style), "font-style: italic; font-weight: bold");
    }

    /// What CSS does not have is told of, the first of it, and what this engine does
    /// not have is not.
    #[test]
    fn what_css_does_not_have_is_a_fault() {
        for (style, property, value) in [
            (Style::new().font_size(f64::NAN), "font-size", "NaNpt"),
            (Style::new().font_size(f64::INFINITY), "font-size", "infpt"),
            (Style::new().font_size(-9.0), "font-size", "-9pt"),
            (Style::new().line_height(f64::NAN), "line-height", "NaN"),
            (Style::new().line_height(-1.0), "line-height", "-1"),
            (
                Style::new().padding(Edges::sides(1.0, -2.0)),
                "padding",
                "1pt -2pt 1pt -2pt",
            ),
            (
                Style::new().margin(Edges::sides(1.0, Length::Em(f64::NAN))),
                "margin",
                "1pt NaNem 1pt NaNem",
            ),
            (
                Style::new().border(Rule::solid(f64::NEG_INFINITY)),
                "border",
                "-infpt solid",
            ),
            (Style::new().widows(0), "widows", "0"),
            (Style::new().columns(0), "column-count", "0"),
            (Style::new().column_gap(-1.0), "column-gap", "-1pt"),
            (Style::new().font_family(""), "font-family", ""),
            (Style::new().declare("colour", "red"), "colour", "red"),
            (Style::new().declare("color", "12pt"), "color", "12pt"),
            // Two declarations in one, and what would take in the one after it.
            (
                Style::new().declare("color", "red; width: 9pt"),
                "color",
                "red; width: 9pt",
            ),
            (
                Style::new().declare("grid-area", "a; b"),
                "grid-area",
                "a; b",
            ),
            (Style::new().declare("grid-area", "\"a"), "grid-area", "\"a"),
            (Style::new().declare("grid-area", "(a"), "grid-area", "(a"),
            (Style::new().declare("grid-area", "a\\"), "grid-area", "a\\"),
            (
                Style::new().declare("grid-area", "a /* b"),
                "grid-area",
                "a /* b",
            ),
            (
                Style::new()
                    .declare("no", "a")
                    .and(Style::new().declare("color", "")),
                "no",
                "a",
            ),
        ] {
            let expected = LayoutError::Style {
                property: property.to_owned(),
                value: value.to_owned(),
            };
            let found = style.and(Style::new().bold()).attribute();
            assert_eq!(
                found.map_err(|error| error.to_string()),
                Err(expected.to_string())
            );
        }
        let gap = Style::new().declare("grid-area", "a").weight(0);
        assert_eq!(said(&gap), "grid-area: a; font-weight: 0");
    }
}
