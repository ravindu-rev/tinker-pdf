//! A packet, written (clause 7): what was read with the edits in it, or all of it anew.
//!
//! An element is written on one line, so that no value has white space that is the layout's:
//! a structure with `rdf:parseType="Resource"` (7.9.2.3), and so is a value with qualifiers.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use tinker_pdf_xml::{is_char, is_ncname, Reader, XMLNS_NAMESPACE};

use super::markup::at_each;
use super::read::{Place, Stand, DEEPEST};
use super::{
    Reading, XmpArrayKind, XmpEntry, XmpError, XmpForm, XmpName, XmpPacket, XmpValue, RDF, XML,
};

/// What stands before the nodes of a packet that is written anew, and after them (7.3).
pub(crate) const HEAD: &str = "<?xpacket begin=\"\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n\
     <x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\n\
     <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n";
pub(crate) const TAIL: &str = "</rdf:RDF>\n</x:xmpmeta>\n<?xpacket end=\"w\"?>";

/// The prefixes that the namespaces are known by which are of fields and qualifiers alone: those
/// of the structures of 8.2.2.9 and of clause 1.2 of *XMP Specification Part 2*. The schemas'
/// own are where the schemas are.
const KNOWN: [(&str, &str); 9] = [
    ("http://ns.adobe.com/xap/1.0/g/", "xmpG"),
    ("http://ns.adobe.com/xap/1.0/g/img/", "xmpGImg"),
    ("http://ns.adobe.com/xap/1.0/sType/Dimensions#", "stDim"),
    ("http://ns.adobe.com/xap/1.0/sType/Font#", "stFnt"),
    ("http://ns.adobe.com/xap/1.0/sType/Job#", "stJob"),
    ("http://ns.adobe.com/xap/1.0/sType/ResourceEvent#", "stEvt"),
    ("http://ns.adobe.com/xap/1.0/sType/ResourceRef#", "stRef"),
    ("http://ns.adobe.com/xap/1.0/sType/Version#", "stVer"),
    (RDF, "rdf"),
];

fn known_prefix(namespace: &str) -> Option<&'static str> {
    let its = KNOWN.iter().find(|(known, _)| *known == namespace);
    let its = its.map(|(_, prefix)| *prefix);
    its.or_else(|| crate::pdfa::prefix_of(namespace))
        .or_else(|| crate::pdfua::prefix_of(namespace))
}

/// How much white space a writer has left for edits at the least: that of a line, of which
/// 7.2 says how long it is there. What is shorter is how the packet is laid out.
const ROOM: usize = 100;

/// How many namespaces an element declares for all that is in it. Each is an attribute, and a
/// reader takes no more of them than so many.
const DECLARED_TOGETHER: usize = 100;

/// Whether `value` can be a property that is called `name`, or a field, an item or a
/// qualifier that is.
pub(super) fn check(name: &XmpName, value: &XmpValue) -> Result<(), XmpError> {
    check_name(name)?;
    check_value(name, value, 1)
}

fn check_name(name: &XmpName) -> Result<(), XmpError> {
    let called = || name.to_string();
    if name.namespace.is_empty() {
        return Err(XmpError::NoNamespace { name: called() });
    }
    if !is_ncname(&name.local) {
        return Err(XmpError::BadName { name: called() });
    }
    characters(&name.namespace, &name.local)?;
    let is_its_own = matches!(&*name.namespace, XML | XMLNS_NAMESPACE)
        || (*name.namespace == *RDF && name.local != "type");
    match is_its_own {
        true => Err(XmpError::ReservedName { name: called() }),
        false => Ok(()),
    }
}

