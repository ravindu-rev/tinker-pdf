//! XML 1.0 with namespaces: bytes in, events out, and no PDF vocabulary
//! anywhere — nor any XPS vocabulary, which is the same rule read twice.
//!
//! **And HTML, which is not XML** ([`html`]): the WHATWG standard's tokenizer
//! and tree builder, bytes in and a document tree out, for the loose `.html`
//! file the XML reader stops at in its first line. It shares this crate's
//! [`Limits`] and nothing else of the XML reader; the module comment says
//! why it lives here.
//!
//! Feature documentation: `docs/features/xps.md`.
//!
//! The eighth leaf. It exists because three different parts of an OPC package
//! are XML — the content-types item, every relationships part, and the fixed
//! payload itself — and because there is no XML parser in this repository and
//! CONTRIBUTING rule 1 says there will not be a third-party one. Ruling 8's
//! August 2026 amendment makes the test of a leaf the definition rather than
//! the list: *a leaf is any crate that takes bytes and plain parameters and
//! returns bytes and values, whatever the list says.* A markup reader is a
//! textbook one, and nothing below knows what a page, a part or an object is.
//!
//! # The four things worth knowing before reading further
//!
//! **`<!DOCTYPE` is refused by name, before one byte past it is read.** Not
//! bounded — refused. ECMA-388 9.3.2 [M2.71]: *"DTD content MUST NOT be used in
//! the XML markup defined in this Standard, and consumers MUST instantiate an
//! error condition when encountering DTD content."* So billion laughs, the
//! quadratic-blowup variant, an external entity and a parameter entity in the
//! internal subset are each [`Error::DoctypeUnsupported`] rather than a cap
//! being hit, and `tests/bombs.rs` asserts each of them **by that name**. A
//! test that only asserted "refused" could not tell a structural defence from a
//! depth counter that happened to trip, and the difference between those two is
//! the whole of this decision.
//!
//! **There is a second mode, and the four bombs are re-asserted under it.**
//! [`Doctype::SkipExternalId`] exists because XHTML in the wild carries a
//! declaration and a reader that refuses one loses the file — gap 31's
//! milestone 1 measured 100 % of one producer's EPUB 2 content documents
//! carrying `<!DOCTYPE html PUBLIC '-//W3C//DTD XHTML 1.1//EN' …>`. It splits
//! the construct where the danger is: the external identifier's two literals
//! are read and thrown away, and an internal subset — where **every one** of
//! the four attacks lives — is [`Error::InternalSubset`], refused at the `[`
//! with nothing inside it read. `tests/bombs.rs` asserts all four by that name
//! **in the relaxed mode too**, which is the test that says the defence
//! survived the relaxation. [`Doctype::Refuse`] remains the default and
//! `xps.rs` passes it explicitly.
//!
//! What is left cannot expand, in either mode. The five predefined entities and
//! both radixes of numeric character reference each produce exactly one
//! character from at least four bytes of source, so decoded text is never
//! longer than the text it came from.
//!
//! **One table of names exists, and it is a table and not an expander.** A
//! document whose declaration names one of XHTML 1.x's DTDs
//! ([`XHTML_PUBLIC_IDENTIFIERS`]) has, by that DTD, the 253 names of XHTML
//! 1.0's three entity sets declared — `&nbsp;`, `&mdash;`, `&eacute;` — and
//! under [`Doctype::SkipExternalId`] this reader resolves them from those
//! three `.ent` files, vendored verbatim from the W3C and compiled by
//! `build.rs` into one sorted `(name, char)` array. Every value is a single
//! code point, so a lookup is still one character out of at least four bytes
//! in, and `build.rs` checks that for all 253 rather than trusting it; a name
//! the table does not hold is [`Error::UnknownEntity`] exactly as before, and
//! so is every name in a document that names no XHTML DTD. The HTML living
//! standard's own list is deliberately **not** the table: it declares names
//! that expand to two code points (`&nGt;` is U+226B U+20D2), which would end
//! the invariant above, and it is not what an XHTML DTD declares.
//!
//! **It is a pull parser, and an empty-element tag produces two events.**
//! `<a/>` is [`Event::Start`] followed by [`Event::End`], so a caller matching
//! on starts and ends never has to special-case it —
//! [`Element::was_empty`] is there for a caller that wants to know anyway. A
//! tree would allocate the whole of a part before anything looked at it, and a
//! fixed page is the one part of the format gap 30 is for whose size is chosen
//! by the file.
//!
//! **Namespace declarations are resolved, not reported.** `xmlns` and
//! `xmlns:p` are consumed: they do not appear in [`Element::attributes`],
//! because Namespaces in XML says they are not attributes. `xml:lang` and
//! `xml:space` **do** appear, as ordinary attributes in the XML namespace, and
//! nothing here acts on either — a consumer that wants to honour `xml:space`
//! has every character it needs, and one that does not is not silently having
//! whitespace removed underneath it.
//!
//! **Encoding is detected, not expected.** Milestone 1 measured two Microsoft
//! producers writing the same format: WPF puts the UTF-8 signature on every
//! part and the XPS object model puts one on none. A reader that required a
//! byte order mark would refuse every OpenXPS file Windows writes; one that
//! required its absence would refuse every XPS file it writes.
//! [`Source::new`] takes both, and UTF-16 in both byte orders.
//! [`Source::with_declared_encoding`] also takes the WHATWG Encoding Standard's
//! single-byte encodings when the declaration names one — FictionBook's
//! `windows-1251` and `koi8-r` — from tables vendored in [`encoding`], and the
//! standard's other labels for UTF-8 and UTF-16 (`ISO-10646-UCS-2`,
//! `unicode-1-1-utf-8`) in the declaration; it is a second constructor because
//! XPS forbids what XML allows there.
//!
//! # Using it
//!
//! ```
//! use tinker_pdf_xml::{Event, Limits, Source};
//!
//! let source = Source::new(b"<page size=\"a4\">text</page>")?;
//! let mut names = Vec::new();
//! for event in source.reader(&Limits::DEFAULT) {
//!     if let Event::Start(element) = event? {
//!         names.push(element.local().to_string());
//!     }
//! }
//! assert_eq!(names, ["page"]);
//! # Ok::<(), tinker_pdf_xml::Error>(())
//! ```

#![forbid(unsafe_code)]

pub mod encoding;
pub mod html;
pub mod limits;
mod namespace;
mod scan;
mod sort;
mod text;

#[cfg(test)]
mod tests;

/// The character XHTML 1.0's three entity sets declare for `name`, or `None`.
///
/// The same vendored table a document declaring an XHTML 1.x DTD has its
/// named references resolved from, for a caller that meets a named reference
/// in text that is not XML — the facade's Markdown reader, where CommonMark
/// §2.5 resolves `&copy;` in a paragraph. Case-sensitive, as XML names are:
/// `&Eacute;` and `&eacute;` are two entries and `&NBSP;` is none. HTML's own
/// larger list is not here, for the reason the entity sets' THIRDPARTY.md
/// section gives.
#[must_use]
pub fn xhtml_entity(name: &str) -> Option<char> {
    text::xhtml_entity(name)
}

/// Whether XML has the character `c` (§2.2, `Char`): a document cannot hold any
/// other, not by a reference either, so a caller that writes one leaves them
/// out or refuses the text.
#[must_use]
pub fn is_char(c: char) -> bool {
    text::is_xml_char(c)
}

/// Whether `name` is an `NCName` (Namespaces in XML §3 [4]): a name without a
/// colon, as a prefix and a local part each are.
///
/// ```
/// assert!(tinker_pdf_xml::is_ncname("title"));
/// assert!(!tinker_pdf_xml::is_ncname("dc:title"));
/// assert!(!tinker_pdf_xml::is_ncname("1st"));
/// assert!(!tinker_pdf_xml::is_ncname(""));
/// ```
#[must_use]
pub fn is_ncname(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| text::is_name_start(c) && c != ':')
        && chars.all(|c| text::is_name_char(c) && c != ':')
}

use std::borrow::Cow;
use std::collections::HashSet;
use std::fmt;

use namespace::{Namespace, Scope};
use scan::Cursor;

/// The namespace the `xml` prefix is bound to, always, without a declaration.
pub const XML_NAMESPACE: &str = "http://www.w3.org/XML/1998/namespace";

/// The namespace namespace declarations themselves live in. Nothing may be
/// bound to it and nothing may use it as a prefix.
pub const XMLNS_NAMESPACE: &str = "http://www.w3.org/2000/xmlns/";

/// Resource ceilings, defaulting to the constants in [`limits`].
///
/// Separate fields rather than one number because they bound different things
/// and one of them is a **total**: [`Limits::max_tokens`] is spent across a
/// whole part and never refunded, and the three before it bound one element, one
/// name or one nesting. The two of HTML are totals of the tree that is built.
/// Reading a per-item cap as the total is the mistake `MAX_SCRIPT_TOTAL` and
/// `MAX_TILE_WORK` each exist to name.
///
/// ```
/// use tinker_pdf_xml::{Error, Limits, Source};
///
/// // What stops a reader that takes elements two deep and no deeper.
/// let limits = Limits { max_depth: 2, ..Limits::DEFAULT };
/// let stops = |text: &'static str| {
///     Source::new(text.as_bytes()).map(|source| source.reader(&limits).find_map(Result::err))
/// };
/// assert_eq!(stops("<page><text/></page>"), Ok(None));
/// assert_eq!(stops("<page><text><b/></text></page>"), Ok(Some(Error::DepthCap)));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Element nesting. See [`limits::MAX_XML_DEPTH`].
    pub max_depth: usize,
    /// Attributes on one element, namespace declarations included. See
    /// [`limits::MAX_XML_ATTRIBUTES`].
    pub max_attributes: usize,
    /// Bytes of one qualified name; a longer one refuses rather than
    /// truncating. See [`limits::MAX_XML_NAME_LEN`].
    pub max_name_len: usize,
    /// Events one part may produce. **The total.** See
    /// [`limits::MAX_XML_TOKENS`].
    pub max_tokens: usize,
    /// Entries in the list of active formatting elements of an HTML document. See
    /// [`limits::MAX_HTML_ACTIVE_FORMATTING`].
    pub max_html_active_formatting: usize,
    /// Bytes that an HTML document has copied again, in all. See
    /// [`limits::MAX_HTML_CLONE_BYTES`].
    pub max_html_clone_bytes: usize,
}

