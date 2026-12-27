//! The packet of a document that is written under a profile (ISO 19005): what the profile has it
//! say of the file and of the information dictionary, and beside that what the document's own
//! packet says.
//!
//! The writer makes the first from the profile and `/Info`, and reads no XML
//! (`crates/tinker-pdf-cos/src/outline.rs` says why). A document that is there already has a packet
//! of its own, and what it says of who holds the rights to the document, what it was made from and
//! which other standard it is of is the document's to keep. So the two are put together here, in
//! the crate that has both readers.
//!
//! - **What the file claims to be is the profile's**, whatever the document claimed.
//! - **A property that `/Info` states too** ([`PAIRINGS`]) stays as the document's packet has it
//!   where the two say the same, and is `/Info`'s where they do not: 6.7.3 has them agree, and an
//!   entry of `/Info` is what a caller sets.
//! - **Every other property stays**, whatever it is. One that the part does not have is for the
//!   validator to name, and not for a save to leave out unsaid.
//!
//! What is copied is what the packet says and not how it is laid out. Each node of the graph
//! declares every namespace it is in itself, so that a node stands by itself and looks as the
//! writer's do; where a prefix stands for another namespace further in, it is declared there.

use std::collections::BTreeMap;

use tinker_pdf_cos::ArchivalPart;
use tinker_pdf_xml::{Element, Event, Limits, Name, Source};

use super::is_pdfaid;
use super::xmp::{matches, properties, same, Pairing, Properties, PAIRINGS, RDF, XML_NAMESPACE};

/// How many bytes of namespaces are gone through for each byte of a packet, and for a packet of
/// any length. Each name's is compared with what its prefix stands for in the copy, and a packet
/// may declare a long one once and have a hundred thousand names in it. The shortest element and
/// the shortest attribute are within the first of these in a namespace of ninety bytes.
const NAMED_A_BYTE: usize = 16;
const NAMED_IN_ANY: usize = 1 << 20;

/// The packet of a document that has `own`, written under a profile of `part` whose claim, with
/// what `/Info` says, is `claim`. `None` where `own` cannot be read to its end, or takes more room
/// for its namespaces than [`NAMED_A_BYTE`] has, so that what it says cannot be kept.
pub(crate) fn joined(own: &[u8], claim: &[u8], part: ArchivalPart) -> Option<Vec<u8>> {
    let (theirs, ours) = (properties(own)?, properties(claim)?);
    let stays = |pairing: &Pairing| match (members(&theirs, pairing), members(&ours, pairing)) {
        (Some(theirs), Some([ours])) => {
            // Part 1 has a property say what `/Info` does and nothing beside it. The others have
            // room for the same title in more languages than the one that is for all of them.
            let is_alone = theirs.len() == 1 || part != ArchivalPart::One;
            is_alone
                && theirs
                    .first()
                    .is_some_and(|value| same(value, ours, pairing))
        }
        // `/Info` says nothing of it.
        (Some(_), _) => true,
        (None, _) => false,
    };
    let paired = |name: &Name<'_>| PAIRINGS.iter().find(|pairing| matches(name, pairing));

    let own = nodes(own, None, &|name| {
        !is_pdfaid(name) && paired(name).is_none_or(stays)
    })?;
    let claim = nodes(claim, own.about.as_deref(), &|name| {
        paired(name).is_none_or(|pairing| !stays(pairing))
    })?;
    let mut out = String::with_capacity(own.text.len() + claim.text.len() + 256);
    out.push_str("<?xpacket begin=\"\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n");
    out.push_str("<x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\n<rdf:RDF xmlns:rdf=\"");
    out.push_str(RDF);
    out.push_str("\">\n");
    out.push_str(&claim.text);
    out.push_str(&own.text);
    out.push_str("</rdf:RDF>\n</x:xmpmeta>\n<?xpacket end=\"w\"?>");
    Some(out.into_bytes())
}

fn members<'p>(properties: &'p Properties, pairing: &Pairing) -> Option<&'p [String]> {
    properties.get(pairing.namespace, pairing.prefix, pairing.local)
}

