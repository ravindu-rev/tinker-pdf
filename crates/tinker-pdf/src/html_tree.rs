//! Markup as a tree that can be changed before it is laid out.
//!
//! Feature documentation: `docs/features/creation.md`, *HTML as a tree*.
//!
//! [`HtmlTree::read`] reads markup as [`crate::FromHtml::from_html`] does, and what
//! it read is there to be asked for and changed. What is laid out of it is what the
//! markup with the change written in it would be: an element is laid out by what it
//! is and where it is, and not by how it came to be there.

use tinker_pdf_css::parser::component_values;
use tinker_pdf_css::selector::{matches, parse_list};
use tinker_pdf_css::tokenizer::tokenize;
use tinker_pdf_css::{Budget, Limits as CssLimits};
use tinker_pdf_xml::Limits as XmlLimits;

use crate::epub::xhtml::{self, Child, Dom, MarkupDefect};
use crate::epub::Limits;

/// Markup read into a tree of elements and text, or one made with no markup.
///
/// A template that is filled in, say, with a row for each line of an invoice:
///
/// ```
/// use tinker_pdf::{DocumentBuilder, FromHtml, HtmlTree, PageBox};
///
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// let mut invoice = HtmlTree::read(
///     "<h1>Invoice <span id=number></span></h1>
///      <table><tr class=line><td></td><td></td></tr></table>",
/// );
/// let number = invoice.by_id("number").ok_or("no place for the number")?;
/// invoice.set_text(number, "1047")?;
/// for line in invoice.find("tr.line")? {
///     for (what, price) in [("Paper", "4.20"), ("Ink", "18.00")] {
///         let row = invoice.clone_node(line)?;
///         invoice.insert_before(row, line)?;
///         for (cell, text) in invoice.find_in(row, "td")?.into_iter().zip([what, price]) {
///             invoice.set_text(cell, text)?;
///         }
///     }
///     invoice.remove(line)?;
/// }
/// let page = PageBox::new(300.0, 200.0);
/// let (made, _) = DocumentBuilder::from_html_tree(&invoice, "td { padding: 2pt }", page)?;
/// # let document = tinker_pdf::Document::open(made.finish())?;
/// # let text = document.page(0).ok_or("a page")?.text().plain_text();
/// # assert_eq!(text.split_whitespace().collect::<String>(), "Invoice1047Paper4.20Ink18.00");
/// # Ok(())
/// # }
/// ```
///
/// An element or a text of it is an [`HtmlNode`], which stays the same one wherever
/// it is moved, and after it is taken out: what is in no place of the document is
/// not laid out, and can be put in one again.
///
/// One made with no markup, a paragraph for each line of a program's data:
///
/// ```
/// use tinker_pdf::{Document, DocumentBuilder, FromHtml, HtmlTree, PageBox};
///
/// let mut note = HtmlTree::new();
/// let body = note.body().ok_or("it has a body")?;
/// for line in ["Paper < Ink", "Ink & Glue"] {
///     let paragraph = note.create_element("p")?;
///     let text = note.create_text(line);
///     note.append(paragraph, text)?;
///     note.set_attribute(paragraph, "class", "line")?;
///     note.append(body, paragraph)?;
/// }
/// let page = PageBox::new(300.0, 200.0);
/// let (made, _) = DocumentBuilder::from_html_tree(&note, ".line { margin: 0 }", page)?;
/// let document = Document::open(made.finish())?;
/// let text = document.page(0).ok_or("a page")?.text().plain_text();
/// assert_eq!(text, "Paper < Ink\nInk & Glue\n");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// What was read may be gone through from its root:
///
/// ```
/// use tinker_pdf::{HtmlNode, HtmlTree};
///
/// fn write(tree: &HtmlTree, node: HtmlNode, out: &mut String) {
///     match tree.name(node) {
///         Some(name) => {
///             out.push_str(&format!("({name}"));
///             tree.children(node).for_each(|child| write(tree, child, out));
///             out.push(')');
///         }
///         None => out.push_str(tree.text(node).unwrap_or_default()),
///     }
/// }
///
/// let tree = HtmlTree::read("<p>Paid <b>in full");
/// let mut out = String::new();
/// write(&tree, tree.root().ok_or("a document")?, &mut out);
/// assert_eq!(out, "(html(head)(body(pPaid (bin full))))");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug)]
pub struct HtmlTree {
    slots: Vec<Slot>,
    root: Option<usize>,
    /// What reading the markup came to say of it.
    defects: Vec<MarkupDefect>,
    warnings: Vec<tinker_pdf_xml::Warning>,
}