impl Limits {
    /// The constants in [`limits`], which is what [`Default`] hands back.
    pub const DEFAULT: Self = Self {
        max_depth: limits::MAX_XML_DEPTH,
        max_attributes: limits::MAX_XML_ATTRIBUTES,
        max_name_len: limits::MAX_XML_NAME_LEN,
        max_tokens: limits::MAX_XML_TOKENS,
        max_html_active_formatting: limits::MAX_HTML_ACTIVE_FORMATTING,
        max_html_clone_bytes: limits::MAX_HTML_CLONE_BYTES,
    };
}

impl Default for Limits {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// What a document type declaration is: **two values and no third**.
///
/// [`Doctype::Refuse`] is what this crate shipped with and what [`Default`]
/// hands back, and it is the whole of the answer to entity expansion — not a
/// budget, but never entering the grammar that has one. ECMA-388 9.3.2 [M2.71]
/// makes it the *conformant* reading for a fixed document, and
/// `tests/bombs.rs` asserts each of four committed attacks against it by name.
///
/// [`Doctype::SkipExternalId`] exists because XHTML in the wild carries a
/// declaration and refusing one loses the file: gap 31's milestone 1 measured
/// **100 %** of one producer's content documents carrying
/// `<!DOCTYPE html PUBLIC '-//W3C//DTD XHTML 1.1//EN' …>` and every EPUB 3
/// cover wrapper carrying `<!DOCTYPE html>`. It splits the construct exactly
/// where the danger is:
///
/// | | `Refuse` | `SkipExternalId` |
/// | --- | --- | --- |
/// | `<!DOCTYPE html>` | [`Error::DoctypeUnsupported`] | skipped |
/// | `<!DOCTYPE html PUBLIC "…" "…">` | [`Error::DoctypeUnsupported`] | the two literals read and discarded |
/// | `<!DOCTYPE html SYSTEM "…">` | [`Error::DoctypeUnsupported`] | the literal read and discarded |
/// | an identifier outside [`ALLOWED_PUBLIC_IDENTIFIERS`] | [`Error::DoctypeUnsupported`] | discarded, and [`Warning::ExternalIdentifierNotAllowed`] |
/// | an identifier in [`XHTML_PUBLIC_IDENTIFIERS`] | [`Error::DoctypeUnsupported`] | discarded and warned as above, **and** XHTML 1.0's 253 named references resolve from then on |
/// | `<!DOCTYPE html [ … ]>` | [`Error::DoctypeUnsupported`] | [`Error::InternalSubset`] |
/// | one of the four bombs | [`Error::DoctypeUnsupported`] | [`Error::InternalSubset`] |
///
/// **Every one of the four bombs lives in the internal subset**, which is why
/// splitting there costs nothing: billion laughs is nested internal general
/// entities, the quadratic-blowup variant is one large internal entity
/// referenced many times, XXE is an entity *declaration*, and the
/// parameter-entity form reaches the same place through the internal subset's
/// own grammar. What is left — a public and a system literal naming a DTD — is
/// read as two strings and thrown away, and this engine performs no I/O, so it
/// names a file that will never be opened.
///
/// **Neither mode parses a declaration.** There is no expander in either and
/// no code path one refactor away from resolving an external entity:
/// `SkipExternalId` reads the external identifier's two literals *as literals*
/// — so a `>` inside one does not end the declaration — and refuses at `[`.
/// The one table it consults is compiled in, is the one [`XHTML_PUBLIC_IDENTIFIERS`]'s
/// DTDs all declare, and maps a name to exactly one character; the identifier
/// chooses whether it is consulted and never *what* is in it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Doctype {
    /// Refused before one byte past `<!DOCTYPE` is read, wherever it appears.
    #[default]
    Refuse,
    /// The external identifier is read and discarded; an internal subset is
    /// [`Error::InternalSubset`], and a declaration anywhere but the prolog —
    /// or a second one there — is [`Error::MisplacedDoctype`].
    SkipExternalId,
}

/// The closed set of external identifiers EPUB 3.3 Appendix B allows, against
/// which [`Doctype::SkipExternalId`] decides whether to warn.
///
/// Three public identifiers, and this crate holds them as **strings it
/// compares against** rather than as anything it knows the meaning of. That is
/// the boundary ruling 8 draws and `no_public_item_names_a_pdf_or_an_xps_concept`
/// checks: nothing here knows what a spine, a package document or a content
/// document is, and the only thing the set changes is whether a warning is
/// recorded.
///
/// EPUB 3.3 §3.9 says an XML publication resource *"MAY only specify a document
/// type declaration that references an external identifier appropriate for its
/// media type"*; Appendix B is what "appropriate" means. **XHTML 1.1's
/// identifier is deliberately not in it** — it was banned from EPUB 3 — which is
/// why an identifier outside the set is warned about rather than refused: every
/// EPUB 2 content document of one measured producer carries it, and refusing
/// would lose the book while accepting silently would lose the fact.
pub const ALLOWED_PUBLIC_IDENTIFIERS: [&str; 3] = [
    "-//W3C//DTD SVG 1.1//EN",
    "-//W3C//DTD MathML 3.0//EN",
    // Added to the table after the first edition, per `epubcheck`'s own commit
    // history: an EPUB 3 package may still carry an EPUB 2 navigation part.
    "-//NISO//DTD ncx 2005-1//EN",
];

/// The public identifiers whose DTDs declare XHTML 1.0's three entity sets,
/// against which [`Doctype::SkipExternalId`] decides whether named character
/// references resolve.
///
/// Six, and each is here because its DTD, as the W3C publishes it, pulls in
/// exactly `xhtml-lat1.ent`, `xhtml-symbol.ent` and `xhtml-special.ent` and no
/// other entity set: XHTML 1.0's three DTDs directly, and XHTML 1.1 and both
/// XHTML Basic DTDs through XHTML Modularization's framework module, which
/// includes `xhtml-charent-1.mod`, which includes the three. The variants that
/// add MathML or SVG are **not** here — their DTDs declare hundreds of MathML
/// names this table does not hold, and resolving the XHTML names in such a
/// document while refusing the MathML ones would be half an answer that looks
/// like a whole one.
///
/// Compared after XML 1.0 §4.2.2's normalisation — runs of white space as one
/// space, none at either end — which is how a public identifier is matched.
///
/// **Not the same set as [`ALLOWED_PUBLIC_IDENTIFIERS`], and the two answer
/// different questions.** That one is what EPUB 3.3 permits and decides a
/// warning; this one is what a DTD declares and decides a lookup. XHTML 1.1's
/// identifier is in this set and not that one: EPUB 3 banned it, and every EPUB
/// 2 content document of one measured producer carries it anyway.
pub const XHTML_PUBLIC_IDENTIFIERS: [&str; 6] = [
    "-//W3C//DTD XHTML 1.0 Strict//EN",
    "-//W3C//DTD XHTML 1.0 Transitional//EN",
    "-//W3C//DTD XHTML 1.0 Frameset//EN",
    "-//W3C//DTD XHTML 1.1//EN",
    "-//W3C//DTD XHTML Basic 1.0//EN",
    "-//W3C//DTD XHTML Basic 1.1//EN",
];

/// XML 1.0 §4.2.2: two public identifiers are the same when they match after
/// every run of white space is one space and none is left at either end.
fn same_public_identifier(a: &str, b: &str) -> bool {
    a.split_ascii_whitespace().eq(b.split_ascii_whitespace())
}

/// The external identifier a skipped declaration named, as two strings that
/// were read and discarded.
///
/// It is here so that a caller can *name* what it tolerated —
/// [`Warning::ExternalIdentifierNotAllowed`] says that something was outside
/// [`ALLOWED_PUBLIC_IDENTIFIERS`] and this says which something. Nothing is
/// fetched, opened or resolved: this engine performs no I/O, and the literal
/// is a string that happens to look like a URL.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ExternalId<'a> {
    public: Option<&'a str>,
    system: &'a str,
}

impl<'a> ExternalId<'a> {
    /// The public identifier, or `None` for the `SYSTEM`-only form.
    #[must_use]
    pub fn public(&self) -> Option<&'a str> {
        self.public
    }

    /// The system identifier, which both forms carry.
    #[must_use]
    pub fn system(&self) -> &'a str {
        self.system
    }

    /// Whether [`ALLOWED_PUBLIC_IDENTIFIERS`] holds this one.
    ///
    /// The `SYSTEM`-only form is never in it: Appendix B's rows are pairs, and
    /// a declaration naming no public identifier names nothing the set can
    /// contain. Milestone 1 found **no** real document in 270 writing that
    /// form, so warning about it costs a book nothing.
    #[must_use]
    pub fn is_allowed(&self) -> bool {
        self.public.is_some_and(|public| {
            ALLOWED_PUBLIC_IDENTIFIERS
                .iter()
                .any(|allowed| same_public_identifier(public, allowed))
        })
    }

    /// Whether this names one of the DTDs [`XHTML_PUBLIC_IDENTIFIERS`] holds,
    /// and so declares XHTML 1.0's 253 named character references.
    #[must_use]
    pub fn declares_xhtml_entities(&self) -> bool {
        self.public.is_some_and(|public| {
            XHTML_PUBLIC_IDENTIFIERS
                .iter()
                .any(|xhtml| same_public_identifier(public, xhtml))
        })
    }
}

/// How the bytes encoded their characters, as detected rather than as declared.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Encoding {
    /// With or without the signature form of the byte order mark; §4.3.3 makes
    /// this the default when nothing says otherwise.
    Utf8,
    Utf16LittleEndian,
    Utf16BigEndian,
    /// One of the Encoding Standard's single-byte encodings, which the XML
    /// declaration named — read only by [`Source::with_declared_encoding`],
    /// since a declaration is the one thing that can say a file is in one.
    SingleByte(encoding::SingleByte),
}

