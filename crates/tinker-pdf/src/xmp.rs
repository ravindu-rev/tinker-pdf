//! XMP metadata (ISO 16684-1): what the packet of a document says of it, read as data,
//! edited, and written back.
//!
//! Feature documentation: `docs/features/document-model.md`, *XMP*.
//!
//! A packet is a set of properties that describe one resource, each a name and a value. A
//! value is a text, a URI, a structure of named fields or an array of values, whatever each of
//! those is in turn, and may have qualifiers, which say something of the value (clause 6).
//! It is written as RDF, in more than one way for nearly everything (clause 7), and as what
//! comes of them all [`XmpPacket::read`] reads it.
//!
//! **A packet in which nothing was changed is written as the bytes that were read.** In one
//! that was edited what was not touched stands as it did, comments, layout, encoding and
//! what is not XMP among it, and the white space that a writer leaves behind a packet is
//! taken up or given back, so that the packet is as long as it was as far as there is room.
//!
//! ```
//! use tinker_pdf::xmp::{XmpName, XmpPacket, XmpValue};
//!
//! # fn main() -> Result<(), tinker_pdf::xmp::XmpError> {
//! const DC: &str = "http://purl.org/dc/elements/1.1/";
//! let packet = r#"<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
//!   <rdf:Description rdf:about="" xmlns:dc="http://purl.org/dc/elements/1.1/">
//!     <dc:format>application/pdf</dc:format>
//!     <dc:title><rdf:Alt><rdf:li xml:lang="x-default">Tides</rdf:li></rdf:Alt></dc:title>
//!   </rdf:Description>
//! </rdf:RDF>"#;
//! let mut packet = XmpPacket::read(packet.as_bytes());
//! let title = packet.property(DC, "title").expect("a title");
//! assert_eq!(title.in_language("en").and_then(XmpValue::as_text), Some("Tides"));
//!
//! packet.set(XmpName::new(DC, "source"), XmpValue::text("The harbour's log"))?;
//! let written = String::from_utf8(packet.to_bytes()).expect("the encoding it was in");
//! assert!(written.contains("\n    <dc:source>The harbour's log</dc:source>\n  </rdf:Desc"));
//! # Ok(())
//! # }
//! ```
//!
//! The clauses that are named here are those of the standard, whose text Adobe publishes as
//! *XMP Specification Part 1* (April 2012).
//!
//! # A packet, read
//!
//! ```
//! # let packet = br#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF
//! # xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description rdf:about=""
//! # xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title><rdf:Alt>
//! # <rdf:li xml:lang="x-default">Rates</rdf:li>
//! # <rdf:li xml:lang="de">Tarife</rdf:li></rdf:Alt></dc:title><dc:creator><rdf:Seq>
//! # <rdf:li>The board</rdf:li><rdf:li>The office</rdf:li></rdf:Seq></dc:creator>
//! # </rdf:Description></rdf:RDF></x:xmpmeta>"#;
//! use tinker_pdf::xmp::{XmpPacket, XmpValue};
//!
//! let dublin_core = "http://purl.org/dc/elements/1.1/";
//! let read = XmpPacket::read(packet);
//! let title = read.property(dublin_core, "title").ok_or("a title")?;
//! let german = title.in_language("de-AT").and_then(XmpValue::as_text);
//! assert_eq!(german, Some("Tarife"));
//! let authors = read.property(dublin_core, "creator").ok_or("authors")?;
//! let authors: Vec<&str> = authors.items().iter().filter_map(XmpValue::as_text).collect();
//! assert_eq!(authors, ["The board", "The office"]);
//! // It is about the document that it is in, and is as it should be.
//! assert!(read.about().is_empty() && read.defects().is_empty());
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # One, written
//!
//! ```
//! use tinker_pdf::xmp::{XmpArrayKind, XmpEntry, XmpName, XmpPacket, XmpValue};
//!
//! let (dublin_core, own) = ("http://purl.org/dc/elements/1.1/", "https://a.example/rates/");
//! let mut packet = XmpPacket::new();
//! let titles = [("x-default", "Rates"), ("de", "Tarife")];
//! let titles = titles.map(|(language, text)| (language.to_owned(), text.to_owned()));
//! packet.set(XmpName::new(dublin_core, "title"), XmpValue::languages(titles.to_vec()))?;
//! let years = ["2025", "2026"].map(XmpValue::text).to_vec();
//! packet.set(XmpName::new(own, "years"), XmpValue::array(XmpArrayKind::Seq, years))?;
//! let office = XmpEntry::new(XmpName::new(own, "site"), XmpValue::uri("https://a.example/"));
//! packet.set(XmpName::new(own, "office"), XmpValue::structure(vec![office]))?;
//!
//! let read = XmpPacket::read(&packet.to_bytes());
//! let office = read.property(own, "office").ok_or("it was set")?;
//! let site = office.field(own, "site").and_then(XmpValue::as_text);
//! assert_eq!((site, office.fields().len()), (Some("https://a.example/"), 1));
//! assert_eq!(read.properties().len(), 3);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! A value may have something said of it, and a packet that is changed says so
//! and has all else that it had:
//!
//! ```
//! use tinker_pdf::xmp::{XmpEntry, XmpForm, XmpName, XmpPacket, XmpValue};
//!
//! let own = "https://a.example/rates/";
//! let mut rate = XmpValue::text("31.20");
//! rate.qualifiers.push(XmpEntry::new(XmpName::new(own, "unit"), XmpValue::text("a year")));
//! let mut packet = XmpPacket::new();
//! packet.set(XmpName::new(own, "rate"), rate)?;
//! packet.set_about("https://a.example/water.pdf")?;
//!
//! let mut read = XmpPacket::read(&packet.to_bytes());
//! let rate = read.property(own, "rate").ok_or("it was set")?;
//! assert_eq!(rate.form, XmpForm::Text("31.20".to_owned()));
//! assert_eq!(rate.qualifier(own, "unit").and_then(XmpValue::as_text), Some("a year"));
//! assert!(!read.is_edited());
//! assert!(read.remove(own, "rate") && read.is_edited());
//! assert_eq!((read.about(), read.properties().len()), ("https://a.example/water.pdf", 0));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # What is not as it should be
//!
//! ```
//! use tinker_pdf::xmp::{XmpDefect, XmpDefectKind, XmpError, XmpName, XmpPacket, XmpValue};
//!
//! let read = XmpPacket::read(b"<html>No packet</html>");
//! let defect: &XmpDefect = read.defects().first().ok_or("it is none")?;
//! assert_eq!(defect.kind, XmpDefectKind::NoGraph);
//! // And what would make a packet that is none is not set.
//! let mut packet = XmpPacket::new();
//! let refused = packet.set(XmpName::new("", "rate"), XmpValue::text("31.20"));
//! assert!(matches!(refused, Err(XmpError::NoNamespace { .. })));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