/// `depth` is how many values this one stands in, with itself.
fn check_value(name: &XmpName, value: &XmpValue, depth: usize) -> Result<(), XmpError> {
    // A value with qualifiers is read as one of the values of a structure.
    let depth = depth + usize::from(!value.qualifiers.is_empty());
    if depth > DEEPEST {
        let name = name.to_string();
        return Err(XmpError::TooDeep { name });
    }
    if let Some(language) = value.language.as_ref().filter(|tag| !is_language(tag)) {
        let language = language.clone();
        return Err(XmpError::BadLanguage { language });
    }
    match &value.form {
        XmpForm::Text(text) | XmpForm::Uri(text) => characters(text, &name.to_string())?,
        XmpForm::Structure(fields) => check_entries(fields, depth)?,
        XmpForm::Array { items, .. } => {
            let mut items = items.iter();
            items.try_for_each(|item| check_value(name, item, depth + 1))?;
        }
    }
    check_entries(&value.qualifiers, depth)
}

fn check_entries(entries: &[XmpEntry], depth: usize) -> Result<(), XmpError> {
    let mut met = HashSet::with_capacity(entries.len());
    for entry in entries {
        check_name(&entry.name)?;
        if !met.insert((&*entry.name.namespace, &*entry.name.local)) {
            let name = entry.name.to_string();
            return Err(XmpError::Repeated { name });
        }
        check_value(&entry.name, &entry.value, depth + 1)?;
    }
    Ok(())
}

/// Whether XML has every character of `text`, which is what `name` says.
pub(super) fn characters(text: &str, name: &str) -> Result<(), XmpError> {
    match text.chars().find(|c| !is_char(*c)) {
        None => Ok(()),
        Some(character) => Err(XmpError::BadCharacter {
            name: name.to_string(),
            character,
        }),
    }
}

/// Whether `tag` is a language tag as RFC 3066 has them (6.4): runs of one to eight letters
/// or digits with a hyphen between them, the first of letters alone.
fn is_language(tag: &str) -> bool {
    let is_run = |run: &str| {
        let is_long = (1..=8).contains(&run.len());
        is_long && run.bytes().all(|b| b.is_ascii_alphanumeric())
    };
    let first = tag.split('-').next().unwrap_or_default();
    tag.split('-').all(is_run) && first.bytes().all(|b| b.is_ascii_alphabetic())
}

/// `text` as character data, or as the value of an attribute, whose white space a reader would
/// take for spaces (XML 1.0, 3.3.3).
pub(crate) fn escaped(out: &mut String, text: &str, is_attribute: bool) {
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' if is_attribute => out.push_str("&quot;"),
            '\n' | '\t' if is_attribute => out.push_str(&format!("&#{};", u32::from(ch))),
            '\r' => out.push_str("&#13;"),
            _ => out.push(ch),
        }
    }
}

/// Declares that `prefix` stands for `namespace`, in the start tag that `out` ends in.
pub(crate) fn declaration(out: &mut String, prefix: &str, namespace: &str) {
    out.push_str(" xmlns");
    if !prefix.is_empty() {
        out.push(':');
        out.push_str(prefix);
    }
    out.push_str("=\"");
    escaped(out, namespace, true);
    out.push('"');
}

fn attribute(out: &mut String, name: &str, value: &str) {
    out.push(' ');
    out.push_str(name);
    out.push_str("=\"");
    escaped(out, value, true);
    out.push('"');
}

/// What the prefixes stand for round an element that is written.
trait Around {
    fn stands_for(&self, prefix: &str, namespace: &str) -> bool;
    /// One that stands for `namespace`.
    fn prefix_of(&self, namespace: &str) -> Option<&str>;
}

/// Where the reader is in a packet that is there.
impl Around for Reader<'_> {
    fn stands_for(&self, prefix: &str, namespace: &str) -> bool {
        self.bound(prefix) == Some(namespace)
    }

    fn prefix_of(&self, namespace: &str) -> Option<&str> {
        Reader::prefix_of(self, namespace)
    }
}

/// What stands round it, and in there this prefix for RDF.
struct Rdf<'a> {
    around: Option<&'a dyn Around>,
    prefix: &'a str,
}