/// Which construct ran off the end of the input.
///
/// Named rather than collapsed into one "unterminated", because the four of
/// them fail in different places and a caller reporting to a human wants to say
/// which: an unclosed comment swallows the rest of a page, an unclosed
/// attribute value swallows the rest of a tag, and an unclosed element means
/// the file simply stopped.
///
/// ```
/// use tinker_pdf_xml::{Construct, Error, Limits, Source};
///
/// // A comment that nothing closes. It is what is named, and not the end that it runs into.
/// let source = Source::new(b"<page><!-- Paid</page>")?;
/// let error = source.reader(&Limits::DEFAULT).find_map(Result::err);
/// assert_eq!(error, Some(Error::Unterminated(Construct::Comment)));
/// assert_eq!(Construct::Comment.to_string(), "a comment");
/// # Ok::<(), Error>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Construct {
    Comment,
    CdataSection,
    Instruction,
    Declaration,
    /// A start or end tag: the `>` never arrived.
    Tag,
    AttributeValue,
    /// An `&` with no `;` after it.
    Reference,
    /// The input ended with elements still open.
    Element,
    /// A document type declaration under [`Doctype::SkipExternalId`]: the `>`
    /// never arrived, or a literal inside it was never closed. Under
    /// [`Doctype::Refuse`] a declaration cannot be unterminated, because no
    /// byte of it is ever read.
    Doctype,
}

impl fmt::Display for Construct {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Comment => "a comment",
            Self::CdataSection => "a CDATA section",
            Self::Instruction => "a processing instruction",
            Self::Declaration => "the XML declaration",
            Self::Tag => "a tag",
            Self::AttributeValue => "an attribute value",
            Self::Reference => "a reference",
            Self::Element => "an element",
            Self::Doctype => "a document type declaration",
        })
    }
}

/// Why the input was refused, one variant per reason.
///
/// The set is deliberately wide. Gap 29's milestone 2 found that *"this archive
/// promised 5 000 bytes and produced 4 000"* and *"checksum wrong"* both
/// refused, and that a test asserting only "refused" could not tell them apart
/// — so it could not tell a working check from a deleted one either. The same
/// argument applies to every well-formedness rule here: a mismatched end tag, a
/// duplicate attribute, an undeclared prefix and an unterminated construct are
/// four different things a producer did wrong, and collapsing them would make
/// this crate's tests unable to see three of the four.
///
/// Remedy: correct the text at the place that the error names, with the program
/// that wrote it.
/// ```
/// use tinker_pdf_xml::{Error, Limits, Source};
///
/// let stops = |text: &'static str| {
///     Source::new(text.as_bytes())?.reader(&Limits::DEFAULT).try_for_each(|event| event.map(drop))
/// };
/// assert_eq!(stops("<page>Paid</page>"), Ok(()));
/// assert_eq!(stops("<page>Paid</text>"), Err(Error::MismatchedEndTag));
/// assert_eq!(stops("<page>&paid;</page>"), Err(Error::UnknownEntity));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Error {
    /// The bytes are not UTF-8, and nothing said they were anything else.
    ///
    /// Remedy: save the text as UTF-8, or name its encoding in the XML
    /// declaration.
    NotUtf8,
    /// A byte order mark said UTF-16 and the units are not valid UTF-16: an odd
    /// length, or a lone surrogate.
    ///
    /// Remedy: save the text as UTF-8.
    NotUtf16,
    /// An encoding this crate does not decode, named in the declaration or by a
    /// UTF-32 byte order mark. UTF-8 and UTF-16 are the two XML requires.
    ///
    /// Remedy: save the text as UTF-8.
    UnsupportedEncoding,
    /// `version` in the XML declaration is not `1.0`. XML 1.1 has a different
    /// `Char` production and different line-end rules; refusing it by name is
    /// honest where reading it as 1.0 would be a guess.
    ///
    /// Remedy: write the text as XML 1.0.
    UnsupportedVersion,
    /// A character §2.2's `Char` production does not admit — a NUL, a C0
    /// control other than tab, newline and carriage return, `U+FFFE` or
    /// `U+FFFF`.
    IllegalCharacter,
    /// A construct began and the input ended before it did.
    ///
    /// Remedy: get a whole copy of the file: its end is missing.
    Unterminated(Construct),
    /// **`<!DOCTYPE`.** Refused before one byte past it is read, per ECMA-388
    /// 9.3.2 [M2.71]. This is the variant billion laughs, the quadratic-blowup
    /// variant, an external entity and an internal-subset parameter entity are
    /// each refused as — none of them reaches a cap, because none of them
    /// reaches the grammar that would expand it.
    ///
    /// [`Doctype::Refuse`] only. Under [`Doctype::SkipExternalId`] this variant
    /// is never produced: what a declaration is refused as there is
    /// [`Error::InternalSubset`], [`Error::MalformedDoctype`] or
    /// [`Error::MisplacedDoctype`], each of which says something narrower.
    ///
    /// Remedy: take the document type out: what it declares is not read, so
    /// that nobody can have the reader fetch or build more than is there.
    DoctypeUnsupported,
    /// **`[`.** A document type declaration's internal subset, under
    /// [`Doctype::SkipExternalId`], refused at the bracket with nothing inside
    /// it read.
    ///
    /// This is where all four of the committed bombs live and it is the reason
    /// relaxing the external identifier costs nothing: an internal subset is
    /// the only half of the construct that can declare an entity, and EPUB 3.3
    /// §3.9 forbids one there in as many words.
    ///
    /// Remedy: take the document type's own declarations out, and write what
    /// they stand for.
    InternalSubset,
    /// A document type declaration under [`Doctype::SkipExternalId`] whose
    /// shape is not `'<!DOCTYPE' S Name (S ExternalID)? S? '>'` — an external
    /// identifier keyword that is not exactly `PUBLIC` or `SYSTEM`, a `PUBLIC`
    /// with one literal rather than two, an unquoted literal, or anything but
    /// `>` where the declaration should end.
    MalformedDoctype,
    /// A document type declaration where §2.8's prolog has no room for one:
    /// inside the root element, after it, or a second one before it. Under
    /// [`Doctype::SkipExternalId`] only — [`Doctype::Refuse`] answers
    /// [`Error::DoctypeUnsupported`] in all four places, since it never asks
    /// where the declaration is.
    MisplacedDoctype,
    /// `<!ENTITY`, `<!ELEMENT`, `<!ATTLIST` or `<!NOTATION` outside a document
    /// type declaration, which is the only place any of them may appear.
    MarkupDeclaration,
    /// The XML declaration is not `<?xml version="1.0" …?>`: a pseudo-attribute
    /// out of order, one that is not one of the three, or a missing `?>` — or
    /// an `encoding` that is not an `EncName` (XML 1.0 [81]: a letter, then
    /// letters, digits, `.`, `_` and `-`), such as ` utf-8` with white space
    /// in it, or the Encoding Standard's `866`.
    MalformedDeclaration,
    /// A processing instruction whose target is `xml` in any case, which XML
    /// reserves.
    ReservedTarget,
    /// Not a `Name` (§2.3), or a qualified name with an empty half or two
    /// colons.
    MalformedName,
    /// A tag whose syntax is not `<name (S attribute)* S? ('/')? >` — most
    /// often two attributes with no whitespace between them.
    MalformedTag,
    /// An attribute name with no `=` after it.
    ExpectedEquals,
    /// An attribute value that does not begin with `"` or `'`.
    UnquotedAttributeValue,
    /// A literal `<` inside an attribute value, which §3.1 forbids. Usually the
    /// real fault is a start tag whose `>` is missing.
    LessThanInAttributeValue,
    /// `</b>` where `</a>` was owed, or an end tag with nothing open.
    MismatchedEndTag,
    /// Two attributes on one element with the same name — either the same
    /// qualified name, or two different prefixes bound to the same namespace
    /// (Namespaces §5.3, which is the half a raw-name comparison misses).
    DuplicateAttribute,
    /// A prefix used and never bound in scope, or one bound and then undeclared
    /// by an enclosing element's `xmlns:p=""`.
    UndeclaredPrefix,
    /// A declaration Namespaces reserves: `xmlns:xmlns`, `xmlns:xml` bound to
    /// anything but the XML namespace, any other prefix bound to the XML or
    /// xmlns namespace, or `xmlns` used as a prefix in a name.
    ReservedNamespace,
    /// A reference to an entity nothing declared: not one of the five
    /// predefined ones, and — in a document whose declaration names an XHTML
    /// 1.x DTD ([`XHTML_PUBLIC_IDENTIFIERS`]) — not one of the 253 that DTD
    /// declares either. Refused rather than guessed at, by a name that says
    /// the entity was never declared rather than that the markup is broken.
    ///
    /// Remedy: write the character itself, or its number.
    UnknownEntity,
    /// A numeric character reference naming a surrogate, a value past
    /// `U+10FFFF`, or a scalar §2.2 does not admit.
    BadCharacterReference,
    /// Character data before the root element, which the prolog has no room
    /// for.
    TextBeforeRoot,
    /// Anything but whitespace, a comment or a processing instruction after the
    /// root element's end tag — a second root, most often.
    ContentAfterRoot,
    /// The input held a prolog and no element.
    ///
    /// Remedy: get a whole copy of the file: there is no element in it.
    NoRootElement,
    /// [`Limits::max_depth`]. Per part, and not the total.
    ///
    /// Remedy: write the text with fewer elements inside each other.
    /// `xml.max_depth`, of `OpenOptions::limits`, goes no higher than it is by
    /// itself.
    DepthCap,
    /// [`Limits::max_attributes`]. Per element, and not the total.
    ///
    /// Remedy: write fewer attributes on one element, or, for the markup of a
    /// document, raise `xml.max_attributes`, of `OpenOptions::limits`.
    AttributeCap,
    /// [`Limits::max_name_len`]. Per name, and not the total.
    ///
    /// Remedy: write shorter names, or, for the markup of a document, raise
    /// `xml.max_name_len`, of `OpenOptions::limits`.
    NameCap,
    /// [`Limits::max_tokens`]. **The total**, which a per-item cap is not.
    ///
    /// Remedy: split the document, or, for the markup of one that is known,
    /// raise `xml.max_tokens`, of `OpenOptions::limits`. A text of so many
    /// parts may be made to exhaust its reader.
    TokenCap,
    /// [`limits::MAX_HTML_ACTIVE_FORMATTING`]: HTML's list of active
    /// formatting elements, which only [`html`]'s tree builder keeps.
    ///
    /// Remedy: close each element of formatting that is opened, such as `<b>`,
    /// or, for the markup of a document, raise
    /// `xml.max_html_active_formatting`, of `OpenOptions::limits`.
    FormattingCap,
    /// [`limits::MAX_HTML_CLONE_BYTES`]: the attribute bytes [`html`]'s tree
    /// builder copies onto clones of formatting elements. A total, per parse.
    ///
    /// Remedy: close each element of formatting that is opened, such as `<b>`,
    /// or, for the markup of a document, raise `xml.max_html_clone_bytes`, of
    /// `OpenOptions::limits`.
    CloneCap,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotUtf8 => f.write_str("not UTF-8"),
            Self::NotUtf16 => f.write_str("not UTF-16"),
            Self::UnsupportedEncoding => f.write_str("an encoding this reader does not decode"),
            Self::UnsupportedVersion => f.write_str("an XML version other than 1.0"),
            Self::IllegalCharacter => f.write_str("a character XML 1.0 does not admit"),
            Self::Unterminated(what) => write!(f, "{what} was never terminated"),
            Self::DoctypeUnsupported => {
                f.write_str("a document type declaration, which is refused rather than parsed")
            }
            Self::InternalSubset => {
                f.write_str("a document type declaration with an internal subset")
            }
            Self::MalformedDoctype => f.write_str("a malformed document type declaration"),
            Self::MisplacedDoctype => {
                f.write_str("a document type declaration where the prolog has no room for one")
            }
            Self::MarkupDeclaration => f.write_str("a markup declaration outside a DTD"),
            Self::MalformedDeclaration => f.write_str("a malformed XML declaration"),
            Self::ReservedTarget => f.write_str("a processing instruction targeting `xml`"),
            Self::MalformedName => f.write_str("not a name"),
            Self::MalformedTag => f.write_str("a malformed tag"),
            Self::ExpectedEquals => f.write_str("an attribute name with no `=` after it"),
            Self::UnquotedAttributeValue => f.write_str("an unquoted attribute value"),
            Self::LessThanInAttributeValue => f.write_str("a literal `<` in an attribute value"),
            Self::MismatchedEndTag => f.write_str("an end tag that does not match its start tag"),
            Self::DuplicateAttribute => f.write_str("two attributes with one name"),
            Self::UndeclaredPrefix => f.write_str("a namespace prefix that is not in scope"),
            Self::ReservedNamespace => f.write_str("a namespace declaration XML reserves"),
            Self::UnknownEntity => f.write_str("an entity that was never declared"),
            Self::BadCharacterReference => f.write_str("a character reference naming no character"),
            Self::TextBeforeRoot => f.write_str("character data before the root element"),
            Self::ContentAfterRoot => f.write_str("content after the root element"),
            Self::NoRootElement => f.write_str("no root element"),
            Self::DepthCap => f.write_str("elements nested past the depth cap"),
            Self::AttributeCap => f.write_str("more attributes on one element than the cap allows"),
            Self::NameCap => f.write_str("a name past the length cap"),
            Self::TokenCap => f.write_str("more events than the part's cap allows"),
            Self::FormattingCap => {
                f.write_str("more active formatting elements than the cap allows")
            }
            Self::CloneCap => f.write_str(
                "more attribute bytes copied onto reopened formatting elements than the cap allows",
            ),
        }
    }
}