/// An element or a text of an [`HtmlTree`], which is the one tree it means anything
/// to, with its copies.
///
/// One that is moved is the same one, at another place:
///
/// ```
/// use tinker_pdf::{HtmlNode, HtmlTree};
///
/// let mut letter = HtmlTree::read("<div id=top></div><div id=end><p>J. Marsh</p></div>");
/// let name: HtmlNode = letter.find("#end > p")?[0];
/// let top = letter.by_id("top").ok_or("a place at the top")?;
/// letter.append(top, name)?;
/// assert_eq!(letter.parent(name), Some(top));
/// assert_eq!(letter.parent(name).and_then(|parent| letter.attribute(parent, "id")), Some("top"));
/// assert!(letter.find("#end > p")?.is_empty());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HtmlNode(usize);

#[derive(Clone, Debug)]
struct Slot {
    parent: Option<usize>,
    what: What,
}

#[derive(Clone, Debug)]
enum What {
    Element(Element),
    Text(String),
}

#[derive(Clone, Debug)]
struct Element {
    name: String,
    /// The namespace that its markup had it in, or `None` for one that was made here,
    /// which is in the one of its place ([`xhtml::namespace_at`]).
    namespace: Option<Option<String>>,
    attributes: Vec<(String, String)>,
    children: Vec<usize>,
}

/// Why something was not found in an [`HtmlTree`], or was not done to it.
///
/// What no markup can say is not done, and the tree is as it was:
///
/// ```
/// use tinker_pdf::{HtmlTree, HtmlTreeError};
///
/// let mut tree = HtmlTree::read("<div><p>Paid</p></div>");
/// let (outer, inner) = (tree.find("div")?[0], tree.find("p")?[0]);
/// assert_eq!(tree.append(inner, outer), Err(HtmlTreeError::InsideItself));
/// assert_eq!(tree.create_element("two words"), Err(HtmlTreeError::Name));
/// let text = tree.children(inner).next().ok_or("a text")?;
/// assert_eq!(tree.set_attribute(text, "class", "paid"), Err(HtmlTreeError::NotAnElement));
/// assert_eq!(tree.find("p:"), Err(HtmlTreeError::Selector));
/// assert_eq!(tree.parent(inner), Some(outer));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum HtmlTreeError {
    /// The tree has no such node: it is another tree's.
    ///
    /// Remedy: ask of the tree that the node is of.
    NoSuchNode,
    /// Only an element has an attribute, or something in it, and the node is a text.
    ///
    /// Remedy: ask of an element: a text has neither attributes nor children.
    NotAnElement,
    /// An element is not put inside itself, or inside something that is in it.
    ///
    /// Remedy: take the element out of there first, or copy it.
    InsideItself,
    /// Nothing can be put beside a node that is in no element: the document element,
    /// or one that is in no place.
    ///
    /// Remedy: put the node into an element first.
    NoParent,
    /// No markup can spell the name of the element, or of the attribute.
    ///
    /// Remedy: give a name that HTML has room for: letters, numbers and
    /// hyphens, a letter first.
    Name,
    /// The selector is not one of CSS's, or is of a kind that is not read here.
    ///
    /// Remedy: write the selector by what CSS has of an element, without a
    /// state such as `:hover`.
    Selector,
    /// Trying the selector on every element takes more than
    /// [`tinker_pdf_css::limits::MAX_SELECTOR_MATCHES`] comparisons.
    ///
    /// Remedy: write a simpler selector, or ask within one element.
    TooManyMatches,
}

impl core::fmt::Display for HtmlTreeError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            HtmlTreeError::NoSuchNode => "the tree has no such node",
            HtmlTreeError::NotAnElement => "the node is a text, which has nothing in it",
            HtmlTreeError::InsideItself => "an element cannot be put inside itself",
            HtmlTreeError::NoParent => "the node to put another beside is in no element",
            HtmlTreeError::Name => "markup cannot spell the name",
            HtmlTreeError::Selector => "the selector cannot be read",
            HtmlTreeError::TooManyMatches => "the selector takes too many comparisons",
        })
    }
}

impl std::error::Error for HtmlTreeError {}

impl Default for HtmlTree {
    fn default() -> HtmlTree {
        HtmlTree::new()
    }
}