impl Around for Rdf<'_> {
    fn stands_for(&self, prefix: &str, namespace: &str) -> bool {
        match prefix == self.prefix {
            true => namespace == RDF,
            false => self
                .around
                .is_some_and(|it| it.stands_for(prefix, namespace)),
        }
    }

    fn prefix_of(&self, namespace: &str) -> Option<&str> {
        if namespace == RDF {
            return Some(self.prefix);
        }
        let its = self.around.and_then(|around| around.prefix_of(namespace));
        its.filter(|prefix| *prefix != self.prefix)
    }
}

/// The namespaces of an element that is written, and of all that is in it, each with one
/// prefix in the whole of it.
struct Names<'w> {
    /// The prefixes of the packet, by their namespaces.
    known: &'w HashMap<&'w str, &'w str>,
    around: &'w dyn Around,
    /// The prefixes given so far, in their order, with what each stands for.
    given: Vec<(String, Arc<str>)>,
    taken: HashSet<String>,
    /// Which of them a namespace has, by what it is called, and by the copy of that, which
    /// any number of names share.
    by_name: HashMap<Arc<str>, usize>,
    by_copy: HashMap<usize, usize>,
    /// Whether each element declares its own.
    is_apart: bool,
}

impl<'w> Names<'w> {
    fn new(known: &'w HashMap<&'w str, &'w str>, around: &'w dyn Around) -> Names<'w> {
        Names {
            known,
            around,
            given: Vec::new(),
            taken: HashSet::new(),
            by_name: HashMap::new(),
            by_copy: HashMap::new(),
            is_apart: false,
        }
    }

    /// The name of `name` with its prefix.
    fn of(&mut self, name: &XmpName) -> String {
        match &*name.namespace {
            "" => name.local.clone(),
            XML => format!("xml:{}", name.local),
            _ => {
                let at = self.prefix(&name.namespace, &name.prefix);
                let prefix = self.given.get(at).map_or("", |(prefix, _)| prefix);
                format!("{prefix}:{}", name.local)
            }
        }
    }

    fn rdf(&mut self, local: &str) -> String {
        self.of(&XmpName::new(RDF, local))
    }

    /// Which of the prefixes `namespace` has: the one that is `asked` for it, one that stands
    /// for it already, the packet's, the one that it is known by, or one that says nothing.
    fn prefix(&mut self, namespace: &Arc<str>, asked: &str) -> usize {
        let copy = namespace.as_ptr() as usize;
        if let Some(at) = self.by_copy.get(&copy) {
            return *at;
        }
        let at = match self.by_name.get(&**namespace) {
            Some(at) => *at,
            None => {
                let around = self.around.prefix_of(namespace);
                let its = self.known.get(&**namespace).copied();
                let candidates = [Some(asked), around, its, known_prefix(namespace)];
                let prefix = candidates.into_iter().flatten().find(|prefix| {
                    let is_xmls = prefix
                        .get(..3)
                        .is_some_and(|p| p.eq_ignore_ascii_case("xml"));
                    // Namespaces §3: those that begin so are XML's.
                    is_ncname(prefix) && !is_xmls && !self.taken.contains(*prefix)
                });
                let mut number = self.given.len();
                let prefix = prefix.map(str::to_string).unwrap_or_else(|| loop {
                    number += 1;
                    let prefix = format!("ns{number}");
                    if !self.taken.contains(&prefix) {
                        break prefix;
                    }
                });
                self.taken.insert(prefix.clone());
                self.given.push((prefix, Arc::clone(namespace)));
                self.by_name
                    .insert(Arc::clone(namespace), self.given.len() - 1);
                self.given.len() - 1
            }
        };
        // `rdf`'s own names are made for the asking, and their copy is gone with them.
        if **namespace != *RDF {
            self.by_copy.insert(copy, at);
        }
        at
    }

    /// The declarations of all of them that do not stand round the element.
    fn declared(&self) -> String {
        let mut out = String::new();
        for (prefix, namespace) in &self.given {
            if !self.around.stands_for(prefix, namespace) {
                declaration(&mut out, prefix, namespace);
            }
        }
        out
    }

    /// Declares the namespace of `name` where it stands, where each element declares its own.
    fn declare_apart(&mut self, out: &mut String, name: &XmpName) {
        if !self.is_apart || name.namespace.is_empty() || *name.namespace == *XML {
            return;
        }
        let at = self.prefix(&name.namespace, &name.prefix);
        if let Some((prefix, namespace)) = self.given.get(at) {
            if !self.around.stands_for(prefix, namespace) {
                declaration(out, prefix, namespace);
            }
        }
    }

    /// Writes `value` as the element `name`, which is called `called`, and says where in its
    /// start tag its declarations go.
    fn element(&mut self, out: &mut String, name: &XmpName, value: &XmpValue) -> usize {
        let called = self.of(name);
        out.push('<');
        out.push_str(&called);
        let at = out.len();
        self.declare_apart(out, name);
        if let Some(language) = &value.language {
            attribute(out, "xml:lang", language);
        }
        if value.qualifiers.is_empty() {
            self.form(out, &called, &value.form);
            return at;
        }
        // 7.8: the value and what qualifies it, beside one another in a structure.
        self.resource(out);
        let rdf = self.rdf("value");
        out.push('<');
        out.push_str(&rdf);
        self.form(out, &rdf, &value.form);
        for qualifier in &value.qualifiers {
            self.element(out, &qualifier.name, &qualifier.value);
        }
        close(out, &called);
        at
    }

    /// Ends the start tag that `out` ends in as that of an element which is a resource.
    fn resource(&mut self, out: &mut String) {
        attribute(out, &self.rdf("parseType"), "Resource");
        out.push('>');
    }

    /// Writes `form` and the end of the element `called` whose start tag `out` ends in.
    fn form(&mut self, out: &mut String, called: &str, form: &XmpForm) {
        match form {
            XmpForm::Text(text) => {
                out.push('>');
                escaped(out, text, false);
            }
            XmpForm::Uri(uri) => {
                attribute(out, &self.rdf("resource"), uri);
                out.push_str("/>");
                return;
            }
            XmpForm::Structure(fields) => {
                self.resource(out);
                for field in fields {
                    self.element(out, &field.name, &field.value);
                }
            }
            XmpForm::Array { kind, items } => {
                let array = self.rdf(match kind {
                    XmpArrayKind::Bag => "Bag",
                    XmpArrayKind::Seq => "Seq",
                    XmpArrayKind::Alt => "Alt",
                });
                let item = XmpName::new(RDF, "li");
                out.push_str("><");
                out.push_str(&array);
                out.push('>');
                for value in items {
                    self.element(out, &item, value);
                }
                close(out, &array);
            }
        }
        close(out, called);
    }

    /// `entry` as an element that says all of its namespaces which are not said round it.
    fn whole(&mut self, entry: &XmpEntry) -> String {
        let mut out = String::new();
        let at = self.element(&mut out, &entry.name, &entry.value);
        if self.given.len() <= DECLARED_TOGETHER {
            out.insert_str(at, &self.declared());
            return out;
        }
        // Each of the elements in it says its own, and this one RDF's, which is all of theirs.
        self.is_apart = true;
        out.clear();
        let at = self.element(&mut out, &entry.name, &entry.value);
        let rdf = self.prefix(&RDF.into(), "");
        if let Some((prefix, _)) = self.given.get(rdf) {
            if *entry.name.namespace != *RDF && !self.around.stands_for(prefix, RDF) {
                let mut declared = String::new();
                declaration(&mut declared, prefix, RDF);
                out.insert_str(at, &declared);
            }
        }
        out
    }
}