/// The nodes of a packet's graph, as text.
#[derive(Default)]
struct Nodes {
    text: String,
    /// What the first of them is about (`rdf:about`), which all of a packet's are.
    about: Option<String>,
}

/// The nodes that stand in the `rdf:RDF` of `packet`, each a line or more of text that says its
/// own namespaces, and has of an `rdf:Description` the properties that `keeps` keeps. One that
/// has none left is left out. They are about `about` where that is given. `None` is as in
/// [`joined`], and where the packet has no such graph.
fn nodes(packet: &[u8], about: Option<&str>, keeps: &dyn Fn(&Name<'_>) -> bool) -> Option<Nodes> {
    let packet = super::readable(packet);
    let source = Source::new(&packet).ok()?;
    let left = source.text().len().saturating_mul(NAMED_A_BYTE);
    let mut copying = Copying {
        about,
        keeps,
        outer: BTreeMap::new(),
        within: BTreeMap::new(),
        order: Vec::new(),
        left: Some(left.saturating_add(NAMED_IN_ANY)),
        open: Vec::new(),
        graph: None,
        node: None,
        nodes: Nodes::default(),
        any: false,
    };
    for event in source.reader(&Limits::default()) {
        match event.ok()? {
            Event::Start(element) => copying.start(&element),
            Event::End(name) => copying.end(&name),
            Event::Text(text) | Event::Cdata(text) => copying.text(&text),
            Event::Comment(_) | Event::Instruction { .. } => {}
        }
        copying.left?;
    }
    copying.any.then_some(copying.nodes)
}

/// An element that is open.
struct Open {
    /// Whether it is copied.
    is_copied: bool,
    /// Whether it is a node whose elements are properties.
    is_description: bool,
    /// How many prefixes were declared within the node before it.
    declared: usize,
}

/// A node being copied.
struct Node {
    /// Where its text begins.
    from: usize,
    /// Where its start tag ends, and its namespaces go.
    tag: usize,
    /// Whether it says anything.
    says: bool,
}

struct Copying<'k> {
    about: Option<&'k str>,
    keeps: &'k dyn Fn(&Name<'_>) -> bool,
    /// What each prefix stands for that the node declares: a name of no prefix has an empty one,
    /// and one of no namespace is in an empty one.
    outer: BTreeMap<String, String>,
    /// What those stand for that are declared within the node, the innermost last.
    within: BTreeMap<String, Vec<String>>,
    /// The prefixes in [`Copying::within`], in the order of their declarations.
    order: Vec<String>,
    /// How many bytes of namespaces may still be gone through, and none once they were too many.
    left: Option<usize>,
    open: Vec<Open>,
    /// How deep the graph is, once it is open.
    graph: Option<usize>,
    node: Option<Node>,
    nodes: Nodes,
    /// Whether there was a graph.
    any: bool,
}

fn is_rdf(name: &Name<'_>, local: &str) -> bool {
    name.local() == local && (name.namespace() == Some(RDF) || name.prefix() == Some("rdf"))
}

