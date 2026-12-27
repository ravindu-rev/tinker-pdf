//! An EPUB content document, read into an element tree (gap 31, milestone 8).
//!
//! This is the join between `tinker-pdf-xml`'s event stream and
//! `tinker-pdf-css`'s [`tinker_pdf_css::Element`] trait, and it is the only
//! file in the workspace that knows both that `class` is a space-separated
//! token list and that `<html>` is a document element. Ruling 8 is why it is
//! here rather than in either leaf: the CSS crate matches selectors against a
//! trait so that *no XHTML vocabulary is in its public API*, and the whole
//! value of that boundary is lost if the vocabulary leaks back across it.
//!
//! Every pseudo-class `selectors-4` defers to the document language is
//! answered in [`Node`]'s trait implementation below and **nowhere else**:
//! that `xml:lang` beats `lang`, that an `<a>` is only a link when it has an
//! `href`, that a checkbox is `:checked` when it carries the attribute, and
//! that white-space-only character data does not stop an element being
//! `:empty`. Each of those is a sentence about HTML and XML, and the CSS crate
//! contains none of them.
//!
//! # The shape, and why it is indices
//!
//! [`tinker_pdf_css::cascade::cascade`] takes a slice in **document order**
//! with every link an index into it, and refuses a slice whose parents do not
//! precede their children. So the tree is built as a flat `Vec<Node>` in the
//! order the reader met the start tags, which is document order by
//! construction — the refusal is unreachable from this producer and the test
//! that says so is `elements_are_in_document_order`.
//!
//! # What is dropped, and what is emphatically not
//!
//! **Comments, processing instructions and the doctype are dropped**, because
//! none of them is content. **Character data is kept exactly as written**,
//! including the indentation a producer put in — `css-text-3` §4.1.1's
//! collapsing is `tinker-pdf-layout`'s and doing it here would throw away the
//! distinction between a collapsible newline and a preserved one before
//! `white-space` had been consulted. A `<![CDATA[…]]>` section is character
//! data too: it is where calibre puts a `<style>` element's body, and a build
//! that dropped it would lose a stylesheet.
//!
//! **An element outside the XHTML namespace is kept**, and that is a decision
//! rather than an omission. Two of the committed books wrap their cover in an
//! SVG `<image>`; whether that draws is `epub::svg`'s question and not this
//! reader's, and the elements carry no text, so keeping them costs a handful
//! of nodes and keeps the tree a faithful record of the document. What it must
//! not do is let an
//! SVG `<title>` be matched by this build's UA rule for HTML's `<title>` — see
//! [`Node::local_name`], which reports the local name and
//! [`Node::is_html`], which is what the tree walk keys the UA vocabulary on.
//!
//! # A document, read
//!
//! What is written in the element that a link leads to:
//!
//! ```
//! use tinker_pdf::epub::xhtml::{read, Child, Dom, XHTML_NAMESPACE};
//! use tinker_pdf::XmlLimits;
//!
//! /// The text of an element and of those in it.
//! fn text(document: &Dom, at: usize) -> String {
//!     let inside = document.nodes[at].children.iter().map(|child| match child {
//!         Child::Text(own) => own.clone(),
//!         Child::Element(at) => text(document, *at),
//!     });
//!     inside.collect()
//! }
//!
//! let markup = format!(
//!     r#"<html xmlns="{}"><body><p>It rains.</p>
//!     <p id="note">As it did <i>last</i> year.</p></body></html>"#,
//!     XHTML_NAMESPACE
//! );
//! let document = read(markup.as_bytes(), &XmlLimits::DEFAULT)?;
//! let at = document.by_id("note").ok_or("it is there")?;
//! assert_eq!(text(&document, at), "As it did last year.");
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! The links of a chapter's text, without that of its head to its style sheet:
//!
//! ```
//! # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/book.epub");
//! # let file = std::fs::read(path)?;
//! # let mut files = tinker_pdf::cbz::open_archive(&file, &tinker_pdf::cbz::ZipLimits::DEFAULT)
//! #     .map_err(|why| why.to_string())?;
//! # let mut names = files.entries().iter();
//! # let at = names.position(|entry| entry.name == "EPUB/one.xhtml").ok_or("it is there")?;
//! # let markup = files.read(at)?.into_owned();
//! use tinker_pdf::epub::xhtml::{read, Node};
//! use tinker_pdf::XmlLimits;
//!
//! // `markup` is the file of a chapter.
//! let document = read(&markup, &XmlLimits::DEFAULT)?;
//! assert_eq!(document.title().as_deref(), Some("The First Chapter"));
//! let body = document.body().ok_or("a body")?;
//! let nodes = document.nodes.iter().enumerate();
//! let of_the_text = nodes.filter(|(at, _)| document.contains(body, *at));
//! let links = of_the_text.filter_map(|(_, node): (usize, &Node)| node.attr("href"));
//! assert_eq!(links.collect::<Vec<_>>(), ["two.xhtml#figure", "https://example.com/"]);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! A loose file need not be XML: one that is none is read as a browser does:
//!
//! ```
//! use tinker_pdf::epub::xhtml::{read_markup_or_html, MarkupDefect};
//! use tinker_pdf::XmlLimits;
//!
//! let file = br#"<title>A notice</title><base href="https://a.example/2026/">
//! <p>The road is closed.<br>Go by the <a href=river.html>river</a>."#;
//! let document = read_markup_or_html(file, &XmlLimits::DEFAULT);
//! assert_eq!(document.defects, [MarkupDefect::NotXml]);
//! assert_eq!(document.title().as_deref(), Some("A notice"));
//! // What its links lead from:
//! assert_eq!(document.base(), Some("https://a.example/2026/"));
//! ```
//!
//! The letters in the formulas of a document, which are elements of another
//! language among its own:
//!
//! ```
//! use tinker_pdf::epub::xhtml::{read, Node};
//! use tinker_pdf::XmlLimits;
//!
//! let markup = r#"<html xmlns="http://www.w3.org/1999/xhtml"><body><p>That is
//! <math xmlns="http://www.w3.org/1998/Math/MathML"><mi>F</mi><mo>=</mo><mi>m</mi><mi>a</mi></math>
//! .</p></body></html>"#;
//! let document = read(markup.as_bytes(), &XmlLimits::DEFAULT)?;
//! assert!(document.has_formula());
//! let is_letter = |node: &&Node| node.is_mathml() && node.name == "mi";
//! let letters = document.nodes.iter().filter(is_letter).count();
//! assert_eq!(letters, 3);
//! // The formula is one element in the paragraph's text.
//! let formula = document.nodes.iter().find(|node| node.is_formula()).ok_or("a formula")?;
//! assert!(formula.parent.is_some_and(|around| document.nodes[around].is_html()));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! How large the page is that a document was made for, where it says so. Four
//! of its pixels are three points:
//!
//! ```
//! use tinker_pdf::epub::xhtml::{read, Viewport};
//! use tinker_pdf::XmlLimits;
//!
//! let markup = r#"<html xmlns="http://www.w3.org/1999/xhtml"><head>
//! <meta name="viewport" content="width=600, height=800"/></head><body/></html>"#;
//! let document = read(markup.as_bytes(), &XmlLimits::DEFAULT)?;
//! let page: Viewport = document.viewport().ok_or("it says so")?;
//! assert_eq!((page.width * 0.75, page.height * 0.75), (450.0, 600.0));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use tinker_pdf_css::selector::UiState;
use tinker_pdf_css::Element as CssElement;
use tinker_pdf_shape::unicode::{bidi_class, BidiClass};
use tinker_pdf_xml::{Doctype, Error as XmlError, Event, Limits as XmlLimits, Source};

