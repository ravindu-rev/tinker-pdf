//! A validator of the XML Schema constructs the word-box formats' published
//! schemas use (`docs/design/word-boxes.md`, "The XML Schema constructs the
//! validator implements"), over documents read with `tinker-pdf-xml`.
//!
//! Written against *XML Schema Part 1: Structures* and *Part 2: Datatypes*
//! (W3C Recommendations, Second Edition), for exactly the constructs ALTO
//! 4.4's schema, the XLink schema it imports and PAGE XML 2019-07-15's schema
//! use. A construct outside that list is refused by name when a schema is
//! loaded, so a schema that grows one fails to load rather than validating
//! less. It is first-party code reading published data, so no outside program
//! says whether a document is valid (ruling 13).
//!
//! # What a schema may hold
//!
//! - **Schemas**: `schema` with `targetNamespace`, `elementFormDefault`,
//!   `attributeFormDefault` and `version`; `import` of a namespace another
//!   loaded document declares; `annotation`, read past whole.
//! - **Elements**: global declarations, and local ones with `name`, `type`,
//!   `minOccurs` and `maxOccurs` (a number or `unbounded`) or an anonymous
//!   complex type.
//! - **Complex types**: named and anonymous; `mixed="false"`; `abstract`.
//! - **Content models**: `sequence` and `choice`, nested, with occurrences;
//!   named model groups and `group ref`; `any` with `namespace="##any"` and
//!   `processContents="lax"`.
//! - **Attributes**: `name`, `type`, `use` (`optional`, `required`), an
//!   anonymous simple type, `ref` to a global declaration, `fixed` and
//!   `form`; `attributeGroup` definitions and references, across namespaces;
//!   `xsi:schemaLocation` on any element of a document.
//! - **Derivation**: `complexContent` with `extension` — the base's content,
//!   then the extension's, and both sets of attributes — and
//!   `simpleContent` with `extension`.
//! - **Simple types**: `restriction` by `base` or an anonymous simple type,
//!   with `enumeration`, `pattern` (literals, character-class ranges, groups
//!   and `+`), `length`, `minLength`, `maxLength`, `minInclusive`,
//!   `maxInclusive` and `whiteSpace`; `list` by `itemType` or an anonymous
//!   item type; `union` by `memberTypes`.
//! - **Built-in types**: `string`, `boolean`, `float`, `int`, `integer`,
//!   `date`, `dateTime`, `gYear`, `gYearMonth`, `anyURI`, `language`,
//!   `hexBinary`, `ID`, `IDREF` and `IDREFS`, with an `ID` unique in its
//!   document and each `IDREF` naming one, and each type's own white-space
//!   rule.
//!
//! # How a document is assessed
//!
//! The document element must have a global declaration. An element is
//! assessed against the declaration its parent's content model gives it: a
//! complex type's attributes must each be declared, its required ones present
//! and its fixed ones equal; its content is empty (no character data at all),
//! element-only (white space between the elements, which the model's
//! automaton must accept in order) or simple (the text a value of its type).
//! An element a lax wildcard takes is assessed against a global declaration
//! where one exists, and otherwise its attributes and children are, likewise.
//! A content model compiles to an automaton over element names, written out
//! for its occurrences, and is matched by keeping every state the children
//! read so far can reach, so no model costs more than its states times its
//! children.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use tinker_pdf_xml::{Event, Limits, Source, XML_NAMESPACE};

/// XML Schema's namespace.
pub const XSD: &str = "http://www.w3.org/2001/XMLSchema";

/// The namespace of the attributes an instance document addresses to a
/// validator.
pub const XSI: &str = "http://www.w3.org/2001/XMLSchema-instance";

/// The most states one content model or pattern is written out to.
const MAX_STATES: usize = 100_000;

/// The largest occurrence count a particle may state, written out as copies.
const MAX_OCCURS: u32 = 1_000;

// ---------------------------------------------------------------------------
// A document as a tree
// ---------------------------------------------------------------------------

/// An element of a document read with `tinker-pdf-xml`.
#[derive(Clone, Debug)]
pub struct Node {
    /// Its namespace, `""` for none.
    pub namespace: String,
    /// Its local name.
    pub local: String,
    /// Its attributes, namespace declarations aside.
    pub attributes: Vec<Attr>,
    /// Its children, elements and character data, in order.
    pub children: Vec<Child>,
    /// The namespace bindings in scope, by prefix, `""` the default one: what
    /// a QName in a schema's attribute value is resolved by.
    scope: BTreeMap<String, String>,
}

/// An attribute.
#[derive(Clone, Debug)]
pub struct Attr {
    /// Its namespace, `""` for none.
    pub namespace: String,
    /// Its local name.
    pub local: String,
    /// Its value, references resolved.
    pub value: String,
}

/// A child of an element.
#[derive(Clone, Debug)]
pub enum Child {
    /// An element.
    Element(Node),
    /// Character data, a CDATA section's included.
    Text(String),
}

impl Node {
    fn name(&self) -> QName {
        QName::new(&self.namespace, &self.local)
    }

    /// The value of the attribute in no namespace named `local`.
    fn attribute(&self, local: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|a| a.namespace.is_empty() && a.local == local)
            .map(|a| a.value.as_str())
    }

    fn elements(&self) -> impl Iterator<Item = &Node> {
        self.children.iter().filter_map(|child| match child {
            Child::Element(node) => Some(node),
            Child::Text(_) => None,
        })
    }

    fn text(&self) -> String {
        self.children
            .iter()
            .filter_map(|child| match child {
                Child::Text(text) => Some(text.as_str()),
                Child::Element(_) => None,
            })
            .collect()
    }

    /// `qname` resolved by the bindings in scope here: a prefix by its
    /// binding, no prefix by the default namespace, or none where there is
    /// none.
    fn resolve(&self, qname: &str) -> Option<QName> {
        match qname.split_once(':') {
            Some((prefix, local)) => {
                let namespace = self.scope.get(prefix)?;
                Some(QName::new(namespace, local))
            }
            None => Some(QName::new(
                self.scope.get("").map_or("", String::as_str),
                qname,
            )),
        }
    }
}

/// Reads `bytes` into a tree: the document element, with every element's
/// namespace bindings recorded from its start tag.
///
/// # Errors
///
/// The reader's refusal, as text.
pub fn read(bytes: &[u8]) -> Result<Node, String> {
    let source = Source::new(bytes).map_err(|error| error.to_string())?;
    let text = source.text();
    let mut reader = source.reader(&Limits::DEFAULT);
    let mut open: Vec<Node> = Vec::new();
    let mut root = None;
    loop {
        let before = reader.offset();
        let Some(event) = reader.next() else {
            break;
        };
        match event.map_err(|error| error.to_string())? {
            Event::Start(element) => {
                let mut scope = open.last().map_or_else(
                    || BTreeMap::from([("xml".to_string(), XML_NAMESPACE.to_string())]),
                    |parent| parent.scope.clone(),
                );
                let tag = text.get(before..reader.offset()).unwrap_or("");
                for (prefix, uri) in declarations(tag, element.name().qualified()) {
                    scope.insert(prefix, uri);
                }
                open.push(Node {
                    namespace: element.namespace().unwrap_or("").to_string(),
                    local: element.local().to_string(),
                    attributes: element
                        .attributes()
                        .iter()
                        .map(|a| Attr {
                            namespace: a.namespace().unwrap_or("").to_string(),
                            local: a.local().to_string(),
                            value: a.value().to_string(),
                        })
                        .collect(),
                    children: Vec::new(),
                    scope,
                });
            }
            Event::End(_) => {
                let node = open.pop().ok_or("an end tag with nothing open")?;
                match open.last_mut() {
                    Some(parent) => parent.children.push(Child::Element(node)),
                    None => root = Some(node),
                }
            }
            Event::Text(text) | Event::Cdata(text) => {
                if let Some(parent) = open.last_mut() {
                    parent.children.push(Child::Text(text.into_owned()));
                }
            }
            Event::Comment(_) | Event::Instruction { .. } => {}
        }
    }
    root.ok_or_else(|| "no document element".to_string())
}

/// The namespace declarations in the start tag of `qualified`, found in
/// `span`, the text the reader read for it: `(prefix, uri)`, `""` the default
/// namespace's prefix. The reader has already held the tag well-formed.
fn declarations(span: &str, qualified: &str) -> Vec<(String, String)> {
    let open = format!("<{qualified}");
    let Some(at) = span.find(&open) else {
        return Vec::new();
    };
    let mut rest = span.get(at + open.len()..).unwrap_or("");
    let mut out = Vec::new();
    loop {
        rest = rest.trim_start_matches(is_xml_space);
        if rest.is_empty() || rest.starts_with('>') || rest.starts_with('/') {
            break;
        }
        let Some(eq) = rest.find('=') else {
            break;
        };
        let name = rest.get(..eq).unwrap_or("").trim_end_matches(is_xml_space);
        rest = rest
            .get(eq + 1..)
            .unwrap_or("")
            .trim_start_matches(is_xml_space);
        let Some(quote) = rest.chars().next().filter(|q| *q == '"' || *q == '\'') else {
            break;
        };
        let body = rest.get(1..).unwrap_or("");
        let Some(close) = body.find(quote) else {
            break;
        };
        let value = unescape(body.get(..close).unwrap_or(""));
        rest = body.get(close + 1..).unwrap_or("");
        if name == "xmlns" {
            out.push((String::new(), value));
        } else if let Some(prefix) = name.strip_prefix("xmlns:") {
            out.push((prefix.to_string(), value));
        }
    }
    out
}

fn is_xml_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r')
}