impl HtmlTree {
    /// A document with nothing in it: `<html><head></head><body></body></html>`.
    #[must_use]
    pub fn new() -> HtmlTree {
        let made = |parent, name: &str, children| Slot {
            parent,
            what: What::Element(Element {
                name: name.to_owned(),
                namespace: None,
                attributes: Vec::new(),
                children,
            }),
        };
        HtmlTree {
            slots: vec![
                made(None, "html", vec![1, 2]),
                made(Some(0), "head", Vec::new()),
                made(Some(0), "body", Vec::new()),
            ],
            root: Some(0),
            defects: Vec::new(),
            warnings: Vec::new(),
        }
    }

    /// Reads `markup` as [`crate::FromHtml::from_html`] does: as XML where it is XML,
    /// and by HTML's own parser where it is not, which puts an `<html>` and a `<body>`
    /// round what has none.
    ///
    /// What the reader had to say of it, the report of what is laid out says
    /// ([`crate::HtmlReport::warnings`]).
    #[must_use]
    pub fn read(markup: impl AsRef<[u8]>) -> HtmlTree {
        HtmlTree::read_within(markup.as_ref(), &Limits::DEFAULT.xml)
    }

    /// [`HtmlTree::read`], held to `limits` in place of the engine's own caps.
    pub(crate) fn read_within(markup: &[u8], limits: &XmlLimits) -> HtmlTree {
        let Dom {
            nodes,
            root,
            defects,
            warnings,
        } = xhtml::read_markup_or_html(markup, limits);
        // The elements where the reader has them, and the texts after them.
        let mut slots: Vec<Slot> = Vec::with_capacity(nodes.len());
        let mut texts: Vec<Slot> = Vec::new();
        let elements = nodes.len();
        for (at, node) in nodes.into_iter().enumerate() {
            let mut children = Vec::with_capacity(node.children.len());
            for child in node.children {
                children.push(match child {
                    Child::Element(child) => child,
                    Child::Text(text) => {
                        texts.push(Slot {
                            parent: Some(at),
                            what: What::Text(text),
                        });
                        elements + texts.len() - 1
                    }
                });
            }
            slots.push(Slot {
                parent: node.parent,
                what: What::Element(Element {
                    name: node.name,
                    namespace: Some(node.namespace),
                    attributes: node.attributes,
                    children,
                }),
            });
        }
        slots.append(&mut texts);
        HtmlTree {
            slots,
            root,
            defects,
            warnings,
        }
    }

    /// The document element, an `<html>` as a rule. `None` where there is nothing in
    /// the document.
    #[must_use]
    pub fn root(&self) -> Option<HtmlNode> {
        self.root.map(HtmlNode)
    }

    /// The `<body>` of the document, or the document element where it has none.
    #[must_use]
    pub fn body(&self) -> Option<HtmlNode> {
        let mut inside = self.inside(self.root?);
        let body = inside.find(|at| {
            self.element(*at)
                .is_ok_and(|element| element.name == "body")
        });
        body.or(self.root).map(HtmlNode)
    }

    /// The first element of the document whose `id` is this one.
    #[must_use]
    pub fn by_id(&self, id: &str) -> Option<HtmlNode> {
        let mut inside = self.inside(self.root?);
        let found = inside.find(|at| self.attribute(HtmlNode(*at), "id") == Some(id));
        found.map(HtmlNode)
    }

    /// The elements of the document that a CSS selector, or one of a list of them,
    /// selects, in the order of the document: `"table.lines > tbody > tr"`.
    ///
    /// The selectors are the ones a style sheet has here
    /// (`docs/features/epub.md`).
    ///
    /// # Errors
    ///
    /// [`HtmlTreeError::Selector`] and [`HtmlTreeError::TooManyMatches`].
    pub fn find(&self, selector: &str) -> Result<Vec<HtmlNode>, HtmlTreeError> {
        self.selected(self.root, None, selector)
    }

    /// The elements inside `node` that a selector selects, as
    /// [`find`](HtmlTree::find) says: a selector with more than one part may begin
    /// outside it. `node` need be in no place in the document.
    ///
    /// # Errors
    ///
    /// Those of [`find`](HtmlTree::find), [`HtmlTreeError::NoSuchNode`] and
    /// [`HtmlTreeError::NotAnElement`].
    pub fn find_in(&self, node: HtmlNode, selector: &str) -> Result<Vec<HtmlNode>, HtmlTreeError> {
        self.element(node.0)?;
        let mut top = node.0;
        while let Some(parent) = self.slots.get(top).and_then(|slot| slot.parent) {
            top = parent;
        }
        self.selected(Some(top), Some(node.0), selector)
    }