use super::read::is_image_button;

/// SVG's namespace, whose elements are in the tree of a document that holds a drawing.
const SVG_NAMESPACE: &str = "http://www.w3.org/2000/svg";

/// The XHTML namespace, which is what tells an `<image>` from an `<img>`.
pub const XHTML_NAMESPACE: &str = "http://www.w3.org/1999/xhtml";

/// MathML's, which is what makes an element part of a formula.
pub use tinker_pdf_cos::MATHML_NAMESPACE;

/// EPUB's own, which an `epub:switch` and what it chooses from are in, and the
/// `epub:type` of anything.
pub(super) const OPS_NAMESPACE: &str = "http://www.idpf.org/2007/ops";

/// One element of a content document.
///
/// The four fields the cascade needs are precomputed rather than derived on
/// each call: `id` and `classes` are read once out of the attribute list, and
/// the sibling links are filled in as the tree is built. Selector matching asks
/// for them once per candidate rule per element, which for a real book is the
/// hot loop of the whole reader.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Node {
    /// The local name, without a prefix.
    pub name: String,
    /// The namespace the name resolved in, or `None` for a name in no
    /// namespace at all.
    pub namespace: Option<String>,
    /// `id`, which XHTML spells with no namespace.
    pub id: Option<String>,
    /// `class`, split on white space per HTML's token-list rules.
    pub classes: Vec<String>,
    /// Every attribute, under the name the source spelled — `epub:type` stays
    /// `epub:type`, because that is what an author writing `[epub|type]` would
    /// have to have written and this build has no namespace syntax in
    /// selectors.
    pub attributes: Vec<(String, String)>,
    /// The parent's index, always less than this node's own.
    pub parent: Option<usize>,
    /// The previous element sibling.
    pub previous: Option<usize>,
    /// The next element sibling.
    pub next: Option<usize>,
    /// Children, in document order, elements and text interleaved.
    pub children: Vec<Child>,
    /// `style=""`, unparsed. The cascade parses it, because the declarations it
    /// yields do not outlive the call that matched them.
    pub style: Option<String>,
    /// HTML's **auto directionality** (§3.2.6.4, *the `dir` attribute*), for
    /// an element whose `dir` is in the auto state — `dir="auto"`, or a
    /// `<bdi>` with no valid `dir` — and `None` for every other element.
    ///
    /// `Some(true)` where the first character of type `L`, `R` or `AL` in the
    /// element's text — skipping every `bdi`, `script`, `style` and
    /// `textarea` inside it and every element with a `dir` of its own — is
    /// `R` or `AL`; `Some(false)` otherwise, including where there is no such
    /// character, which HTML resolves to `ltr`. Worked out once the whole
    /// tree is read ([`read`]), since it is a fact about the element's
    /// content.
    pub auto_rtl: Option<bool>,
    /// The rules of MathML Core's user agent stylesheet (Appendix A) that
    /// apply to a MathML element where it stands, each a block of
    /// declarations, a later one over an earlier; empty for every other
    /// element. Worked out once the whole tree is read ([`read`]), since most
    /// of them are about an element's place among its parent's children.
    pub user_agent: Vec<&'static str>,
    /// What the spaces and widths MathML 3 has on a table come to for one of its
    /// entries, as the declarations of a presentational hint; `None` for every
    /// other element, and where the table states none. Worked out with
    /// [`Node::user_agent`].
    pub entry: Option<String>,
}

/// What sits inside an element.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Child {
    /// A child element, by index into [`Dom::nodes`].
    Element(usize),
    /// Character data, exactly as the source wrote it.
    Text(String),
}

impl Node {
    /// Whether this element is in the XHTML namespace.
    ///
    /// A document with no `xmlns` at all — which EPUB 2's XHTML 1.1 profile
    /// permits and one committed producer writes — has `None` here, and its
    /// elements are treated as XHTML. That is the only reading that makes
    /// sense of a document whose media type already said what it is, and the
    /// alternative would set every EPUB 2 book with no UA rules at all.
    #[must_use]
    pub fn is_html(&self) -> bool {
        match &self.namespace {
            None => true,
            Some(ns) => ns == XHTML_NAMESPACE,
        }
    }

    /// Whether this element is in the MathML namespace: a `<math>`, or
    /// something of the formula one holds. A document that wrote `<math>`
    /// and declared no namespace for it has been put right by the time the
    /// tree is handed out ([`read`]).
    #[must_use]
    pub fn is_mathml(&self) -> bool {
        self.namespace.as_deref() == Some(MATHML_NAMESPACE)
    }

    /// Whether this element is a formula: MathML's one top-level element
    /// (MathML Core 2.1.1).
    #[must_use]
    pub fn is_formula(&self) -> bool {
        self.name == "math" && self.is_mathml()
    }

    /// Whether this is the element of EPUB's own that has the name.
    fn is_ops(&self, name: &str) -> bool {
        self.name == name && self.namespace.as_deref() == Some(OPS_NAMESPACE)
    }

    /// An attribute's value, by the name the source spelled.
    #[must_use]
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }
}

impl CssElement for Node {
    fn local_name(&self) -> &str {
        &self.name
    }

    fn id(&self) -> Option<&str> {
        self.id.as_deref()
    }

    fn classes(&self) -> &[String] {
        &self.classes
    }

    fn attribute(&self, name: &str) -> Option<&str> {
        self.attr(name)
    }

    fn parent(&self) -> Option<usize> {
        self.parent
    }

    fn previous_sibling(&self) -> Option<usize> {
        self.previous
    }

    fn next_sibling(&self) -> Option<usize> {
        self.next
    }

    fn inline_style(&self) -> Option<&str> {
        self.style.as_deref()
    }

    fn user_agent(&self) -> &[&'static str] {
        &self.user_agent
    }

    /// HTML §15.3.8's list numbering, §15.3.5's bidirectional text and §15.3.4's
    /// page margins, as the presentational hints they state, and for a MathML
    /// element its own ([`super::mathml::hints`]).
    ///
    /// `<ol start="n">` is `counter-reset: list-item n−1` and `<li value="n">`
    /// is `counter-set: list-item n`, parsed by HTML's *rules for parsing
    /// integers* — leading white space, an optional sign, digits, and anything
    /// after them ignored. `<ol reversed>` is `counter-reset:
    /// reversed(list-item)`, which this build refuses by value: the parser
    /// counts it against `counter-reset` on the element, rather than the list
    /// being numbered upwards with nothing to say so.
    ///
    /// The bidirectional half is [`bidi_hints`]'s, the margins are
    /// [`page_margins`]', and an `<img>`, a button that is a picture and an
    /// `<object>` are as large as they state ([`dimensions`]).
    fn presentational_hints(&self) -> Option<String> {
        if self.is_mathml() {
            return super::mathml::hints(self);
        }
        let own = match self.name.as_str() {
            "ol" if self.attr("reversed").is_some() => {
                Some("counter-reset: reversed(list-item)".to_owned())
            }
            "ol" => self
                .attr("start")
                .and_then(html_integer)
                .map(|start| format!("counter-reset: list-item {}", start.saturating_sub(1))),
            "li" => self
                .attr("value")
                .and_then(html_integer)
                .map(|value| format!("counter-set: list-item {value}")),
            "body" if self.is_html() => page_margins(self),
            "img" | "object" if self.is_html() => dimensions(self),
            "input" if self.is_html() && is_image_button(self) => dimensions(self),
            _ => None,
        };
        match (own, bidi_hints(self)) {
            (Some(own), Some(bidi)) => Some(format!("{own}; {bidi}")),
            (own, bidi) => own.or_else(|| bidi.map(str::to_owned)),
        }
    }