mod encoding;
pub(crate) mod markup;
pub(crate) mod read;
#[cfg(test)]
mod tests;
mod write;

pub(crate) use write::{declaration, escaped, HEAD, TAIL};

use std::collections::BTreeSet;
use std::fmt;
use std::sync::Arc;

use tinker_pdf_xml::Limits;

use encoding::{Characters, Encoding};
use markup::{Markup, Stop};
use read::{Graph, Place, Stand};

/// RDF's namespace.
pub(crate) const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
/// XML's, which `xml` stands for whether a packet declares it or not.
pub(crate) const XML: &str = tinker_pdf_xml::XML_NAMESPACE;

/// The name of a property, of a field of a structure, or of a qualifier (6.2).
///
/// It is a name in a namespace, and two are the same where both of those are, whatever
/// prefixes they are written with.
#[derive(Clone, Debug)]
pub struct XmpName {
    /// The namespace: a URI that says whose the name is, such as
    /// `http://purl.org/dc/elements/1.1/` for Dublin Core's.
    pub namespace: Arc<str>,
    /// The prefix that the packet has it under, which is empty where the packet has it under
    /// none. For a name that is to be written it is the one that is asked for: an empty one
    /// is the packet's own for the namespace, or the one that the namespace is known by.
    pub prefix: Arc<str>,
    /// The name in the namespace, such as `title`.
    pub local: String,
}