    /// The name of an element: `p`. `None` for a text.
    #[must_use]
    pub fn name(&self, node: HtmlNode) -> Option<&str> {
        let element = self.element(node.0).ok()?;
        Some(&element.name)
    }

    /// The characters of a text. `None` for an element.
    #[must_use]
    pub fn text(&self, node: HtmlNode) -> Option<&str> {
        match &self.slots.get(node.0)?.what {
            What::Element(_) => None,
            What::Text(text) => Some(text),
        }
    }

    /// An attribute of an element, by its name as the markup spells it.
    #[must_use]
    pub fn attribute(&self, node: HtmlNode, name: &str) -> Option<&str> {
        let mut attributes = self.element(node.0).ok()?.attributes.iter();
        let found = attributes.find(|(stated, _)| stated == name);
        found.map(|(_, value)| value.as_str())
    }

    /// The element that a node is in.
    #[must_use]
    pub fn parent(&self, node: HtmlNode) -> Option<HtmlNode> {
        self.slots.get(node.0)?.parent.map(HtmlNode)
    }

    /// What is in an element, in its order.
    pub fn children(&self, node: HtmlNode) -> impl DoubleEndedIterator<Item = HtmlNode> + '_ {
        let children = self.element(node.0).map(|element| element.children.iter());
        children.into_iter().flatten().copied().map(HtmlNode)
    }

    /// Makes an element with nothing in it, which is in no place yet.
    ///
    /// Its name is as XHTML spells it, `div`, in lower case. An `svg` and a `math` are
    /// a picture's and a formula's, and what is put in one of them belongs to it, as
    /// HTML's parser has it.
    ///
    /// # Errors
    ///
    /// [`HtmlTreeError::Name`].
    pub fn create_element(&mut self, name: &str) -> Result<HtmlNode, HtmlTreeError> {
        if !names_an_element(name) {
            return Err(HtmlTreeError::Name);
        }
        Ok(self.add(What::Element(Element {
            name: name.to_owned(),
            namespace: None,
            attributes: Vec::new(),
            children: Vec::new(),
        })))
    }

    /// Makes a text, which is in no place yet. Each character is itself: a `<` begins
    /// nothing.
    pub fn create_text(&mut self, text: &str) -> HtmlNode {
        self.add(What::Text(text.to_owned()))
    }

    /// Copies a node, with all that is in it. The copy is in no place yet.
    ///
    /// # Errors
    ///
    /// [`HtmlTreeError::NoSuchNode`].
    pub fn clone_node(&mut self, node: HtmlNode) -> Result<HtmlNode, HtmlTreeError> {
        let copied = |slot: &Slot| match &slot.what {
            What::Text(text) => What::Text(text.clone()),
            What::Element(element) => What::Element(Element {
                children: Vec::with_capacity(element.children.len()),
                ..element.clone()
            }),
        };
        let what = copied(self.slots.get(node.0).ok_or(HtmlTreeError::NoSuchNode)?);
        let copy = self.add(what);
        let mut left = vec![(node.0, copy.0)];
        while let Some((from, to)) = left.pop() {
            for child in self.children(HtmlNode(from)).collect::<Vec<_>>() {
                let Some(slot) = self.slots.get(child.0) else {
                    continue;
                };
                let what = copied(slot);
                let copy = self.add(what);
                self.put(to, usize::MAX, copy.0);
                left.push((child.0, copy.0));
            }
        }
        Ok(copy)
    }

    /// Puts a node in an element, after what is in it. One that is somewhere else is
    /// taken from there.
    ///
    /// # Errors
    ///
    /// [`HtmlTreeError::NoSuchNode`], [`HtmlTreeError::NotAnElement`] and
    /// [`HtmlTreeError::InsideItself`].
    pub fn append(&mut self, parent: HtmlNode, node: HtmlNode) -> Result<(), HtmlTreeError> {
        self.fits(parent.0, node.0)?;
        self.take(node.0);
        self.put(parent.0, usize::MAX, node.0);
        Ok(())
    }

    /// Puts a node before another that is in an element. One that is somewhere else is
    /// taken from there.
    ///
    /// # Errors
    ///
    /// [`HtmlTreeError::NoSuchNode`], [`HtmlTreeError::NoParent`] and
    /// [`HtmlTreeError::InsideItself`].
    pub fn insert_before(&mut self, node: HtmlNode, next: HtmlNode) -> Result<(), HtmlTreeError> {
        self.beside(node.0, next.0, 0)
    }

    /// Puts a node after another that is in an element. One that is somewhere else is
    /// taken from there.
    ///
    /// A mark after each link that leads out of the document, which then opens
    /// where it is:
    ///
    /// ```
    /// use tinker_pdf::HtmlTree;
    ///
    /// let links =
    ///     "<p><a href=https://example.org target=_blank>A site</a>, <a href=#end>the end</a>";
    /// let mut page = HtmlTree::read(links);
    /// for link in page.find("a")? {
    ///     let leads_out = page.attribute(link, "href").is_some_and(|to| to.starts_with("https:"));
    ///     page.remove_attribute(link, "target")?;
    ///     if leads_out {
    ///         let mark = page.create_text(" (outside)");
    ///         page.insert_after(mark, link)?;
    ///         assert_eq!(page.parent(mark), page.parent(link));
    ///     }
    /// }
    /// assert!(page.find("a[target]")?.is_empty());
    /// let paragraph = page.find("p")?[0];
    /// let texts: Vec<&str> =
    ///     page.children(paragraph).filter_map(|node| page.text(node)).collect();
    /// assert_eq!(texts, [" (outside)", ", "]);
    /// # Ok::<(), tinker_pdf::HtmlTreeError>(())
    /// ```
    ///
    /// # Errors
    ///
    /// Those of [`insert_before`](HtmlTree::insert_before).
    pub fn insert_after(
        &mut self,
        node: HtmlNode,
        previous: HtmlNode,
    ) -> Result<(), HtmlTreeError> {
        self.beside(node.0, previous.0, 1)
    }

    /// Takes a node out of its place, with all that is in it. It is still the tree's,
    /// and can be put in another.
    ///
    /// # Errors
    ///
    /// [`HtmlTreeError::NoSuchNode`].
    pub fn remove(&mut self, node: HtmlNode) -> Result<(), HtmlTreeError> {
        self.slots.get(node.0).ok_or(HtmlTreeError::NoSuchNode)?;
        self.take(node.0);
        Ok(())
    }

    /// Gives an element an attribute, or the one it has another value: its `style` and
    /// its `class`, its `id`, a link's `href`, a cell's `colspan`.
    ///
    /// The value is what the attribute is to say, as it is after markup is read: a `"`
    /// and a `&` are themselves.
    ///
    /// # Errors
    ///
    /// [`HtmlTreeError::NoSuchNode`], [`HtmlTreeError::NotAnElement`] and
    /// [`HtmlTreeError::Name`].
    pub fn set_attribute(
        &mut self,
        node: HtmlNode,
        name: &str,
        value: &str,
    ) -> Result<(), HtmlTreeError> {
        let element = self.element_mut(node.0)?;
        if !names_an_attribute(name) {
            return Err(HtmlTreeError::Name);
        }
        let mut attributes = element.attributes.iter_mut();
        match attributes.find(|(stated, _)| stated == name) {
            Some((_, stated)) => value.clone_into(stated),
            None => element.attributes.push((name.to_owned(), value.to_owned())),
        }
        Ok(())
    }

    /// Takes an attribute from an element, if it has it.
    ///
    /// # Errors
    ///
    /// [`HtmlTreeError::NoSuchNode`] and [`HtmlTreeError::NotAnElement`].
    pub fn remove_attribute(&mut self, node: HtmlNode, name: &str) -> Result<(), HtmlTreeError> {
        let attributes = &mut self.element_mut(node.0)?.attributes;
        attributes.retain(|(stated, _)| stated != name);
        Ok(())
    }

    /// Changes what a text says; or what is in an element, for this text alone.
    ///
    /// # Errors
    ///
    /// [`HtmlTreeError::NoSuchNode`].
    pub fn set_text(&mut self, node: HtmlNode, text: &str) -> Result<(), HtmlTreeError> {
        let slot = self.slots.get_mut(node.0);
        let slot = slot.ok_or(HtmlTreeError::NoSuchNode)?;
        let inside = match &mut slot.what {
            What::Text(stated) => {
                text.clone_into(stated);
                return Ok(());
            }
            What::Element(element) => std::mem::take(&mut element.children),
        };
        for at in inside {
            if let Some(child) = self.slots.get_mut(at) {
                child.parent = None;
            }
        }
        let text = self.create_text(text);
        self.put(node.0, 0, text.0);
        Ok(())
    }

    /// Makes an element of a name and attributes that this crate states, with this text
    /// in it, or none, and puts it in `parent` before what is `place`th in it.
    #[cfg(feature = "mail")]
    pub(crate) fn put_element(
        &mut self,
        parent: HtmlNode,
        place: usize,
        name: &str,
        attributes: &[(&str, &str)],
        text: Option<&str>,
    ) -> HtmlNode {
        let stated = |(name, value): &(&str, &str)| ((*name).to_owned(), (*value).to_owned());
        let node = self.add(What::Element(Element {
            name: name.to_owned(),
            namespace: None,
            attributes: attributes.iter().map(stated).collect(),
            children: Vec::new(),
        }));
        self.put(parent.0, place, node.0);
        if let Some(text) = text {
            self.put_text(node, text);
        }
        node
    }

    /// Puts a text behind what is in `parent`.
    #[cfg(feature = "mail")]
    pub(crate) fn put_text(&mut self, parent: HtmlNode, text: &str) {
        let text = self.create_text(text);
        self.put(parent.0, usize::MAX, text.0);
    }

    /// The document as the reader of markup has one, for it to be laid out.
    pub(crate) fn dom(&self) -> Dom {
        let limits: XmlLimits = Limits::DEFAULT.xml;
        let mut dom = Dom {
            defects: self.defects.clone(),
            warnings: self.warnings.clone(),
            ..Dom::default()
        };
        // Both are said again of the tree as it is.
        dom.defects
            .retain(|defect| !matches!(defect, MarkupDefect::Empty | MarkupDefect::TooDeep));
        if self.write(self.root, limits.max_depth, &mut dom, &mut Vec::new()) {
            dom.defects.push(MarkupDefect::TooDeep);
        }
        dom.whole()
    }

    fn element(&self, at: usize) -> Result<&Element, HtmlTreeError> {
        match self.slots.get(at).map(|slot| &slot.what) {
            Some(What::Element(element)) => Ok(element),
            Some(What::Text(_)) => Err(HtmlTreeError::NotAnElement),
            None => Err(HtmlTreeError::NoSuchNode),
        }
    }

    fn element_mut(&mut self, at: usize) -> Result<&mut Element, HtmlTreeError> {
        match self.slots.get_mut(at).map(|slot| &mut slot.what) {
            Some(What::Element(element)) => Ok(element),
            Some(What::Text(_)) => Err(HtmlTreeError::NotAnElement),
            None => Err(HtmlTreeError::NoSuchNode),
        }
    }

    fn add(&mut self, what: What) -> HtmlNode {
        self.slots.push(Slot { parent: None, what });
        HtmlNode(self.slots.len() - 1)
    }

    /// A node and all that is in it, in the order of the document.
    fn inside(&self, top: usize) -> impl Iterator<Item = usize> + '_ {
        let mut left = vec![top];
        std::iter::from_fn(move || {
            let at = left.pop()?;
            left.extend(self.children(HtmlNode(at)).rev().map(|child| child.0));
            Some(at)
        })
    }

    /// Whether `node` can be put in `parent`.
    fn fits(&self, parent: usize, node: usize) -> Result<(), HtmlTreeError> {
        self.slots.get(node).ok_or(HtmlTreeError::NoSuchNode)?;
        self.element(parent)?;
        let mut around = Some(parent);
        while let Some(at) = around {
            if at == node {
                return Err(HtmlTreeError::InsideItself);
            }
            around = self.slots.get(at).and_then(|slot| slot.parent);
        }
        Ok(())
    }

    /// Takes a node from where it is.
    fn take(&mut self, node: usize) {
        if self.root == Some(node) {
            self.root = None;
        }
        let Some(slot) = self.slots.get_mut(node) else {
            return;
        };
        let parent = slot.parent.take();
        if let Some(parent) = parent.and_then(|parent| self.element_mut(parent).ok()) {
            // Beside the last of them is where a tree is mostly built.
            let place = parent.children.iter().rposition(|child| *child == node);
            if let Some(place) = place {
                parent.children.remove(place);
            }
        }
    }

    /// Puts a node that is in no place in an element, before what is `place`th in it.
    fn put(&mut self, parent: usize, place: usize, node: usize) {
        let Ok(element) = self.element_mut(parent) else {
            return;
        };
        let place = place.min(element.children.len());
        element.children.insert(place, node);
        if let Some(slot) = self.slots.get_mut(node) {
            slot.parent = Some(parent);
        }
    }

    /// Puts `node` so many places after `other` in the element that `other` is in.
    fn beside(&mut self, node: usize, other: usize, after: usize) -> Result<(), HtmlTreeError> {
        let there = self.slots.get(other).ok_or(HtmlTreeError::NoSuchNode)?;
        let parent = there.parent.ok_or(HtmlTreeError::NoParent)?;
        self.fits(parent, node)?;
        if node == other {
            return Ok(());
        }
        self.take(node);
        let children = &self.element(parent)?.children;
        let place = children.iter().rposition(|child| *child == other);
        self.put(
            parent,
            place.map_or(usize::MAX, |place| place + after),
            node,
        );
        Ok(())
    }

    /// Writes `top` and what is in it after what is in `dom`, with the node of each
    /// element after those in `nodes`, and says whether an element was too deep to be
    /// one there. What that has in it is in the deepest there is, as
    /// [`xhtml::from_html`] has it.
    fn write(
        &self,
        top: Option<usize>,
        deepest: usize,
        dom: &mut Dom,
        nodes: &mut Vec<HtmlNode>,
    ) -> bool {
        let mut too_deep = false;
        // A node, the element it goes in, and how deep it is.
        let mut left: Vec<(usize, Option<usize>, usize)> =
            top.map(|top| (top, None, 1)).into_iter().collect();
        while let Some((at, parent, depth)) = left.pop() {
            let element = match self.slots.get(at).map(|slot| &slot.what) {
                Some(What::Element(element)) => element,
                Some(What::Text(text)) => {
                    dom.text(parent, text);
                    continue;
                }
                None => continue,
            };
            let children = element.children.iter().rev();
            if depth > deepest {
                too_deep = true;
                left.extend(children.map(|child| (*child, parent, depth)));
                continue;
            }
            let namespace = element.namespace.clone().unwrap_or_else(|| {
                let parent = parent.and_then(|parent| dom.nodes.get(parent));
                Some(xhtml::namespace_at(parent, &element.name).to_owned())
            });
            let (name, attributes) = (element.name.clone(), element.attributes.clone());
            let index = dom.element(parent, name, namespace, attributes);
            nodes.push(HtmlNode(at));
            left.extend(children.map(|child| (*child, Some(index), depth + 1)));
        }
        too_deep
    }

    /// The elements of what is in `top`, and inside `within`, that a selector selects.
    fn selected(
        &self,
        top: Option<usize>,
        within: Option<usize>,
        selector: &str,
    ) -> Result<Vec<HtmlNode>, HtmlTreeError> {
        let limits = CssLimits::DEFAULT;
        let selectors = component_values(tokenize(selector));
        let selectors = parse_list(&selectors, limits.max_selector_parts)
            .map_err(|_| HtmlTreeError::Selector)?;
        let (mut dom, mut nodes) = (Dom::default(), Vec::new());
        self.write(top, usize::MAX, &mut dom, &mut nodes);
        // What is in an element is after it, and before the next that is not.
        let from = within.map_or(0, |within| {
            let place = nodes.iter().position(|node| node.0 == within);
            place.map_or(nodes.len(), |place| place + 1)
        });
        let mut budget = Budget::new(&limits);
        let mut found = Vec::new();
        for (at, node) in nodes.iter().enumerate().skip(from) {
            let around = dom.nodes.get(at).and_then(|node| node.parent);
            if from > 0 && around.is_none_or(|around| around + 1 < from) {
                break;
            }
            for selector in &selectors {
                let selected = matches(selector, &dom.nodes, at, &mut budget);
                if selected.map_err(|_| HtmlTreeError::TooManyMatches)? {
                    found.push(*node);
                    break;
                }
            }
        }
        Ok(found)
    }
}