    /// `selectors-4` §6.6.3's `:empty`.
    ///
    /// **Character data that is only white space is not content**, so
    /// `<td></td>` and `<td>\n  </td>` are the same empty cell. That is a
    /// decision and it is made here rather than in the CSS crate because it is
    /// a claim about *this* document language: a producer's indentation is
    /// markup formatting, and a book whose every empty table cell stopped
    /// matching `:empty` because pandoc indents its output would be styled by
    /// the pretty-printer.
    ///
    /// Comments and processing instructions cannot appear in `children` at
    /// all — [`read`] drops them — so §6.6.3's rule that they do not affect
    /// emptiness holds by construction rather than by a test here.
    fn is_empty(&self) -> bool {
        self.children.iter().all(|child| match child {
            Child::Element(_) => false,
            Child::Text(text) => text.chars().all(is_document_white_space),
        })
    }

    /// `selectors-4` §6.5.1's language, as XHTML declares it.
    ///
    /// `xml:lang` beats `lang`: an EPUB content document is XML (EPUB 3.3
    /// §3.2), and where a producer writes both — several do, to be readable by
    /// an HTML parser as well — the XML attribute is the normative one.
    ///
    /// An empty declaration is returned as itself rather than as `None`,
    /// because `lang=""` means *the language is not known* and that is a
    /// different statement from not having said: the CSS crate stops
    /// inheriting at it, and it matches no range.
    fn language(&self) -> Option<&str> {
        self.attr("xml:lang").or_else(|| self.attr("lang"))
    }

    /// `selectors-4` §6.6's directionality, as XHTML declares it.
    ///
    /// The value is passed through rather than resolved, `auto` included:
    /// HTML's `dir="auto"` means *work it out from the first strong character
    /// of the content*, which this build does for the `direction` it gives the
    /// element ([`Node::auto_rtl`], [`bidi_hints`]) and not yet for `:dir()` —
    /// so it reaches `:dir()` as `auto`, matches neither keyword, and stops
    /// the inheritance, rather than being guessed at as one of the two.
    ///
    /// The document element with nothing declared is `ltr`, which is HTML's
    /// own default and is the one place a default belongs: an element deeper
    /// in the tree that says nothing must inherit rather than assume.
    fn direction(&self) -> Option<&str> {
        match self.attr("dir") {
            Some(value) if !value.is_empty() => Some(value),
            _ if self.parent.is_none() => Some("ltr"),
            _ => None,
        }
    }

    /// `selectors-4` §6.6.1's hyperlink source, as HTML defines one: `<a>`,
    /// `<area>` or `<link>` **with an `href`**. Without the attribute none of
    /// the three is a link, which is the negative half `:any-link` is for.
    fn is_link(&self) -> bool {
        self.is_html()
            && matches!(self.name.as_str(), "a" | "area" | "link")
            && self.attr("href").is_some()
    }

    /// `selectors-4` §12's states, as HTML defines them.
    ///
    /// Three of the four are `Option` because HTML scopes them to the elements
    /// that can hold the state at all — a `<p>` is neither `:enabled` nor
    /// `:disabled` — and the fourth, `read_only`, is `Some` for **every**
    /// element, which is HTML's rule rather than a slip: everything that is
    /// not editable is `:read-only`, so `p:read-only` does match a paragraph.
    ///
    /// **Two simplifications, named.** A control inside a disabled
    /// `<fieldset>` is `:disabled` in HTML and is not here, because this
    /// method sees one element and the ancestor walk would be the CSS crate
    /// asking a question only HTML can pose. And `readonly` is treated as
    /// applying to every `<input>`, where HTML applies it only to the text-like
    /// types. Both are seen only where an author's sheet has a rule for the
    /// state: the user-agent sheet has rules of its own for the controls in such
    /// a `<fieldset>`.
    fn ui_state(&self) -> UiState {
        if !self.is_html() {
            return UiState::NONE;
        }
        let present = |name: &str| self.attr(name).is_some();
        let editable = self
            .attr("contenteditable")
            .is_some_and(|value| !value.eq_ignore_ascii_case("false"));
        UiState {
            checked: match self.name.as_str() {
                "input" => {
                    present("checked")
                        && self.attr("type").is_some_and(|kind| {
                            kind.eq_ignore_ascii_case("checkbox")
                                || kind.eq_ignore_ascii_case("radio")
                        })
                }
                "option" => present("selected"),
                _ => false,
            },
            disabled: match self.name.as_str() {
                "button" | "input" | "select" | "textarea" | "optgroup" | "option" | "fieldset" => {
                    Some(present("disabled"))
                }
                _ => None,
            },
            required: match self.name.as_str() {
                "input" | "select" | "textarea" => Some(present("required")),
                _ => None,
            },
            read_only: Some(match self.name.as_str() {
                "input" | "textarea" => present("readonly") || present("disabled"),
                _ => !editable,
            }),
        }
    }
}

/// HTML §15.3.4's page margins, which the attributes of a `<body>` state in pixels:
/// each side by the first of its two that the element has. A side with neither, or
/// with one that is no length, has the eight pixels of the user agent's sheet.
fn page_margins(body: &Node) -> Option<String> {
    const SIDES: [(&str, [&str; 2]); 4] = [
        ("top", ["marginheight", "topmargin"]),
        ("right", ["marginwidth", "rightmargin"]),
        ("bottom", ["marginheight", "bottommargin"]),
        ("left", ["marginwidth", "leftmargin"]),
    ];
    let hint = |(side, attributes): (&str, [&str; 2])| {
        let stated = attributes.iter().find_map(|name| body.attr(name))?;
        let margin = html_integer(stated).filter(|margin| *margin >= 0)?;
        Some(format!("margin-{side}: {margin}px"))
    };
    let hints: Vec<String> = SIDES.into_iter().filter_map(hint).collect();
    (!hints.is_empty()).then(|| hints.join("; "))
}

/// HTML §15.4.3's `width` and `height` of an element that shows something else: what it
/// states for each, in pixels or as a percentage. Where it states one of them the other is
/// left to what is shown, whose ratio it has (CSS 2.2 §10.3.2, §10.6.2).
fn dimensions(node: &Node) -> Option<String> {
    let hint = |name: &str| Some(format!("{name}: {}", dimension(node.attr(name)?)?));
    let hints: Vec<String> = ["width", "height"].into_iter().filter_map(hint).collect();
    (!hints.is_empty()).then(|| hints.join("; "))
}

/// HTML §2.3.4.4's *rules for parsing dimension values*, as the CSS length or percentage
/// that the value is: white space, digits, a fraction and a `%`, and whatever else there is
/// after them. `None` for one that begins with no digit.
fn dimension(raw: &str) -> Option<String> {
    let text = raw.trim_start_matches(is_document_white_space);
    let digits = |from: usize| {
        let digits = text.bytes().skip(from).take_while(u8::is_ascii_digit);
        from + digits.count()
    };
    let mut number = digits(0);
    if number == 0 {
        return None;
    }
    let mut at = number;
    if text[at..].starts_with('.') {
        at = digits(at + 1);
        // A full stop with no digit after it is none of the number.
        if at > number + 1 {
            number = at;
        }
    }
    let unit = if text[at..].starts_with('%') {
        "%"
    } else {
        "px"
    };
    Some(format!("{}{unit}", &text[..number]))
}