fn close(out: &mut String, called: &str) {
    out.push_str("</");
    out.push_str(called);
    out.push('>');
}

/// `packet` as bytes, in the encoding that it was read in.
pub(super) fn bytes(packet: &XmpPacket) -> Vec<u8> {
    let read = packet.read.as_deref();
    let mut known = HashMap::new();
    for (namespace, prefix) in read.map_or(&[][..], |read| &read.prefixes) {
        known.entry(&**namespace).or_insert(&**prefix);
    }
    let edited = read.and_then(|read| edited(packet, read, &known));
    let text = edited.unwrap_or_else(|| anew(packet, &known));
    let encoding = read.map(|read| read.encoding).unwrap_or_default();
    encoding.bytes(&text)
}

/// The packet as a new one: a node for each namespace that has properties in it, in the order
/// of the first of each (7.4).
fn anew(packet: &XmpPacket, known: &HashMap<&str, &str>) -> String {
    let mut nodes: Vec<Vec<&XmpEntry>> = Vec::new();
    let mut by_name: HashMap<&str, usize> = HashMap::new();
    let mut by_copy: HashMap<usize, usize> = HashMap::new();
    for property in &packet.properties {
        let namespace = &property.name.namespace;
        let at = *by_copy
            .entry(namespace.as_ptr() as usize)
            .or_insert_with(|| {
                *by_name.entry(namespace).or_insert_with(|| {
                    nodes.push(Vec::new());
                    nodes.len() - 1
                })
            });
        if let Some(node) = nodes.get_mut(at) {
            node.push(property);
        }
    }
    if nodes.is_empty() && !packet.about.is_empty() {
        nodes.push(Vec::new());
    }
    let around = Rdf {
        around: None,
        prefix: "rdf",
    };
    let mut out = HEAD.to_string();
    for node in &nodes {
        out.push_str(&new_node(&packet.about, node, "\n", known, &around));
        out.push('\n');
    }
    out.push_str(TAIL);
    out
}