impl std::error::Error for Error {}

/// What reading XML tolerated, as data rather than a log line (ruling 10).
///
/// The set is closed and each variant is recorded **at most once per part**, in
/// first-occurrence order: a page with two hundred carriage returns inside
/// comments yields one warning, not two hundred. That is the contract
/// `tinker_pdf_zip::Warning` and `tinker_pdf_filters::Warning` already carry,
/// and it is what keeps "it parsed" and "it parsed cleanly" distinguishable for
/// a format whose element count is chosen by the file.
///
/// Remedy: none is needed: the text is read as it was meant.
/// ```
/// use tinker_pdf_xml::{Limits, Source, Warning};
///
/// // Two hyphens are not allowed within a comment, and nothing is lost by them.
/// let source = Source::new(b"<page><!-- Paid -- by Ada --></page>")?;
/// let mut reader = source.reader(&Limits::DEFAULT);
/// assert!(reader.by_ref().all(|event| event.is_ok()));
/// assert_eq!(reader.warnings(), [Warning::DoubleHyphenInComment]);
/// # Ok::<(), tinker_pdf_xml::Error>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Warning {
    /// UTF-16 with no byte order mark, recognised from Appendix F's `3C 00` /
    /// `00 3C` shape. §4.3.3 makes the mark mandatory for a UTF-16 entity, so
    /// this reader is inferring rather than reading.
    Utf16WithoutByteOrderMark,
    /// The declaration's `encoding` names a different encoding from the one the
    /// bytes are in. The bytes win — a byte order mark is evidence and a
    /// declaration is a claim — and this says the claim was set aside.
    ///
    /// Remedy: have the declaration name the encoding that the text is in.
    EncodingDeclarationIgnored,
    /// `xmlns:p=""`, which Namespaces 1.0 forbids and 1.1 legalised as
    /// undeclaring a prefix. Taken as the 1.1 meaning: `p` is unbound from here
    /// down, and using it is [`Error::UndeclaredPrefix`].
    PrefixUndeclared,
    /// `--` inside a comment, which §2.5 forbids. The comment still ends at its
    /// first `-->`, which is the only place it could end.
    DoubleHyphenInComment,
    /// `]]>` in character data outside a CDATA section, which §2.4's `CharData`
    /// production excludes. The text is unambiguous and is kept: refusing a
    /// whole part over it would lose a page for a sequence with only one
    /// possible meaning.
    CdataCloseInContent,
    /// Under [`Doctype::SkipExternalId`]: the declaration named an external
    /// identifier that [`ALLOWED_PUBLIC_IDENTIFIERS`] does not hold. The two
    /// literals were discarded like any other pair, and
    /// [`Reader::external_identifier`] says which they were.
    ///
    /// Refusing would lose the book — every EPUB 2 content document of one
    /// measured producer names XHTML 1.1's identifier, which EPUB 3 banned —
    /// and accepting silently would lose the fact. Ruling 10's shape: the mode
    /// reports rather than merely tolerates.
    ///
    /// Remedy: none is needed where the text reads as it should: only the
    /// entities of the known document types are.
    ExternalIdentifierNotAllowed,
    /// A byte the declared single-byte encoding leaves unmapped, read as
    /// U+FFFD — the Encoding Standard's own *replacement* error mode.
    /// windows-1252 has none: the standard's index maps the five bytes
    /// Windows leaves undefined to the C1 controls they would be. Eight of the
    /// twenty-eight have some — windows-874, -1253, -1255 and -1257, and
    /// ISO 8859-3, -6, -7 and -8 — from windows-1257's two to ISO 8859-6's
    /// forty-five; windows-1253's 0xAA is one.
    ///
    /// Remedy: save the text as UTF-8, or name the encoding that it is in.
    UnmappedByte,
}

impl fmt::Display for Warning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Utf16WithoutByteOrderMark => "UTF-16 with no byte order mark",
            Self::EncodingDeclarationIgnored => "the declared encoding is not the one in the bytes",
            Self::PrefixUndeclared => "a prefix was undeclared, which XML 1.0 does not allow",
            Self::DoubleHyphenInComment => "`--` inside a comment",
            Self::CdataCloseInContent => "`]]>` in character data",
            Self::ExternalIdentifierNotAllowed => {
                "an external identifier outside the set EPUB 3.3 Appendix B allows"
            }
            Self::UnmappedByte => "a byte the declared encoding maps to no character",
        })
    }
}

/// An element or attribute name, with its namespace resolved.
///
/// Equality is **expanded-name equality**: the namespace and the local part,
/// never the prefix. That is what Namespaces in XML means by "the same name",
/// and it is the comparison [`Error::DuplicateAttribute`] needs — two prefixes
/// bound to one namespace produce one name, however differently they are
/// spelled. End-tag matching does not use it, because XML 1.0 requires an end
/// tag to repeat the start tag's *spelling*, and the parser compares the
/// qualified forms there.
#[derive(Clone, Debug)]
pub struct Name<'a> {
    qualified: &'a str,
    colon: Option<usize>,
    namespace: Option<Namespace<'a>>,
}

impl<'a> Name<'a> {
    /// The name as the source spells it, prefix and all.
    #[must_use]
    pub fn qualified(&self) -> &'a str {
        self.qualified
    }

    /// The prefix, or `None` for an unprefixed name.
    #[must_use]
    pub fn prefix(&self) -> Option<&'a str> {
        self.colon.map(|at| self.qualified.get(..at).unwrap_or(""))
    }

    /// The part after the colon, or the whole name when there is none.
    #[must_use]
    pub fn local(&self) -> &'a str {
        match self.colon {
            Some(at) => self.qualified.get(at + 1..).unwrap_or(""),
            None => self.qualified,
        }
    }

    /// The namespace this name resolved to.
    ///
    /// `None` is a real answer rather than a failure: an unprefixed attribute
    /// is never in the default namespace, and an unprefixed element is not in
    /// one either when no default namespace is declared.
    #[must_use]
    pub fn namespace(&self) -> Option<&str> {
        self.namespace.as_ref().map(Namespace::as_str)
    }

    /// Which of its document's namespaces the name is in: two names of one
    /// document have the same number where their namespaces are the same.
    ///
    /// What a namespace is called is as long as a file cares to make it, and
    /// any number of names may be in it. It was gone through once, where it was
    /// declared, so a caller that keeps names has this to tell theirs apart by
    /// and need not go through it again for each. 0 is [`XML_NAMESPACE`]'s, and
    /// the others count on from 1 as they are declared.
    #[must_use]
    pub fn namespace_number(&self) -> Option<usize> {
        self.namespace.as_ref().map(Namespace::number)
    }

    /// What tells the name from the others of its document: its namespace, by its
    /// number, and its local part.
    fn identity(&self) -> (Option<usize>, &'a str) {
        (self.namespace_number(), self.local())
    }
}

impl PartialEq for Name<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.local() == other.local() && self.namespace() == other.namespace()
    }
}

impl Eq for Name<'_> {}

