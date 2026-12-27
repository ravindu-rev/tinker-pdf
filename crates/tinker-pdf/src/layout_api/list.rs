//! Lists and their items.

use super::{elements, holders, Block, Element, Style};

/// A list: items one below another, each with a marker beside it.
///
/// The steps of an instruction, with what the first of them takes in a list of
/// its own:
///
/// ```
/// use tinker_pdf::layout_api::{Item, Layout, List};
/// use tinker_pdf::{Document, InferenceOptions, PageBox};
///
/// let tools = List::bulleted().items(["a saw", "a ruler"]);
/// let steps = List::numbered()
///     .item(Item::new("Cut the board. It takes").add(tools))
///     .item("Sand its edges.");
/// let (builder, _) = Layout::new().add(steps).pages(PageBox::new(300.0, 200.0))?;
/// let document = Document::open(builder.finish())?;
/// let page = document.page(0).ok_or("a page")?;
/// // The markers are drawn and are no part of the text, so this reads all that is drawn.
/// let drawn = page.inferred_order(&InferenceOptions { hide_structure: true });
/// let lines = drawn.blocks.iter().flat_map(|block| &block.lines).map(|line| line.text.trim());
/// let markers: Vec<&str> = lines.step_by(2).collect();
/// assert_eq!(markers, ["1.", "◦", "◦", "2."]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// The clauses of a contract, which go on in a second list after what is said
/// between them:
///
/// ```
/// use tinker_pdf::layout_api::{Layout, List, Marker, Style};
/// use tinker_pdf::HtmlBox;
///
/// let clauses = |list: List| list.markers(Marker::UpperRoman).class("clauses").language("en-GB");
/// let first = clauses(List::numbered()).items(["The parties", "The goods"]);
/// let others = clauses(List::numbered_from(3)).id("others").item("The price");
/// let laid = Layout::new()
///     .stylesheet(".clauses { margin: 0; padding-left: 30pt }")
///     .style(Style::new().font_size(10.0).line_height(1.5))
///     .add(first.style(Style::new().keep_with_next()))
///     .add("Agreed on 9 March, and on 12 March:")
///     .add(others)
///     .in_box(&HtmlBox::new([0.0, 0.0, 200.0, 120.0]))?;
/// let placed = laid.placed();
/// let others = placed.iter().find(|one| one.id.as_deref() == Some("others"));
/// // Under three lines of 15 points.
/// assert_eq!(others.ok_or("it is there")?.rects, [[0.0, 60.0, 200.0, 75.0]]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct List {
    element: Element,
}

/// What stands beside the items of a list, each time as its [`List`] says or an item's own
/// [`Style::marker`].
///
/// What stands beside the fourth item of a list, with each kind of number:
///
/// ```
/// use tinker_pdf::layout_api::{Layout, List, Marker};
/// use tinker_pdf::{Document, InferenceOptions, PageBox};
///
/// let numbers = [Marker::Decimal, Marker::LowerAlpha, Marker::LowerRoman, Marker::UpperRoman];
/// for (marker, expected) in numbers.into_iter().zip(["4.", "d.", "iv.", "IV."]) {
///     let list = List::numbered_from(4).markers(marker).item("Delivery");
///     let (builder, _) = Layout::new().add(list).pages(PageBox::new(300.0, 200.0))?;
///     let document = Document::open(builder.finish())?;
///     let page = document.page(0).ok_or("a page")?;
///     let drawn = page.inferred_order(&InferenceOptions { hide_structure: true });
///     assert_eq!(drawn.blocks[0].lines[0].text, expected);
/// }
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Marker {
    /// Nothing.
    None,
    /// A round bullet.
    Disc,
    /// A ring.
    Circle,
    /// A square bullet.
    Square,
    /// 1, 2, 3.
    Decimal,
    /// a, b, c.
    LowerAlpha,
    /// A, B, C.
    UpperAlpha,
    /// i, ii, iii.
    LowerRoman,
    /// I, II, III.
    UpperRoman,
}