/// A node that is about `about` and has `properties`, each after `lead`.
fn new_node(
    about: &str,
    properties: &[&XmpEntry],
    lead: &str,
    known: &HashMap<&str, &str>,
    around: &dyn Around,
) -> String {
    let mut names = Names::new(known, around);
    let called = names.rdf("Description");
    let said = names.rdf("about");
    let mut body = String::new();
    for property in properties {
        body.push_str(lead);
        names.element(&mut body, &property.name, &property.value);
    }
    let mut declared = names.declared();
    if names.given.len() > DECLARED_TOGETHER {
        // The node says RDF's alone, and each of its properties its own.
        let mut own = Names::new(known, around);
        let its = own.rdf("Description");
        declared = own.declared();
        let around = Rdf {
            around: Some(around),
            prefix: its.strip_suffix(":Description").unwrap_or_default(),
        };
        body.clear();
        for property in properties {
            body.push_str(lead);
            body.push_str(&Names::new(known, &around).whole(property));
        }
    }
    let mut out = format!("<{called}");
    attribute(&mut out, &said, about);
    out.push_str(&declared);
    out.push('>');
    out.push_str(&body);
    out.push_str(lead);
    close(&mut out, &called);
    out
}

/// What is to be done in one node.
#[derive(Default)]
struct Edits<'p> {
    /// The properties that are taken out.
    gone: Vec<(&'p XmpName, &'p Place)>,
    /// Those that say something else.
    changed: Vec<(&'p XmpEntry, &'p Place)>,
    /// Those that are put in.
    added: Vec<&'p XmpEntry>,
}

/// Text in place of what stands somewhere.
struct Splice {
    at: Range<usize>,
    with: String,
}

