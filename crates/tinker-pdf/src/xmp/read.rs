//! What the markup of a packet says: the RDF of 7.4 to 7.9, read top down as annex C has it.
//!
//! A value is written in one of seven forms of RDF's property element (C.2.5), of which XMP
//! has four, and in each of those qualifiers can take the place of fields. What XMP has not
//! is read where RDF leaves no doubt of what it says and told of as [`Irregular`], and is
//! told of as [`Unread`] and left out where the model has nothing that would hold it.
//!
//! [`Irregular`]: XmpDefectKind::Irregular
//! [`Unread`]: XmpDefectKind::Unread

use std::collections::HashSet;
use std::ops::Range;
use std::sync::Arc;

use super::markup::{Attribute, Child, Element, Markup};
use super::{
    XmpArrayKind, XmpDefect, XmpDefectKind, XmpEntry, XmpForm, XmpName, XmpValue, RDF, XML,
};

/// The attributes of RDF's that very early packets have without a prefix, which a reader of
/// RDF takes for its own (RDF/XML Syntax, 6.1.4).
const UNPREFIXED: [&str; 5] = ["ID", "about", "resource", "parseType", "type"];

/// How many values stand in one another at most that are read, a property's being the first:
/// a structure in an array in a structure is three of them. XMP has no bound (6.3.1). This is
/// far past what anything is modelled by, and within what a value of the facade may be nested
/// where another language hands one in.
pub(super) const DEEPEST: usize = 60;

/// How many bytes of namespaces are written out for typed nodes of a packet, for each byte of
/// it and for one of any length. The type of a node is its namespace and its name one after
/// the other (7.9.2.5), and a packet may declare a long one once and have any number of nodes
/// in it.
const TYPES_A_BYTE: usize = 16;
const TYPES_IN_ANY: usize = 1 << 20;

/// What is read of a packet.
#[derive(Debug, Default)]
pub(super) struct Graph {
    /// What all of it is about (`rdf:about`).
    pub(super) about: String,
    pub(super) properties: Vec<XmpEntry>,
    /// Where each of them stands.
    pub(super) places: Vec<Place>,
    /// The graph itself.
    pub(super) graph: Option<Stand>,
    /// Where the graph ends, where the text goes on as far.
    pub(super) end: Option<usize>,
    /// The nodes that have the properties.
    pub(super) nodes: Vec<Stand>,
    /// Whether RDF is another namespace than RDF's in it.
    pub(super) is_of_another_rdf: bool,
    pub(super) defects: Vec<XmpDefect>,
    met: HashSet<(XmpDefectKind, String)>,
}

/// Where a property stands.
#[derive(Clone, Debug)]
pub(super) struct Place {
    /// The node it is a property of, by its number.
    pub(super) node: usize,
    /// Its element, and `None` for one that is an attribute of the node.
    pub(super) element: Option<Range<usize>>,
}

/// Where an element is that others are put into: the graph, or a node.
#[derive(Clone, Debug)]
pub(super) struct Stand {
    /// Its start tag.
    pub(super) tag: Range<usize>,
    /// Whether it has no other tag.
    pub(super) is_empty: bool,
    /// The last element in it.
    pub(super) last: Option<Range<usize>>,
}

impl Stand {
    fn of(element: &Element) -> Stand {
        let end = element.end.as_ref();
        Stand {
            tag: element.tag.clone(),
            is_empty: end.is_some_and(Range::is_empty),
            last: element.elements().last().and_then(Element::span),
        }
    }
}