impl Copying<'_> {
    /// How deep what comes next is in the graph: 0 for a node, 1 for a property.
    fn depth(&self) -> Option<usize> {
        self.open.len().checked_sub(self.graph? + 1)
    }

    fn start(&mut self, element: &Element<'_>) {
        let name = element.name();
        let declared = self.order.len();
        let Some(depth) = self.depth() else {
            if self.graph.is_none() && is_rdf(name, "RDF") {
                self.graph = Some(self.open.len());
                self.any = true;
            }
            self.open.push(Open {
                is_copied: false,
                is_description: false,
                declared,
            });
            return;
        };
        let is_property = depth == 1 && self.open.last().is_some_and(|node| node.is_description);
        let is_copied = match depth {
            0 => true,
            _ => {
                let within = self.open.last().is_some_and(|around| around.is_copied);
                within && !(is_property && !(self.keeps)(name))
            }
        };
        let is_description = depth == 0 && is_rdf(name, "Description");
        if depth == 0 {
            let from = self.nodes.text.len();
            self.node = Some(Node {
                from,
                tag: from,
                says: !is_description,
            });
            self.outer = BTreeMap::from([("rdf".to_string(), RDF.to_string())]);
        }
        if is_copied {
            let end = self.tag(element, is_description);
            if depth == 0 {
                self.node.iter_mut().for_each(|node| node.tag = end);
            }
            if depth == 1 {
                self.says();
            }
        }
        self.open.push(Open {
            is_copied,
            is_description,
            declared,
        });
    }

    fn says(&mut self) {
        if let Some(node) = &mut self.node {
            node.says = true;
        }
    }

    /// Writes the start tag of `element`, and says where it ends.
    fn tag(&mut self, element: &Element<'_>, is_description: bool) -> usize {
        let is_about = |its: &Name<'_>| is_description && is_rdf(its, "about");
        // A property may be an attribute of the node that it is one of.
        let is_property = |its: &Name<'_>| {
            let is_of_the_node = matches!(its.namespace(), Some(RDF | XML_NAMESPACE));
            is_description && its.prefix().is_some() && !is_of_the_node && !is_about(its)
        };
        let keeps = self.keeps;
        let stays = |its: &Name<'_>| !is_property(its) || keeps(its);
        let attributes = element.attributes().iter();
        let attributes: Vec<_> = attributes.filter(|its| stays(its.name())).collect();

        let name = element.name();
        self.nodes.text.push('<');
        self.nodes.text.push_str(name.qualified());
        self.declare(name);
        // An attribute without a prefix is in no namespace, whatever one stands for.
        let names = attributes.iter().map(|attribute| attribute.name());
        names
            .filter(|its| its.prefix().is_some())
            .for_each(|its| self.declare(its));
        for attribute in &attributes {
            let its = attribute.name();
            if is_property(its) {
                self.says();
            }
            let value = match self.about.filter(|_| is_about(its)) {
                Some(about) => about,
                None => attribute.value(),
            };
            if is_about(its) && self.nodes.about.is_none() {
                self.nodes.about = Some(value.to_string());
            }
            self.nodes.text.push(' ');
            self.nodes.text.push_str(its.qualified());
            self.nodes.text.push_str("=\"");
            escaped(&mut self.nodes.text, value, true);
            self.nodes.text.push('"');
        }
        let end = self.nodes.text.len();
        self.nodes.text.push('>');
        if is_description {
            self.nodes.text.push('\n');
        }
        end
    }

    /// Has the prefix of `name` stand for its namespace where the copy is. The node declares it
    /// where no name in it had the prefix before, and the element that is being written does where
    /// the prefix stands for another around it.
    fn declare(&mut self, name: &Name<'_>) {
        let prefix = name.prefix().unwrap_or_default();
        let namespace = name.namespace().unwrap_or_default();
        self.left = self.left.and_then(|left| left.checked_sub(namespace.len()));
        if prefix == "xml" || self.left.is_none() {
            return;
        }
        let within = self.within.get(prefix).and_then(|all| all.last());
        match within.or_else(|| self.outer.get(prefix)) {
            Some(is) if is == namespace => {}
            Some(_) => {
                declaration(&mut self.nodes.text, prefix, namespace);
                let within = self.within.entry(prefix.to_string()).or_default();
                within.push(namespace.to_string());
                self.order.push(prefix.to_string());
            }
            None => {
                let (prefix, namespace) = (prefix.to_string(), namespace.to_string());
                self.outer.insert(prefix, namespace);
            }
        }
    }

    /// Ends the node: its start tag declares what its names have been in, or it is taken out
    /// again where it says nothing.
    fn end_node(&mut self) {
        let Some(node) = self.node.take() else {
            return;
        };
        if !node.says {
            self.nodes.text.truncate(node.from);
            return;
        }
        let mut declared = String::new();
        for (prefix, namespace) in &self.outer {
            // The graph declares its own, and no namespace is what an element of no prefix is in
            // where nothing is declared.
            if prefix != "rdf" && !(prefix.is_empty() && namespace.is_empty()) {
                declaration(&mut declared, prefix, namespace);
            }
        }
        self.nodes.text.insert_str(node.tag, &declared);
        self.nodes.text.push('\n');
    }

    fn end(&mut self, name: &Name<'_>) {
        let Some(open) = self.open.pop() else {
            return;
        };
        if self.graph == Some(self.open.len()) {
            self.graph = None;
            return;
        }
        if open.is_copied {
            self.nodes.text.push_str("</");
            self.nodes.text.push_str(name.qualified());
            self.nodes.text.push('>');
        }
        for prefix in self.order.drain(open.declared..) {
            if let Some(all) = self.within.get_mut(&prefix) {
                all.pop();
            }
        }
        let is_of_a_description = self.open.last().is_some_and(|node| node.is_description);
        match self.depth() {
            Some(0) => self.end_node(),
            // A property of a description, whose own white space is not copied.
            Some(1) if open.is_copied && is_of_a_description => self.nodes.text.push('\n'),
            _ => {}
        }
    }

    fn text(&mut self, text: &str) {
        let Some(around) = self.open.last().filter(|around| around.is_copied) else {
            return;
        };
        // What stands between the properties of a node is how they are laid out.
        if !(around.is_description && text.trim().is_empty()) {
            escaped(&mut self.nodes.text, text, false);
        }
    }
}