/// What was read with the edits in it. `None` where that would be no packet: one that has no
/// graph, or is no XML from somewhere on.
fn edited(packet: &XmpPacket, read: &Reading, known: &HashMap<&str, &str>) -> Option<String> {
    if read.stop.is_some_and(|stop| !stop.is_a_cap()) {
        return None;
    }
    let text = &*read.text;
    let graph = read.graph.as_ref()?;
    let mut nodes: BTreeMap<usize, Edits<'_>> = BTreeMap::new();
    for (name, place) in &packet.gone {
        nodes
            .entry(place.node)
            .or_default()
            .gone
            .push((name, place));
    }
    let homes = Homes::of(packet);
    let mut fresh: Vec<&XmpEntry> = Vec::new();
    for (property, held) in packet.properties.iter().zip(&packet.places) {
        match (&held.place, homes.of_one(property, read.nodes.len())) {
            (Some(place), _) if held.is_changed => {
                nodes
                    .entry(place.node)
                    .or_default()
                    .changed
                    .push((property, place));
            }
            (Some(_), _) => {}
            (None, Some(node)) => nodes.entry(node).or_default().added.push(property),
            (None, None) => fresh.push(property),
        }
    }
    if packet.is_about_set {
        // Every node says what the packet is about (7.4).
        (0..read.nodes.len()).for_each(|node| {
            nodes.entry(node).or_default();
        });
    }

    let mut splices: Vec<Splice> = Vec::new();
    let mut ends: Vec<usize> = Vec::new();
    if !fresh.is_empty() {
        ends.push(graph.tag.end);
    }
    let of_nodes = nodes.keys().filter_map(|node| read.nodes.get(*node));
    ends.extend(of_nodes.map(|stand| stand.tag.end));
    let mut nodes = nodes.iter();
    at_each(text, &ends, |end, reader: &Reader<'_>| {
        if end == graph.tag.end {
            let lead = lead_within(text, graph, None);
            let node = new_node(&packet.about, &fresh, &lead, known, reader);
            splices.extend(put_into(text, graph, &format!("{lead}{node}")));
            return;
        }
        let Some((node, edits)) = nodes.next() else {
            return;
        };
        if let Some(stand) = read.nodes.get(*node) {
            let about = packet.is_about_set.then_some(&*packet.about);
            let lead = lead_within(text, stand, Some(graph));
            let names = || Names::new(known, reader);
            splices.extend(in_node(text, stand, edits, about, &lead, &names));
        }
    });
    splices.sort_by_key(|splice| (splice.at.start, splice.at.end));

    let end = read.end.unwrap_or(text.len());
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    for splice in &splices {
        out.push_str(text.get(from..splice.at.start)?);
        out.push_str(&splice.with);
        from = splice.at.end;
    }
    out.push_str(text.get(from..end)?);
    let tail = text.get(end..)?;
    let now = read.encoding.len(&out) + read.encoding.len(tail) - read.encoding.len("");
    out.push_str(&fitted(tail, now, read.bytes.len(), read.encoding.width()));
    Some(out)
}

/// Where a property goes that is new: into the last node that has another of its namespace,
/// or the last of all.
struct Homes<'p> {
    by_name: HashMap<&'p str, usize>,
}

