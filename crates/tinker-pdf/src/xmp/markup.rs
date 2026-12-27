//! A packet as the markup it is: its elements with their names resolved, and where in its
//! text each of them stands.
//!
//! This is where the XML of a packet is read, and nowhere else. What it says as XMP is read
//! from here (`read.rs`), what is copied from one packet to another is, and an edit is made
//! in the text by the places that stand here.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use tinker_pdf_xml::{Error, Event, Limits, Reader, Source};

use super::{XmpName, RDF};

/// The elements of a packet, as far as its text is XML.
#[derive(Debug, Default)]
pub(crate) struct Markup {
    /// The one that is round all the others, where there is any.
    pub(crate) root: Option<Element>,
    /// Why no more of the text is read, where it is not read to its end.
    pub(crate) stop: Option<Stop>,
    /// The prefix that each namespace has where the first name in it is.
    pub(super) prefixes: Vec<(Arc<str>, Arc<str>)>,
}

/// Where the reading of a text ends before the text does.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Stop {
    /// How many bytes of the text stand before it.
    pub(super) at: usize,
    error: Error,
}

impl Stop {
    /// Whether the text only has more in it than the reader of XML goes through of one,
    /// which says nothing against it.
    pub(crate) fn is_a_cap(self) -> bool {
        matches!(
            self.error,
            Error::DepthCap | Error::AttributeCap | Error::NameCap | Error::TokenCap
        )
    }

    /// What is wrong there.
    pub(super) fn reason(self) -> Error {
        self.error
    }
}

/// An element.
#[derive(Debug)]
pub(crate) struct Element {
    pub(crate) name: XmpName,
    pub(crate) attributes: Vec<Attribute>,
    pub(crate) children: Vec<Child>,
    /// Its start tag, in the text.
    pub(super) tag: Range<usize>,
    /// Its end tag, which is empty after the tag of an element that has none, and is not
    /// there where the text is not read as far.
    pub(super) end: Option<Range<usize>>,
}

/// An attribute, a declaration of a namespace being none.
#[derive(Debug)]
pub(crate) struct Attribute {
    pub(crate) name: XmpName,
    pub(crate) value: String,
}

/// What stands in an element.
#[derive(Debug)]
pub(crate) enum Child {
    Element(Box<Element>),
    /// A run of characters, without what stands for them in the text.
    Text(String),
}

impl Element {
    /// Where the element is in the text, where it is there as a whole.
    pub(super) fn span(&self) -> Option<Range<usize>> {
        let end = self.end.as_ref()?;
        Some(self.tag.start..end.end)
    }

    /// The elements in it, those apart that the text breaks off in.
    pub(super) fn elements(&self) -> impl Iterator<Item = &Element> {
        self.children.iter().filter_map(|child| match child {
            Child::Element(element) if element.end.is_some() => Some(&**element),
            _ => None,
        })
    }

    /// Adds every `rdf:RDF` that this is or has in it to `graphs`, none that is in another.
    fn graphs<'e>(&'e self, graphs: &mut Vec<&'e Element>) {
        let name = &self.name;
        if name.local == "RDF" && (*name.namespace == *RDF || *name.prefix == *"rdf") {
            graphs.push(self);
            return;
        }
        for child in &self.children {
            if let Child::Element(element) = child {
                element.graphs(graphs);
            }
        }
    }
}

impl Markup {
    /// The markup of `text`, no character of which is one that XML does not have.
    pub(super) fn of(text: &str, limits: &Limits) -> Markup {
        let mut out = Markup::default();
        let source = match Source::new(text.as_bytes()) {
            Ok(source) => source,
            Err(error) => {
                out.stop = Some(Stop { at: 0, error });
                return out;
            }
        };
        // A mark that is there twice is a character of the text the second time.
        let before = text.len() - source.text().len();
        let mut reader = source.reader(limits);
        let mut names = Names::default();
        let mut open: Vec<Element> = Vec::new();
        loop {
            let from = before + reader.offset();
            let Some(event) = reader.next() else {
                break;
            };
            let to = before + reader.offset();
            match event {
                Err(error) => {
                    out.stop = Some(Stop { at: to, error });
                    break;
                }
                Ok(Event::Start(element)) => {
                    // White space before the root is passed over with it.
                    let from = text.get(from..to).map_or(from, |tag| {
                        from + (tag.len() - tag.trim_ascii_start().len())
                    });
                    let attributes = element.attributes().iter();
                    let attributes = attributes.map(|attribute| Attribute {
                        name: names.name(attribute.name()),
                        value: attribute.value().to_string(),
                    });
                    open.push(Element {
                        attributes: attributes.collect(),
                        name: names.name(element.name()),
                        children: Vec::new(),
                        tag: from..to,
                        end: None,
                    });
                }
                Ok(Event::End(_)) => {
                    if let Some(mut element) = open.pop() {
                        element.end = Some(from..to);
                        out.keep(&mut open, element);
                    }
                }
                Ok(Event::Text(text) | Event::Cdata(text)) => {
                    if let Some(around) = open.last_mut() {
                        around.children.push(Child::Text(text.into_owned()));
                    }
                }
                Ok(Event::Comment(_) | Event::Instruction { .. }) => {}
            }
        }
        while let Some(element) = open.pop() {
            out.keep(&mut open, element);
        }
        out.prefixes = names.prefixes();
        out
    }