/// An attribute value's references resolved: the five predefined entities and
/// character references.
fn unescape(raw: &str) -> String {
    let mut out = String::new();
    let mut rest = raw;
    while let Some(at) = rest.find('&') {
        out.push_str(rest.get(..at).unwrap_or(""));
        let after = rest.get(at + 1..).unwrap_or("");
        let Some(end) = after.find(';') else {
            out.push_str(after);
            return out;
        };
        let reference = after.get(..end).unwrap_or("");
        let resolved = match reference {
            "lt" => Some('<'),
            "gt" => Some('>'),
            "amp" => Some('&'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => reference
                .strip_prefix("#x")
                .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                .or_else(|| reference.strip_prefix('#').and_then(|dec| dec.parse().ok()))
                .and_then(char::from_u32),
        };
        if let Some(c) = resolved {
            out.push(c);
        }
        rest = after.get(end + 1..).unwrap_or("");
    }
    out.push_str(rest);
    out
}

// ---------------------------------------------------------------------------
// Names, errors and problems
// ---------------------------------------------------------------------------

/// A name and its namespace, `""` for none.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct QName {
    /// The namespace.
    pub namespace: String,
    /// The local name.
    pub local: String,
}

impl QName {
    fn new(namespace: &str, local: &str) -> QName {
        QName {
            namespace: namespace.to_string(),
            local: local.to_string(),
        }
    }
}

impl fmt::Display for QName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{{{}}}{}", self.namespace, self.local)
    }
}

/// Why a schema did not load.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SchemaError(pub String);

impl fmt::Display for SchemaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

type Load<T> = Result<T, SchemaError>;

/// A construct the validator does not implement, refused by name.
fn refuse<T>(what: impl fmt::Display) -> Load<T> {
    Err(SchemaError(format!(
        "the validator does not implement {what}"
    )))
}

/// A schema that breaks XML Schema's own rules.
fn malformed<T>(what: impl fmt::Display) -> Load<T> {
    Err(SchemaError(format!("not a schema: {what}")))
}

/// What is wrong with a document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The bytes are not well-formed XML.
    NotXml,
    /// The document element has no global declaration.
    Root,
    /// An element its parent's content model does not allow there.
    Unexpected,
    /// Content that ends before its model is satisfied.
    Incomplete,
    /// Character data where the content type holds none.
    Text,
    /// An attribute the element's type does not declare.
    Undeclared,
    /// A required attribute that is absent.
    Missing,
    /// An attribute that differs from its fixed value.
    Fixed,
    /// A value that is not in its simple type.
    Value,
    /// An element whose type is abstract.
    Abstract,
    /// An `xsi:` attribute other than `xsi:schemaLocation`.
    Xsi,
    /// An `ID` given twice in one document.
    DuplicateId,
    /// An `IDREF` naming no `ID` of the document.
    UnknownIdref,
}

/// One thing wrong with a document, where it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// What is wrong.
    pub kind: Kind,
    /// The element it is in, as a path of local names.
    pub at: String,
    /// What the validator saw.
    pub detail: String,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?} at {}: {}", self.kind, self.at, self.detail)
    }
}

// ---------------------------------------------------------------------------
// The schema's components
// ---------------------------------------------------------------------------

/// A loaded schema: every component of the documents loaded together.
#[derive(Clone, Debug)]
pub struct Schema {
    types: Vec<Type>,
    elements: Vec<ElementDecl>,
    globals: BTreeMap<QName, usize>,
    global_attributes: BTreeMap<QName, AttributeUse>,
}

#[derive(Clone, Debug)]
struct ElementDecl {
    name: QName,
    ty: usize,
}

#[derive(Clone, Debug)]
enum Type {
    Unbuilt,
    Simple(Simple),
    Complex(Complex),
}

#[derive(Clone, Debug)]
struct Complex {
    abstract_: bool,
    content: Content,
    attributes: Vec<AttributeUse>,
}

#[derive(Clone, Debug)]
enum Content {
    /// No element and no character data.
    Empty,
    /// Elements, accepted by the automaton, white space between them.
    Elements(Nfa),
    /// Character data, a value of the simple type.
    Simple(usize),
}

#[derive(Clone, Debug)]
struct AttributeUse {
    name: QName,
    ty: usize,
    required: bool,
    fixed: Option<String>,
}