/// `css-text-3`'s document white space: the five characters a producer's
/// indentation is made of.
fn is_document_white_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{000C}')
}

/// HTML §2.3.4.1's *rules for parsing integers*: leading ASCII white space, an
/// optional `-` or `+`, at least one digit, and nothing after the digits read.
///
/// `None` where there is no digit, which HTML calls an error and which leaves
/// the attribute without effect — `start="x"` numbers from one, as it does in
/// a browser. A value past `i32`'s range is clamped, `css-values-4` §5.1's rule
/// for the integer the hint becomes.
pub(super) fn html_integer(raw: &str) -> Option<i32> {
    let text = raw.trim_start_matches(is_document_white_space);
    let (negative, digits) = match text.as_bytes().first() {
        Some(b'-') => (true, &text[1..]),
        Some(b'+') => (false, &text[1..]),
        _ => (false, text),
    };
    let digits: &str = &digits[..digits
        .bytes()
        .position(|b| !b.is_ascii_digit())
        .unwrap_or(digits.len())];
    if digits.is_empty() {
        return None;
    }
    let magnitude = digits.bytes().fold(0i64, |acc, b| {
        (acc * 10 + i64::from(b - b'0')).min(i64::from(i32::MAX) + 1)
    });
    let value = if negative { -magnitude } else { magnitude };
    Some(value.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32)
}

/// What could not be read about a content document.
///
/// Separate from [`crate::epub::SpineDefect`] because these are recoverable:
/// a document that hit one of them still produces the pages its text needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum MarkupDefect {
    /// The reader stopped before the end of the document: a well-formedness
    /// error, a cap, or an encoding this build does not decode.
    ///
    /// **The tree built so far is kept**, which is ruling 2 rather than
    /// laziness: a book whose last chapter has one unescaped `&` in its last
    /// paragraph should lose that paragraph and not the chapter.
    ///
    /// Remedy: write the chapter as XHTML that is well formed. What is past the
    /// place is on no page. Where a cap stopped the reader, raise the limit of
    /// `xml` that it is, of `OpenOptions::limits`.
    Truncated,
    /// The document has no element at all.
    ///
    /// Remedy: write the chapter again: there is nothing in it.
    Empty,
    /// The XML reader refused the document and HTML's own parser (WHATWG
    /// §13.2), which reads every input to its end, read it instead: a loose
    /// HTML file, or HTML handed to `DocumentBuilder::from_html`. Refused for
    /// its syntax — it is not well-formed — or, beside
    /// [`MarkupDefect::EncodingNotDecoded`], for an encoding XML's reader does
    /// not decode. Never said of an EPUB chapter, which is XHTML by its media
    /// type.
    ///
    /// Remedy: none is needed where the page looks as it should: a browser
    /// reads the file so too.
    NotXml,
    /// Bytes the decoder in front of HTML's parser could not map — malformed
    /// UTF-8 or UTF-16 after its byte order mark, or a byte the single-byte
    /// table a `<meta>` or an XML declaration named leaves unmapped, as
    /// windows-1253 leaves 0xAA — each read as U+FFFD. Never windows-1252,
    /// HTML's default, whose table maps all 256 bytes.
    ///
    /// Remedy: save the file as UTF-8, or name the encoding that it is in.
    Undecodable,
    /// A `<meta charset>` or an XML declaration named an encoding this build
    /// does not decode — one of the multi-byte legacy encodings — and the
    /// bytes were read as UTF-8 where they are UTF-8 and as windows-1252 where
    /// they are not, or, where a byte order mark or UTF-16's shape had decided
    /// before the declaration was read, as that said. Beside
    /// [`MarkupDefect::NotXml`] when the XML reader refused a well-formed file
    /// for its declaration.
    ///
    /// Remedy: save the file as UTF-8.
    EncodingNotDecoded,
    /// Elements HTML's tree builder nested past the XML reader's depth cap,
    /// which it can do by nesting the adoption agency's clones: their text is
    /// kept, in the deepest element the cap allows, and their structure is
    /// not.
    ///
    /// Remedy: write the markup with fewer elements inside each other.
    TooDeep,
    /// Nothing is drawn of an `epub:switch`: this build draws the vocabulary of
    /// none of its cases, and it has no `epub:default`, which every one is to
    /// have (EPUB Content Documents 3.0.1, 2.1.3.3.2.3).
    ///
    /// Remedy: give the `epub:switch` an `epub:default`.
    SwitchWithoutDefault,
}

/// Whether this build draws what is in a namespace where it stands in an XHTML
/// content document.
fn is_drawn(namespace: &str) -> bool {
    matches!(namespace, XHTML_NAMESPACE | MATHML_NAMESPACE)
}

/// The child of an `epub:switch` that is drawn in its place (EPUB Content
/// Documents 3.0.1, 2.1.3.3.2.1): the first `epub:case` whose vocabulary this
/// build draws, or else the `epub:default`, wherever among them it is written.
fn branch_of(nodes: &[Node], switch: &Node) -> Option<usize> {
    let mut children = switch.children.iter().filter_map(|child| match child {
        Child::Element(at) => Some(*at),
        Child::Text(_) => None,
    });
    let is_case = |at: &usize| {
        let required = nodes[*at].attr("required-namespace").map(str::trim);
        nodes[*at].is_ops("case") && required.is_some_and(is_drawn)
    };
    let case = children.clone().find(is_case);
    case.or_else(|| children.find(|at| nodes[*at].is_ops("default")))
}

/// HTML §15.3.5's bidirectional rendering, as the declarations an element's
/// `dir` attribute and its name make.
///
/// HTML writes these as user-agent rules keyed on `[dir]` and `:dir()`; they
/// are hints here, at the start of the author sheet rather than in
/// `ua.css`, because a rule keyed on an attribute alone is tried against
/// every element of every book and a hint is asked of each element once —
/// and an author rule beats both alike. The value is HTML's enumerated
/// attribute, ASCII case-insensitive, and a value that is none of the three
/// is no `dir` at all.
///
/// - `dir="ltr"` and `dir="rtl"` set `direction` and open an isolate, as
///   §15.3.5's `[dir]:dir(ltr) { direction: ltr }` and `[dir] {
///   unicode-bidi: isolate }` do;
/// - `dir="auto"`, and a `<bdi>` with no `dir`, are the same isolate, with
///   the `direction` HTML's auto directionality gives the element
///   ([`Node::auto_rtl`]) — computed once from its content and **inherited**
///   by everything inside it, a block child's paragraphs included;
/// - **only `<pre dir="auto">` and `<textarea dir="auto">` are `unicode-bidi:
///   plaintext`**, §15.3.5's one rule for it, so that each paragraph of
///   preformatted text takes its own direction after every preserved
///   newline or `<br>`, each a forced break of bidi type B (a U+2028 is not
///   one; `epub::read::push_newline`). A `<p dir="auto">` was mapped to
///   `plaintext` too, which re-decided the direction after every one of
///   them and left its block descendants the parent's `ltr` (review of lane
///   8C);
/// - `<bdo>` is `unicode-bidi: isolate-override`, which this build refuses
///   by value, so each `<bdo>` is counted rather than read as honoured.
fn bidi_hints(node: &Node) -> Option<&'static str> {
    if !node.is_html() {
        return None;
    }
    let declared = match dir_keyword(node) {
        Some("auto") => node.auto_rtl.map(|rtl| if rtl { "rtl" } else { "ltr" }),
        None if node.name == "bdi" => node.auto_rtl.map(|rtl| if rtl { "rtl" } else { "ltr" }),
        other => other,
    };
    let plaintext =
        dir_keyword(node) == Some("auto") && matches!(node.name.as_str(), "pre" | "textarea");
    Some(match (declared, node.name == "bdo", plaintext) {
        (Some("ltr"), true, _) => "direction: ltr; unicode-bidi: isolate-override",
        (Some("rtl"), true, _) => "direction: rtl; unicode-bidi: isolate-override",
        (_, true, _) => "unicode-bidi: isolate-override",
        (Some("ltr"), false, true) => "direction: ltr; unicode-bidi: plaintext",
        (Some("rtl"), false, true) => "direction: rtl; unicode-bidi: plaintext",
        (Some("ltr"), false, false) => "direction: ltr; unicode-bidi: isolate",
        (Some("rtl"), false, false) => "direction: rtl; unicode-bidi: isolate",
        // An element in the auto state whose content was never resolved —
        // one built by hand rather than by [`read`] — is the isolate HTML
        // gives every `[dir]`, its direction inherited.
        (Some(_), false, _) => "unicode-bidi: isolate",
        (None, false, _) if node.name == "bdi" => "unicode-bidi: isolate",
        (None, false, _) => return None,
    })
}

