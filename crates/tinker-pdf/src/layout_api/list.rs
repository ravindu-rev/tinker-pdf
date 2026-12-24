//! Lists and their items.

use super::{elements, holders, Block, Element, Style};

/// A list: items one below another, each with a marker beside it.
#[derive(Clone, Debug, PartialEq)]
pub struct List {
    element: Element,
}

/// What stands beside the items of a list, each time as its [`List`] says or an item's own
/// [`Style::marker`].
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