impl Marker {
    pub(super) fn keyword(self) -> &'static str {
        match self {
            Marker::None => "none",
            Marker::Disc => "disc",
            Marker::Circle => "circle",
            Marker::Square => "square",
            Marker::Decimal => "decimal",
            Marker::LowerAlpha => "lower-alpha",
            Marker::UpperAlpha => "upper-alpha",
            Marker::LowerRoman => "lower-roman",
            Marker::UpperRoman => "upper-roman",
        }
    }
}

impl List {
    /// One whose items have no order, with a bullet beside each: a round one, and a ring
    /// or a square in a list that is in another.
    #[must_use]
    pub fn bulleted() -> List {
        List {
            element: Element::new("ul"),
        }
    }

    /// One whose items are numbered, from one.
    #[must_use]
    pub fn numbered() -> List {
        List {
            element: Element::new("ol"),
        }
    }

    /// One whose items are numbered from `first`, where it goes on from another.
    #[must_use]
    pub fn numbered_from(first: i32) -> List {
        let mut list = List::numbered();
        list.element.head.set("start", first.to_string());
        list
    }

    /// The same with other markers.
    #[must_use]
    pub fn markers(self, marker: Marker) -> List {
        self.style(Style::new().marker(marker))
    }

    /// The same with `item` after those it has.
    #[must_use]
    pub fn item(mut self, item: impl Into<Item>) -> List {
        self.element.inside.extend(item.into().element.steps());
        self
    }

    /// The same with each of `items` after those it has.
    #[must_use]
    pub fn items<T: Into<Item>>(self, items: impl IntoIterator<Item = T>) -> List {
        items.into_iter().fold(self, List::item)
    }
}

/// An item of a [`List`]: blocks, which text by itself is as well.
///
/// The result of a race in which two were second, and nobody third:
///
/// ```
/// use tinker_pdf::layout_api::{Item, Layout, List, Paragraph, Style};
/// use tinker_pdf::{Document, InferenceOptions, PageBox};
///
/// let ford = Item::new("Ford")
///     .value(4)
///     .id("ford")
///     .class("late")
///     .language("en-GB")
///     .style(Style::new().keep_together())
///     .add_all(["He lost a shoe.", "He ran on."].map(Paragraph::new));
/// let result = List::numbered()
///     .items(["Marsh", "Reed"])
///     .item(Item::new("Brook").value(2).add(Paragraph::new("With Reed.")))
///     .item(ford);
/// let (builder, _) = Layout::new()
///     .stylesheet(".late { font-style: italic }")
///     .add(result)
///     .pages(PageBox::new(300.0, 300.0))?;
/// let document = Document::open(builder.finish())?;
/// let page = document.page(0).ok_or("a page")?;
/// let drawn = page.inferred_order(&InferenceOptions { hide_structure: true });
/// let lines = drawn.blocks.iter().flat_map(|block| &block.lines).map(|line| line.text.trim());
/// let places: Vec<&str> = lines.filter(|line| line.len() == 2).collect();
/// assert_eq!(places, ["1.", "2.", "2.", "4."]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    element: Element,
}

impl Item {
    /// An item.
    #[must_use]
    pub fn new(content: impl Into<Block>) -> Item {
        let element = Element::new("li");
        Item { element }.add(content)
    }

    /// The same as the item of that number, from which those after it go on.
    #[must_use]
    pub fn value(mut self, number: i32) -> Item {
        self.element.head.set("value", number.to_string());
        self
    }
}

impl<T: Into<Block>> From<T> for Item {
    fn from(content: T) -> Item {
        Item::new(content)
    }
}

impl From<List> for Block {
    fn from(list: List) -> Block {
        Block(list.element.steps())
    }
}

elements! { List Item }

holders! {
    Item of Block;
}