/// EPUB 3.3 §8.2.2.6's viewport dimensions, in CSS pixels.
///
/// **This is where a fixed-layout content document's page size comes from**,
/// and it is in the *content document* rather than in the package: §8.2.2.6
/// makes the `<meta name="viewport">` element the one place a pre-paginated
/// XHTML document states how big it is, so two spine items of one book may be
/// two different sizes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    /// The `width` of the initial containing block, in CSS pixels.
    pub width: f64,
    /// The `height`.
    pub height: f64,
}

/// A content document as an element tree.
#[derive(Clone, Debug, Default)]
pub struct Dom {
    /// Every element, in document order, parents before children.
    pub nodes: Vec<Node>,
    /// The document element's index, if the document had one.
    pub root: Option<usize>,
    /// What had to be tolerated.
    pub defects: Vec<MarkupDefect>,
    /// What `tinker-pdf-xml` warned about, carried so a caller can report the
    /// doctype question milestone 2 built the warning for.
    pub warnings: Vec<tinker_pdf_xml::Warning>,
}

impl Dom {
    /// Every descendant of `at`, including `at` itself, as a predicate.
    ///
    /// Used to decide whether a positioned text run came from inside a given
    /// element — which is how an `<a href>`'s rectangle and an `id`'s page are
    /// found once the tree has been flattened, fragmented and paginated.
    /// Walking up from the descendant is what makes it O(depth) rather than
    /// O(subtree).
    #[must_use]
    pub fn contains(&self, at: usize, descendant: usize) -> bool {
        let mut cursor = Some(descendant);
        while let Some(index) = cursor {
            if index == at {
                return true;
            }
            cursor = self.nodes.get(index).and_then(|node| node.parent);
        }
        false
    }

    /// Whether the document holds a formula.
    #[must_use]
    pub fn has_formula(&self) -> bool {
        self.nodes.iter().any(Node::is_formula)
    }

    /// The first element with the given `id`, in document order.
    #[must_use]
    pub fn by_id(&self, id: &str) -> Option<usize> {
        self.nodes
            .iter()
            .position(|node| node.id.as_deref() == Some(id))
    }

    /// §8.2.2.6's viewport dimensions, or `None`.
    ///
    /// `None` covers three different documents and the caller cannot act on
    /// the difference, so they are one answer: no `<meta name="viewport">` at
    /// all, one whose `content` names neither dimension, and one that says
    /// `width=device-width` — which is valid HTML and is **not** valid here,
    /// because §8.2.2.6's grammar is two numbers and a reading system with no
    /// device cannot resolve the keyword into one.
    ///
    /// The first `<meta name="viewport">` in document order wins, which is what
    /// a browser does with two of them.
    #[must_use]
    pub fn viewport(&self) -> Option<Viewport> {
        let meta = self.nodes.iter().find(|node| {
            node.is_html()
                && node.name == "meta"
                && node
                    .attr("name")
                    .is_some_and(|name| name.eq_ignore_ascii_case("viewport"))
        })?;
        let content = meta.attr("content")?;
        let mut width = None;
        let mut height = None;
        for pair in content.split(',') {
            let Some((key, value)) = pair.split_once('=') else {
                continue;
            };
            let value: f64 = value.trim().parse().ok()?;
            if !value.is_finite() || value <= 0.0 {
                return None;
            }
            match key.trim().to_ascii_lowercase().as_str() {
                "width" => width = Some(value),
                "height" => height = Some(value),
                _ => {}
            }
        }
        Some(Viewport {
            width: width?,
            height: height?,
        })
    }

    /// The document's `<title>`, white space collapsed, or `None` when it has
    /// none or the element is empty.
    ///
    /// HTML's own definition — the first `title` element in the HTML
    /// namespace, in tree order — which is why an SVG `<title>` inside the body
    /// is never it. A book's title comes from its package document instead;
    /// this is for a content document that is the whole document.
    #[must_use]
    pub fn title(&self) -> Option<String> {
        let node = self
            .nodes
            .iter()
            .find(|node| node.is_html() && node.name == "title")?;
        let mut text = String::new();
        for child in &node.children {
            if let Child::Text(chunk) = child {
                text.push_str(chunk);
            }
        }
        let title = text
            .split(is_document_white_space)
            .filter(|word| !word.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        (!title.is_empty()).then_some(title)
    }

    /// What the document's `<base href>` names (HTML §4.2.3), as it was
    /// written: the `href` of the first `base` element that has one.
    #[must_use]
    pub fn base(&self) -> Option<&str> {
        self.nodes
            .iter()
            .filter(|node| node.is_html() && node.name == "base")
            .find_map(|node| node.attr("href"))
    }

    /// The `<body>`, or the document element when there is none.
    ///
    /// A content document without a `<body>` is not well-formed XHTML and is
    /// also not worth losing a chapter over: laying the document element out
    /// sets the same text, and the `<head>` inside it is `display: none` by the
    /// UA sheet either way.
    #[must_use]
    pub fn body(&self) -> Option<usize> {
        self.nodes
            .iter()
            .position(|node| node.is_html() && node.name == "body")
            .or(self.root)
    }
}

/// A tree being put together, in document order.
impl Dom {
    /// Adds an element inside `parent`, after what is in it, and says where it is. The
    /// first that is inside nothing is the document element.
    pub(crate) fn element(
        &mut self,
        parent: Option<usize>,
        name: String,
        namespace: Option<String>,
        attributes: Vec<(String, String)>,
    ) -> usize {
        let index = self.nodes.len();
        // The three the cascade asks for by name, read once here rather than
        // scanned for on every selector match.
        let stated = |name: &str| {
            let mut attributes = attributes.iter();
            let found = attributes.find(|(stated, _)| stated == name);
            found.map(|(_, value)| value.as_str())
        };
        let id = stated("id").map(str::to_owned);
        let classes = stated("class").unwrap_or_default().split_whitespace();
        let classes = classes.map(str::to_owned).collect();
        let style = stated("style").map(str::to_owned);
        let mut previous = None;
        if let Some(around) = parent.and_then(|parent| self.nodes.get_mut(parent)) {
            // The previous *element* sibling, which is the last element child the
            // parent already has — text between the two is not a sibling in
            // `selectors-4`'s sense.
            previous = around.children.iter().rev().find_map(|child| match child {
                Child::Element(at) => Some(*at),
                Child::Text(_) => None,
            });
            around.children.push(Child::Element(index));
        } else if self.root.is_none() {
            self.root = Some(index);
        }
        if let Some(previous) = previous.and_then(|previous| self.nodes.get_mut(previous)) {
            previous.next = Some(index);
        }
        self.nodes.push(Node {
            name,
            namespace,
            id,
            classes,
            attributes,
            parent,
            previous,
            next: None,
            children: Vec::new(),
            style,
            auto_rtl: None,
            user_agent: Vec::new(),
            entry: None,
        });
        index
    }