impl XmpName {
    /// The name `local` in `namespace`, written with the prefix that the packet has for it.
    #[must_use]
    pub fn new(namespace: &str, local: &str) -> XmpName {
        XmpName {
            namespace: namespace.into(),
            prefix: "".into(),
            local: local.to_string(),
        }
    }

    /// Whether it is `local` in RDF's namespace.
    pub(crate) fn is_of_rdf(&self, local: &str) -> bool {
        self.local == local && *self.namespace == *RDF
    }

    fn is(&self, namespace: &str, local: &str) -> bool {
        self.local == local && *self.namespace == *namespace
    }
}

impl PartialEq for XmpName {
    fn eq(&self, other: &XmpName) -> bool {
        self.local == other.local
            && (Arc::ptr_eq(&self.namespace, &other.namespace) || self.namespace == other.namespace)
    }
}

impl Eq for XmpName {}

impl fmt::Display for XmpName {
    /// As the packet writes it, and where it writes it with no prefix, with its namespace
    /// before it in braces.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (self.prefix.is_empty(), self.namespace.is_empty()) {
            (false, _) => write!(f, "{}:{}", self.prefix, self.local),
            (true, false) => write!(f, "{{{}}}{}", self.namespace, self.local),
            (true, true) => f.write_str(&self.local),
        }
    }
}

/// A name with the value it has: a property of a packet, a field of a structure, or a
/// qualifier of a value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct XmpEntry {
    /// What it is called.
    pub name: XmpName,
    /// What it says.
    pub value: XmpValue,
}

impl XmpEntry {
    /// `value` under `name`.
    #[must_use]
    pub fn new(name: XmpName, value: XmpValue) -> XmpEntry {
        XmpEntry { name, value }
    }
}

/// A value, with what is said of it (6.3 and 6.4). The default is a text of no characters.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct XmpValue {
    /// The value.
    pub form: XmpForm,
    /// The language that it is in, `xml:lang`: a language tag such as `en-GB`, or `x-default`
    /// for the text that is meant where no other is asked for. What it says of a structure or
    /// an array is said of whatever is in that and does not say otherwise.
    pub language: Option<String>,
    /// Its other qualifiers. They are no part of the value: a text with qualifiers is a text.
    pub qualifiers: Vec<XmpEntry>,
}

/// What a value is made of (6.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum XmpForm {
    /// A text.
    Text(String),
    /// A URI, which is written as a reference to a resource (`rdf:resource`).
    Uri(String),
    /// Named fields, whose order says nothing (6.3.3).
    Structure(Vec<XmpEntry>),
    /// Any number of values (6.3.4).
    Array {
        /// What their order says.
        kind: XmpArrayKind,
        /// The values, in their order.
        items: Vec<XmpValue>,
    },
}

impl Default for XmpForm {
    fn default() -> XmpForm {
        XmpForm::Text(String::new())
    }
}

/// What the order of the items in an array says (6.3.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum XmpArrayKind {
    /// Nothing: an unordered array (`rdf:Bag`), such as the keywords of a document.
    Bag,
    /// Whatever the property has it say: an ordered array (`rdf:Seq`), such as the authors
    /// of a document.
    Seq,
    /// Which is taken where nothing else decides, the first before the others: an
    /// alternative array (`rdf:Alt`), such as a title in several languages.
    Alt,
}

impl XmpValue {
    /// A text.
    #[must_use]
    pub fn text(text: &str) -> XmpValue {
        XmpForm::Text(text.to_string()).into()
    }

    /// A URI.
    #[must_use]
    pub fn uri(uri: &str) -> XmpValue {
        XmpForm::Uri(uri.to_string()).into()
    }