    /// Puts `element` where it stands, in the innermost of those that are `open` round it.
    fn keep(&mut self, open: &mut [Element], element: Element) {
        match open.last_mut() {
            Some(around) => around.children.push(Child::Element(Box::new(element))),
            None => self.root = Some(element),
        }
    }

    /// The graphs, which have all that the packet says: every `rdf:RDF`, by the namespace that
    /// is RDF's or the prefix that stands for it. A packet has one (7.1).
    pub(super) fn graphs(&self) -> Vec<&Element> {
        let mut graphs = Vec::new();
        if let Some(root) = &self.root {
            root.graphs(&mut graphs);
        }
        graphs
    }
}

/// The names of one text. What a namespace is called is as long as a file cares to make it
/// and any number of names may be in it, so each has one copy of that, which its names share:
/// two names of a text are in one namespace where that is the same copy.
#[derive(Default)]
struct Names {
    /// The namespaces by their numbers, each with the first prefix that a name in it has.
    namespaces: Vec<Option<(Arc<str>, Arc<str>)>>,
    prefixes: HashMap<String, Arc<str>>,
    none: Arc<str>,
}

impl Names {
    fn name(&mut self, name: &tinker_pdf_xml::Name<'_>) -> XmpName {
        let prefix = self.prefix(name.prefix().unwrap_or_default());
        let namespace = match name.namespace_number().zip(name.namespace()) {
            None => Arc::clone(&self.none),
            Some((number, namespace)) => {
                if self.namespaces.len() <= number {
                    self.namespaces.resize(number + 1, None);
                }
                match self.namespaces.get_mut(number) {
                    Some(Some((namespace, known))) => {
                        if known.is_empty() {
                            *known = Arc::clone(&prefix);
                        }
                        Arc::clone(namespace)
                    }
                    Some(unknown) => {
                        let namespace: Arc<str> = namespace.into();
                        *unknown = Some((Arc::clone(&namespace), Arc::clone(&prefix)));
                        namespace
                    }
                    None => namespace.into(),
                }
            }
        };
        XmpName {
            namespace,
            prefix,
            local: name.local().to_string(),
        }
    }

    fn prefix(&mut self, prefix: &str) -> Arc<str> {
        if prefix.is_empty() {
            return Arc::clone(&self.none);
        }
        if let Some(known) = self.prefixes.get(prefix) {
            return Arc::clone(known);
        }
        let known: Arc<str> = prefix.into();
        self.prefixes.insert(prefix.to_string(), Arc::clone(&known));
        known
    }

    fn prefixes(self) -> Vec<(Arc<str>, Arc<str>)> {
        let named = self.namespaces.into_iter().flatten();
        named.filter(|(_, prefix)| !prefix.is_empty()).collect()
    }
}

/// Goes through `text` as far as the start tag that ends at each of `ends`, in their order,
/// and calls `at` there with what the prefixes stand for in the element that it begins. They
/// are of markup that was read before, within limits that are none past their ceilings.
pub(super) fn at_each(text: &str, ends: &[usize], mut at: impl FnMut(usize, &Reader<'_>)) {
    let Ok(source) = Source::new(text.as_bytes()) else {
        return;
    };
    let before = text.len() - source.text().len();
    let limits = crate::DocumentLimits::ceilings().xml;
    let mut reader = source.reader(&limits);
    let mut ends = ends.iter().copied().peekable();
    while ends.peek().is_some() {
        let Some(Ok(event)) = reader.next() else {
            return;
        };
        if matches!(event, Event::Start(_)) {
            let to = before + reader.offset();
            if let Some(end) = ends.next_if_eq(&to) {
                at(end, &reader);
            }
        }
    }
}