    /// Adds text inside `parent`, after what is in it.
    ///
    /// Text after text is one text: what stood between the two, a comment or the
    /// start of a CDATA section, is none of what is laid out, and a word that it is
    /// in is one word.
    pub(crate) fn text(&mut self, parent: Option<usize>, text: &str) {
        let Some(around) = parent.and_then(|parent| self.nodes.get_mut(parent)) else {
            return;
        };
        match around.children.last_mut() {
            Some(Child::Text(before)) => before.push_str(text),
            _ if text.is_empty() => {}
            _ => around.children.push(Child::Text(text.to_owned())),
        }
    }

    /// The tree once all of it is there, with what follows from where each element
    /// stands in it.
    pub(crate) fn whole(mut self) -> Dom {
        if self.nodes.is_empty() {
            self.defects.push(MarkupDefect::Empty);
        }
        self.take_branches();
        adopt_formulas(&mut self.nodes);
        super::mathml::attach_rules(&mut self.nodes);
        resolve_auto_directions(&mut self.nodes);
        self
    }

    /// Leaves each `epub:switch` the one child that is drawn of it ([`branch_of`]).
    ///
    /// EPUB Content Documents 3.0.1 (2.1.3.3.3) has its other children processed as
    /// though they had HTML's `hidden`. They are taken out of the tree, so that no
    /// rule of a style sheet shows one again and nothing that one names is asked for,
    /// and with them the text between them, which is the source's own white space.
    fn take_branches(&mut self) {
        if !self.nodes.iter().any(|node| node.is_ops("switch")) {
            return;
        }
        let mut kept = vec![true; self.nodes.len()];
        let mut undrawn = false;
        for (at, node) in self.nodes.iter().enumerate() {
            // A parent is before what is in it, so all is said of it by now.
            if node.parent.is_some_and(|parent| !kept[parent]) {
                kept[at] = false;
            }
            if !kept[at] || !node.is_ops("switch") {
                continue;
            }
            let branch = branch_of(&self.nodes, node);
            for child in &node.children {
                if let Child::Element(child) = child {
                    kept[*child] = Some(*child) == branch;
                    undrawn |= branch.is_none();
                }
            }
        }
        let mut places = Vec::with_capacity(kept.len());
        let mut next = 0;
        for kept in kept {
            places.push(kept.then_some(next));
            next += usize::from(kept);
        }
        let nodes = std::mem::take(&mut self.nodes);
        for (mut node, _) in nodes
            .into_iter()
            .zip(&places)
            .filter(|(_, at)| at.is_some())
        {
            for link in [&mut node.parent, &mut node.previous, &mut node.next] {
                *link = link.and_then(|at| places[at]);
            }
            let is_switch = node.is_ops("switch");
            node.children.retain_mut(|child| match child {
                Child::Text(_) => !is_switch,
                Child::Element(at) => match places[*at] {
                    Some(place) => {
                        *at = place;
                        true
                    }
                    None => false,
                },
            });
            self.nodes.push(node);
        }
        self.root = self.root.and_then(|root| places[root]);
        if undrawn {
            self.defects.push(MarkupDefect::SwitchWithoutDefault);
        }
    }

    /// The tree with every element that is in the namespace of its document element in
    /// XHTML's: for a document that is XHTML by what holds it, whatever it states.
    pub(crate) fn taken_as_xhtml(mut self) -> Dom {
        let stated = self.root.and_then(|root| self.nodes.get(root));
        let stated = stated.and_then(|root| root.namespace.clone());
        let foreign = [XHTML_NAMESPACE, SVG_NAMESPACE, MATHML_NAMESPACE];
        if let Some(stated) = stated.filter(|stated| !foreign.contains(&stated.as_str())) {
            for node in &mut self.nodes {
                if node.namespace.as_ref() == Some(&stated) {
                    node.namespace = Some(XHTML_NAMESPACE.to_owned());
                }
            }
            resolve_auto_directions(&mut self.nodes);
        }
        self
    }