#[derive(Clone, Debug)]
enum Simple {
    Builtin(Builtin),
    Restriction { base: usize, facets: Facets },
    List { item: usize },
    Union { members: Vec<usize> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Builtin {
    String,
    Boolean,
    Float,
    Int,
    Integer,
    Date,
    DateTime,
    GYear,
    GYearMonth,
    AnyUri,
    Language,
    HexBinary,
    Id,
    IdRef,
    IdRefs,
}

/// The built-in types the validator implements, by their local names in
/// XML Schema's namespace.
const BUILTINS: [(&str, Builtin); 15] = [
    ("string", Builtin::String),
    ("boolean", Builtin::Boolean),
    ("float", Builtin::Float),
    ("int", Builtin::Int),
    ("integer", Builtin::Integer),
    ("date", Builtin::Date),
    ("dateTime", Builtin::DateTime),
    ("gYear", Builtin::GYear),
    ("gYearMonth", Builtin::GYearMonth),
    ("anyURI", Builtin::AnyUri),
    ("language", Builtin::Language),
    ("hexBinary", Builtin::HexBinary),
    ("ID", Builtin::Id),
    ("IDREF", Builtin::IdRef),
    ("IDREFS", Builtin::IdRefs),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WhiteSpace {
    Preserve,
    Replace,
    Collapse,
}

impl WhiteSpace {
    fn apply(self, value: &str) -> String {
        match self {
            WhiteSpace::Preserve => value.to_string(),
            WhiteSpace::Replace => value
                .chars()
                .map(|c| {
                    if matches!(c, '\t' | '\n' | '\r') {
                        ' '
                    } else {
                        c
                    }
                })
                .collect(),
            WhiteSpace::Collapse => value
                .split(is_xml_space)
                .filter(|piece| !piece.is_empty())
                .collect::<Vec<_>>()
                .join(" "),
        }
    }
}

#[derive(Clone, Debug, Default)]
struct Facets {
    enumeration: Vec<String>,
    patterns: Vec<Pattern>,
    length: Option<usize>,
    min_length: Option<usize>,
    max_length: Option<usize>,
    min_inclusive: Option<String>,
    max_inclusive: Option<String>,
    white_space: Option<WhiteSpace>,
}

/// A particle as a schema writes it, group references written in.
#[derive(Clone, Debug)]
enum Particle {
    Element {
        decl: usize,
        min: u32,
        max: Option<u32>,
    },
    Any {
        min: u32,
        max: Option<u32>,
    },
    Sequence {
        items: Vec<Particle>,
        min: u32,
        max: Option<u32>,
    },
    Choice {
        items: Vec<Particle>,
        min: u32,
        max: Option<u32>,
    },
}

impl Particle {
    fn occurs(&self) -> (u32, Option<u32>) {
        match self {
            Particle::Element { min, max, .. }
            | Particle::Any { min, max }
            | Particle::Sequence { min, max, .. }
            | Particle::Choice { min, max, .. } => (*min, *max),
        }
    }

    /// Whether it matches nothing but the empty sequence: XML Schema's empty
    /// content.
    fn is_empty(&self) -> bool {
        match self {
            _ if self.occurs().1 == Some(0) => true,
            Particle::Sequence { items, .. } => items.iter().all(Particle::is_empty),
            Particle::Choice { items, min, .. } => items.is_empty() && *min == 0,
            Particle::Element { .. } | Particle::Any { .. } => false,
        }
    }
}

// ---------------------------------------------------------------------------
// Content models as automata
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
enum State {
    Element { decl: usize, next: usize },
    Any { next: usize },
    Split { first: usize, second: usize },
    Match,
    Dead,
}

#[derive(Clone, Debug)]
struct Nfa {
    states: Vec<State>,
    start: usize,
}

impl Nfa {
    fn compile(particle: &Particle) -> Load<Nfa> {
        let mut nfa = Nfa {
            states: vec![State::Match],
            start: 0,
        };
        nfa.start = nfa.emit(particle, 0)?;
        Ok(nfa)
    }

    fn push(&mut self, state: State) -> Load<usize> {
        if self.states.len() >= MAX_STATES {
            return refuse(format!("a content model past {MAX_STATES} states"));
        }
        self.states.push(state);
        Ok(self.states.len() - 1)
    }

    /// The entry of `particle`, its occurrences written out, continuing to
    /// `next`.
    fn emit(&mut self, particle: &Particle, next: usize) -> Load<usize> {
        let (min, max) = particle.occurs();
        let term = |nfa: &mut Nfa, after: usize| nfa.term(particle, after);
        let mut at = match max {
            None => {
                let split = self.push(State::Split {
                    first: next,
                    second: next,
                })?;
                let body = term(&mut *self, split)?;
                if let Some(state) = self.states.get_mut(split) {
                    *state = State::Split {
                        first: body,
                        second: next,
                    };
                }
                split
            }
            Some(max) => {
                let mut tail = next;
                for _ in min..max {
                    let body = term(&mut *self, tail)?;
                    tail = self.push(State::Split {
                        first: body,
                        second: next,
                    })?;
                }
                tail
            }
        };
        for _ in 0..min {
            at = term(&mut *self, at)?;
        }
        Ok(at)
    }

    /// One occurrence of `particle`, continuing to `next`.
    fn term(&mut self, particle: &Particle, next: usize) -> Load<usize> {
        match particle {
            Particle::Element { decl, .. } => self.push(State::Element { decl: *decl, next }),
            Particle::Any { .. } => self.push(State::Any { next }),
            Particle::Sequence { items, .. } => {
                let mut at = next;
                for item in items.iter().rev() {
                    at = self.emit(item, at)?;
                }
                Ok(at)
            }
            Particle::Choice { items, .. } => {
                let mut entries = Vec::new();
                for item in items {
                    entries.push(self.emit(item, next)?);
                }
                let Some(mut at) = entries.pop() else {
                    return self.push(State::Dead);
                };
                for entry in entries.into_iter().rev() {
                    at = self.push(State::Split {
                        first: entry,
                        second: at,
                    })?;
                }
                Ok(at)
            }
        }
    }

    /// Every state `from` reaches without reading, splits followed, added to
    /// `set` once.
    fn close(&self, from: usize, set: &mut Vec<usize>, seen: &mut [bool]) {
        let mut stack = vec![from];
        while let Some(state) = stack.pop() {
            match seen.get_mut(state) {
                Some(seen) if !*seen => *seen = true,
                _ => continue,
            }
            match self.states.get(state) {
                Some(State::Split { first, second }) => {
                    stack.push(*second);
                    stack.push(*first);
                }
                Some(_) => set.push(state),
                None => {}
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Patterns: the subset of the regular-expression language PAGE's needs
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
enum PState {
    Class {
        ranges: Vec<(char, char)>,
        next: usize,
    },
    Split {
        first: usize,
        second: usize,
    },
    Match,
}

/// A `pattern` facet: literals, character-class ranges, groups and `+`,
/// matched against a whole value.
#[derive(Clone, Debug)]
struct Pattern {
    states: Vec<PState>,
    start: usize,
}

enum Re {
    Class(Vec<(char, char)>),
    Concat(Vec<Re>),
    Plus(Box<Re>),
}

type Chars<'a> = std::iter::Peekable<std::str::Chars<'a>>;

impl Pattern {
    fn compile(pattern: &str) -> Load<Pattern> {
        let mut chars = pattern.chars().peekable();
        let re = Pattern::branch(&mut chars, 0)?;
        if chars.next().is_some() {
            return malformed(format!(
                "the pattern {pattern:?} closes a group it never opened"
            ));
        }
        let mut compiled = Pattern {
            states: vec![PState::Match],
            start: 0,
        };
        compiled.start = compiled.emit(&re, 0)?;
        Ok(compiled)
    }

    fn branch(chars: &mut Chars<'_>, depth: usize) -> Load<Re> {
        let mut items = Vec::new();
        while let Some(&c) = chars.peek() {
            let atom = match c {
                ')' => break,
                '(' => {
                    chars.next();
                    if depth >= 32 {
                        return refuse("a pattern nested past 32 groups");
                    }
                    let inner = Pattern::branch(chars, depth + 1)?;
                    if chars.next() != Some(')') {
                        return malformed("a pattern with a group it never closes");
                    }
                    inner
                }
                '[' => {
                    chars.next();
                    Pattern::class(chars)?
                }
                '|' | '.' | '\\' | '?' | '*' | '{' | '}' | ']' | '+' => {
                    return refuse(format!("the pattern construct `{c}`"));
                }
                c => {
                    chars.next();
                    Re::Class(vec![(c, c)])
                }
            };
            if chars.peek() == Some(&'+') {
                chars.next();
                items.push(Re::Plus(Box::new(atom)));
            } else {
                items.push(atom);
            }
        }
        Ok(Re::Concat(items))
    }

    fn class(chars: &mut Chars<'_>) -> Load<Re> {
        let mut ranges = Vec::new();
        loop {
            let Some(c) = chars.next() else {
                return malformed("a pattern with a class it never closes");
            };
            match c {
                ']' if !ranges.is_empty() => break,
                '^' if ranges.is_empty() => return refuse("a negated character class"),
                '\\' | '[' => return refuse(format!("`{c}` inside a character class")),
                c => {
                    let mut ahead = (*chars).clone();
                    let range =
                        ahead.next() == Some('-') && !matches!(ahead.peek(), Some(&']') | None);
                    if range {
                        chars.next();
                        let Some(last) = chars.next() else {
                            return malformed("a pattern with a class it never closes");
                        };
                        if last < c {
                            return malformed("a character range whose end is below its start");
                        }
                        ranges.push((c, last));
                    } else {
                        ranges.push((c, c));
                    }
                }
            }
        }
        Ok(Re::Class(ranges))
    }

    fn push(&mut self, state: PState) -> Load<usize> {
        if self.states.len() >= MAX_STATES {
            return refuse(format!("a pattern past {MAX_STATES} states"));
        }
        self.states.push(state);
        Ok(self.states.len() - 1)
    }

    fn emit(&mut self, re: &Re, next: usize) -> Load<usize> {
        match re {
            Re::Class(ranges) => self.push(PState::Class {
                ranges: ranges.clone(),
                next,
            }),
            Re::Concat(items) => {
                let mut at = next;
                for item in items.iter().rev() {
                    at = self.emit(item, at)?;
                }
                Ok(at)
            }
            Re::Plus(inner) => {
                let split = self.push(PState::Split {
                    first: next,
                    second: next,
                })?;
                let body = self.emit(inner, split)?;
                if let Some(state) = self.states.get_mut(split) {
                    *state = PState::Split {
                        first: body,
                        second: next,
                    };
                }
                Ok(body)
            }
        }
    }

    fn close(&self, from: usize, set: &mut Vec<usize>, seen: &mut [bool]) {
        let mut stack = vec![from];
        while let Some(state) = stack.pop() {
            match seen.get_mut(state) {
                Some(seen) if !*seen => *seen = true,
                _ => continue,
            }
            match self.states.get(state) {
                Some(PState::Split { first, second }) => {
                    stack.push(*second);
                    stack.push(*first);
                }
                Some(_) => set.push(state),
                None => {}
            }
        }
    }

    /// Whether the whole of `value` is in the pattern's language.
    fn matches(&self, value: &str) -> bool {
        let mut seen = vec![false; self.states.len()];
        let mut current = Vec::new();
        self.close(self.start, &mut current, &mut seen);
        for c in value.chars() {
            let mut seen = vec![false; self.states.len()];
            let mut next = Vec::new();
            for &state in &current {
                if let Some(PState::Class {
                    ranges,
                    next: after,
                }) = self.states.get(state)
                {
                    if ranges.iter().any(|&(first, last)| first <= c && c <= last) {
                        self.close(*after, &mut next, &mut seen);
                    }
                }
            }
            current = next;
        }
        current
            .iter()
            .any(|&state| matches!(self.states.get(state), Some(PState::Match)))
    }
}

// ---------------------------------------------------------------------------
// Loading
// ---------------------------------------------------------------------------

/// One schema document and the defaults it sets.
struct Doc<'a> {
    root: &'a Node,
    target: String,
    qualified_elements: bool,
    qualified_attributes: bool,
}

/// A top-level component: the document it is in and its element.
type Raw<'a> = (usize, &'a Node);

#[derive(Clone, Debug)]
struct Body {
    particle: Option<Particle>,
    attributes: Vec<AttributeUse>,
    simple: Option<usize>,
}

struct Loader<'a> {
    docs: Vec<Doc<'a>>,
    complex: BTreeMap<QName, Raw<'a>>,
    simple: BTreeMap<QName, Raw<'a>>,
    groups: BTreeMap<QName, Raw<'a>>,
    attribute_groups: BTreeMap<QName, Raw<'a>>,
    attributes: BTreeMap<QName, Raw<'a>>,
    elements: BTreeMap<QName, Raw<'a>>,
    types: Vec<Type>,
    named: BTreeMap<QName, usize>,
    raw_of: BTreeMap<usize, Raw<'a>>,
    bodies: BTreeMap<usize, Body>,
    building: BTreeSet<usize>,
    group_cache: BTreeMap<QName, Particle>,
    groups_building: BTreeSet<QName>,
    attribute_group_cache: BTreeMap<QName, Vec<AttributeUse>>,
    attribute_groups_building: BTreeSet<QName>,
    attribute_cache: BTreeMap<QName, AttributeUse>,
    decls: Vec<ElementDecl>,
}

/// The XML Schema element `node` is, by local name, or a refusal for an
/// element of another namespace.
fn xsd_name(node: &Node) -> Load<&str> {
    if node.namespace == XSD {
        Ok(&node.local)
    } else {
        refuse(format!("the element {} inside a schema", node.name()))
    }
}

/// `node`'s schema children, its `annotation`s read past.
fn schema_children(node: &Node) -> Load<Vec<&Node>> {
    let mut out = Vec::new();
    for child in &node.children {
        match child {
            Child::Element(element) => {
                if xsd_name(element)? != "annotation" {
                    out.push(element);
                }
            }
            Child::Text(text) => {
                if !text.chars().all(is_xml_space) {
                    return malformed(format!("text inside xsd:{}", node.local));
                }
            }
        }
    }
    Ok(out)
}

/// Refuses every attribute of `node` but `allowed` (and the XML namespace's,
/// which a schema document may carry anywhere).
fn only(node: &Node, allowed: &[&str]) -> Load<()> {
    for attribute in &node.attributes {
        if attribute.namespace == XML_NAMESPACE {
            continue;
        }
        if !attribute.namespace.is_empty() || !allowed.contains(&attribute.local.as_str()) {
            return refuse(format!(
                "the attribute {} on xsd:{}",
                attribute.local, node.local
            ));
        }
    }
    Ok(())
}

fn occurs(node: &Node) -> Load<(u32, Option<u32>)> {
    let count = |text: &str| -> Load<u32> {
        let value: u32 = text
            .trim()
            .parse()
            .or_else(|_| malformed(format!("the occurrence count {text:?}")))?;
        if value > MAX_OCCURS {
            return refuse(format!("an occurrence count past {MAX_OCCURS}"));
        }
        Ok(value)
    };
    let min = match node.attribute("minOccurs") {
        Some(text) => count(text)?,
        None => 1,
    };
    let max = match node.attribute("maxOccurs").map(str::trim) {
        Some("unbounded") => None,
        Some(text) => Some(count(text)?),
        None => Some(1),
    };
    if max.is_some_and(|max| max < min) {
        return malformed("maxOccurs below minOccurs");
    }
    Ok((min, max))
}

impl<'a> Loader<'a> {
    fn new(roots: &'a [Node]) -> Load<Loader<'a>> {
        let mut loader = Loader {
            docs: Vec::new(),
            complex: BTreeMap::new(),
            simple: BTreeMap::new(),
            groups: BTreeMap::new(),
            attribute_groups: BTreeMap::new(),
            attributes: BTreeMap::new(),
            elements: BTreeMap::new(),
            types: Vec::new(),
            named: BTreeMap::new(),
            raw_of: BTreeMap::new(),
            bodies: BTreeMap::new(),
            building: BTreeSet::new(),
            group_cache: BTreeMap::new(),
            groups_building: BTreeSet::new(),
            attribute_group_cache: BTreeMap::new(),
            attribute_groups_building: BTreeSet::new(),
            attribute_cache: BTreeMap::new(),
            decls: Vec::new(),
        };
        for (name, builtin) in BUILTINS {
            loader.types.push(Type::Simple(Simple::Builtin(builtin)));
            loader
                .named
                .insert(QName::new(XSD, name), loader.types.len() - 1);
        }
        let mut imports = Vec::new();
        for root in roots {
            if root.namespace != XSD || root.local != "schema" {
                return malformed(format!("a document whose element is {}", root.name()));
            }
            only(
                root,
                &[
                    "targetNamespace",
                    "elementFormDefault",
                    "attributeFormDefault",
                    "version",
                ],
            )?;
            let form = |name: &str| -> Load<bool> {
                match root.attribute(name) {
                    None | Some("unqualified") => Ok(false),
                    Some("qualified") => Ok(true),
                    Some(other) => malformed(format!("{name}=\"{other}\"")),
                }
            };
            let doc = Doc {
                root,
                target: root.attribute("targetNamespace").unwrap_or("").to_string(),
                qualified_elements: form("elementFormDefault")?,
                qualified_attributes: form("attributeFormDefault")?,
            };
            let at = loader.docs.len();
            for child in schema_children(root)? {
                let kind = xsd_name(child)?;
                if kind == "import" {
                    only(child, &["namespace", "schemaLocation"])?;
                    imports.push(child.attribute("namespace").unwrap_or("").to_string());
                    continue;
                }
                let map = match kind {
                    "complexType" => &mut loader.complex,
                    "simpleType" => &mut loader.simple,
                    "group" => &mut loader.groups,
                    "attributeGroup" => &mut loader.attribute_groups,
                    "attribute" => &mut loader.attributes,
                    "element" => &mut loader.elements,
                    other => return refuse(format!("xsd:{other}")),
                };
                let Some(name) = child.attribute("name") else {
                    return malformed(format!("a top-level xsd:{kind} with no name"));
                };
                let qname = QName::new(&doc.target, name);
                if map.insert(qname.clone(), (at, child)).is_some() {
                    return malformed(format!("two top-level xsd:{kind} named {qname}"));
                }
            }
            loader.docs.push(doc);
        }
        for namespace in imports {
            if !loader.docs.iter().any(|doc| doc.target == namespace) {
                return refuse(format!(
                    "an import of {namespace:?}, which no document loaded with it declares"
                ));
            }
        }
        let named: Vec<(QName, Raw<'a>)> = loader
            .complex
            .iter()
            .chain(loader.simple.iter())
            .map(|(name, raw)| (name.clone(), *raw))
            .collect();
        for (name, raw) in named {
            if loader.named.contains_key(&name) {
                return malformed(format!("two types named {name}"));
            }
            loader.types.push(Type::Unbuilt);
            let id = loader.types.len() - 1;
            loader.named.insert(name, id);
            loader.raw_of.insert(id, raw);
        }
        Ok(loader)
    }

    fn doc(&self, at: usize) -> Load<&Doc<'a>> {
        self.docs
            .get(at)
            .map_or_else(|| malformed("a component of no document"), Ok)
    }

    /// The type `qname` names, as written on `node`.
    fn type_named(&self, node: &Node, qname: &str) -> Load<usize> {
        let Some(name) = node.resolve(qname) else {
            return malformed(format!("the type {qname:?}, whose prefix is unbound"));
        };
        match self.named.get(&name) {
            Some(&id) => Ok(id),
            None if name.namespace == XSD => refuse(format!("the built-in type {}", name.local)),
            None => malformed(format!("the type {name}, which is not declared")),
        }
    }

    /// Builds the named type `id` if it is not built.
    fn build(&mut self, id: usize) -> Load<()> {
        if !matches!(self.types.get(id), Some(Type::Unbuilt)) {
            return Ok(());
        }
        let Some(&(at, node)) = self.raw_of.get(&id) else {
            return malformed("a type with no declaration");
        };
        if node.local == "complexType" {
            self.complex_type(id, at, node)
        } else {
            self.simple_type(id, at, node)
        }
    }

    /// The simple type `id` is, built.
    fn simple(&mut self, id: usize) -> Load<usize> {
        self.build(id)?;
        match self.types.get(id) {
            Some(Type::Simple(_)) => Ok(id),
            _ => malformed("a complex type where a simple type must stand"),
        }
    }

    fn new_type(&mut self) -> usize {
        self.types.push(Type::Unbuilt);
        self.types.len() - 1
    }

    // ---- simple types ----

    fn simple_type(&mut self, id: usize, at: usize, node: &'a Node) -> Load<()> {
        if !self.building.insert(id) {
            return malformed("a simple type derived from itself");
        }
        only(node, &["name"])?;
        let children = schema_children(node)?;
        let [definition] = children.as_slice() else {
            return malformed("an xsd:simpleType without exactly one definition");
        };
        let simple = match xsd_name(definition)? {
            "restriction" => self.restriction(at, definition)?,
            "list" => {
                only(definition, &["itemType"])?;
                let anonymous = schema_children(definition)?;
                let item = match (definition.attribute("itemType"), anonymous.as_slice()) {
                    (Some(qname), []) => {
                        let item = self.type_named(definition, qname)?;
                        self.simple(item)?
                    }
                    (None, [item]) => self.anonymous_simple(at, item)?,
                    _ => return malformed("an xsd:list without exactly one item type"),
                };
                Simple::List { item }
            }
            "union" => {
                only(definition, &["memberTypes"])?;
                if !schema_children(definition)?.is_empty() {
                    return refuse("anonymous member types in an xsd:union");
                }
                let mut members = Vec::new();
                for qname in definition
                    .attribute("memberTypes")
                    .unwrap_or("")
                    .split(is_xml_space)
                    .filter(|name| !name.is_empty())
                {
                    let member = self.type_named(definition, qname)?;
                    members.push(self.simple(member)?);
                }
                if members.is_empty() {
                    return malformed("an xsd:union of no types");
                }
                Simple::Union { members }
            }
            other => return refuse(format!("xsd:{other} inside xsd:simpleType")),
        };
        if let Some(slot) = self.types.get_mut(id) {
            *slot = Type::Simple(simple);
        }
        self.building.remove(&id);
        Ok(())
    }

    fn anonymous_simple(&mut self, at: usize, node: &'a Node) -> Load<usize> {
        if xsd_name(node)? != "simpleType" {
            return malformed(format!("xsd:{} where a simple type must stand", node.local));
        }
        let id = self.new_type();
        self.simple_type(id, at, node)?;
        Ok(id)
    }

    fn restriction(&mut self, at: usize, node: &'a Node) -> Load<Simple> {
        only(node, &["base"])?;
        let children = schema_children(node)?;
        let (base, facets) = match (node.attribute("base"), children.split_first()) {
            (Some(qname), _) => {
                let base = self.type_named(node, qname)?;
                (self.simple(base)?, children.as_slice())
            }
            (None, Some((first, rest))) if first.local == "simpleType" => {
                (self.anonymous_simple(at, first)?, rest)
            }
            _ => return malformed("an xsd:restriction with no base"),
        };
        let mut out = Facets::default();
        for facet in facets {
            let kind = xsd_name(facet)?;
            only(facet, &["value", "fixed"])?;
            let Some(value) = facet.attribute("value") else {
                return malformed(format!("xsd:{kind} with no value"));
            };
            let size = || -> Load<usize> {
                value
                    .trim()
                    .parse()
                    .or_else(|_| malformed(format!("xsd:{kind} value {value:?}")))
            };
            match kind {
                "enumeration" => out.enumeration.push(value.to_string()),
                "pattern" => out.patterns.push(Pattern::compile(value)?),
                "length" => out.length = Some(size()?),
                "minLength" => out.min_length = Some(size()?),
                "maxLength" => out.max_length = Some(size()?),
                "minInclusive" | "maxInclusive" => {
                    let ordered = self.primitive(base).is_some_and(|primitive| {
                        matches!(primitive, Builtin::Float | Builtin::Int | Builtin::Integer)
                    });
                    if !ordered {
                        return refuse(format!("xsd:{kind} on a type that is not a number"));
                    }
                    let mut scratch = Ids::default();
                    if let Err(why) = self.check(base, value, &mut scratch) {
                        return malformed(format!("xsd:{kind} {why}"));
                    }
                    let normalized = WhiteSpace::Collapse.apply(value);
                    if kind == "minInclusive" {
                        out.min_inclusive = Some(normalized);
                    } else {
                        out.max_inclusive = Some(normalized);
                    }
                }
                "whiteSpace" => {
                    out.white_space = Some(match value {
                        "preserve" => WhiteSpace::Preserve,
                        "replace" => WhiteSpace::Replace,
                        "collapse" => WhiteSpace::Collapse,
                        other => return malformed(format!("xsd:whiteSpace {other:?}")),
                    });
                }
                other => return refuse(format!("the facet xsd:{other}")),
            }
        }
        Ok(Simple::Restriction { base, facets: out })
    }

    /// The built-in type `id` restricts, through any number of restrictions;
    /// `None` for a list or a union.
    fn primitive(&self, id: usize) -> Option<Builtin> {
        primitive(&self.types, id)
    }

    /// `value` held to the simple type `id`, during loading: a facet's own
    /// value against its base.
    fn check(&self, id: usize, value: &str, ids: &mut Ids) -> Result<(), String> {
        check(&self.types, id, value, ids)
    }

    // ---- complex types ----

    fn complex_type(&mut self, id: usize, at: usize, node: &'a Node) -> Load<()> {
        if !self.building.insert(id) {
            return malformed("a complex type derived from itself");
        }
        only(node, &["name", "mixed", "abstract"])?;
        match node.attribute("mixed") {
            None | Some("false") => {}
            Some(_) => return refuse("mixed content"),
        }
        let abstract_ = match node.attribute("abstract") {
            None | Some("false") => false,
            Some("true") => true,
            Some(other) => return malformed(format!("abstract=\"{other}\"")),
        };
        let children = schema_children(node)?;
        let body = match children.first().map(|first| first.local.as_str()) {
            Some("complexContent") => {
                let [content, rest @ ..] = children.as_slice() else {
                    return malformed("xsd:complexContent alone");
                };
                if !rest.is_empty() {
                    return malformed("xsd:complexContent beside other content");
                }
                self.complex_content(at, content)?
            }
            Some("simpleContent") => {
                let [content, rest @ ..] = children.as_slice() else {
                    return malformed("xsd:simpleContent alone");
                };
                if !rest.is_empty() {
                    return malformed("xsd:simpleContent beside other content");
                }
                self.simple_content(at, content)?
            }
            _ => {
                let (particle, attributes) = self.particle_and_attributes(at, &children)?;
                Body {
                    particle,
                    attributes,
                    simple: None,
                }
            }
        };
        let content = match (body.simple, &body.particle) {
            (Some(simple), _) => Content::Simple(simple),
            (None, Some(particle)) if !particle.is_empty() => {
                Content::Elements(Nfa::compile(particle)?)
            }
            (None, _) => Content::Empty,
        };
        if let Some(slot) = self.types.get_mut(id) {
            *slot = Type::Complex(Complex {
                abstract_,
                content,
                attributes: body.attributes.clone(),
            });
        }
        self.bodies.insert(id, body);
        self.building.remove(&id);
        Ok(())
    }

    /// The built body of the complex type `id`, for a type extending it.
    fn base_body(&mut self, node: &Node) -> Load<Body> {
        let Some(qname) = node.attribute("base") else {
            return malformed("an xsd:extension with no base");
        };
        let base = self.type_named(node, qname)?;
        if self.building.contains(&base) {
            return malformed("a type derived from itself");
        }
        self.build(base)?;
        match self.types.get(base) {
            Some(Type::Simple(_)) => Ok(Body {
                particle: None,
                attributes: Vec::new(),
                simple: Some(base),
            }),
            Some(Type::Complex(_)) => self
                .bodies
                .get(&base)
                .cloned()
                .map_or_else(|| malformed("a base type not built"), Ok),
            _ => malformed("a base type not built"),
        }
    }

    fn complex_content(&mut self, at: usize, node: &'a Node) -> Load<Body> {
        only(node, &[])?;
        let children = schema_children(node)?;
        let [extension] = children.as_slice() else {
            return malformed("xsd:complexContent without exactly one derivation");
        };
        match xsd_name(extension)? {
            "extension" => {}
            other => return refuse(format!("xsd:{other} of a complex type")),
        }
        only(extension, &["base"])?;
        let base = self.base_body(extension)?;
        if base.simple.is_some() {
            return refuse("complex content extending simple content");
        }
        let (particle, attributes) =
            self.particle_and_attributes(at, &schema_children(extension)?)?;
        let particle = match (base.particle, particle) {
            (Some(inherited), Some(own)) if !inherited.is_empty() && !own.is_empty() => {
                Some(Particle::Sequence {
                    items: vec![inherited, own],
                    min: 1,
                    max: Some(1),
                })
            }
            (Some(inherited), Some(own)) if inherited.is_empty() => Some(own),
            (Some(inherited), _) => Some(inherited),
            (None, own) => own,
        };
        Ok(Body {
            particle,
            attributes: joined(base.attributes, attributes)?,
            simple: None,
        })
    }

    fn simple_content(&mut self, at: usize, node: &'a Node) -> Load<Body> {
        only(node, &[])?;
        let children = schema_children(node)?;
        let [extension] = children.as_slice() else {
            return malformed("xsd:simpleContent without exactly one derivation");
        };
        match xsd_name(extension)? {
            "extension" => {}
            other => return refuse(format!("xsd:{other} of simple content")),
        }
        only(extension, &["base"])?;
        let base = self.base_body(extension)?;
        let Some(simple) = base.simple else {
            return malformed("simple content extending a type without it");
        };
        let (particle, attributes) =
            self.particle_and_attributes(at, &schema_children(extension)?)?;
        if particle.is_some() {
            return malformed("simple content with a content model");
        }
        Ok(Body {
            particle: None,
            attributes: joined(base.attributes, attributes)?,
            simple: Some(simple),
        })
    }

    /// A content model's particle, if it has one, then its attributes.
    fn particle_and_attributes(
        &mut self,
        at: usize,
        children: &[&'a Node],
    ) -> Load<(Option<Particle>, Vec<AttributeUse>)> {
        let mut particle = None;
        let mut attributes = Vec::new();
        for (i, child) in children.iter().enumerate() {
            match xsd_name(child)? {
                "sequence" | "choice" | "group" if i == 0 => {
                    particle = Some(self.particle(at, child)?);
                }
                "attribute" => attributes.push(self.attribute_use(at, child)?),
                "attributeGroup" => {
                    only(child, &["ref"])?;
                    let Some(qname) = child.attribute("ref") else {
                        return malformed("an xsd:attributeGroup reference with no ref");
                    };
                    let Some(name) = child.resolve(qname) else {
                        return malformed(format!("the attribute group {qname:?}"));
                    };
                    let uses = self.attribute_group(&name)?;
                    attributes = joined(attributes, uses)?;
                }
                other => return refuse(format!("xsd:{other} in a complex type")),
            }
        }
        Ok((particle, joined(attributes, Vec::new())?))
    }

    fn particle(&mut self, at: usize, node: &'a Node) -> Load<Particle> {
        match xsd_name(node)? {
            "element" => {
                only(node, &["name", "type", "minOccurs", "maxOccurs"])?;
                let (min, max) = occurs(node)?;
                let decl = self.element_decl(at, node, false)?;
                Ok(Particle::Element { decl, min, max })
            }
            kind @ ("sequence" | "choice") => {
                only(node, &["minOccurs", "maxOccurs"])?;
                let (min, max) = occurs(node)?;
                let mut items = Vec::new();
                for child in schema_children(node)? {
                    items.push(self.particle(at, child)?);
                }
                Ok(if kind == "sequence" {
                    Particle::Sequence { items, min, max }
                } else {
                    Particle::Choice { items, min, max }
                })
            }
            "group" => {
                only(node, &["ref", "minOccurs", "maxOccurs"])?;
                let (min, max) = occurs(node)?;
                let Some(qname) = node.attribute("ref") else {
                    return malformed("an xsd:group reference with no ref");
                };
                let Some(name) = node.resolve(qname) else {
                    return malformed(format!("the group {qname:?}"));
                };
                let group = self.group(&name)?;
                Ok(Particle::Sequence {
                    items: vec![group],
                    min,
                    max,
                })
            }
            "any" => {
                only(
                    node,
                    &["namespace", "processContents", "minOccurs", "maxOccurs"],
                )?;
                match node.attribute("namespace") {
                    None | Some("##any") => {}
                    Some(other) => return refuse(format!("a wildcard for {other:?}")),
                }
                match node.attribute("processContents") {
                    Some("lax") => {}
                    other => {
                        return refuse(format!(
                            "a wildcard processed {}",
                            other.unwrap_or("strict")
                        ))
                    }
                }
                let (min, max) = occurs(node)?;
                Ok(Particle::Any { min, max })
            }
            other => refuse(format!("xsd:{other} in a content model")),
        }
    }

    fn group(&mut self, name: &QName) -> Load<Particle> {
        if let Some(group) = self.group_cache.get(name) {
            return Ok(group.clone());
        }
        let Some(&(at, node)) = self.groups.get(name) else {
            return malformed(format!("the group {name}, which is not declared"));
        };
        if !self.groups_building.insert(name.clone()) {
            return malformed(format!("the group {name} inside itself"));
        }
        only(node, &["name"])?;
        let children = schema_children(node)?;
        let [model] = children.as_slice() else {
            return malformed(format!("the group {name} without exactly one model"));
        };
        let particle = match xsd_name(model)? {
            "sequence" | "choice" => self.particle(at, model)?,
            other => return refuse(format!("xsd:{other} as a group's model")),
        };
        self.groups_building.remove(name);
        self.group_cache.insert(name.clone(), particle.clone());
        Ok(particle)
    }

    /// An element declaration: a global one when `global`, else a local one,
    /// named by its document's form.
    fn element_decl(&mut self, at: usize, node: &'a Node, global: bool) -> Load<usize> {
        let Some(local) = node.attribute("name") else {
            return refuse("an element declaration with no name (a reference)");
        };
        let doc = self.doc(at)?;
        let namespace = if global || doc.qualified_elements {
            doc.target.clone()
        } else {
            String::new()
        };
        let mut anonymous = None;
        for child in schema_children(node)? {
            match xsd_name(child)? {
                "complexType" if anonymous.is_none() => anonymous = Some(child),
                other => return refuse(format!("xsd:{other} inside an element declaration")),
            }
        }
        let ty = match (node.attribute("type"), anonymous) {
            (Some(qname), None) => self.type_named(node, qname)?,
            (None, Some(anonymous)) => {
                let id = self.new_type();
                self.complex_type(id, at, anonymous)?;
                id
            }
            (None, None) => return refuse("an element declaration with no type"),
            (Some(_), Some(_)) => return malformed("an element declaration with two types"),
        };
        self.decls.push(ElementDecl {
            name: QName::new(&namespace, local),
            ty,
        });
        Ok(self.decls.len() - 1)
    }

    // ---- attributes ----

    fn attribute_use(&mut self, at: usize, node: &'a Node) -> Load<AttributeUse> {
        only(node, &["name", "type", "use", "fixed", "form", "ref"])?;
        let required = match node.attribute("use") {
            None | Some("optional") => false,
            Some("required") => true,
            Some(other) => return refuse(format!("use=\"{other}\"")),
        };
        let fixed = node.attribute("fixed").map(str::to_string);
        if let Some(qname) = node.attribute("ref") {
            if node.attribute("name").is_some()
                || node.attribute("type").is_some()
                || node.attribute("form").is_some()
            {
                return malformed("an attribute reference that also declares");
            }
            let Some(name) = node.resolve(qname) else {
                return malformed(format!("the attribute {qname:?}"));
            };
            let global = self.global_attribute(&name)?;
            let fixed = fixed.or_else(|| global.fixed.clone());
            return Ok(AttributeUse {
                required,
                fixed,
                ..global
            });
        }
        let Some(local) = node.attribute("name") else {
            return malformed("an attribute with neither name nor ref");
        };
        let doc = self.doc(at)?;
        let qualified = match node.attribute("form") {
            None => doc.qualified_attributes,
            Some("qualified") => true,
            Some("unqualified") => false,
            Some(other) => return malformed(format!("form=\"{other}\"")),
        };
        let namespace = if qualified {
            doc.target.clone()
        } else {
            String::new()
        };
        let ty = self.attribute_type(at, node)?;
        Ok(AttributeUse {
            name: QName::new(&namespace, local),
            ty,
            required,
            fixed,
        })
    }

    fn attribute_type(&mut self, at: usize, node: &'a Node) -> Load<usize> {
        let children = schema_children(node)?;
        match (node.attribute("type"), children.as_slice()) {
            (Some(qname), []) => {
                let ty = self.type_named(node, qname)?;
                self.simple(ty)
            }
            (None, [anonymous]) => self.anonymous_simple(at, anonymous),
            (None, []) => refuse("an attribute declaration with no type"),
            _ => malformed("an attribute declaration with two types"),
        }
    }

    fn global_attribute(&mut self, name: &QName) -> Load<AttributeUse> {
        if let Some(found) = self.attribute_cache.get(name) {
            return Ok(found.clone());
        }
        let Some(&(at, node)) = self.attributes.get(name) else {
            return malformed(format!("the attribute {name}, which is not declared"));
        };
        only(node, &["name", "type", "fixed"])?;
        let ty = self.attribute_type(at, node)?;
        let found = AttributeUse {
            name: name.clone(),
            ty,
            required: false,
            fixed: node.attribute("fixed").map(str::to_string),
        };
        self.attribute_cache.insert(name.clone(), found.clone());
        Ok(found)
    }

    fn attribute_group(&mut self, name: &QName) -> Load<Vec<AttributeUse>> {
        if let Some(uses) = self.attribute_group_cache.get(name) {
            return Ok(uses.clone());
        }
        let Some(&(at, node)) = self.attribute_groups.get(name) else {
            return malformed(format!("the attribute group {name}, which is not declared"));
        };
        if !self.attribute_groups_building.insert(name.clone()) {
            return malformed(format!("the attribute group {name} inside itself"));
        }
        only(node, &["name"])?;
        let mut uses = Vec::new();
        for child in schema_children(node)? {
            match xsd_name(child)? {
                "attribute" => uses.push(self.attribute_use(at, child)?),
                "attributeGroup" => {
                    only(child, &["ref"])?;
                    let Some(qname) = child.attribute("ref") else {
                        return malformed("an xsd:attributeGroup reference with no ref");
                    };
                    let Some(inner) = child.resolve(qname) else {
                        return malformed(format!("the attribute group {qname:?}"));
                    };
                    let more = self.attribute_group(&inner)?;
                    uses = joined(uses, more)?;
                }
                other => return refuse(format!("xsd:{other} in an attribute group")),
            }
        }
        let uses = joined(uses, Vec::new())?;
        self.attribute_groups_building.remove(name);
        self.attribute_group_cache
            .insert(name.clone(), uses.clone());
        Ok(uses)
    }

    fn finish(mut self) -> Load<Schema> {
        let ids: Vec<usize> = self.raw_of.keys().copied().collect();
        for id in ids {
            self.build(id)?;
        }
        let mut globals = BTreeMap::new();
        let elements: Vec<(QName, Raw<'a>)> = self
            .elements
            .iter()
            .map(|(name, raw)| (name.clone(), *raw))
            .collect();
        for (name, (at, node)) in elements {
            only(node, &["name", "type"])?;
            let decl = self.element_decl(at, node, true)?;
            globals.insert(name, decl);
        }
        let attributes: Vec<QName> = self.attributes.keys().cloned().collect();
        let mut global_attributes = BTreeMap::new();
        for name in attributes {
            let found = self.global_attribute(&name)?;
            global_attributes.insert(name, found);
        }
        if self.types.iter().any(|ty| matches!(ty, Type::Unbuilt)) {
            return malformed("a type left unbuilt");
        }
        Ok(Schema {
            types: self.types,
            elements: self.decls,
            globals,
            global_attributes,
        })
    }
}

/// Two lists of attribute uses as one, refusing a name given twice.
fn joined(mut first: Vec<AttributeUse>, second: Vec<AttributeUse>) -> Load<Vec<AttributeUse>> {
    first.extend(second);
    let mut names = BTreeSet::new();
    for attribute in &first {
        if !names.insert(attribute.name.clone()) {
            return malformed(format!("the attribute {} declared twice", attribute.name));
        }
    }
    Ok(first)
}

// ---------------------------------------------------------------------------
// Simple values
// ---------------------------------------------------------------------------

/// The `ID`s a document defines and the `IDREF`s it makes.
#[derive(Clone, Debug, Default)]
struct Ids {
    defined: BTreeSet<String>,
    duplicates: Vec<String>,
    references: Vec<String>,
}

fn primitive(types: &[Type], mut id: usize) -> Option<Builtin> {
    loop {
        match types.get(id)? {
            Type::Simple(Simple::Builtin(builtin)) => return Some(*builtin),
            Type::Simple(Simple::Restriction { base, .. }) => id = *base,
            _ => return None,
        }
    }
}

/// How the type `id`'s length facets count: a list's items, hexBinary's
/// octets, or any other type's characters.
fn length_of(types: &[Type], mut id: usize, value: &str) -> usize {
    loop {
        match types.get(id) {
            Some(Type::Simple(Simple::Restriction { base, .. })) => id = *base,
            Some(Type::Simple(Simple::List { .. }))
            | Some(Type::Simple(Simple::Builtin(Builtin::IdRefs))) => {
                return value.split(' ').filter(|item| !item.is_empty()).count();
            }
            Some(Type::Simple(Simple::Builtin(Builtin::HexBinary))) => return value.len() / 2,
            _ => return value.chars().count(),
        }
    }
}

fn white_space(types: &[Type], id: usize) -> WhiteSpace {
    match types.get(id) {
        Some(Type::Simple(Simple::Builtin(Builtin::String))) => WhiteSpace::Preserve,
        Some(Type::Simple(Simple::Builtin(_))) => WhiteSpace::Collapse,
        Some(Type::Simple(Simple::Restriction { base, facets })) => facets
            .white_space
            .unwrap_or_else(|| white_space(types, *base)),
        Some(Type::Simple(Simple::List { .. })) => WhiteSpace::Collapse,
        _ => WhiteSpace::Preserve,
    }
}

/// `raw` held to the simple type `id`: normalised by its white-space rule,
/// then its lexical space and every facet on the way to its built-in type.
fn check(types: &[Type], id: usize, raw: &str, ids: &mut Ids) -> Result<(), String> {
    let value = white_space(types, id).apply(raw);
    match types.get(id) {
        Some(Type::Simple(Simple::Builtin(builtin))) => lexical(*builtin, &value, ids),
        Some(Type::Simple(Simple::Restriction { base, facets })) => {
            check(types, *base, &value, ids)?;
            facets_hold(types, *base, facets, &value)
        }
        Some(Type::Simple(Simple::List { item })) => {
            for token in value.split(' ').filter(|token| !token.is_empty()) {
                check(types, *item, token, ids)?;
            }
            Ok(())
        }
        Some(Type::Simple(Simple::Union { members })) => {
            for member in members {
                let mut trial = ids.clone();
                if check(types, *member, &value, &mut trial).is_ok() {
                    *ids = trial;
                    return Ok(());
                }
            }
            Err(format!("{value:?} is in none of the union's types"))
        }
        _ => Err("a value of a type that is not simple".to_string()),
    }
}

fn facets_hold(types: &[Type], base: usize, facets: &Facets, value: &str) -> Result<(), String> {
    let primitive = primitive(types, base);
    let ws = white_space(types, base);
    if !facets.enumeration.is_empty()
        && !facets
            .enumeration
            .iter()
            .any(|allowed| equal(primitive, value, &ws.apply(allowed)))
    {
        return Err(format!("{value:?} is not one of the enumeration"));
    }
    if !facets.patterns.is_empty() && !facets.patterns.iter().any(|p| p.matches(value)) {
        return Err(format!("{value:?} does not match the pattern"));
    }
    let length = length_of(types, base, value);
    if facets.length.is_some_and(|n| length != n)
        || facets.min_length.is_some_and(|n| length < n)
        || facets.max_length.is_some_and(|n| length > n)
    {
        return Err(format!("{value:?} has a length of {length}"));
    }
    for (bound, below) in [
        (&facets.min_inclusive, true),
        (&facets.max_inclusive, false),
    ] {
        let Some(bound) = bound else {
            continue;
        };
        let order = compare(primitive, value, bound);
        let holds = match order {
            Some(Ordering::Less) => !below,
            Some(Ordering::Greater) => below,
            Some(Ordering::Equal) => true,
            None => false,
        };
        if !holds {
            return Err(format!("{value:?} is out of the range"));
        }
    }
    Ok(())
}

/// Whether two normalised values of a type whose built-in type is
/// `primitive` are one value.
fn equal(primitive: Option<Builtin>, a: &str, b: &str) -> bool {
    match primitive {
        Some(Builtin::Float) => match (float(a), float(b)) {
            (Some(x), Some(y)) => x == y || (x.is_nan() && y.is_nan()),
            _ => a == b,
        },
        Some(Builtin::Int | Builtin::Integer) => {
            matches!((integer(a), integer(b)), (Some(x), Some(y)) if x == y)
        }
        Some(Builtin::Boolean) => {
            let truth = |v: &str| matches!(v, "true" | "1");
            truth(a) == truth(b)
        }
        _ => a == b,
    }
}

/// The order of two normalised numbers of the built-in type `primitive`.
fn compare(primitive: Option<Builtin>, a: &str, b: &str) -> Option<Ordering> {
    match primitive {
        Some(Builtin::Float) => float(a)?.partial_cmp(&float(b)?),
        Some(Builtin::Int | Builtin::Integer) => {
            let (x, y) = (integer(a)?, integer(b)?);
            Some(compare_integers(&x, &y))
        }
        _ => None,
    }
}

/// An `integer`'s canonical form: a minus sign unless it is zero, and its
/// digits without leading zeros.
fn integer(value: &str) -> Option<String> {
    let (negative, digits) = match value.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, value.strip_prefix('+').unwrap_or(value)),
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let digits = digits.trim_start_matches('0');
    Some(match (negative, digits.is_empty()) {
        (_, true) => "0".to_string(),
        (true, false) => format!("-{digits}"),
        (false, false) => digits.to_string(),
    })
}

fn compare_integers(a: &str, b: &str) -> Ordering {
    match (a.strip_prefix('-'), b.strip_prefix('-')) {
        (Some(x), Some(y)) => compare_magnitudes(y, x),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => compare_magnitudes(a, b),
    }
}

fn compare_magnitudes(a: &str, b: &str) -> Ordering {
    a.len().cmp(&b.len()).then_with(|| a.cmp(b))
}

/// A `float`'s value, its lexical form held to Part 2's: a decimal mantissa
/// and an optional exponent, or `INF`, `-INF` or `NaN`.
fn float(value: &str) -> Option<f32> {
    match value {
        "INF" => return Some(f32::INFINITY),
        "-INF" => return Some(f32::NEG_INFINITY),
        "NaN" => return Some(f32::NAN),
        _ => {}
    }
    let bytes = value.as_bytes();
    let mut at = usize::from(matches!(bytes.first(), Some(b'+' | b'-')));
    let digits = |at: &mut usize| {
        let start = *at;
        while bytes.get(*at).is_some_and(u8::is_ascii_digit) {
            *at += 1;
        }
        *at - start
    };
    let whole = digits(&mut at);
    let mut fraction = 0;
    if bytes.get(at) == Some(&b'.') {
        at += 1;
        fraction = digits(&mut at);
    }
    if whole + fraction == 0 {
        return None;
    }
    if matches!(bytes.get(at), Some(b'e' | b'E')) {
        at += 1;
        if matches!(bytes.get(at), Some(b'+' | b'-')) {
            at += 1;
        }
        if digits(&mut at) == 0 {
            return None;
        }
    }
    if at != bytes.len() {
        return None;
    }
    value.parse().ok()
}

fn days_in(year: i64, month: u32) -> u32 {
    // Part 2's years count 1 BCE as -0001, so the leap rule reads one more.
    let year = if year < 0 { year + 1 } else { year };
    match month {
        4 | 6 | 9 | 11 => 30,
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        _ => 31,
    }
}

/// A year: an optional minus, four digits or more with no leading zero past
/// four, and not 0000. The rest of the text after it.
fn year(value: &str) -> Option<(i64, &str)> {
    let (negative, rest) = match value.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, value),
    };
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    let text = rest.get(..digits)?;
    if digits < 4 || (digits > 4 && text.starts_with('0')) {
        return None;
    }
    let year: i64 = text.parse().ok()?;
    if year == 0 {
        return None;
    }
    Some((if negative { -year } else { year }, rest.get(digits..)?))
}

/// Two digits, and the rest of the text after them.
fn two(value: &str) -> Option<(u32, &str)> {
    let text = value.get(..2)?;
    if !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((text.parse().ok()?, value.get(2..)?))
}

/// An optional time zone and nothing after it: `Z`, or a sign, hours to 14
/// and minutes, `+14:00` the furthest.
fn zone(value: &str) -> bool {
    if value.is_empty() || value == "Z" {
        return true;
    }
    let Some(rest) = value.strip_prefix('+').or_else(|| value.strip_prefix('-')) else {
        return false;
    };
    let Some((hours, rest)) = two(rest) else {
        return false;
    };
    let Some(rest) = rest.strip_prefix(':') else {
        return false;
    };
    let Some((minutes, rest)) = two(rest) else {
        return false;
    };
    rest.is_empty() && minutes < 60 && (hours < 14 || (hours == 14 && minutes == 0))
}

/// A year and a month, and the rest of the text after them.
fn year_month(value: &str) -> Option<(i64, u32, &str)> {
    let (year, rest) = year(value)?;
    let (month, rest) = two(rest.strip_prefix('-')?)?;
    (1..=12).contains(&month).then_some((year, month, rest))
}

/// A date, and the rest of the text after it.
fn day(value: &str) -> Option<&str> {
    let (year, month, rest) = year_month(value)?;
    let (day, rest) = two(rest.strip_prefix('-')?)?;
    (1..=days_in(year, month)).contains(&day).then_some(rest)
}

fn date_time(value: &str) -> bool {
    let Some(rest) = day(value).and_then(|rest| rest.strip_prefix('T')) else {
        return false;
    };
    let Some((hours, rest)) = two(rest) else {
        return false;
    };
    let Some((minutes, rest)) = rest.strip_prefix(':').and_then(two) else {
        return false;
    };
    let Some((seconds, mut rest)) = rest.strip_prefix(':').and_then(two) else {
        return false;
    };
    let mut fraction_zero = true;
    if let Some(after) = rest.strip_prefix('.') {
        let digits = after.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            return false;
        }
        fraction_zero = after.bytes().take(digits).all(|b| b == b'0');
        rest = after.get(digits..).unwrap_or("");
    }
    let midnight = hours == 24 && minutes == 0 && seconds == 0 && fraction_zero;
    (hours < 24 || midnight) && minutes < 60 && seconds < 60 && zone(rest)
}

fn language(value: &str) -> bool {
    let mut parts = value.split('-');
    let first = parts.next().unwrap_or("");
    let alpha =
        |part: &str| (1..=8).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_alphabetic());
    let alphanumeric = |part: &str| {
        (1..=8).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_alphanumeric())
    };
    alpha(first) && parts.all(alphanumeric)
}

fn name_start(c: char) -> bool {
    matches!(c,
        'A'..='Z' | '_' | 'a'..='z'
        | '\u{C0}'..='\u{D6}' | '\u{D8}'..='\u{F6}' | '\u{F8}'..='\u{2FF}'
        | '\u{370}'..='\u{37D}' | '\u{37F}'..='\u{1FFF}' | '\u{200C}'..='\u{200D}'
        | '\u{2070}'..='\u{218F}' | '\u{2C00}'..='\u{2FEF}' | '\u{3001}'..='\u{D7FF}'
        | '\u{F900}'..='\u{FDCF}' | '\u{FDF0}'..='\u{FFFD}' | '\u{10000}'..='\u{EFFFF}')
}

fn name_char(c: char) -> bool {
    name_start(c)
        || matches!(c, '-' | '.' | '0'..='9' | '\u{B7}' | '\u{300}'..='\u{36F}' | '\u{203F}'..='\u{2040}')
}

/// Whether `value` is an XML name with no colon.
fn ncname(value: &str) -> bool {
    let mut chars = value.chars();
    chars.next().is_some_and(name_start) && chars.all(name_char)
}

/// `value`, already normalised, held to the lexical space of `builtin`.
fn lexical(builtin: Builtin, value: &str, ids: &mut Ids) -> Result<(), String> {
    let valid = match builtin {
        Builtin::String | Builtin::AnyUri => true,
        Builtin::Boolean => matches!(value, "true" | "false" | "1" | "0"),
        Builtin::Float => float(value).is_some(),
        Builtin::Integer => integer(value).is_some(),
        Builtin::Int => integer(value).is_some_and(|n| {
            compare_integers(&n, "-2147483648") != Ordering::Less
                && compare_integers(&n, "2147483647") != Ordering::Greater
        }),
        Builtin::Date => day(value).is_some_and(zone),
        Builtin::DateTime => date_time(value),
        Builtin::GYear => year(value).is_some_and(|(_, rest)| zone(rest)),
        Builtin::GYearMonth => year_month(value).is_some_and(|(_, _, rest)| zone(rest)),
        Builtin::Language => language(value),
        Builtin::HexBinary => value.len() % 2 == 0 && value.bytes().all(|b| b.is_ascii_hexdigit()),
        Builtin::Id => {
            let valid = ncname(value);
            if valid && !ids.defined.insert(value.to_string()) {
                ids.duplicates.push(value.to_string());
            }
            valid
        }
        Builtin::IdRef => {
            let valid = ncname(value);
            if valid {
                ids.references.push(value.to_string());
            }
            valid
        }
        Builtin::IdRefs => {
            let items: Vec<&str> = value.split(' ').filter(|item| !item.is_empty()).collect();
            let valid = !items.is_empty() && items.iter().all(|item| ncname(item));
            if valid {
                ids.references
                    .extend(items.iter().map(|item| item.to_string()));
            }
            valid
        }
    };
    if valid {
        Ok(())
    } else {
        Err(format!("{value:?} is not a valid {builtin:?}"))
    }
}

// ---------------------------------------------------------------------------
// Assessing a document
// ---------------------------------------------------------------------------

impl Schema {
    /// Loads the schema documents in `documents` together: one schema set,
    /// in which each may refer to the others' components.
    ///
    /// # Errors
    ///
    /// A document that is not well-formed, not a schema, or holds a construct
    /// the validator does not implement — refused by name.
    pub fn load(documents: &[&[u8]]) -> Result<Schema, SchemaError> {
        let mut roots = Vec::new();
        for document in documents {
            roots.push(read(document).map_err(|why| SchemaError(format!("not XML: {why}")))?);
        }
        Loader::new(&roots)?.finish()
    }