    /// A structure of `fields`.
    #[must_use]
    pub fn structure(fields: Vec<XmpEntry>) -> XmpValue {
        XmpForm::Structure(fields).into()
    }

    /// An array of `items`.
    #[must_use]
    pub fn array(kind: XmpArrayKind, items: Vec<XmpValue>) -> XmpValue {
        XmpForm::Array { kind, items }.into()
    }

    /// One text in several languages (8.2.2.4), each a language tag and the text in it. The
    /// first is the one that is meant where none is asked for, and may be `x-default`.
    #[must_use]
    pub fn languages(texts: Vec<(String, String)>) -> XmpValue {
        let items = texts.into_iter().map(|(language, text)| XmpValue {
            language: Some(language),
            ..XmpForm::Text(text).into()
        });
        XmpValue::array(XmpArrayKind::Alt, items.collect())
    }

    /// The text or the URI that it is, where it is one of them.
    #[must_use]
    pub fn as_text(&self) -> Option<&str> {
        match &self.form {
            XmpForm::Text(text) | XmpForm::Uri(text) => Some(text),
            XmpForm::Structure(_) | XmpForm::Array { .. } => None,
        }
    }

    /// The items of the array that it is: none where it is no array.
    #[must_use]
    pub fn items(&self) -> &[XmpValue] {
        match &self.form {
            XmpForm::Array { items, .. } => items,
            _ => &[],
        }
    }

    /// The fields of the structure that it is: none where it is no structure.
    #[must_use]
    pub fn fields(&self) -> &[XmpEntry] {
        match &self.form {
            XmpForm::Structure(fields) => fields,
            _ => &[],
        }
    }

    /// The field `local` in `namespace` of the structure that it is.
    #[must_use]
    pub fn field(&self, namespace: &str, local: &str) -> Option<&XmpValue> {
        find(self.fields(), namespace, local)
    }

    /// The qualifier `local` in `namespace` of the value. The language is
    /// [`XmpValue::language`].
    #[must_use]
    pub fn qualifier(&self, namespace: &str, local: &str) -> Option<&XmpValue> {
        find(&self.qualifiers, namespace, local)
    }

    /// Of an array of alternatives, the item that is for `language`: the one in it, else the
    /// one in the language with fewer subtags that is nearest, else the first in one that has
    /// more; and where there is none, the one that is `x-default`, else the first (6.3.4 and
    /// 8.2.2.4). Tags are compared whatever their letters' case is (6.4).
    ///
    /// `None` for what is no array of alternatives, or one of no items.
    #[must_use]
    pub fn in_language(&self, language: &str) -> Option<&XmpValue> {
        let XmpForm::Array {
            kind: XmpArrayKind::Alt,
            items,
        } = &self.form
        else {
            return None;
        };
        let is_in = |item: &&XmpValue, wanted: &str| {
            let its = item.language.as_deref();
            its.is_some_and(|its| its.eq_ignore_ascii_case(wanted))
        };
        let mut wanted = Some(language).filter(|language| !language.is_empty());
        while let Some(tag) = wanted {
            if let Some(item) = items.iter().find(|item| is_in(item, tag)) {
                return Some(item);
            }
            wanted = tag.rsplit_once('-').map(|(fewer, _)| fewer);
        }
        let primary = language.split('-').next().unwrap_or_default();
        let is_of_it = |item: &&XmpValue| {
            let its = item.language.as_deref().unwrap_or_default();
            let its = its.split('-').next().unwrap_or_default();
            !primary.is_empty() && its.eq_ignore_ascii_case(primary)
        };
        let default = items.iter().find(|item| is_in(item, "x-default"));
        items.iter().find(is_of_it).or(default).or(items.first())
    }
}

impl From<XmpForm> for XmpValue {
    fn from(form: XmpForm) -> XmpValue {
        XmpValue {
            form,
            language: None,
            qualifiers: Vec::new(),
        }
    }
}