    /// The tree inside one more XHTML element for each of `names`, the first of them round
    /// all the others: they are the first of its elements, in that order, and each other is
    /// as many places on.
    pub(crate) fn inside(mut self, names: &[&str]) -> Dom {
        let Some(root) = self.root else {
            return self;
        };
        let by = names.len();
        for node in &mut self.nodes {
            for link in [&mut node.parent, &mut node.previous, &mut node.next] {
                *link = link.map(|at| at + by);
            }
            for child in &mut node.children {
                if let Child::Element(at) = child {
                    *at += by;
                }
            }
        }
        let mut around = Dom::default();
        for name in names {
            let parent = around.nodes.len().checked_sub(1);
            around.element(
                parent,
                (*name).to_owned(),
                Some(XHTML_NAMESPACE.to_owned()),
                Vec::new(),
            );
        }
        if let Some(innermost) = around.nodes.last_mut() {
            innermost.children.push(Child::Element(root + by));
            self.nodes[root].parent = Some(by - 1);
            self.root = Some(0);
        }
        self.nodes.splice(0..0, around.nodes);
        self
    }
}

/// Reads a content document into a tree.
///
/// [`Doctype::SkipExternalId`] is milestone 2's mode and this is its first
/// caller: every EPUB 2 content document in the committed corpus carries
/// XHTML 1.1's doctype, and `Doctype::Refuse` — which is what XPS passes and
/// what every other reader in this workspace uses — would refuse each of them
/// before the first tag.
///
/// # Errors
/// Only what [`Source::new`] refuses: an encoding this build does not decode,
/// or a character §2.2 forbids. Everything the *reader* refuses is a
/// [`MarkupDefect`] on a partial tree instead, because a document that stops
/// half way has still said most of a chapter.
pub fn read(bytes: &[u8], limits: &XmlLimits) -> Result<Dom, XmlError> {
    let source = Source::new(bytes)?;
    Ok(read_reporting(&source, limits).0)
}

/// [`read`] of a decoded source, and the refusal that truncated the tree, if
/// one did — which is what [`read_markup_or_html`] decides on.
fn read_reporting(source: &Source<'_>, limits: &XmlLimits) -> (Dom, Option<XmlError>) {
    let mut dom = Dom {
        warnings: source.warnings().to_vec(),
        ..Dom::default()
    };
    let mut reader = source.reader_with(limits, Doctype::SkipExternalId);
    // The indices of the elements that are open, innermost last.
    let mut open: Vec<usize> = Vec::new();
    let mut refusal = None;

    for event in &mut reader {
        let event = match event {
            Ok(event) => event,
            Err(error) => {
                dom.defects.push(MarkupDefect::Truncated);
                refusal = Some(error);
                break;
            }
        };
        match event {
            Event::Start(element) => {
                let attributes = element.attributes().iter().map(|attribute| {
                    let name = attribute.name().qualified();
                    (name.to_owned(), attribute.value().to_owned())
                });
                let index = dom.element(
                    open.last().copied(),
                    element.local().to_owned(),
                    element.namespace().map(str::to_owned),
                    attributes.collect(),
                );
                open.push(index);
            }
            Event::End(_) => {
                // `open` cannot be empty here, and that is the reader's
                // guarantee rather than an assumption: `tinker-pdf-xml` emits
                // one `End` per `Start` — an empty-element tag produces both —
                // and refuses a stray end tag by name before it reaches this
                // loop. The injection matrix is what says so: a defect that
                // recorded a mismatch here survived every test in the suite
                // because nothing can produce one.
                open.pop();
            }
            Event::Text(text) | Event::Cdata(text) => dom.text(open.last().copied(), &text),
            Event::Comment(_) | Event::Instruction { .. } => {}
        }
    }

    dom.warnings.extend_from_slice(reader.warnings());
    // **There is no second check for elements left open**, and its absence is
    // the injection matrix's finding rather than an oversight. A document that
    // ends inside an element is `Error::Unterminated(Construct::Element)` from
    // the reader, which the arm above has already recorded as
    // [`MarkupDefect::Truncated`]; a fallback here would be the same rule
    // enforced twice, with only one half reachable — and a defect injected into
    // the unreachable half survived the whole suite, which is exactly what a
    // rule enforced twice hides.
    (dom.whole(), refusal)
}

/// The namespace that HTML's parser (WHATWG §13.2.6) has an element of this name in
/// inside `parent`: SVG's for an `<svg>` and MathML's for a `<math>`, with what is in
/// them, but for what is in one of their integration points (§13.2.6.5), which is the
/// document's own again, as everything else is.
pub(crate) fn namespace_at(parent: Option<&Node>, name: &str) -> &'static str {
    let around = parent.and_then(|parent| Some((parent.namespace.as_deref()?, &*parent.name)));
    let annotates_in_html = || {
        let encoding = parent.and_then(|parent| parent.attr("encoding"));
        encoding.is_some_and(|encoding| {
            encoding.eq_ignore_ascii_case("text/html")
                || encoding.eq_ignore_ascii_case("application/xhtml+xml")
        })
    };
    let foreign = match around {
        Some((SVG_NAMESPACE, "foreignObject" | "desc" | "title")) => None,
        Some((MATHML_NAMESPACE, "annotation-xml")) if name == "svg" || annotates_in_html() => None,
        Some((MATHML_NAMESPACE, "mi" | "mo" | "mn" | "ms" | "mtext")) => {
            matches!(name, "mglyph" | "malignmark").then_some(MATHML_NAMESPACE)
        }
        Some((SVG_NAMESPACE, _)) => Some(SVG_NAMESPACE),
        Some((MATHML_NAMESPACE, _)) => Some(MATHML_NAMESPACE),
        _ => None,
    };
    foreign.unwrap_or(match name {
        "svg" => SVG_NAMESPACE,
        "math" => MATHML_NAMESPACE,
        _ => XHTML_NAMESPACE,
    })
}

/// Puts a formula in MathML's namespace where the document wrote `<math>` in
/// XHTML's or in none, having declared no other.
///
/// It is what HTML's parser does with the same tags (WHATWG §13.2.6.4.7), and
/// what is inside goes where that parser puts it: every element is MathML
/// until one of its text integration points — `mi`, `mo`, `mn`, `ms`, `mtext`
/// — or an `annotation-xml`, inside which it is the document's own again. A
/// file that declared the namespace is already right, and is not touched.
fn adopt_formulas(nodes: &mut [Node]) {
    if !nodes
        .iter()
        .any(|node| node.name == "math" && node.is_html())
    {
        return;
    }
    let mut adopted = vec![false; nodes.len()];
    for at in 0..nodes.len() {
        let node = &nodes[at];
        // A parent's index is below its child's, so it has been decided.
        let within = node.parent.filter(|parent| adopted[*parent]);
        let mathml = match within.map(|parent| nodes[parent].name.as_str()) {
            Some("mi" | "mo" | "mn" | "ms" | "mtext") => {
                matches!(node.name.as_str(), "math" | "mglyph" | "malignmark")
            }
            Some("annotation-xml") | None => node.name == "math",
            Some(_) => true,
        };
        if mathml && node.is_html() {
            nodes[at].namespace = Some(MATHML_NAMESPACE.to_owned());
            adopted[at] = true;
        }
    }
}

/// Reads a document that is HTML **or** XHTML: as XML first, and — when the
/// XML reader refuses it for anything but one of its caps — by HTML's own
/// parser (`tinker_pdf_xml::html`, WHATWG §13.2), with
/// [`MarkupDefect::NotXml`] saying so.
///
/// **XML first**, because a loose file that is well-formed XHTML is read
/// exactly as an EPUB's chapter is, and `tests/standalone.rs` holds the two
/// pixel-equal; HTML's parser reads `<div/>` as an open `<div>` and would
/// break that for every such file. **HTML when XML refuses**, because a file
/// that is not well-formed XML is HTML — a `<p>` left open, an attribute
/// unquoted, a `&nbsp` without its semicolon — and HTML's parser reads every
/// input to the end where the XML reader stopped at the first of them. A
/// refusal at a cap is not a question of syntax, and reading the document
/// again would meet the same cap, so the XML reader's tree stands.
///
/// **In the encoding its declaration names**, single-byte ones included, by
/// any of the Encoding Standard's labels that is an XML `EncName`
/// ([`Source::with_declared_encoding`]):
/// a loose file is not an EPUB chapter, which EPUB 3.3 holds to UTF-8 or
/// UTF-16, and an XHTML file whose declaration says `windows-1251` is
/// well-formed XML in windows-1251. Read by
/// [`Source::new`] it was refused for its encoding and handed to HTML's
/// parser, which then read no XML declaration and set the page in
/// windows-1252's letters.
///
/// **One file, one encoding, well-formed or not.** A file the XML reader
/// decoded — by its byte order mark, its UTF-16 shape, the encoding its
/// declaration names, or as UTF-8, which bytes that are UTF-8 are — and then
/// refused goes to HTML's parser as those characters, with
/// [`MarkupDefect::Undecodable`] if a single-byte table left a byte unmapped:
/// a `<br>` left open does not change which letters the page is in, and a
/// UTF-16 file with no mark is not read again as bytes HTML's decoder has no
/// rule for. That includes a file refused at its declaration for naming an
/// encoding this build does not decode — Shift_JIS over bytes that are ASCII
/// or UTF-8, or behind a byte order mark — which says so with
/// [`MarkupDefect::EncodingNotDecoded`], whether or not the rest of it is
/// well-formed. Only a file the XML reader could not decode at all —
/// malformed bytes, among them a multi-byte encoding's that are not UTF-8, a
/// UTF-32 byte order mark, or a character XML does not admit, such as a form
/// feed — is decoded by HTML's own §13.2.3
/// (`tinker_pdf_xml::html::parse_bytes`), whose prescan reads a `<meta>` and
/// then the same XML declaration, and names an encoding this build does not
/// decode as [`MarkupDefect::EncodingNotDecoded`] too.
#[must_use]
pub fn read_markup_or_html(bytes: &[u8], limits: &XmlLimits) -> Dom {
    let Ok(source) = Source::with_declared_encoding(bytes) else {
        return from_html(&tinker_pdf_xml::html::parse_bytes(bytes, limits), limits);
    };
    let refusal = match read_reporting(&source, limits) {
        (dom, None) => return dom,
        (
            dom,
            Some(
                XmlError::DepthCap
                | XmlError::AttributeCap
                | XmlError::NameCap
                | XmlError::TokenCap,
            ),
        ) => return dom,
        (_, Some(refusal)) => refusal,
    };
    let mut dom = from_html(&tinker_pdf_xml::html::parse(source.text(), limits), limits);
    // The reader's one refusal of a Source it decoded that is about the
    // encoding rather than the syntax: its declaration names one this build
    // does not decode, over bytes that are UTF-8 or that a byte order mark or
    // UTF-16's shape decided. (A UTF-32 mark is refused before there is a
    // Source.) A file that is well-formed says why it is not XML.
    if refusal == XmlError::UnsupportedEncoding {
        dom.defects.push(MarkupDefect::EncodingNotDecoded);
    }
    if source
        .warnings()
        .contains(&tinker_pdf_xml::Warning::UnmappedByte)
    {
        dom.defects.push(MarkupDefect::Undecodable);
    }
    dom
}