impl Graph {
    pub(super) fn of(markup: &Markup, text: &str) -> Graph {
        let mut out = Graph::default();
        let left = text.len().saturating_mul(TYPES_A_BYTE);
        let mut left = left.saturating_add(TYPES_IN_ANY);
        for graph in markup.graphs() {
            if out.graph.is_none() {
                out.graph = Some(Stand::of(graph));
            } else {
                // 7.1: a packet is one graph. What another says is said all the same.
                let what = qualified(&graph.name);
                out.tell(XmpDefectKind::Irregular, what, graph.tag.start);
            }
            if *graph.name.namespace != *RDF {
                let what = graph.name.namespace.to_string();
                out.tell(XmpDefectKind::OtherRdf, what, graph.tag.start);
                out.is_of_another_rdf = true;
            }
            out.end = graph.end.as_ref().map(|end| end.end);
            let mut reading = Reading {
                text,
                rdf: Arc::clone(&graph.name.namespace),
                left,
                depth: 0,
                out: &mut out,
            };
            reading.graph(graph);
            left = reading.left;
        }
        // 6.1: each name is there once.
        let properties = std::mem::take(&mut out.properties);
        for (again, at) in repeated(&properties) {
            let place = out.places.get(at);
            let at = place.and_then(|place| match &place.element {
                Some(element) => Some(element.start),
                None => out.nodes.get(place.node).map(|node| node.tag.start),
            });
            out.tell(XmpDefectKind::Repeated, again, at.unwrap_or_default());
        }
        out.properties = properties;
        out
    }

    /// Tells of a defect, once of each that a name has.
    pub(super) fn tell(&mut self, kind: XmpDefectKind, what: String, offset: usize) {
        if self.met.insert((kind, what.clone())) {
            self.defects.push(XmpDefect { kind, what, offset });
        }
    }
}

/// How a name is written.
pub(crate) fn qualified(name: &XmpName) -> String {
    match name.prefix.is_empty() {
        true => name.local.clone(),
        false => format!("{}:{}", name.prefix, name.local),
    }
}

/// `rdf:type` or `rdf:value`, whatever prefix the packet has for RDF's.
fn of_rdf(local: &str) -> XmpName {
    XmpName {
        namespace: RDF.into(),
        prefix: "rdf".into(),
        local: local.to_string(),
    }
}

/// What the attributes of an element say.
#[derive(Default)]
struct Said {
    /// `xml:lang`.
    language: Option<String>,
    /// `rdf:resource`.
    resource: Option<String>,
    /// `rdf:parseType`.
    parsed_as: Option<String>,
    /// Those that are properties, `rdf:value` and `rdf:type` among them.
    entries: Vec<XmpEntry>,
}

struct Reading<'t> {
    text: &'t str,
    /// The namespace that is RDF's in this packet.
    rdf: Arc<str>,
    /// How many bytes of namespaces are still written out for typed nodes.
    left: usize,
    /// How many values the one that is read stands in.
    depth: usize,
    out: &'t mut Graph,
}