fn find<'e>(entries: &'e [XmpEntry], namespace: &str, local: &str) -> Option<&'e XmpValue> {
    let mut entries = entries.iter();
    let entry = entries.find(|entry| entry.name.is(namespace, local))?;
    Some(&entry.value)
}

/// What a packet has that is not as XMP has it, and what was made of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct XmpDefect {
    /// What is wrong.
    pub kind: XmpDefectKind,
    /// What it is about: the name of an element or an attribute, as the packet writes it, or
    /// what the reader of XML says.
    pub what: String,
    /// Where: how many characters of the packet stand before it, its byte-order mark not
    /// counted.
    pub offset: usize,
}

/// How a packet is not as XMP has it.
///
/// Remedy: write the packet again with `DocumentEditor::set_xmp_metadata`, from
/// what `Document::xmp` reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum XmpDefectKind {
    /// Bytes that are no character of the encoding, or characters that XML does not have.
    /// Each is read as U+FFFD. This is told of once, where the first is.
    BadCharacters,
    /// The markup is no XML from here on, or ends where an element does not. What is after it
    /// is not read, and a packet that is edited is written without it.
    BreaksOff,
    /// The packet has more elements, or deeper ones, than are read of one packet. What is
    /// after that is not read, and stands in a packet that is edited as it did.
    TooMuch,
    /// There is no `rdf:RDF`, so the packet has no properties.
    NoGraph,
    /// The prefix `rdf` stands for another namespace than RDF's. It is read as RDF's.
    OtherRdf,
    /// Something that RDF or XML may have there and XMP does not. The model has nothing of
    /// it, and a packet that is edited keeps it where it is in no property that is changed.
    Unread,
    /// Something is written in a way that XMP does not have. It is read as what it says.
    ///
    /// Remedy: none is needed: it is read as it was meant.
    Irregular,
    /// A name that is there twice where each is of one name. Both are read.
    Repeated,
    /// A part of the packet is about another resource than the packet is (`rdf:about`). It is
    /// read as if it were about the packet's.
    OtherResource,
}

impl fmt::Display for XmpDefect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let what = &self.what;
        match self.kind {
            XmpDefectKind::BadCharacters => {
                f.write_str("the packet has bytes or characters that are none of XML's")?;
            }
            XmpDefectKind::BreaksOff => write!(f, "the packet is no XML from here on: {what}")?,
            XmpDefectKind::TooMuch => {
                write!(f, "the packet has more in it than is read of one: {what}")?;
            }
            XmpDefectKind::NoGraph => f.write_str("the packet has no rdf:RDF")?,
            XmpDefectKind::OtherRdf => {
                write!(f, "rdf stands for another namespace than RDF's: {what}")?;
            }
            XmpDefectKind::Unread => write!(f, "XMP has no {what} here, and it is not read")?,
            XmpDefectKind::Irregular => {
                write!(f, "{what} is written in a way that XMP does not have")?;
            }
            XmpDefectKind::Repeated => write!(f, "{what} is there more than once")?,
            XmpDefectKind::OtherResource => {
                write!(f, "a part of the packet is about another resource: {what}")?;
            }
        }
        write!(f, ", at character {}", self.offset)
    }
}