    /// Holds `document` to the schema.
    ///
    /// # Errors
    ///
    /// Every problem found, in document order.
    pub fn validate(&self, document: &[u8]) -> Result<(), Vec<Problem>> {
        let root = match read(document) {
            Ok(root) => root,
            Err(why) => {
                return Err(vec![Problem {
                    kind: Kind::NotXml,
                    at: String::new(),
                    detail: why,
                }])
            }
        };
        let mut run = Run {
            schema: self,
            problems: Vec::new(),
            ids: Ids::default(),
        };
        let path = format!("/{}", root.local);
        match self.globals.get(&root.name()) {
            Some(&decl) => run.element(&root, decl, &path),
            None => run.problem(
                Kind::Root,
                &path,
                format!("no global declaration of {}", root.name()),
            ),
        }
        let Ids {
            defined,
            duplicates,
            references,
        } = std::mem::take(&mut run.ids);
        for id in duplicates {
            run.problem(
                Kind::DuplicateId,
                &path,
                format!("the ID {id:?} is given twice"),
            );
        }
        for reference in references {
            if !defined.contains(&reference) {
                run.problem(Kind::UnknownIdref, &path, format!("no ID is {reference:?}"));
            }
        }
        if run.problems.is_empty() {
            Ok(())
        } else {
            Err(run.problems)
        }
    }
}

/// One assessment of one document.
struct Run<'s> {
    schema: &'s Schema,
    problems: Vec<Problem>,
    ids: Ids,
}