/// Declares that `prefix` stands for `namespace`, in the start tag that `out` ends in.
fn declaration(out: &mut String, prefix: &str, namespace: &str) {
    out.push_str(" xmlns");
    if !prefix.is_empty() {
        out.push(':');
        out.push_str(prefix);
    }
    out.push_str("=\"");
    escaped(out, namespace, true);
    out.push('"');
}

/// `text` as character data, or as the value of an attribute, whose white space a reader would
/// take for spaces (XML 1.0, 3.3.3).
fn escaped(out: &mut String, text: &str, is_attribute: bool) {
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

#[cfg(test)]
mod tests {
    use super::*;

    /// What the writer makes for a document of a title.
    const CLAIM: &str = r#"<?xpacket begin="" id="W5M0MpCehiHzreSzNTczkc9d"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/">
<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
<rdf:Description rdf:about="" xmlns:pdfaid="http://www.aiim.org/pdfa/ns/id/">
<pdfaid:part>2</pdfaid:part>
<pdfaid:conformance>B</pdfaid:conformance>
</rdf:Description>
<rdf:Description rdf:about="" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:xmp="http://ns.adobe.com/xap/1.0/">
<dc:title><rdf:Alt><rdf:li xml:lang="x-default">A &amp; B</rdf:li></rdf:Alt></dc:title>
<xmp:CreateDate>2024-01-02T03:04:05+01:00</xmp:CreateDate>
</rdf:Description>
</rdf:RDF>
</x:xmpmeta>
<?xpacket end="w"?>"#;

    /// A packet whose graph is `graph`.
    fn packet(graph: &str) -> String {
        format!(
            "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF \
             xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\" \
             xmlns:dc=\"http://purl.org/dc/elements/1.1/\" \
             xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\">{graph}</rdf:RDF></x:xmpmeta>"
        )
    }

    fn both(graph: &str, part: ArchivalPart) -> String {
        let own = packet(graph);
        let both = joined(own.as_bytes(), CLAIM.as_bytes(), part).expect("it is read");
        String::from_utf8(both).expect("UTF-8")
    }

    /// The lines of the graph of `packet`.
    fn graph(packet: &str) -> Vec<&str> {
        let lines = packet.lines().skip(3);
        lines.take_while(|line| *line != "</rdf:RDF>").collect()
    }

    /// Beside a packet that says no more the claim is what it was to the letter, and so it is
    /// beside itself.
    #[test]
    fn a_packet_that_says_no_more_is_the_claim() {
        let empty = packet("<rdf:Description rdf:about=\"\"/>");
        for own in [&empty, CLAIM] {
            let packet = joined(own.as_bytes(), CLAIM.as_bytes(), ArchivalPart::Two);
            let packet = String::from_utf8(packet.expect("it is read")).expect("UTF-8");
            assert_eq!(packet, CLAIM, "{own}");
        }
    }

    /// **A property that both state stays the document's where they agree**: a title in more
    /// languages than one under every part but the first, which has one say what the information
    /// dictionary does alone; a date however it is spelled. Where they do not, it is the claim's,
    /// and one that the claim does not state stays.
    #[test]
    fn a_property_that_both_state_is_the_documents_where_they_agree() {
        let title = |first: &str| {
            format!(
                "<rdf:Description rdf:about=\"\"><dc:title><rdf:Alt>\
                 <rdf:li xml:lang=\"x-default\">{first}</rdf:li><rdf:li xml:lang=\"de\">\
                 A und B</rdf:li></rdf:Alt></dc:title></rdf:Description>"
            )
        };
        let says = |graph: &str, part, text: &str| both(graph, part).contains(text);
        let (one, two) = (ArchivalPart::One, ArchivalPart::Two);
        assert!(says(&title("A &amp; B"), two, "A und B"));
        assert!(!says(&title("A &amp; B"), one, "A und B"));
        assert!(!says(&title("C"), two, "A und B"));
        for part in [one, two] {
            for graph in [title("A &amp; B"), title("C")] {
                let packet = both(&graph, part);
                assert_eq!(packet.matches("<dc:title").count(), 1, "{packet}");
                assert!(packet.contains(">A &amp; B</rdf:li>"), "{packet}");
            }
        }

        let date =
            |date: &str| format!("<rdf:Description rdf:about=\"\" xmp:CreateDate=\"{date}\"/>");
        let same = both(&date("2024-01-02T02:04:05Z"), two);
        assert!(
            same.contains("xmp:CreateDate=\"2024-01-02T02:04:05Z\""),
            "{same}"
        );
        assert!(!same.contains("+01:00"), "{same}");
        let other = both(&date("2023-01-02T02:04:05Z"), two);
        assert!(
            other.contains("+01:00") && !other.contains("2023"),
            "{other}"
        );

        let creator = "<rdf:Description rdf:about=\"\"><dc:creator><rdf:Seq><rdf:li>One</rdf:li>\
                       <rdf:li>Two</rdf:li></rdf:Seq></dc:creator></rdf:Description>";
        assert!(says(creator, one, "<rdf:li>Two</rdf:li>"));
    }

    /// **What is copied says what it said by itself**: with every namespace it is in on its node,
    /// a default one too, and one that is taken for another further in where it is; with its
    /// white space and its characters that markup is made of; and of a kind that is no
    /// description. What it is about, the claim is.
    #[test]
    fn what_is_copied_stands_by_itself() {
        let graph = "<rdf:Description rdf:about=\"uuid:1\" pdfaid:part=\"1\" \
             xmlns:pdfaid=\"http://www.aiim.org/pdfa/ns/id/\" xmlns:p=\"urn:p\">\n  \
             <p:a xmlns:q=\"urn:q\" q:b=\"&quot;&#10;&lt;\">x &lt;&amp;\n y<p:c xmlns:p=\"urn:r\" \
             p:d=\"\"/></p:a>\n  <e xmlns=\"urn:e\"><f xmlns=\"\"/></e></rdf:Description>\
             <p:Node xmlns:p=\"urn:p\" rdf:about=\"uuid:1\"><p:g>1</p:g></p:Node>\
             <rdf:Description rdf:about=\"uuid:1\"><pdfaid:conformance \
             xmlns:pdfaid=\"http://www.aiim.org/pdfa/ns/id/\">A</pdfaid:conformance></rdf:Description>";
        let packet = both(graph, ArchivalPart::Two);
        let lines = graph_of(&packet);
        let from = lines
            .iter()
            .rposition(|line| line.contains("CreateDate"))
            .expect("the claim");
        assert_eq!(
            lines[from + 2..].join("\n"),
            "<rdf:Description rdf:about=\"uuid:1\" xmlns=\"urn:e\" xmlns:p=\"urn:p\" \
             xmlns:q=\"urn:q\">\n\
             <p:a q:b=\"&quot;&#10;&lt;\">x &lt;&amp;\n y\
             <p:c xmlns:p=\"urn:r\" p:d=\"\"></p:c></p:a>\n\
             <e><f xmlns=\"\"></f></e>\n\
             </rdf:Description>\n\
             <p:Node rdf:about=\"uuid:1\" xmlns:p=\"urn:p\"><p:g>1</p:g></p:Node>"
        );
        assert_eq!(
            packet.matches("rdf:about=\"uuid:1\"").count(),
            4,
            "{packet}"
        );
        assert!(!packet.contains("rdf:about=\"\""), "{packet}");
        assert_eq!(packet.matches("pdfaid:part").count(), 2, "{packet}");
        // And it is read as it was: once more it is the same.
        let two = ArchivalPart::Two;
        let again = joined(packet.as_bytes(), CLAIM.as_bytes(), two).expect("it is read");
        assert_eq!(String::from_utf8(again).expect("UTF-8"), packet);
    }

    fn graph_of(packet: &str) -> Vec<&str> {
        graph(packet)
    }

    /// **A prefix stands in the copy for what it did where it was used**, whatever it stood for
    /// before: the first that a node has it for is the node's, and an element of no prefix that
    /// is in no namespace stays in none beside one that is in a default one.
    #[test]
    fn a_prefix_stands_for_what_it_did_where_it_is_used() {
        let graph = "<rdf:Description rdf:about=\"\">\
             <p:a xmlns:p=\"urn:1\"><p:b xmlns:p=\"urn:2\"><p:c/><p:c/></p:b><p:b/></p:a>\
             <p:a xmlns:p=\"urn:2\"><p:b/></p:a><q><r xmlns=\"urn:3\"><s/></r><r/></q>\
             <rdf:x xmlns:rdf=\"urn:4\"><rdf:y/></rdf:x></rdf:Description>\
             <rdf:Description rdf:about=\"\"><p:a xmlns:p=\"urn:2\"/></rdf:Description>";
        let packet = both(graph, ArchivalPart::Two);
        let lines = graph_of(&packet);
        let from = lines.len() - 9;
        assert_eq!(
            lines[from..],
            [
                "<rdf:Description rdf:about=\"\" xmlns:p=\"urn:1\">",
                "<p:a><p:b xmlns:p=\"urn:2\"><p:c></p:c><p:c></p:c></p:b><p:b></p:b></p:a>",
                "<p:a xmlns:p=\"urn:2\"><p:b></p:b></p:a>",
                "<q><r xmlns=\"urn:3\"><s></s></r><r></r></q>",
                "<rdf:x xmlns:rdf=\"urn:4\"><rdf:y></rdf:y></rdf:x>",
                "</rdf:Description>",
                "<rdf:Description rdf:about=\"\" xmlns:p=\"urn:2\">",
                "<p:a></p:a>",
                "</rdf:Description>",
            ],
            "{packet}"
        );
    }

    /// **A packet's namespaces take no more room than its length has for them.** Elements of the
    /// shortest kind in one of ninety bytes are what they were, however many there are; a
    /// thousand in one that is longer than all of them are refused.
    #[test]
    fn a_long_namespace_is_not_gone_through_for_each_name_in_it() {
        let of = |namespace: &str, count: usize| {
            let elements = "<a:b/>".repeat(count);
            let graph = "<rdf:Description rdf:about=\"\" xmlns:a=\"".to_string()
                + namespace
                + "\">"
                + &elements
                + "</rdf:Description>";
            packet(&graph)
        };
        let two = ArchivalPart::Two;
        let short = of(&format!("urn:{}", "n".repeat(86)), 100_000);
        let both = joined(short.as_bytes(), CLAIM.as_bytes(), two).expect("it is read");
        assert!(
            both.len() < 3 * short.len(),
            "{} of {}",
            both.len(),
            short.len()
        );

        let long = of(&format!("urn:{}", "n".repeat(100_000)), 1_000);
        assert_eq!(joined(long.as_bytes(), CLAIM.as_bytes(), two), None);
    }

    /// One that is not read to its end is not taken for what was read of it.
    #[test]
    fn a_packet_that_breaks_off_is_none() {
        let two = ArchivalPart::Two;
        for own in [
            "",
            "no markup",
            "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"/>",
            &packet("<rdf:Description rdf:about=\"\"><dc:rights>"),
        ] {
            assert_eq!(joined(own.as_bytes(), CLAIM.as_bytes(), two), None, "{own}");
        }
    }
}