/// Whether markup can spell an element of this name: it begins with a letter, and is
/// at an end with a space, a `/` or a `>`.
fn names_an_element(name: &str) -> bool {
    let ends = |c: char| c.is_ascii_whitespace() || matches!(c, '\0' | '/' | '>' | '<');
    name.starts_with(|c: char| c.is_ascii_alphabetic()) && !name.contains(ends)
}

/// Whether markup can spell an attribute of this name, which an `=` ends as well.
fn names_an_attribute(name: &str) -> bool {
    let ends =
        |c: char| c.is_ascii_whitespace() || matches!(c, '\0' | '/' | '>' | '<' | '=' | '"' | '\'');
    !name.is_empty() && !name.contains(ends)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `markup` read, and the same tree made anew with every element in its place.
    fn both(markup: &str) -> (HtmlTree, HtmlTree) {
        let read = HtmlTree::read(markup);
        let mut made = HtmlTree::new();
        let (from, to) = (read.root(), made.root());
        let (from, to) = (from.expect("a root"), to.expect("a root"));
        for child in made.children(to).collect::<Vec<_>>() {
            made.remove(child).expect("it is there");
        }
        let mut left = vec![(from, to)];
        while let Some((from, to)) = left.pop() {
            for child in read.children(from) {
                let copy = match (read.name(child), read.text(child)) {
                    (Some(name), None) => made.create_element(name).expect("a name"),
                    (None, Some(text)) => made.create_text(text),
                    other => panic!("neither an element nor a text: {other:?}"),
                };
                if let Ok(element) = read.element(child.0) {
                    for (name, value) in &element.attributes {
                        made.set_attribute(copy, name, value).expect("a name");
                    }
                    left.push((child, copy));
                }
                made.append(to, copy).expect("an element");
            }
        }
        (read, made)
    }

    /// An element is what HTML's parser makes of its name where it stands, a formula's
    /// and a picture's among them.
    #[test]
    fn what_is_made_in_a_place_is_what_is_read_there() {
        for markup in [
            "<p>one <b class=\"a b\" id=c>two</b></p><ul><li>three</ul>",
            "<p dir=auto>\u{5d0} <bdi>a</bdi></p><table><tr><td style=\"width: 9px\">x</table>",
            "<svg><title><b>t</b></title><g><path d=M0,0 /></g><foreignObject><div><svg><g/></svg>\
             <math><mi>x</mi></math></div></foreignObject><mi/><math/></svg>",
            "<math><mi><b>x</b><mglyph/><svg><g/></svg></mi><mrow><mo>+</mo><mn>1</mn><svg/></mrow>\
             <semantics><annotation-xml encoding=Text/HTML><b>x</b><mi>y</mi></annotation-xml>\
             <annotation-xml><apply><svg><g/></svg></apply><svg><g/></svg></annotation-xml>\
             </semantics></math>",
        ] {
            let (read, made) = both(markup);
            assert_eq!(made.dom().nodes, read.dom().nodes, "{markup}");
        }
    }

    /// A tree is what was read into it, and an element that is too deep for the reader
    /// is as the reader has it.
    #[test]
    fn a_tree_that_is_read_is_the_readers() {
        let deep = |many: usize| "<div>a".repeat(many);
        let formula = "<html><body><math><mfrac><mi>x</mi><mn>2</mn></mfrac></math></body></html>";
        for markup in [
            "",
            "<p>a<!-- c -->b<![CDATA[ c ]]>d</p>",
            "<!DOCTYPE html><title>t</title><p>one<br>two",
            formula,
            &deep(200),
            &deep(300),
        ] {
            let limits = Limits::DEFAULT.xml;
            let read = xhtml::read_markup_or_html(markup.as_bytes(), &limits);
            let tree = HtmlTree::read(markup).dom();
            assert_eq!(tree.nodes, read.nodes, "{markup}");
            assert_eq!(tree.root, read.root, "{markup}");
            assert_eq!(tree.warnings, read.warnings, "{markup}");
        }
        // One that is made too deep has its text in the deepest that there may be, the
        // 256th from the root here, as one has that HTML's parser moves so far down.
        let mut tree = HtmlTree::new();
        let body = tree.body().expect("a body");
        tree.set_attribute(body, "class", "x").expect("a name");
        let mut inside = body;
        for _ in 0..300 {
            let next = tree.create_element("div").expect("a name");
            let text = tree.create_text("a");
            tree.append(next, text).expect("an element");
            tree.append(inside, next).expect("an element");
            inside = next;
        }
        let made = tree.dom();
        let (deepest, others) = made.nodes.split_last().expect("elements");
        assert_eq!(others.len(), 256, "a head is beside the 255 that it is in");
        assert_eq!(deepest.children, [Child::Text("a".repeat(47))]);
        assert_eq!(made.defects, [MarkupDefect::TooDeep]);
    }
}