/// One attribute, with its value decoded and normalised.
///
/// Namespace declarations are not here: `xmlns` and `xmlns:p` are consumed by
/// the parser, because Namespaces in XML says they are not attributes.
/// `xml:lang` and `xml:space` **are** here, in [`XML_NAMESPACE`], untouched.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attribute<'a> {
    name: Name<'a>,
    value: Cow<'a, str>,
}

impl<'a> Attribute<'a> {
    #[must_use]
    pub fn name(&self) -> &Name<'a> {
        &self.name
    }

    /// References resolved and §3.3.3's whitespace mapping applied: every
    /// literal tab, newline and carriage return in the source is a space here,
    /// and every one that arrived as a character reference is not.
    #[must_use]
    pub fn value(&self) -> &str {
        &self.value
    }

    #[must_use]
    pub fn local(&self) -> &'a str {
        self.name.local()
    }

    #[must_use]
    pub fn prefix(&self) -> Option<&'a str> {
        self.name.prefix()
    }

    #[must_use]
    pub fn namespace(&self) -> Option<&str> {
        self.name.namespace()
    }
}

/// A start tag: its name, its attributes, and whether it closed itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Element<'a> {
    name: Name<'a>,
    attributes: Vec<Attribute<'a>>,
    empty: bool,
}

impl<'a> Element<'a> {
    #[must_use]
    pub fn name(&self) -> &Name<'a> {
        &self.name
    }

    #[must_use]
    pub fn local(&self) -> &'a str {
        self.name.local()
    }

    #[must_use]
    pub fn prefix(&self) -> Option<&'a str> {
        self.name.prefix()
    }

    #[must_use]
    pub fn namespace(&self) -> Option<&str> {
        self.name.namespace()
    }

    #[must_use]
    pub fn attributes(&self) -> &[Attribute<'a>] {
        &self.attributes
    }

    /// The value of the attribute with that expanded name.
    ///
    /// `namespace` is `None` for the unprefixed form, which is what almost
    /// every attribute in a real document is — an unprefixed attribute is never
    /// in the default namespace, so passing the element's own namespace here
    /// would find nothing, and that is the mistake this signature is shaped to
    /// prevent rather than to allow.
    #[must_use]
    pub fn attribute(&self, namespace: Option<&str>, local: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|a| a.local() == local && a.namespace() == namespace)
            .map(Attribute::value)
    }

    /// Whether the source wrote `<a/>` rather than `<a></a>`.
    ///
    /// Both produce a [`Event::Start`] and then an [`Event::End`], so a caller
    /// never needs this to be correct; it is here because a caller that wants
    /// to reproduce the source's spelling has no other way to know.
    #[must_use]
    pub fn was_empty(&self) -> bool {
        self.empty
    }
}

/// One thing the reader found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event<'a> {
    /// A start tag, or the opening half of an empty-element tag.
    Start(Element<'a>),
    /// An end tag, or the closing half of an empty-element tag. The name is
    /// resolved in the scope the element itself opened, which is the scope it
    /// is still in when it closes.
    End(Name<'a>),
    /// Character data, references resolved and line ends normalised.
    /// Whitespace between elements arrives here too — the reader has no way to
    /// know whether it is significant and does not guess.
    Text(Cow<'a, str>),
    /// The contents of a `<![CDATA[…]]>` section, verbatim but for line ends.
    /// A separate event rather than more [`Event::Text`], because the source
    /// said something different and a caller reproducing it needs to know.
    Cdata(Cow<'a, str>),
    /// The contents of a `<!--…-->`, without the delimiters.
    Comment(Cow<'a, str>),
    /// A `<?target value?>`. The XML declaration is not one of these: it is
    /// consumed by [`Source`] and reported through [`Source::encoding`].
    Instruction {
        target: &'a str,
        value: Cow<'a, str>,
    },
}

/// Decoded text, and the encoding it was decoded from.
///
/// Two steps rather than one because the two have different lifetimes: UTF-16
/// input has to be transcoded into a buffer somebody owns, and the events a
/// [`Reader`] hands back borrow from that buffer. A caller holds the `Source`
/// for as long as it holds events, which is the same shape
/// `tinker_pdf_zip::Archive` has for the same reason.
#[derive(Clone, Debug)]
pub struct Source<'a> {
    text: Cow<'a, str>,
    encoding: Encoding,
    warnings: Vec<Warning>,
    /// Whether this source was made by [`Source::with_declared_encoding`], which
    /// decides how a declaration giving any `EncName` but `UTF-8`, `UTF8`,
    /// `UTF-16`, `UTF-16LE` or `UTF-16BE` is answered: by the Encoding
    /// Standard's table of labels there — a warning when the label names an
    /// encoding the bytes were not read in — and [`Error::UnsupportedEncoding`]
    /// from [`Source::new`], exactly as before that constructor existed.
    declared: bool,
}

impl<'a> Source<'a> {
    /// Detects the encoding, decodes, and checks every character against §2.2.
    ///
    /// The character sweep is done here, once, over the whole input rather than
    /// per construct. Every construct is bound by the same production, so one
    /// sweep is both cheaper and impossible to get partially right — an illegal
    /// byte inside a comment is exactly as illegal as one inside an attribute
    /// value, and a reader that checked only the second would pass every
    /// fixture anybody would think to write.
    ///
    /// # Errors
    ///
    /// [`Error::NotUtf8`], [`Error::NotUtf16`], [`Error::UnsupportedEncoding`]
    /// or [`Error::IllegalCharacter`].
    pub fn new(bytes: &'a [u8]) -> Result<Self, Error> {
        let (text, encoding, warning) = text::decode(bytes)?;
        if text::illegal_character(&text).is_some() {
            return Err(Error::IllegalCharacter);
        }
        Ok(Source {
            text,
            encoding,
            warnings: warning.into_iter().collect(),
            declared: false,
        })
    }

    /// [`Source::new`], and also the Encoding Standard's single-byte encodings
    /// when the XML declaration names one — `windows-1251`, `koi8-r`,
    /// `iso-8859-2` and their siblings ([`encoding::SingleByte`]).
    ///
    /// §4.3.3 lets a processor read encodings beyond the two it must, and
    /// Appendix F says how one is found: with no byte order mark and no UTF-16
    /// shape, the declaration is ASCII whatever the encoding is, so its
    /// `encoding` pseudo-attribute can be read before a byte past it is
    /// decoded. A label the standard gives a single-byte encoding decodes the
    /// whole input by that encoding's table; every other case is
    /// [`Source::new`]'s. A byte the table leaves unmapped is U+FFFD and
    /// [`Warning::UnmappedByte`]. The declaration may also give any of the
    /// standard's labels for UTF-8 and UTF-16 — `unicode-1-1-utf-8`, `UCS-2`,
    /// and `ISO-10646-UCS-2`, which §4.3.3 itself recommends — and is checked
    /// against the bytes as `UTF-8` and `UTF-16` are, UCS-2's names giving no
    /// byte order. Only a label that is an XML `EncName` is looked up: the
    /// standard trims white space from a label and lists a few that are not
    /// names (`866`, `iso_8859-1:1987`), and a declaration giving any of those
    /// is [`Error::MalformedDeclaration`] here as it is from [`Source::new`].
    ///
    /// **A separate constructor rather than [`Source::new`]'s new behaviour**,
    /// because a format can forbid what XML allows: ECMA-388 requires an XPS
    /// part to be UTF-8 or UTF-16, and that reader keeps refusing a declared
    /// `windows-1252` as [`Error::UnsupportedEncoding`] by calling the other
    /// one. A multi-byte encoding — Shift_JIS, GBK, Big5 — is that same error
    /// from both.
    ///
    /// # Errors
    ///
    /// [`Source::new`]'s.
    pub fn with_declared_encoding(bytes: &'a [u8]) -> Result<Self, Error> {
        if let Some(single) = text::declared_single_byte(bytes) {
            let (decoded, unmapped) = single.decode(bytes);
            if text::illegal_character(&decoded).is_some() {
                return Err(Error::IllegalCharacter);
            }
            return Ok(Source {
                text: Cow::Owned(decoded),
                encoding: Encoding::SingleByte(single),
                warnings: if unmapped > 0 {
                    vec![Warning::UnmappedByte]
                } else {
                    Vec::new()
                },
                declared: true,
            });
        }
        let mut source = Source::new(bytes)?;
        source.declared = true;
        Ok(source)
    }

    /// The decoded characters, with the byte order mark removed.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// What the bytes were in, which is not necessarily what they said they
    /// were in — see [`Warning::EncodingDeclarationIgnored`].
    #[must_use]
    pub fn encoding(&self) -> Encoding {
        self.encoding
    }

    /// What decoding tolerated. A [`Reader`] starts its own list from this one,
    /// so a caller that reads events never has to merge two lists.
    #[must_use]
    pub fn warnings(&self) -> &[Warning] {
        &self.warnings
    }

    /// A pull parser over this text, refusing a document type declaration.
    ///
    /// [`Doctype::Refuse`], which is what this crate shipped with and what
    /// [`Default`] hands back. A caller that wants the other mode says so, in
    /// [`Source::reader_with`], rather than getting it by leaving a field out.
    #[must_use]
    pub fn reader(&self, limits: &Limits) -> Reader<'_> {
        self.reader_with(limits, Doctype::Refuse)
    }

    /// A pull parser over this text, under a stated [`Doctype`] mode.
    #[must_use]
    pub fn reader_with(&self, limits: &Limits, doctype: Doctype) -> Reader<'_> {
        Reader {
            cursor: Cursor::new(&self.text),
            limits: *limits,
            doctype,
            encoding: self.encoding,
            stage: Stage::Declaration,
            open: Vec::new(),
            scope: Scope::default(),
            pending: None,
            tokens: 0,
            work: 0,
            warnings: self.warnings.clone(),
            external_id: None,
            saw_doctype: false,
            xhtml_entities: false,
            declared: self.declared,
        }
    }
}

/// One open element: its spelling, and how many namespace bindings it pushed.
struct Open<'a> {
    qualified: &'a str,
    bindings: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Declaration,
    Prolog,
    Content,
    Epilog,
    Done,
    Failed,
}