/// Why a property is not set: a packet that said it would be none of XMP's.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum XmpError {
    /// The name is in no namespace (6.2).
    ///
    /// Remedy: name the property in a namespace (`xmp::XmpName`).
    NoNamespace {
        /// The name.
        name: String,
    },
    /// The name is none that XML has: it is empty, or has a character such as a space or a
    /// colon that no name has.
    ///
    /// Remedy: give a name of letters, numbers, hyphens and full stops, a
    /// letter first.
    BadName {
        /// The name.
        name: String,
    },
    /// The name is one of RDF's or of XML's own, of which XMP has `rdf:type` and no other
    /// (6.2). The language of a value is [`XmpValue::language`].
    ///
    /// Remedy: give the property a name of its own. A value's language is
    /// `xmp::XmpValue::language`.
    ReservedName {
        /// The name.
        name: String,
    },
    /// Two fields of a structure, or two qualifiers of a value, have one name.
    ///
    /// Remedy: give each field and each qualifier a name of its own.
    Repeated {
        /// The name.
        name: String,
    },
    /// A text has a character that XML does not have, not by a reference either: a control
    /// character but for the tab and the two that end a line, or U+FFFE or U+FFFF.
    ///
    /// Remedy: take the character out of the text.
    BadCharacter {
        /// The name of what has it.
        name: String,
        /// The character.
        character: char,
    },
    /// The language of a value is no language tag.
    ///
    /// Remedy: write the language as BCP 47 has it, as `en-US`.
    BadLanguage {
        /// What it says.
        language: String,
    },
    /// The values stand deeper in one another than are read of a packet, of which there are
    /// sixty at the most.
    ///
    /// Remedy: write the values with fewer structures and lists inside each
    /// other.
    TooDeep {
        /// The name of what is deepest.
        name: String,
    },
}

impl fmt::Display for XmpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            XmpError::NoNamespace { name } => write!(f, "{name} is in no namespace"),
            XmpError::BadName { name } => write!(f, "{name:?} is no name that XML has"),
            XmpError::ReservedName { name } => {
                write!(f, "{name} is a name of RDF's or of XML's own")
            }
            XmpError::Repeated { name } => write!(f, "{name} is there twice"),
            XmpError::BadCharacter { name, character } => {
                let character = u32::from(*character);
                write!(
                    f,
                    "{name} has the character U+{character:04X}, which XML has not"
                )
            }
            XmpError::BadLanguage { language } => {
                write!(f, "{language:?} is no language tag")
            }
            XmpError::TooDeep { name } => {
                write!(
                    f,
                    "{name} stands deeper in other values than is read of a packet"
                )
            }
        }
    }
}

impl std::error::Error for XmpError {}

/// The metadata of a document, or of a part of one, as XMP has it: properties, each a name
/// and a value.
///
/// A packet is read from bytes and never refused: what it has that is not as it should be is
/// told by [`XmpPacket::defects`], and what can be read of it is there. The default is a
/// packet of no properties.
#[derive(Clone, Debug, Default)]
pub struct XmpPacket {
    about: String,
    properties: Vec<XmpEntry>,
    /// Where each of the properties stands, and `None` for one that was not read.
    places: Vec<Held>,
    /// The places of those that were taken out.
    gone: Vec<(XmpName, Place)>,
    is_about_set: bool,
    is_edited: bool,
    /// What was read, where the packet was.
    read: Option<Arc<Reading>>,
}

/// A property of a packet, beside what it says.
#[derive(Clone, Debug)]
struct Held {
    /// Where it was read, if it was.
    place: Option<Place>,
    /// Whether it says something else since.
    is_changed: bool,
}

/// What was read, for what is not edited of it.
#[derive(Debug, Default)]
struct Reading {
    bytes: Vec<u8>,
    text: String,
    encoding: Encoding,
    graph: Option<Stand>,
    /// Where the graph ends.
    end: Option<usize>,
    nodes: Vec<Stand>,
    /// The prefix that the packet has for each of its namespaces.
    prefixes: Vec<(Arc<str>, Arc<str>)>,
    stop: Option<Stop>,
    has_bad_characters: bool,
    has_elements: bool,
    is_of_another_rdf: bool,
    defects: Vec<XmpDefect>,
}

impl XmpPacket {
    /// A packet of no properties, about the resource that it is in.
    #[must_use]
    pub fn new() -> XmpPacket {
        XmpPacket::default()
    }

    /// Reads `packet`, in whichever of Unicode's encodings it is (7.1), with an
    /// `<?xpacket?>` wrapper and an `x:xmpmeta` element round it or without them.
    ///
    /// [`Document::xmp`] reads the one that a document has.
    ///
    /// [`Document::xmp`]: crate::Document::xmp
    #[must_use]
    pub fn read(packet: &[u8]) -> XmpPacket {
        XmpPacket::read_within(packet, &Limits::DEFAULT)
    }