impl Run<'_> {
    fn problem(&mut self, kind: Kind, at: &str, detail: String) {
        self.problems.push(Problem {
            kind,
            at: at.to_string(),
            detail,
        });
    }

    fn value(&mut self, ty: usize, raw: &str, at: &str, what: &str) {
        if let Err(why) = check(&self.schema.types, ty, raw, &mut self.ids) {
            self.problem(Kind::Value, at, format!("{what}: {why}"));
        }
    }

    /// `node` against the declaration `decl`.
    fn element(&mut self, node: &Node, decl: usize, path: &str) {
        let schema = self.schema;
        let Some(declared) = schema.elements.get(decl) else {
            return;
        };
        match schema.types.get(declared.ty) {
            Some(Type::Simple(_)) => {
                self.attributes(node, &[], path);
                if let Some(child) = node.elements().next() {
                    self.problem(
                        Kind::Unexpected,
                        path,
                        format!("the element {}", child.name()),
                    );
                }
                self.value(declared.ty, &node.text(), path, "the element's text");
            }
            Some(Type::Complex(complex)) => {
                if complex.abstract_ {
                    self.problem(
                        Kind::Abstract,
                        path,
                        format!("{} is of an abstract type", node.name()),
                    );
                }
                self.attributes(node, &complex.attributes, path);
                match &complex.content {
                    Content::Empty => {
                        if let Some(child) = node.elements().next() {
                            self.problem(
                                Kind::Unexpected,
                                path,
                                format!("the element {} in empty content", child.name()),
                            );
                        }
                        if !node.text().is_empty() {
                            self.problem(
                                Kind::Text,
                                path,
                                "character data in empty content".into(),
                            );
                        }
                    }
                    Content::Simple(ty) => {
                        if let Some(child) = node.elements().next() {
                            self.problem(
                                Kind::Unexpected,
                                path,
                                format!("the element {}", child.name()),
                            );
                        }
                        self.value(*ty, &node.text(), path, "the element's text");
                    }
                    Content::Elements(nfa) => {
                        if !node.text().chars().all(is_xml_space) {
                            self.problem(
                                Kind::Text,
                                path,
                                "character data in element-only content".into(),
                            );
                        }
                        self.children(node, nfa, path);
                    }
                }
            }
            _ => self.problem(Kind::Value, path, "an element of no built type".into()),
        }
    }

    /// `node`'s element children run through `nfa`, each assessed against
    /// the declaration that took it.
    fn children(&mut self, node: &Node, nfa: &Nfa, path: &str) {
        let schema = self.schema;
        let mut seen = vec![false; nfa.states.len()];
        let mut current = Vec::new();
        nfa.close(nfa.start, &mut current, &mut seen);
        for (index, child) in node.elements().enumerate() {
            let name = child.name();
            let child_path = format!("{path}/{}[{}]", child.local, index + 1);
            let mut seen = vec![false; nfa.states.len()];
            let mut next = Vec::new();
            let mut taken: Option<Option<usize>> = None;
            for &state in &current {
                if let Some(State::Element { decl, next: after }) = nfa.states.get(state) {
                    if schema.elements.get(*decl).is_some_and(|d| d.name == name) {
                        taken.get_or_insert(Some(*decl));
                        nfa.close(*after, &mut next, &mut seen);
                    }
                }
            }
            for &state in &current {
                if let Some(State::Any { next: after }) = nfa.states.get(state) {
                    taken.get_or_insert(None);
                    nfa.close(*after, &mut next, &mut seen);
                }
            }
            match taken {
                None => {
                    self.problem(Kind::Unexpected, &child_path, format!("the element {name}"));
                    return;
                }
                Some(Some(decl)) => self.element(child, decl, &child_path),
                Some(None) => self.lax(child, &child_path),
            }
            current = next;
        }
        if !current
            .iter()
            .any(|&state| matches!(nfa.states.get(state), Some(State::Match)))
        {
            self.problem(
                Kind::Incomplete,
                path,
                "the content ends before its model does".into(),
            );
        }
    }

    /// An element a lax wildcard took: held to a global declaration where
    /// one exists, and otherwise its declared attributes and its children
    /// are, likewise.
    fn lax(&mut self, node: &Node, path: &str) {
        let schema = self.schema;
        if let Some(&decl) = schema.globals.get(&node.name()) {
            self.element(node, decl, path);
            return;
        }
        for attribute in &node.attributes {
            let name = QName::new(&attribute.namespace, &attribute.local);
            if let Some(declared) = schema.global_attributes.get(&name) {
                self.value(
                    declared.ty,
                    &attribute.value,
                    path,
                    &format!("the attribute {name}"),
                );
            }
        }
        for (index, child) in node.elements().enumerate() {
            self.lax(child, &format!("{path}/{}[{}]", child.local, index + 1));
        }
    }

    fn attributes(&mut self, node: &Node, uses: &[AttributeUse], path: &str) {
        let schema = self.schema;
        for attribute in &node.attributes {
            let name = QName::new(&attribute.namespace, &attribute.local);
            if attribute.namespace == XSI {
                if attribute.local != "schemaLocation" {
                    self.problem(
                        Kind::Xsi,
                        path,
                        format!("the attribute xsi:{}", attribute.local),
                    );
                }
                continue;
            }
            let Some(declared) = uses.iter().find(|u| u.name == name) else {
                self.problem(Kind::Undeclared, path, format!("the attribute {name}"));
                continue;
            };
            let before = self.problems.len();
            self.value(
                declared.ty,
                &attribute.value,
                path,
                &format!("the attribute {name}"),
            );
            if self.problems.len() > before {
                continue;
            }
            if let Some(fixed) = &declared.fixed {
                let ws = white_space(&schema.types, declared.ty);
                let primitive = primitive(&schema.types, declared.ty);
                if !equal(primitive, &ws.apply(&attribute.value), &ws.apply(fixed)) {
                    self.problem(
                        Kind::Fixed,
                        path,
                        format!("the attribute {name} is fixed at {fixed:?}"),
                    );
                }
            }
        }
        for declared in uses.iter().filter(|u| u.required) {
            let present = node
                .attributes
                .iter()
                .any(|a| a.namespace == declared.name.namespace && a.local == declared.name.local);
            if !present {
                self.problem(
                    Kind::Missing,
                    path,
                    format!("the attribute {}", declared.name),
                );
            }
        }
    }
}