impl Reading<'_> {
    /// What `name` is in RDF's vocabulary, where it is in that.
    fn rdf<'n>(&self, name: &'n XmpName) -> Option<&'n str> {
        let is_its = Arc::ptr_eq(&name.namespace, &self.rdf) || *name.namespace == *RDF;
        is_its.then_some(&*name.local)
    }

    fn tell(&mut self, kind: XmpDefectKind, what: impl Into<String>, at: &Element) {
        self.out.tell(kind, what.into(), at.tag.start);
    }

    /// Tells of `text` where only elements may stand (7.2), which says nothing.
    fn stray(&mut self, text: &str, around: &Element) {
        if !text.trim_ascii().is_empty() {
            self.tell(XmpDefectKind::Unread, "text", around);
        }
    }

    /// 7.4: the graph is `rdf:Description` elements and nothing else.
    fn graph(&mut self, graph: &Element) {
        for attribute in &graph.attributes {
            self.tell(XmpDefectKind::Unread, qualified(&attribute.name), graph);
        }
        for child in &graph.children {
            match child {
                Child::Text(text) => self.stray(text, graph),
                Child::Element(node) if self.rdf(&node.name) == Some("Description") => {
                    self.node(node);
                }
                // 7.9.2.5: no typed node stands at the top.
                Child::Element(node) => {
                    self.tell(XmpDefectKind::Unread, qualified(&node.name), node);
                }
            }
        }
    }

    /// A node of the graph: its attributes and its elements are properties of the packet.
    fn node(&mut self, node: &Element) {
        let at = self.out.nodes.len();
        self.out.nodes.push(Stand::of(node));
        for attribute in &node.attributes {
            if let Some("about") = self.vocabulary(attribute, node) {
                self.about(&attribute.value, node);
                continue;
            }
            if *attribute.name.namespace == *XML {
                if attribute.name.local == "lang" {
                    self.tell(XmpDefectKind::Unread, "xml:lang", node);
                }
                continue;
            }
            let mut said = Said::default();
            self.attribute(attribute, node, &mut said);
            for entry in said.entries {
                // 7.8 has `rdf:value` for a value with qualifiers, and the packet is none.
                if self.rdf(&entry.name) == Some("value") {
                    self.tell(XmpDefectKind::Unread, qualified(&entry.name), node);
                    continue;
                }
                self.out.properties.push(entry);
                self.out.places.push(Place {
                    node: at,
                    element: None,
                });
            }
            if said.resource.is_some() || said.parsed_as.is_some() {
                self.tell(XmpDefectKind::Unread, qualified(&attribute.name), node);
            }
        }
        for child in &node.children {
            let property = match child {
                Child::Text(text) => {
                    self.stray(text, node);
                    continue;
                }
                Child::Element(property) => property,
            };
            // One that the text breaks off in is not read.
            let Some(span) = property.span() else {
                continue;
            };
            if self.rdf(&property.name) == Some("value") {
                self.tell(XmpDefectKind::Unread, qualified(&property.name), property);
                continue;
            }
            if let Some(entry) = self.entry(property) {
                self.out.properties.push(entry);
                self.out.places.push(Place {
                    node: at,
                    element: Some(span),
                });
            }
        }
    }

    /// 7.4: every node is about one resource, those that do not say of which among them.
    fn about(&mut self, about: &str, node: &Element) {
        if about.is_empty() || about == self.out.about {
            return;
        }
        match self.out.about.is_empty() {
            true => self.out.about = about.to_string(),
            false => self.tell(XmpDefectKind::OtherResource, about, node),
        }
    }

    /// What `attribute` is in RDF's vocabulary.
    fn vocabulary<'a>(&mut self, attribute: &'a Attribute, at: &Element) -> Option<&'a str> {
        let name = &attribute.name;
        if name.namespace.is_empty() && UNPREFIXED.contains(&&*name.local) {
            self.tell(XmpDefectKind::Irregular, name.local.clone(), at);
            return Some(&name.local);
        }
        self.rdf(name)
    }

    /// Adds what `attribute` of `at` says to `said`.
    fn attribute(&mut self, attribute: &Attribute, at: &Element, said: &mut Said) {
        let (name, value) = (&attribute.name, attribute.value.clone());
        if *name.namespace == *XML {
            // The others say how the characters of the element are taken, which is no more
            // than XML's.
            if name.local == "lang" {
                said.language = Some(value);
            }
            return;
        }
        match self.vocabulary(attribute, at) {
            Some("resource") => said.resource = Some(value),
            Some("parseType") => said.parsed_as = Some(value),
            Some("value") => said.entries.push(XmpEntry {
                name: of_rdf("value"),
                value: XmpValue::text(&value),
            }),
            Some("type") => said.entries.push(XmpEntry {
                name: of_rdf("type"),
                value: XmpValue::uri(&value),
            }),
            // `rdf:ID`, `rdf:nodeID`, `rdf:datatype`, `rdf:about` where no node of the graph
            // is, and whatever is no attribute of RDF's; and one without a prefix.
            Some(_) => self.tell(XmpDefectKind::Unread, qualified(name), at),
            None if name.namespace.is_empty() => {
                self.tell(XmpDefectKind::Unread, qualified(name), at);
            }
            None => said.entries.push(XmpEntry {
                name: name.clone(),
                value: XmpValue::text(&value),
            }),
        }
    }

    /// The property, field or qualifier that `element` is, where it is one.
    fn entry(&mut self, element: &Element) -> Option<XmpEntry> {
        let name = match self.rdf(&element.name) {
            // 6.2: XMP has these two of RDF's names and no other.
            Some(local @ ("type" | "value")) => of_rdf(local),
            Some(_) => {
                self.tell(XmpDefectKind::Unread, qualified(&element.name), element);
                return None;
            }
            None => {
                if element.name.namespace.is_empty() || *element.name.namespace == *XML {
                    self.tell(XmpDefectKind::Irregular, qualified(&element.name), element);
                }
                element.name.clone()
            }
        };
        let value = self.value(element);
        Some(XmpEntry { name, value })
    }

    /// What the element of a property says, of a field, an item or a qualifier (7.2.14 of
    /// RDF/XML's grammar, `propertyElt`): C.2.5 tells which of its forms it is of.
    fn value(&mut self, element: &Element) -> XmpValue {
        if self.depth == DEEPEST {
            self.tell(XmpDefectKind::Unread, qualified(&element.name), element);
            return XmpValue::default();
        }
        self.depth += 1;
        let mut said = Said::default();
        for attribute in &element.attributes {
            self.attribute(attribute, element, &mut said);
        }
        let value = match said.parsed_as.take() {
            Some(parsed_as) => self.parsed_as(&parsed_as, element, said),
            None if element.elements().next().is_some() => self.of_a_node(element, said),
            None => self.of_text(element, said),
        };
        self.depth -= 1;
        value
    }

    /// `entries` as the qualifiers of a value that is said already: `rdf:value` is none.
    fn qualifiers(&mut self, mut entries: Vec<XmpEntry>, at: &Element) -> Vec<XmpEntry> {
        let count = entries.len();
        entries.retain(|entry| !entry.name.is_of_rdf("value"));
        if entries.len() < count {
            self.tell(XmpDefectKind::Unread, "rdf:value", at);
        }
        self.repeated(&entries, at);
        entries
    }

    /// C.2.8 to C.2.11: an element with `rdf:parseType`. What is one that is parsed as a
    /// resource is the fields or the qualifiers of its value; of the others, which XMP does
    /// not have, the markup is the text.
    fn parsed_as(&mut self, parsed_as: &str, element: &Element, said: Said) -> XmpValue {
        if said.resource.is_some() {
            self.tell(XmpDefectKind::Unread, "rdf:resource", element);
        }
        if parsed_as != "Resource" {
            self.tell(XmpDefectKind::Irregular, "rdf:parseType", element);
            let end = element
                .end
                .as_ref()
                .map_or(element.tag.end, |end| end.start);
            let markup = self.text.get(element.tag.end..end).unwrap_or_default();
            return XmpValue {
                form: XmpForm::Text(markup.to_string()),
                language: said.language,
                qualifiers: self.qualifiers(said.entries, element),
            };
        }
        if !said.entries.is_empty() {
            // 7.9.2.4: fields that are attributes stand by themselves.
            self.tell(XmpDefectKind::Irregular, "rdf:parseType", element);
        }
        let mut entries = said.entries;
        self.fields(element, &mut entries);
        self.described(entries, said.language, element)
    }

    /// C.2.6: an element with a node in it, which is an array or has the fields or the
    /// qualifiers of the value.
    fn of_a_node(&mut self, element: &Element, said: Said) -> XmpValue {
        for child in &element.children {
            if let Child::Text(text) = child {
                self.stray(text, element);
            }
        }
        let mut nodes = element.elements();
        let node = nodes.next();
        for other in nodes {
            self.tell(XmpDefectKind::Unread, qualified(&other.name), other);
        }
        if said.resource.is_some() {
            // C.2.12: such an element has nothing in it, and this one has a value there.
            self.tell(XmpDefectKind::Unread, "rdf:resource", element);
        }
        let mut value = match node {
            Some(node) => self.node_value(node, said.language),
            None => XmpValue::default(),
        };
        if !said.entries.is_empty() {
            self.tell(XmpDefectKind::Irregular, qualified(&element.name), element);
            let mut qualifiers = std::mem::take(&mut value.qualifiers);
            qualifiers.extend(said.entries);
            value.qualifiers = self.qualifiers(qualifiers, element);
        }
        value
    }

    /// C.2.3: a node that is no property's own, with the `language` that its property has.
    fn node_value(&mut self, node: &Element, language: Option<String>) -> XmpValue {
        let array = match self.rdf(&node.name) {
            Some("Bag") => Some(XmpArrayKind::Bag),
            Some("Seq") => Some(XmpArrayKind::Seq),
            Some("Alt") => Some(XmpArrayKind::Alt),
            _ => None,
        };
        if let Some(kind) = array {
            for attribute in &node.attributes {
                self.tell(XmpDefectKind::Unread, qualified(&attribute.name), node);
            }
            return XmpValue {
                form: XmpForm::Array {
                    kind,
                    items: self.items(node),
                },
                language,
                qualifiers: Vec::new(),
            };
        }
        let mut said = Said::default();
        for attribute in &node.attributes {
            self.attribute(attribute, node, &mut said);
        }
        if said.language.is_some() {
            self.tell(XmpDefectKind::Unread, "xml:lang", node);
        }
        if said.resource.is_some() || said.parsed_as.is_some() {
            self.tell(XmpDefectKind::Unread, qualified(&node.name), node);
        }
        let mut entries = said.entries;
        self.fields(node, &mut entries);
        let mut value = self.described(entries, language, node);
        match self.rdf(&node.name) {
            Some("Description") => {}
            // `rdf:li` without an array round it, and other words of RDF's.
            Some(_) => self.tell(XmpDefectKind::Unread, qualified(&node.name), node),
            // 7.9.2.5: a typed node is a node whose type qualifies the value.
            None => {
                let name = &node.name;
                let room = name.namespace.len() + name.local.len();
                match self.left.checked_sub(room) {
                    Some(left) => {
                        self.left = left;
                        value.qualifiers.push(XmpEntry {
                            name: of_rdf("type"),
                            value: XmpValue::uri(&format!("{}{}", name.namespace, name.local)),
                        });
                    }
                    None => self.tell(XmpDefectKind::Unread, qualified(name), node),
                }
            }
        }
        value
    }

    /// 7.7: the items of an array.
    fn items(&mut self, array: &Element) -> Vec<XmpValue> {
        let mut items = Vec::new();
        for child in &array.children {
            let item = match child {
                Child::Text(text) => {
                    self.stray(text, array);
                    continue;
                }
                Child::Element(item) if item.end.is_some() => item,
                Child::Element(_) => continue,
            };
            match self.rdf(&item.name) {
                Some("li") => {}
                // 7.9.3.3: `rdf:_1`, `rdf:_2` and so on, which are RDF's names of the places.
                Some(local) if is_a_place(local) => {
                    self.tell(XmpDefectKind::Irregular, qualified(&item.name), item);
                }
                _ => {
                    self.tell(XmpDefectKind::Unread, qualified(&item.name), item);
                    continue;
                }
            }
            items.push(self.value(item));
        }
        items
    }

    /// The elements in `node` as fields, or as the parts of a value with qualifiers.
    fn fields(&mut self, node: &Element, entries: &mut Vec<XmpEntry>) {
        for child in &node.children {
            match child {
                Child::Text(text) => self.stray(text, node),
                Child::Element(field) if field.end.is_some() => entries.extend(self.entry(field)),
                Child::Element(_) => {}
            }
        }
    }

    /// What `entries` are of: a structure, or where `rdf:value` is among them, the value
    /// that this is, with the others for its qualifiers (7.8).
    fn described(
        &mut self,
        mut entries: Vec<XmpEntry>,
        language: Option<String>,
        at: &Element,
    ) -> XmpValue {
        let is_value = |entry: &XmpEntry| entry.name.is_of_rdf("value");
        let Some(value) = entries.iter().position(is_value) else {
            self.repeated(&entries, at);
            return XmpValue {
                form: XmpForm::Structure(entries),
                language,
                qualifiers: Vec::new(),
            };
        };
        let XmpEntry { mut value, .. } = entries.remove(value);
        if value.language.is_some() || !value.qualifiers.is_empty() {
            // 7.8: neither stands on `rdf:value`, and what they say is of the same value.
            self.tell(XmpDefectKind::Irregular, "rdf:value", at);
        }
        value.language = language.or(value.language);
        value.qualifiers.append(&mut entries);
        value.qualifiers = self.qualifiers(std::mem::take(&mut value.qualifiers), at);
        value
    }

    /// C.2.7 and C.2.12: an element without elements, which has a text, or says all in its
    /// attributes.
    fn of_text(&mut self, element: &Element, said: Said) -> XmpValue {
        let mut text = String::new();
        for child in &element.children {
            if let Child::Text(run) = child {
                text.push_str(run);
            }
        }
        let is_value = |entry: &XmpEntry| entry.name.is_of_rdf("value");
        let mut entries = said.entries;
        let form = if !text.trim_ascii().is_empty() {
            // C.2.7: the attributes of an element with a text qualify it. RDF has none there,
            // and no element with a text says its value in an attribute.
            if entries.iter().any(|entry| !is_value(entry)) {
                self.tell(XmpDefectKind::Irregular, qualified(&element.name), element);
            }
            if said.resource.is_some() {
                self.tell(XmpDefectKind::Unread, "rdf:resource", element);
            }
            XmpForm::Text(text)
        } else if let Some(at) = entries.iter().position(is_value) {
            // The rules of C.2.12, in the order they are to be asked in.
            if said.resource.is_some() {
                self.tell(XmpDefectKind::Unread, "rdf:resource", element);
            }
            entries.remove(at).value.form
        } else if let Some(resource) = said.resource {
            XmpForm::Uri(resource)
        } else if entries.is_empty() {
            XmpForm::Text(text)
        } else {
            self.repeated(&entries, element);
            XmpForm::Structure(std::mem::take(&mut entries))
        };
        XmpValue {
            form,
            language: said.language,
            qualifiers: self.qualifiers(entries, element),
        }
    }

    /// Tells of each name that `entries` have twice, which are each of one name (6.3.3 and
    /// 6.4).
    fn repeated(&mut self, entries: &[XmpEntry], at: &Element) {
        for (again, _) in repeated(entries) {
            self.tell(XmpDefectKind::Repeated, again, at);
        }
    }
}

/// The names that `entries` have again, and which of them have them.
fn repeated(entries: &[XmpEntry]) -> Vec<(String, usize)> {
    let mut out = Vec::new();
    if entries.len() < 2 {
        return out;
    }
    // The names of a packet are in one namespace where they share the one copy of it.
    let mut met = HashSet::with_capacity(entries.len());
    for (at, entry) in entries.iter().enumerate() {
        let namespace = match entry.name.is_of_rdf(&entry.name.local) {
            true => 0,
            false => entry.name.namespace.as_ptr() as usize,
        };
        if !met.insert((namespace, &*entry.name.local)) {
            out.push((qualified(&entry.name), at));
        }
    }
    out
}

/// Whether `local` is the name of a place in an array: `_1`, `_2` and so on.
fn is_a_place(local: &str) -> bool {
    let number = local.strip_prefix('_').unwrap_or_default();
    !number.is_empty() && number.bytes().all(|digit| digit.is_ascii_digit())
}