    /// [`XmpPacket::read`] of the packet of a document that is held to `limits`.
    pub(crate) fn read_within(packet: &[u8], limits: &Limits) -> XmpPacket {
        XmpPacket::with_markup(packet, limits).0
    }

    /// The same, and the markup it was read from, for what is made of more than the
    /// properties.
    pub(crate) fn with_markup(packet: &[u8], limits: &Limits) -> (XmpPacket, Markup) {
        let Characters {
            text,
            encoding,
            bad,
        } = Characters::of(packet);
        let mut markup = Markup::of(&text, limits);
        let mut graph = Graph::of(&markup, &text);
        if let Some(at) = bad {
            graph.tell(XmpDefectKind::BadCharacters, String::new(), at);
        }
        if let Some(stop) = markup.stop {
            let kind = match stop.is_a_cap() {
                true => XmpDefectKind::TooMuch,
                false => XmpDefectKind::BreaksOff,
            };
            graph.tell(kind, stop.reason().to_string(), stop.at);
        }
        if let Some(root) = markup.root.as_ref().filter(|_| graph.graph.is_none()) {
            graph.tell(XmpDefectKind::NoGraph, String::new(), root.tag.start);
        }
        let places = graph.places.into_iter().map(|place| Held {
            place: Some(place),
            is_changed: false,
        });
        let packet = XmpPacket {
            about: graph.about,
            properties: graph.properties,
            places: places.collect(),
            gone: Vec::new(),
            is_about_set: false,
            is_edited: false,
            read: Some(Arc::new(Reading {
                bytes: packet.to_vec(),
                encoding,
                graph: graph.graph,
                end: graph.end,
                nodes: graph.nodes,
                prefixes: std::mem::take(&mut markup.prefixes),
                stop: markup.stop,
                has_bad_characters: bad.is_some(),
                has_elements: markup.root.is_some(),
                is_of_another_rdf: graph.is_of_another_rdf,
                defects: in_characters(graph.defects, &text),
                text,
            })),
        };
        (packet, markup)
    }

    /// The resource that the packet says it is about (6.1), which is empty where it is about
    /// what it is in.
    #[must_use]
    pub fn about(&self) -> &str {
        &self.about
    }

    /// Has the packet say that it is about `about`, a URI, or about what it is in where that
    /// is empty.
    ///
    /// # Errors
    ///
    /// [`XmpError::BadCharacter`], and the packet is as it was.
    pub fn set_about(&mut self, about: &str) -> Result<(), XmpError> {
        write::characters(about, "rdf:about")?;
        if self.about != about {
            self.about = about.to_string();
            self.is_about_set = true;
            self.is_edited = true;
        }
        Ok(())
    }

    /// The properties, in the order that the packet has them in, which says nothing.
    #[must_use]
    pub fn properties(&self) -> &[XmpEntry] {
        &self.properties
    }

    /// The property `local` in `namespace`: the first of them where a packet has it twice.
    #[must_use]
    pub fn property(&self, namespace: &str, local: &str) -> Option<&XmpValue> {
        find(&self.properties, namespace, local)
    }

    /// Has the packet state `value` as its property `name`, in place of whatever it says of
    /// that. One that is new stands beside those of its namespace.
    ///
    /// # Errors
    ///
    /// [`XmpError`], where that would be no property of XMP's, and the packet is as it was.
    pub fn set(&mut self, name: XmpName, value: XmpValue) -> Result<(), XmpError> {
        write::check(&name, &value)?;
        let mut there = (0..self.properties.len())
            .filter(|at| self.properties.get(*at).is_some_and(|p| p.name == name));
        let first = there.next();
        let others: BTreeSet<usize> = there.collect();
        match first {
            None => {
                self.properties.push(XmpEntry { name, value });
                self.places.push(Held {
                    place: None,
                    is_changed: true,
                });
                self.is_edited = true;
            }
            Some(at) => {
                let held = self.properties.get_mut(at).zip(self.places.get_mut(at));
                if let Some((property, held)) = held.filter(|(its, _)| its.value != value) {
                    property.value = value;
                    held.is_changed = true;
                    self.is_edited = true;
                }
                self.take_out(&others);
            }
        }
        Ok(())
    }