/// The pull parser.
///
/// It is an [`Iterator`] over `Result<Event, Error>`, and it is **fused by
/// refusal**: the first error is yielded once and then the iteration ends. A
/// caller that keeps asking after an error gets `None` rather than a second
/// attempt at the same broken input.
pub struct Reader<'a> {
    cursor: Cursor<'a>,
    limits: Limits,
    doctype: Doctype,
    encoding: Encoding,
    stage: Stage,
    open: Vec<Open<'a>>,
    /// Every namespace binding in scope, by prefix.
    scope: Scope<'a>,
    /// The end event an empty-element tag still owes.
    pending: Option<Name<'a>>,
    tokens: usize,
    /// The steps [`Reader::steps`] adds to the events and the bytes passed.
    work: u64,
    warnings: Vec<Warning>,
    /// The external identifier a skipped declaration named, kept as two
    /// borrowed strings and nothing else. Never a handle, a path or a fetch.
    external_id: Option<ExternalId<'a>>,
    /// Whether the prolog has already spent its one declaration, which is what
    /// makes a second one [`Error::MisplacedDoctype`] rather than a second
    /// skip.
    saw_doctype: bool,
    /// Whether the declaration named an XHTML 1.x DTD, so that XHTML 1.0's
    /// named references resolve. Set once, in the prolog, before any element
    /// has been read — which is the only place a declaration may stand.
    xhtml_entities: bool,
    /// [`Source::declared`], carried over.
    declared: bool,
}

impl<'a> Iterator for Reader<'a> {
    type Item = Result<Event<'a>, Error>;

    fn next(&mut self) -> Option<Self::Item> {
        match self.step() {
            Ok(event) => event.map(Ok),
            Err(error) => {
                self.stage = Stage::Failed;
                Some(Err(error))
            }
        }
    }
}

impl<'a> Reader<'a> {
    /// Where the reader is, in bytes from the start of the decoded text.
    ///
    /// After a refusal this is where the refusal happened, which is what makes
    /// `<!DOCTYPE` refused *before one byte past it is read* a checkable claim
    /// rather than a described one.
    #[must_use]
    pub fn offset(&self) -> usize {
        self.cursor.offset()
    }

    /// How many events have been produced, which is what
    /// [`Limits::max_tokens`] bounds.
    #[must_use]
    pub fn events(&self) -> usize {
        self.tokens
    }

    /// How many elements are open right now, which is what
    /// [`Limits::max_depth`] bounds.
    #[must_use]
    pub fn depth(&self) -> usize {
        self.open.len()
    }

    /// The steps this reader has taken so far
    /// (`docs/design/resource-exhaustion.md`, "The counters"): every event
    /// produced, every byte the cursor has passed, every byte of character
    /// data, an attribute value, a comment, a CDATA section or a processing
    /// instruction read again to resolve its references and line ends, every
    /// attribute name checked against the element's others, once by its
    /// spelling and once by its expanded name, every namespace binding
    /// declared, looked up or unbound, and every byte of what a declaration
    /// calls its namespace, gone through once to tell which it is. A count only
    /// adds; the reader reads what it would read without it.
    #[must_use]
    pub fn steps(&self) -> u64 {
        let events = u64::try_from(self.tokens).unwrap_or(u64::MAX);
        let passed = u64::try_from(self.cursor.offset()).unwrap_or(u64::MAX);
        events.saturating_add(passed).saturating_add(self.work)
    }

    /// `n` steps more, saturating.
    fn count(&mut self, n: usize) {
        self.work = self
            .work
            .saturating_add(u64::try_from(n).unwrap_or(u64::MAX));
    }

    /// What this reader tolerated, deduplicated, in first-occurrence order.
    #[must_use]
    pub fn warnings(&self) -> &[Warning] {
        &self.warnings
    }