impl<'p> Homes<'p> {
    fn of(packet: &'p XmpPacket) -> Homes<'p> {
        // The names that were read share the copy of what their namespace is called.
        let mut by_copy: HashMap<usize, (&str, usize)> = HashMap::new();
        for (property, held) in packet.properties.iter().zip(&packet.places) {
            if let Some(place) = &held.place {
                let namespace = &property.name.namespace;
                let its = (&**namespace, place.node);
                by_copy.insert(namespace.as_ptr() as usize, its);
            }
        }
        let mut by_name: HashMap<&str, usize> = HashMap::new();
        for (namespace, node) in by_copy.into_values() {
            let its = by_name.entry(namespace).or_insert(node);
            *its = node.max(*its);
        }
        Homes { by_name }
    }

    fn of_one(&self, property: &XmpEntry, nodes: usize) -> Option<usize> {
        let its = self.by_name.get(&*property.name.namespace).copied();
        its.or(nodes.checked_sub(1))
    }
}

/// The edits of one node, where `about` is what it is to be about, if that is another.
fn in_node<'w>(
    text: &str,
    node: &Stand,
    edits: &Edits<'_>,
    about: Option<&str>,
    lead: &str,
    names: &dyn Fn() -> Names<'w>,
) -> Vec<Splice> {
    let mut out = Vec::new();
    let mut added: Vec<&XmpEntry> = edits.added.clone();
    let written = text.get(node.tag.clone()).map(Attribute::all);
    let written = written.unwrap_or_default();
    let of_tag = |range: &Range<usize>| node.tag.start + range.start..node.tag.start + range.end;
    let attribute_of = |name: &XmpName| {
        let called = super::read::qualified(name);
        written.iter().find(|its| its.name == called)
    };

    for (name, place) in &edits.gone {
        match (&place.element, attribute_of(name)) {
            (Some(span), _) => out.push(Splice {
                at: with_its_line(text, span),
                with: String::new(),
            }),
            (None, Some(its)) => out.push(Splice {
                at: of_tag(&its.all),
                with: String::new(),
            }),
            (None, None) => {}
        }
    }
    for (property, place) in &edits.changed {
        let value = &property.value;
        let is_plain = value.language.is_none() && value.qualifiers.is_empty();
        match (&place.element, attribute_of(&property.name), &value.form) {
            (Some(span), _, _) => out.push(Splice {
                at: span.clone(),
                with: names().whole(property),
            }),
            // 7.9.2.2: a text that nothing qualifies may be an attribute.
            (None, Some(its), XmpForm::Text(text)) if is_plain => out.push(Splice {
                at: of_tag(&its.value),
                with: quoted(text),
            }),
            (None, its, _) => {
                out.extend(its.map(|its| Splice {
                    at: of_tag(&its.all),
                    with: String::new(),
                }));
                added.push(property);
            }
        }
    }
    if let Some(about) = about {
        // One without a prefix is RDF's too, in a packet as old as that.
        let its = written.iter().find(|its| {
            let (prefix, local) = its.name.split_once(':').unwrap_or(("", its.name));
            local == "about" && (prefix.is_empty() || names().around.stands_for(prefix, RDF))
        });
        out.push(match its {
            Some(its) => Splice {
                at: of_tag(&its.value),
                with: quoted(about),
            },
            None => {
                let mut names = names();
                let mut with = String::new();
                attribute(&mut with, &names.rdf("about"), about);
                with.push_str(&names.declared());
                let called = written
                    .first()
                    .map_or(node.tag.end, |first| node.tag.start + first.all.start);
                let end = node.tag.end - if node.is_empty { 2 } else { 1 };
                let at = called.min(end);
                Splice { at: at..at, with }
            }
        });
    }
    if !added.is_empty() {
        let mut with = String::new();
        for property in added {
            with.push_str(lead);
            with.push_str(&names().whole(property));
        }
        out.extend(put_into(text, node, &with));
    }
    out
}

/// `with` behind the last element in `stand`, which gets an end tag where it has none.
fn put_into(text: &str, stand: &Stand, with: &str) -> Option<Splice> {
    if !stand.is_empty {
        let at = stand.last.as_ref().map_or(stand.tag.end, |last| last.end);
        let with = with.to_string();
        return Some(Splice { at: at..at, with });
    }
    let tag = text.get(stand.tag.clone())?;
    let called = tag
        .get(1..)?
        .split(|c: char| c.is_ascii_whitespace() || c == '/');
    let mut with = format!(">{with}{}", lead(text, stand.tag.start));
    close(&mut with, called.into_iter().next()?);
    let at = stand.tag.end.checked_sub(2)?..stand.tag.end;
    Some(Splice { at, with })
}

/// The line end and the white space that stand before `at` on its line, and nothing where
/// something else does.
fn lead(text: &str, at: usize) -> &str {
    let before = text.get(..at).unwrap_or_default();
    let line = before.trim_end_matches([' ', '\t']);
    let end = match line {
        _ if line.ends_with("\r\n") => 2,
        _ if line.ends_with(['\n', '\r']) => 1,
        _ => return "",
    };
    before.get(line.len() - end..).unwrap_or_default()
}