    /// Takes the property `local` in `namespace` out of the packet, and says whether it was
    /// there.
    pub fn remove(&mut self, namespace: &str, local: &str) -> bool {
        let there = self.properties.iter().enumerate();
        let there = there.filter(|(_, property)| property.name.is(namespace, local));
        let there: BTreeSet<usize> = there.map(|(at, _)| at).collect();
        self.take_out(&there);
        !there.is_empty()
    }

    fn take_out(&mut self, which: &BTreeSet<usize>) {
        if which.is_empty() {
            return;
        }
        self.is_edited = true;
        let properties = std::mem::take(&mut self.properties);
        let places = std::mem::take(&mut self.places);
        for (at, (property, held)) in properties.into_iter().zip(places).enumerate() {
            if !which.contains(&at) {
                self.properties.push(property);
                self.places.push(held);
            } else if let Some(place) = held.place {
                self.gone.push((property.name, place));
            }
        }
    }

    /// What the packet had that is not as XMP has it, in the order that it stands in. A
    /// packet of none is as it should be.
    #[must_use]
    pub fn defects(&self) -> &[XmpDefect] {
        match &self.read {
            Some(read) => &read.defects,
            None => &[],
        }
    }

    /// Whether the packet says something else than what was read.
    #[must_use]
    pub fn is_edited(&self) -> bool {
        self.is_edited
    }

    /// The packet, written: the bytes that were read where nothing was changed.
    ///
    /// One that was edited is what was read but for what was changed, in the encoding it was
    /// in. Where there is white space behind the graph, a hundred characters of it or more,
    /// that is made as much shorter or longer as the rest got longer or shorter, and is left
    /// as it is where it is too short for that. One that breaks off, and one that was not
    /// read, is written as a packet of its own, with a wrapper round it.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        match &self.read {
            Some(read) if !self.is_edited => read.bytes.clone(),
            _ => write::bytes(self),
        }
    }

    /// Whether the packet is XML as far as its first element, each of its characters one that
    /// XML has.
    pub(crate) fn is_xml(&self) -> bool {
        let read = self.read.as_deref();
        read.is_none_or(|read| read.has_elements && !read.has_bad_characters)
    }

    /// Whether the packet's RDF is in RDF's own namespace.
    pub(crate) fn is_of_rdf(&self) -> bool {
        let read = self.read.as_deref();
        read.is_none_or(|read| !read.is_of_another_rdf)
    }

    /// Whether the property that is `at` is written as an attribute, whose value has no white
    /// space that is the layout's.
    pub(crate) fn is_an_attribute(&self, at: usize) -> bool {
        let place = self.places.get(at).and_then(|held| held.place.as_ref());
        place.is_some_and(|place| place.element.is_none())
    }

    /// Whether the packet goes on after what is read of one packet.
    pub(crate) fn is_cut(&self) -> bool {
        let stop = self.read.as_deref().and_then(|read| read.stop);
        stop.is_some_and(Stop::is_a_cap)
    }

    /// How many bytes of text were read.
    pub(crate) fn length(&self) -> usize {
        self.read.as_deref().map_or(0, |read| read.text.len())
    }
}

/// `defects`, which say where they are in bytes of `text`, in their order and in characters.
fn in_characters(mut defects: Vec<XmpDefect>, text: &str) -> Vec<XmpDefect> {
    defects.sort_by_key(|defect| defect.offset);
    let (mut bytes, mut characters) = (0, 0);
    for defect in &mut defects {
        let between = text.get(bytes..defect.offset).unwrap_or_default();
        characters += between.chars().count();
        bytes = defect.offset;
        defect.offset = characters;
    }
    defects
}