/// The tree HTML's parser built, as this reader's tree.
///
/// Elements in document order, parents first, every element in the namespace
/// the parser put it in — so an `<svg>` inside a `<p>` is an SVG element here
/// as it is in an XHTML file that declares it. Comments, the DOCTYPE and a
/// `<template>`'s content (which is not among its children, and is inert) are
/// dropped, as [`read`] drops what is not content.
///
/// **One bound is kept here and not in the parser.** HTML's tree builder can
/// make the tree deeper than its own stack of open elements, because the
/// adoption agency nests clones inside the blocks it moves; every reader past
/// this one was written against `tinker_pdf_xml::limits::MAX_XML_DEPTH`
/// standing in front of it. An element past `limits.max_depth` is not made: its
/// text is kept, in the deepest element the cap allows, and
/// [`MarkupDefect::TooDeep`] says so.
#[must_use]
#[doc(hidden)]
pub fn from_html(document: &tinker_pdf_xml::html::Document, limits: &XmlLimits) -> Dom {
    use tinker_pdf_xml::html::NodeData;

    let mut dom = Dom {
        defects: vec![MarkupDefect::NotXml],
        ..Dom::default()
    };
    if document.stopped().is_some() {
        dom.defects.push(MarkupDefect::Truncated);
    }
    if document.encoding().is_some_and(|d| d.not_decoded.is_some()) {
        dom.defects.push(MarkupDefect::EncodingNotDecoded);
    }
    if document.encoding().is_some_and(|d| d.replaced > 0) {
        dom.defects.push(MarkupDefect::Undecodable);
    }
    let Some(root) = document.document_element() else {
        dom.defects.push(MarkupDefect::Empty);
        return dom;
    };
    let mut too_deep = false;
    // (node in the HTML tree, the element it goes inside, its depth)
    let mut stack: Vec<(usize, Option<usize>, usize)> = vec![(root, None, 1)];
    while let Some((at, parent, depth)) = stack.pop() {
        let Some(node) = document.node(at) else {
            continue;
        };
        match &node.data {
            NodeData::Text(text) => dom.text(parent, text),
            NodeData::Element(element) => {
                if depth > limits.max_depth {
                    // The element is not made; what it holds goes on into the
                    // deepest one that was.
                    too_deep = true;
                    for &child in node.children.iter().rev() {
                        stack.push((child, parent, depth));
                    }
                    continue;
                }
                let attributes = element.attributes.iter();
                let attributes =
                    attributes.map(|stated| (stated.qualified(), stated.value.clone()));
                let index = dom.element(
                    parent,
                    element.name.clone(),
                    Some(element.namespace.uri().to_owned()),
                    attributes.collect(),
                );
                for &child in node.children.iter().rev() {
                    stack.push((child, Some(index), depth + 1));
                }
            }
            NodeData::Document
            | NodeData::Fragment
            | NodeData::Doctype { .. }
            | NodeData::Comment(_) => {}
        }
    }
    if too_deep {
        dom.defects.push(MarkupDefect::TooDeep);
    }
    dom.whole()
}

/// The `dir` keyword an HTML element declares — HTML's enumerated attribute,
/// ASCII case-insensitive — or `None` for no `dir` or a value that is none of
/// the three, which is no `dir` at all (the *undefined* state).
fn dir_keyword(node: &Node) -> Option<&'static str> {
    if !node.is_html() {
        return None;
    }
    node.attr("dir").and_then(|value| {
        ["ltr", "rtl", "auto"]
            .into_iter()
            .find(|keyword| value.eq_ignore_ascii_case(keyword))
    })
}

/// Whether an element's `dir` is in HTML's auto state: `dir="auto"`, or a
/// `<bdi>` whose `dir` is undefined.
fn in_auto_state(node: &Node) -> bool {
    match dir_keyword(node) {
        Some(keyword) => keyword == "auto",
        None => node.is_html() && node.name == "bdi",
    }
}

/// Fills [`Node::auto_rtl`] for every element in the auto state: HTML's
/// *auto directionality*, the first strong character of the element's text
/// in tree order.
///
/// HTML's walk skips every `bdi`, `script`, `style` and `textarea`
/// descendant and every descendant with a `dir` of its own, with all they
/// hold. So the stretches two elements in the auto state walk are disjoint —
/// an inner one has a `dir`, or is a `bdi`, and the outer one skips it — and
/// the whole pass reads each node at most once, however the elements nest.
/// The walk is a stack, not recursion, because the tree's depth is the
/// document's to choose.
fn resolve_auto_directions(nodes: &mut [Node]) {
    let skipped = |node: &Node| {
        node.is_html()
            && (matches!(node.name.as_str(), "bdi" | "script" | "style" | "textarea")
                || dir_keyword(node).is_some())
    };
    for at in 0..nodes.len() {
        if !in_auto_state(&nodes[at]) {
            continue;
        }
        let mut found = None;
        // Each child with the index of the element holding it.
        let mut stack: Vec<(usize, &Child)> = nodes[at]
            .children
            .iter()
            .rev()
            .map(|child| (at, child))
            .collect();
        while let Some((parent, child)) = stack.pop() {
            match child {
                Child::Text(text) => {
                    found = text.chars().find_map(|c| match bidi_class(c) {
                        BidiClass::L => Some(false),
                        BidiClass::R | BidiClass::AL => Some(true),
                        _ => None,
                    });
                    if found.is_some() {
                        break;
                    }
                }
                Child::Element(index) => {
                    // A child's index is above its parent's — [`read`] builds
                    // the tree in document order — so an index that is not
                    // is no child of this tree's, and is passed over rather
                    // than followed: every step goes up, and the walk ends.
                    if let Some(node) = nodes.get(*index).filter(|_| *index > parent) {
                        if !skipped(node) {
                            stack.extend(node.children.iter().rev().map(|child| (*index, child)));
                        }
                    }
                }
            }
        }
        nodes[at].auto_rtl = Some(found.unwrap_or(false));
    }
}