    /// The external identifier the document type declaration named, if it had
    /// one and it was skipped.
    ///
    /// `None` under [`Doctype::Refuse`], always: that mode does not read one.
    /// `None` under [`Doctype::SkipExternalId`] as well when the document
    /// carried no declaration, or carried `<!DOCTYPE html>` — which is the
    /// EPUB 3 shape, and names no identifier at all.
    ///
    /// This is what [`Warning::ExternalIdentifierNotAllowed`] leaves out. The
    /// warning is a closed, copyable set and cannot carry a string; the string
    /// is here, and a caller that wants to *name* what it tolerated reads both.
    #[must_use]
    pub fn external_identifier(&self) -> Option<ExternalId<'a>> {
        self.external_id
    }

    /// Whether XHTML 1.0's 253 named character references resolve in this
    /// document: under [`Doctype::SkipExternalId`], when its declaration named
    /// one of [`XHTML_PUBLIC_IDENTIFIERS`]. Always false under
    /// [`Doctype::Refuse`], which reads no declaration.
    ///
    /// Public for [`Reader::external_identifier`]'s reason: a `&nbsp;` that
    /// became U+00A0 in one document and [`Error::UnknownEntity`] in another
    /// should be a difference a caller can see the cause of.
    #[must_use]
    pub fn resolves_xhtml_entities(&self) -> bool {
        self.xhtml_entities
    }

    /// The namespace `prefix` stands for where the reader is: after the event of
    /// a start tag, in that element. The empty prefix is the default namespace,
    /// and `None` one that nothing declares there.
    ///
    /// For a caller that writes markup into what it read: a name can be written
    /// with a prefix that stands for its namespace already, and has to declare
    /// it anywhere else.
    #[must_use]
    pub fn bound(&self, prefix: &str) -> Option<&str> {
        if prefix == "xml" {
            return Some(XML_NAMESPACE);
        }
        self.scope.bound(prefix)
    }

    /// A prefix that stands for `namespace` where the reader is, as
    /// [`Reader::bound`] has it: the first by its characters where several do,
    /// and never the empty one, which stands for no attribute's.
    #[must_use]
    pub fn prefix_of(&self, namespace: &str) -> Option<&str> {
        if namespace == XML_NAMESPACE {
            return Some("xml");
        }
        self.scope.prefix_of(namespace)
    }

    fn warn(&mut self, warning: Warning) {
        if !self.warnings.contains(&warning) {
            self.warnings.push(warning);
        }
    }

    fn step(&mut self) -> Result<Option<Event<'a>>, Error> {
        loop {
            match self.stage {
                Stage::Done | Stage::Failed => return Ok(None),
                Stage::Declaration => {
                    self.declaration()?;
                    self.stage = Stage::Prolog;
                }
                Stage::Prolog => {
                    if let Some(event) = self.prolog()? {
                        return Ok(Some(event));
                    }
                }
                Stage::Content => return self.content().map(Some),
                Stage::Epilog => return self.epilog(),
            }
        }
    }

    /// Spends one token and hands the event back.
    fn emit(&mut self, event: Event<'a>) -> Result<Event<'a>, Error> {
        if self.tokens >= self.limits.max_tokens {
            return Err(Error::TokenCap);
        }
        self.tokens += 1;
        Ok(event)
    }

    /// `<?xml version="1.0" encoding="…" standalone="…"?>`, if it is there.
    ///
    /// It is only a declaration at offset zero. `<?xml …?>` anywhere else is a
    /// processing instruction with a reserved target, which is
    /// [`Error::ReservedTarget`] rather than a second declaration — and milestone
    /// 1 found four spellings of this line across eight real files, including
    /// none at all, so nothing here is required to be present.
    fn declaration(&mut self) -> Result<(), Error> {
        if !self.cursor.starts_with("<?xml") {
            return Ok(());
        }
        // `<?xmlfoo?>` is a processing instruction, not a declaration. `<?xml?>`
        // is a declaration and a broken one, and saying so is more use than
        // calling it an instruction with a reserved target.
        let after = self.cursor.rest().get(5..).unwrap_or("");
        match after.chars().next() {
            Some(c) if text::is_space(c) || c == '?' => {}
            _ => return Ok(()),
        }
        self.cursor.eat("<?xml");

        let mut seen = 0usize;
        loop {
            self.cursor.skip_space();
            if self.cursor.eat("?>") {
                break;
            }
            if self.cursor.at_end() {
                return Err(Error::Unterminated(Construct::Declaration));
            }
            let name = self
                .cursor
                .name(self.limits.max_name_len)
                .map_err(|_| Error::MalformedDeclaration)?;
            self.cursor.skip_space();
            if !self.cursor.eat("=") {
                return Err(Error::MalformedDeclaration);
            }
            self.cursor.skip_space();
            let value = self
                .cursor
                .attribute_value()
                .map_err(|_| Error::MalformedDeclaration)?;

            match (seen, name) {
                (0, "version") => {
                    if value != "1.0" {
                        return Err(Error::UnsupportedVersion);
                    }
                }
                (1, "encoding") => self.check_encoding(value)?,
                (1 | 2, "standalone") => {
                    if value != "yes" && value != "no" {
                        return Err(Error::MalformedDeclaration);
                    }
                }
                _ => return Err(Error::MalformedDeclaration),
            }
            seen += 1;
        }
        if seen == 0 {
            return Err(Error::MalformedDeclaration);
        }
        Ok(())
    }

    /// The declaration's `encoding`, against the encoding the bytes are in.
    ///
    /// Case-insensitively, because milestone 1 measured both `utf-8` and
    /// `UTF-8` across one corpus from one vendor. A name this crate does not
    /// decode is refused by name; a name it decodes that disagrees with the
    /// bytes is a warning, because a byte order mark is evidence and a
    /// declaration is a claim. A value that is not an `EncName` (XML 1.0 [81])
    /// is [`Error::MalformedDeclaration`] from either constructor, before any
    /// name is looked up: the Encoding Standard's lookup trims white space and
    /// holds labels such as `866` and `iso_8859-1:1987`, none of which a
    /// declaration may give.
    fn check_encoding(&mut self, declared: &str) -> Result<(), Error> {
        if !text::is_enc_name(declared) {
            return Err(Error::MalformedDeclaration);
        }
        let lower = declared.to_ascii_lowercase();
        let named = match lower.as_str() {
            "utf-8" | "utf8" => Encoding::Utf8,
            "utf-16" => self.utf16_in_either_order(),
            "utf-16le" => Encoding::Utf16LittleEndian,
            "utf-16be" => Encoding::Utf16BigEndian,
            // From `Source::new` every other name is what it always was: an
            // encoding that constructor does not decode, because a format
            // such as XPS allows only the names above.
            _ if !self.declared => return Err(Error::UnsupportedEncoding),
            // The Encoding Standard's labels, as `Source::with_declared_encoding`
            // read the bytes by them. A single-byte label agrees with the
            // bytes when that constructor decoded them by its table, and is
            // the claim a byte order mark overruled when it did not; UTF-8's
            // and UTF-16's other labels (`unicode-1-1-utf-8`, `ucs-2`, ...)
            // name encodings every `Source` decodes.
            other => match encoding::lookup(other) {
                Some(encoding::Label::SingleByte(single)) => Encoding::SingleByte(single),
                Some(encoding::Label::Utf8) => Encoding::Utf8,
                // UCS-2's names give no byte order, as `UTF-16` gives none:
                // Appendix F reads either order as ISO-10646-UCS-2. The
                // standard's table gives them to UTF-16LE, but here a byte
                // order mark or UTF-16's shape decided the order before the
                // declaration was read.
                // `other` is an `EncName`, so it has no white space for the
                // lookup to have trimmed: the name it found is this one.
                Some(encoding::Label::Utf16LittleEndian)
                    if matches!(other, "iso-10646-ucs-2" | "ucs-2" | "unicode" | "csunicode") =>
                {
                    self.utf16_in_either_order()
                }
                // `unicodefeff` and `unicodefffe`, named after a mark's bytes.
                Some(encoding::Label::Utf16LittleEndian) => Encoding::Utf16LittleEndian,
                Some(encoding::Label::Utf16BigEndian) => Encoding::Utf16BigEndian,
                Some(encoding::Label::Unsupported(_)) | None => {
                    return Err(Error::UnsupportedEncoding)
                }
            },
        };
        if named != self.encoding {
            self.warn(Warning::EncodingDeclarationIgnored);
        }
        Ok(())
    }

    /// What a name for UTF-16 that gives no byte order names: whichever order
    /// the bytes turned out to be in, and UTF-16BE — so a disagreement — when
    /// they are not UTF-16 at all.
    fn utf16_in_either_order(&self) -> Encoding {
        match self.encoding {
            Encoding::Utf16LittleEndian | Encoding::Utf16BigEndian => self.encoding,
            Encoding::Utf8 | Encoding::SingleByte(_) => Encoding::Utf16BigEndian,
        }
    }

    /// Everything before the root element: whitespace, comments and processing
    /// instructions, and then the root.
    fn prolog(&mut self) -> Result<Option<Event<'a>>, Error> {
        self.cursor.skip_space();
        if self.cursor.at_end() {
            return Err(Error::NoRootElement);
        }
        // §2.8 gives the prolog room for exactly one document type declaration,
        // and this is the only place in the whole grammar that has room for
        // any. [`Doctype::SkipExternalId`] therefore skips one *here* and
        // nowhere else; `aside` refuses it in the other two stages, so the two
        // rules are written apart rather than sharing a branch that could get
        // one of them right.
        if self.cursor.starts_with("<!DOCTYPE") {
            match self.doctype {
                Doctype::Refuse => return Err(Error::DoctypeUnsupported),
                Doctype::SkipExternalId => {
                    if self.saw_doctype {
                        return Err(Error::MisplacedDoctype);
                    }
                    self.skip_doctype()?;
                    self.saw_doctype = true;
                    // Nothing was produced, so `step` comes back here — which
                    // is what lets whitespace and comments follow a
                    // declaration without a second copy of this stage.
                    return Ok(None);
                }
            }
        }
        if let Some(event) = self.aside()? {
            return Ok(Some(event));
        }
        if self.cursor.starts_with("</") {
            return Err(Error::MismatchedEndTag);
        }
        // A CDATA section is character data, and the prolog has no room for
        // any; `<!` anything else is a markup declaration, which only a DTD may
        // hold. Both are named rather than left to fall into the tag parser,
        // where they would come back as "not a name".
        if self.cursor.starts_with("<![CDATA[") {
            return Err(Error::TextBeforeRoot);
        }
        if self.cursor.starts_with("<!") {
            return Err(Error::MarkupDeclaration);
        }
        if self.cursor.starts_with("<") {
            let element = self.start_tag()?;
            self.stage = Stage::Content;
            return self.emit(Event::Start(element)).map(Some);
        }
        Err(Error::TextBeforeRoot)
    }

    /// Inside the root element.
    fn content(&mut self) -> Result<Event<'a>, Error> {
        if let Some(name) = self.pending.take() {
            self.close_top();
            return self.emit(Event::End(name));
        }
        if self.cursor.at_end() {
            return Err(Error::Unterminated(Construct::Element));
        }
        if self.cursor.starts_with("</") {
            let name = self.end_tag()?;
            self.close_top();
            return self.emit(Event::End(name));
        }
        if let Some(event) = self.aside()? {
            return Ok(event);
        }
        if self.cursor.starts_with("<![CDATA[") {
            self.cursor.eat("<![CDATA[");
            let raw = self.cursor.until("]]>", Construct::CdataSection)?;
            self.count(raw.len());
            return self.emit(Event::Cdata(text::line_ends(raw)));
        }
        if self.cursor.starts_with("<!") {
            return Err(Error::MarkupDeclaration);
        }
        if self.cursor.starts_with("<") {
            let element = self.start_tag()?;
            return self.emit(Event::Start(element));
        }
        let rest = self.cursor.rest();
        let end = rest.find('<').unwrap_or(rest.len());
        let raw = rest.get(..end).unwrap_or("");
        self.cursor.eat(raw);
        if raw.contains("]]>") {
            self.warn(Warning::CdataCloseInContent);
        }
        self.count(raw.len());
        let decoded = text::value(raw, false, self.xhtml_entities)?;
        self.emit(Event::Text(decoded))
    }

    /// After the root element's end tag.
    fn epilog(&mut self) -> Result<Option<Event<'a>>, Error> {
        self.cursor.skip_space();
        if self.cursor.at_end() {
            self.stage = Stage::Done;
            return Ok(None);
        }
        // `<!DOCTYPE` here too, and by the same name: a declaration after the
        // root is as much DTD content as one before it, and a reader that
        // checked only the prolog would parse the one place nothing looks.
        if let Some(event) = self.aside()? {
            return Ok(Some(event));
        }
        Err(Error::ContentAfterRoot)
    }

    /// A comment or a processing instruction, either of which is legal in all
    /// three stages — and the two markup declarations that are legal in none.
    ///
    /// **`<!DOCTYPE` is refused here, and the cursor does not move.** That is
    /// the whole of this crate's answer to entity expansion: not a budget, but
    /// never entering the grammar that has one. [`Reader::offset`] afterwards
    /// is the offset of the `<`, which is what makes "before one byte past it
    /// is read" something a test can assert rather than something a comment can
    /// claim.
    fn aside(&mut self) -> Result<Option<Event<'a>>, Error> {
        if self.cursor.starts_with("<!DOCTYPE") {
            // The cursor does not move in either mode. Under `Refuse` that is
            // the criterion; under `SkipExternalId` it is because a
            // declaration here is not a declaration this grammar has a place
            // for, and reading it would be reading DTD content in order to
            // report that DTD content is not allowed.
            return Err(match self.doctype {
                Doctype::Refuse => Error::DoctypeUnsupported,
                Doctype::SkipExternalId => Error::MisplacedDoctype,
            });
        }
        if self.cursor.starts_with("<!--") {
            self.cursor.eat("<!--");
            let raw = self.cursor.until("-->", Construct::Comment)?;
            self.count(raw.len());
            if raw.contains("--") || raw.ends_with('-') {
                self.warn(Warning::DoubleHyphenInComment);
            }
            return self.emit(Event::Comment(text::line_ends(raw))).map(Some);
        }
        for declaration in ["<!ENTITY", "<!ELEMENT", "<!ATTLIST", "<!NOTATION"] {
            if self.cursor.starts_with(declaration) {
                return Err(Error::MarkupDeclaration);
            }
        }
        if self.cursor.starts_with("<?") {
            self.cursor.eat("<?");
            let target = self.cursor.name(self.limits.max_name_len)?;
            if target.eq_ignore_ascii_case("xml") {
                return Err(Error::ReservedTarget);
            }
            let spaced = self.cursor.skip_space();
            if self.cursor.eat("?>") {
                return self
                    .emit(Event::Instruction {
                        target,
                        value: Cow::Borrowed(""),
                    })
                    .map(Some);
            }
            if !spaced {
                return Err(Error::MalformedDeclaration);
            }
            let raw = self.cursor.until("?>", Construct::Instruction)?;
            self.count(raw.len());
            return self
                .emit(Event::Instruction {
                    target,
                    value: text::line_ends(raw),
                })
                .map(Some);
        }
        Ok(None)
    }

    /// `'<!DOCTYPE' S Name (S ExternalID)? S? '>'`, read and thrown away.
    ///
    /// Only under [`Doctype::SkipExternalId`], and only from the prolog. Three
    /// things about how this is written are the whole of why it is safe:
    ///
    /// - **It does not scan for the next `>`.** The two literals are read *as
    ///   literals*, terminated by their own quote, so `PUBLIC "a>b" "c"` is one
    ///   declaration and not a declaration that ended inside a string with the
    ///   rest of it left to be parsed as markup. A scanner that looked for `>`
    ///   would re-enter the document mid-declaration, and re-entering
    ///   mid-declaration is exactly the hole [`Doctype::Refuse`] closed.
    /// - **It refuses at `[` with nothing inside read.** Not "parses the subset
    ///   and rejects what it finds" — never enters it. All four committed bombs
    ///   stop here.
    /// - **The keyword is matched whole.** `PUBLIC` and `SYSTEM` are compared
    ///   against a complete run of ASCII letters, so `<!DOCTYPE a PUBLICITY …>`
    ///   is refused rather than read as a `PUBLIC` with `ITY …` after it. Gap
    ///   31's milestone 1 injected exactly that mutation into its census and it
    ///   survived, because no fixture had the shape.
    fn skip_doctype(&mut self) -> Result<(), Error> {
        self.cursor.eat("<!DOCTYPE");
        // `<!DOCTYPEhtml>` is not a declaration: §2.8 requires the space.
        self.require_space()?;
        // A file that stopped after `<!DOCTYPE ` is truncated, not malformed,
        // and `Cursor::name` at the end of the input would call it "not a
        // name" — which is true of nothing and describes the wrong fault.
        if self.cursor.at_end() {
            return Err(Error::Unterminated(Construct::Doctype));
        }
        // The document type name, bounded by the same cap every other name is.
        self.cursor.name(self.limits.max_name_len)?;
        self.cursor.skip_space();

        if let Some(external) = self.external_id()? {
            self.external_id = Some(external);
            if !external.is_allowed() {
                self.warn(Warning::ExternalIdentifierNotAllowed);
            }
            self.xhtml_entities = external.declares_xhtml_entities();
            self.cursor.skip_space();
        }

        if self.cursor.starts_with("[") {
            return Err(Error::InternalSubset);
        }
        if self.cursor.at_end() {
            return Err(Error::Unterminated(Construct::Doctype));
        }
        if !self.cursor.eat(">") {
            return Err(Error::MalformedDoctype);
        }
        Ok(())
    }

    /// `'SYSTEM' S SystemLiteral | 'PUBLIC' S PubidLiteral S SystemLiteral`,
    /// or nothing at all.
    ///
    /// `PUBLIC` takes **two** literals here and not one. XML gives it one in a
    /// notation declaration and two in a document type declaration, and this
    /// grammar only has the second — so `<!DOCTYPE a PUBLIC "x">` is
    /// [`Error::MalformedDoctype`] rather than a system identifier that
    /// silently went missing.
    fn external_id(&mut self) -> Result<Option<ExternalId<'a>>, Error> {
        let keyword = self.cursor.ascii_word();
        let public = match keyword {
            "" => return Ok(None),
            "PUBLIC" => true,
            "SYSTEM" => false,
            _ => return Err(Error::MalformedDoctype),
        };
        self.cursor.eat(keyword);
        self.require_space()?;
        let first = self.cursor.literal()?;
        if !public {
            return Ok(Some(ExternalId {
                public: None,
                system: first,
            }));
        }
        self.require_space()?;
        let system = self.cursor.literal()?;
        Ok(Some(ExternalId {
            public: Some(first),
            system,
        }))
    }

    /// The `S` §4.2.2 requires between the parts of an external identifier.
    ///
    /// Two refusals rather than one, because the two are different facts about
    /// the file: `<!DOCTYPE html PUBLIC"a" "b">` is a producer that wrote the
    /// declaration wrong, and `<!DOCTYPE html PUBLIC` is a file that stopped.
    /// Collapsing them would make a truncated book and a malformed one report
    /// the same thing.
    fn require_space(&mut self) -> Result<(), Error> {
        if self.cursor.skip_space() {
            Ok(())
        } else if self.cursor.at_end() {
            Err(Error::Unterminated(Construct::Doctype))
        } else {
            Err(Error::MalformedDoctype)
        }
    }

    /// `<name (S attribute)* S? '/'? '>'`.
    fn start_tag(&mut self) -> Result<Element<'a>, Error> {
        if self.open.len() >= self.limits.max_depth {
            return Err(Error::DepthCap);
        }
        if !self.cursor.eat("<") {
            return Err(Error::MalformedTag);
        }
        let qualified = self.cursor.name(self.limits.max_name_len)?;

        let mut raw: Vec<(&'a str, Cow<'a, str>)> = Vec::new();
        let empty;
        loop {
            let spaced = self.cursor.skip_space();
            if self.cursor.eat("/>") {
                empty = true;
                break;
            }
            if self.cursor.eat(">") {
                empty = false;
                break;
            }
            if self.cursor.at_end() {
                return Err(Error::Unterminated(Construct::Tag));
            }
            // `<a b="1"c="2"/>` is not well formed and the only thing that says
            // so is that nothing was consumed between the two.
            if !spaced {
                return Err(Error::MalformedTag);
            }
            if raw.len() >= self.limits.max_attributes {
                return Err(Error::AttributeCap);
            }
            let name = self.cursor.name(self.limits.max_name_len)?;
            self.cursor.skip_space();
            if !self.cursor.eat("=") {
                return Err(Error::ExpectedEquals);
            }
            self.cursor.skip_space();
            let literal = self.cursor.attribute_value()?;
            self.count(literal.len());
            raw.push((name, text::value(literal, true, self.xhtml_entities)?));
        }

        // XML 1.0's own rule, before namespaces get a look in: no element may
        // carry the same *spelling* twice. It catches a repeated `xmlns:p` as
        // well, which the expanded comparison below cannot, because a namespace
        // declaration is not an attribute by the time that runs. Each name is
        // looked up in the set of the names before it rather than compared
        // with every one of them, which was the square of the attribute count.
        let mut spelled: HashSet<&'a str> = HashSet::with_capacity(raw.len());
        for (name, _) in &raw {
            self.count(1);
            if !spelled.insert(*name) {
                return Err(Error::DuplicateAttribute);
            }
        }

        let bindings = self.declare_namespaces(&raw)?;

        // And then Namespaces §5.3, which is a different rule with the same
        // name: two prefixes bound to one namespace produce one attribute name,
        // however differently they are spelled.
        // Expanded names are kept in a set as the spellings are, and checked
        // in source order, so the first repeat is refused where it stands and
        // a name after it that does not resolve is never reached.
        let mut attributes: Vec<Attribute<'a>> = Vec::new();
        let mut expanded: HashSet<(Option<usize>, &'a str)> = HashSet::with_capacity(raw.len());
        for (name, value) in raw {
            if name == "xmlns" || name.starts_with("xmlns:") {
                continue;
            }
            let resolved = self.resolve(name, false)?;
            self.count(1);
            if !expanded.insert(resolved.identity()) {
                return Err(Error::DuplicateAttribute);
            }
            attributes.push(Attribute {
                name: resolved,
                value,
            });
        }

        let name = self.resolve(qualified, true)?;
        self.open.push(Open {
            qualified,
            bindings,
        });
        if empty {
            self.pending = Some(name.clone());
        }
        Ok(Element {
            name,
            attributes,
            empty,
        })
    }

    /// Pushes this element's namespace bindings and says how many there were.
    fn declare_namespaces(&mut self, raw: &[(&'a str, Cow<'a, str>)]) -> Result<usize, Error> {
        let mut pushed = 0;
        for (name, value) in raw {
            let prefix = if *name == "xmlns" {
                ""
            } else if let Some(prefix) = name.strip_prefix("xmlns:") {
                prefix
            } else {
                continue;
            };
            if prefix.contains(':') {
                return Err(Error::MalformedName);
            }
            let uri: &str = value;
            // Namespaces §3: the two reserved namespaces, in all four ways a
            // file can get at them.
            if prefix == "xmlns" || uri == XMLNS_NAMESPACE {
                return Err(Error::ReservedNamespace);
            }
            // One test, four cases: `xmlns:xml` bound to anything else, any
            // other prefix bound to the XML namespace, the default namespace
            // bound to it, and `xmlns:xml=""`, which would undeclare a prefix
            // that cannot be undeclared.
            if (prefix == "xml") != (uri == XML_NAMESPACE) {
                return Err(Error::ReservedNamespace);
            }
            let bound = if uri.is_empty() {
                if !prefix.is_empty() {
                    // Legal in Namespaces 1.1 and not in 1.0. Taken as 1.1's
                    // meaning rather than refused, because the meaning is
                    // unambiguous and refusing would lose a page over it.
                    self.warn(Warning::PrefixUndeclared);
                }
                None
            } else {
                Some(value.clone())
            };
            self.count(1 + uri.len());
            self.scope.bind(prefix, bound);
            pushed += 1;
        }
        Ok(pushed)
    }

    /// A qualified name against the bindings in scope.
    ///
    /// `default` says whether an unprefixed name takes the default namespace,
    /// and it is `false` for every attribute. That is not a shortcut: Namespaces
    /// §6.2 is explicit that the default namespace does not apply to attribute
    /// names, and a reader that applied it would give `Width` and `x:Key` the
    /// same namespace and then find duplicates that are not there.
    fn resolve(&mut self, qualified: &'a str, default: bool) -> Result<Name<'a>, Error> {
        match qualified.find(':') {
            Some(at) => {
                let prefix = qualified.get(..at).unwrap_or("");
                let local = qualified.get(at + 1..).unwrap_or("");
                if prefix.is_empty() || local.is_empty() || local.contains(':') {
                    return Err(Error::MalformedName);
                }
                if prefix == "xmlns" {
                    return Err(Error::ReservedNamespace);
                }
                let namespace = self.lookup(prefix).ok_or(Error::UndeclaredPrefix)?;
                Ok(Name {
                    qualified,
                    colon: Some(at),
                    namespace: Some(namespace),
                })
            }
            None => Ok(Name {
                qualified,
                colon: None,
                namespace: if default { self.lookup("") } else { None },
            }),
        }
    }

    /// The innermost binding for a prefix, or `None` when there is none.
    ///
    /// An inner declaration shadows an outer one, and [`Reader::close_top`]
    /// unbinds what the closing element bound, so a shadowed binding comes
    /// back when the shadowing element closes (`namespace.rs`).
    fn lookup(&mut self, prefix: &str) -> Option<Namespace<'a>> {
        if prefix == "xml" {
            return Some(Namespace::XML);
        }
        self.count(1);
        self.scope.lookup(prefix)
    }

    /// `</name S? >`, matched against the open element's own spelling.
    ///
    /// XML 1.0 §3 requires the end tag to repeat the start tag's `Name`, prefix
    /// included, so this is a literal comparison and not an expanded-name one.
    /// The name handed back is resolved, because the caller wants a name and
    /// not a spelling.
    fn end_tag(&mut self) -> Result<Name<'a>, Error> {
        self.cursor.eat("</");
        let qualified = self.cursor.name(self.limits.max_name_len)?;
        self.cursor.skip_space();
        if !self.cursor.eat(">") {
            if self.cursor.at_end() {
                return Err(Error::Unterminated(Construct::Tag));
            }
            return Err(Error::MalformedTag);
        }
        match self.open.last() {
            Some(open) if open.qualified == qualified => {}
            _ => return Err(Error::MismatchedEndTag),
        }
        self.resolve(qualified, true)
    }

    /// Closes the innermost element and unbinds what it declared.
    fn close_top(&mut self) {
        if let Some(open) = self.open.pop() {
            self.scope.unbind(open.bindings);
            self.count(open.bindings);
        }
        if self.open.is_empty() {
            self.stage = Stage::Epilog;
        }
    }
}