/// What stands before an element that is put into `stand`: what does before the last that is
/// in it, else what does before itself and as much more as it is further in than `around`.
fn lead_within(text: &str, stand: &Stand, around: Option<&Stand>) -> String {
    if let Some(last) = &stand.last {
        return lead(text, last.start).to_string();
    }
    let its = lead(text, stand.tag.start);
    let around = around.map_or("", |around| lead(text, around.tag.start));
    let further = its.strip_prefix(around).filter(|_| !around.is_empty());
    format!("{its}{}", further.unwrap_or_default())
}

/// Where an element is, with the line that it stands on where that has nothing before it.
fn with_its_line(text: &str, span: &Range<usize>) -> Range<usize> {
    span.start - lead(text, span.start).len()..span.end
}

fn quoted(value: &str) -> String {
    let mut out = String::from("\"");
    escaped(&mut out, value, true);
    out.push('"');
    out
}

/// An attribute as a start tag has it, a declaration of a namespace among them.
struct Attribute<'t> {
    name: &'t str,
    /// The white space before it, and it.
    all: Range<usize>,
    /// Its value with the quotes round it.
    value: Range<usize>,
}

impl Attribute<'_> {
    /// Those of `tag`, a start tag that the reader of XML has read.
    fn all(tag: &str) -> Vec<Attribute<'_>> {
        let bytes = tag.as_bytes();
        let from = |at: usize, is: &dyn Fn(u8) -> bool| {
            let rest = bytes.get(at..).unwrap_or_default();
            rest.iter().position(|b| is(*b)).map(|past| at + past)
        };
        let mut out = Vec::new();
        let ends_name = |b: u8| b.is_ascii_whitespace() || matches!(b, b'/' | b'>' | b'=');
        let mut at = from(1, &ends_name).unwrap_or(bytes.len());
        loop {
            let its = (|| {
                let name = from(at, &|b| !b.is_ascii_whitespace())?;
                let name = name..from(name, &ends_name)?;
                let open = from(name.end, &|b| matches!(b, b'"' | b'\''))?;
                let quote = *bytes.get(open)?;
                let close = from(open + 1, &|b| b == quote)?;
                Some(Attribute {
                    name: tag.get(name.clone()).filter(|name| !name.is_empty())?,
                    all: at..close + 1,
                    value: open..close + 1,
                })
            })();
            let Some(its) = its else {
                return out;
            };
            at = its.all.end;
            out.push(its);
        }
    }
}

/// `tail`, what stands behind the graph of a packet that would be `now` bytes long with it, as
/// long as it takes for `was` bytes: a character of white space is `width` bytes.
fn fitted(tail: &str, now: usize, was: usize, width: usize) -> String {
    let is_blank = |b: &u8| matches!(b, b' ' | b'\t' | b'\r' | b'\n');
    // The longest run of white space, the first of those that are.
    let mut room = 0..0;
    let mut at = 0;
    for run in tail.as_bytes().chunk_by(|a, b| is_blank(a) == is_blank(b)) {
        if run.first().is_some_and(is_blank) && run.len() > room.len() {
            room = at..at + run.len();
        }
        at += run.len();
    }
    let (before, rest) = tail.split_at(room.start);
    let (blank, after) = rest.split_at(room.len());
    let by = now.abs_diff(was);
    if blank.len() < ROOM || by % width != 0 {
        return tail.to_string();
    }
    let by = by / width;
    // The line that the run begins on stays, and so does the last one's end.
    let head = blank.len() - blank.trim_start_matches(['\r', '\n']).len();
    let (head, lines) = blank.split_at(head.min(2));
    let mut out = String::with_capacity(tail.len() + by);
    out.push_str(before);
    match now > was {
        true if by > blank.len() => out.push_str(blank),
        true => match lines.get(by..) {
            Some(lines) => {
                out.push_str(head);
                out.push_str(lines);
            }
            None => out.push_str(blank.get(by..).unwrap_or_default()),
        },
        false => {
            out.push_str(head);
            let more = (1..=by).map(|at| if at % ROOM == 0 { '\n' } else { ' ' });
            out.extend(more);
            out.push_str(lines);
        }
    }
    out.push_str(after);
    out
}
