//! Open Packaging Conventions: a ZIP becomes a package of named parts (gap 30,
//! milestone 3).
//!
//! ECMA-388's normative reference is ECMA-376 1st edition Part 2; **the clause
//! numbers here are the 5th edition's (December 2021)**, which is what Ecma
//! publishes today and what was read to write this. The rules are unchanged and
//! the numbering is not, so a reader chasing E.3's "§9.2" will find it at 7.3.
//!
//! # A package, read
//!
//! The part that a package is about is a relationship of its own, and each part
//! has a media type:
//!
//! ```
//! # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/pages.xps");
//! # let file = std::fs::read(path)?;
//! use tinker_pdf::cbz::{ZipArchive, ZipLimits};
//! use tinker_pdf::xps::opc::{resolve_reference, Package, PartName, Relationship, PACKAGE_ROOT};
//! use tinker_pdf::xps::FIXED_DOCUMENT_SEQUENCE_MEDIA_TYPE;
//! use tinker_pdf::XmlLimits;
//!
//! let archive = ZipArchive::open(&file[..], &ZipLimits::DEFAULT)?;
//! let mut package = Package::open(archive, ZipLimits::DEFAULT.max_name_len, XmlLimits::DEFAULT);
//! package.validate(1000)?;
//! let own: Vec<Relationship> = package.relationships(None).map_err(|why| why.to_string())?;
//! let target = resolve_reference(PACKAGE_ROOT, &own[0].target).ok_or("it is in the package")?;
//! let sequence = PartName::from_absolute(&target).ok_or("a part name")?;
//! assert_eq!(package.media_type(&sequence), Ok(Some(FIXED_DOCUMENT_SEQUENCE_MEDIA_TYPE)));
//! let markup = package.read_part(&sequence).map_err(|why| why.to_string())?;
//! assert!(String::from_utf8_lossy(markup).contains("<DocumentReference Source="));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! What is in it, by the archive's entries and by its parts:
//!
//! ```
//! # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/pages.xps");
//! # let file = std::fs::read(path)?;
//! use tinker_pdf::cbz::{ZipArchive, ZipLimits};
//! use tinker_pdf::xps::opc::{Item, Package, PackageDefect, PartName};
//! use tinker_pdf::xps::opc::{
//!     CONTENT_TYPES_ITEM, PACKAGE_RELATIONSHIPS_ITEM, PACKAGE_RELATIONSHIPS_PART,
//! };
//! use tinker_pdf::XmlLimits;
//!
//! let archive = ZipArchive::open(&file[..], &ZipLimits::DEFAULT)?;
//! let mut package = Package::open(archive, ZipLimits::DEFAULT.max_name_len, XmlLimits::DEFAULT);
//! // Every entry of this one is a part but the one that says what each part is.
//! let types = package.item_index(CONTENT_TYPES_ITEM).ok_or("it is there")?;
//! assert_eq!(package.items()[types], Item::ContentTypes);
//! assert_eq!(package.part_count(), package.archive().entries().len() - 1);
//! assert_eq!(package.parts().filter(|part| part.extension() == Some("fpage")).count(), 2);
//!
//! let name = PartName::from_absolute(PACKAGE_RELATIONSHIPS_PART).ok_or("a part name")?;
//! assert_eq!(package.index_of(&name), package.item_index(PACKAGE_RELATIONSHIPS_ITEM));
//! let index = package.index_of(&name).ok_or("it is there")?;
//! assert!(package.read(index).is_ok_and(|bytes| bytes.starts_with(b"<?xml")));
//! let missing = name.resolve("cover.png").ok_or("a part name")?;
//! assert!(!package.has(&missing));
//! assert_eq!(package.read_part(&missing), Err(PackageDefect::Missing));
//!
//! // However often its relationships are asked for they are read once.
//! for _ in 0..3 {
//!     package.relationships(None).map_err(|why| why.to_string())?;
//! }
//! assert_eq!(package.parses(), 1);
//! // The archive is there for another reader.
//! assert_eq!(package.into_archive().entries().len(), 8);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # The names of parts
//!
//! A part has a name of the package's and one in the archive, and names others
//! from where it stands:
//!
//! ```
//! use tinker_pdf::xps::opc::{PartName, CONTENT_TYPES_ITEM};
//!
//! let page = PartName::from_item("Documents/1/Pages/2.fpage").ok_or("a part name")?;
//! assert_eq!((page.as_str(), page.extension()), ("/Documents/1/Pages/2.fpage", Some("fpage")));
//! let relationships = page.relationships_part().ok_or("it may have some")?;
//! assert_eq!(relationships.item_name(), "Documents/1/Pages/_rels/2.fpage.rels");
//!
//! // A reference is resolved from the part that has it, and one name is another in any case.
//! let picture = page.resolve("../../../Resources/picture.png").ok_or("it is in the package")?;
//! assert_eq!(PartName::from_absolute("/RESOURCES/Picture.PNG").as_ref(), Some(&picture));
//! assert_eq!(picture.folded(), "/resources/picture.png");
//! assert_eq!(page.resolve("https://example.org/picture.png"), None);
//!
//! // A package may have no part under another, and one of its files has no name of a part.
//! let folder = PartName::from_absolute("/Resources").ok_or("a part name")?;
//! assert!(folder.is_derivable_from(&picture) && !picture.is_derivable_from(&folder));
//! assert_eq!(PartName::from_item(CONTENT_TYPES_ITEM), None);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # The two files about the others
//!
//! What is said of one part goes before what is said of all with its extension:
//!
//! ```
//! use tinker_pdf::xps::opc::{ContentTypes, PartName, CONTENT_TYPES_NAMESPACE};
//! use tinker_pdf::XmlLimits;
//!
//! let file = format!(
//!     r#"<Types xmlns="{}"><Default Extension="png" ContentType="image/png"/>
//!     <Override PartName="/cover.png" ContentType="image/jpeg"/></Types>"#,
//!     CONTENT_TYPES_NAMESPACE
//! );
//! let types = ContentTypes::parse(file.as_bytes(), &XmlLimits::DEFAULT);
//! let types = types.map_err(|why| why.to_string())?;
//! let kind = |name: &str| types.media_type(&PartName::from_absolute(name)?);
//! assert_eq!(kind("/seal.PNG"), Some("image/png"));
//! assert_eq!(kind("/cover.png"), Some("image/jpeg"));
//! assert_eq!(kind("/notes.txt"), None);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! What a part has to do with others is in a file of its own, each of them by a
//! name that is there once:
//!
//! ```
//! use tinker_pdf::xps::opc::{parse_relationships, PackageDefect, RELATIONSHIPS_NAMESPACE};
//! use tinker_pdf::XmlLimits;
//!
//! let file = format!(
//!     r#"<Relationships xmlns="{}">
//!     <Relationship Id="R1" Type="urn:cover" Target="cover.png"/>
//!     <Relationship Id="R2" Type="urn:site" Target="https://a.example/" TargetMode="External"/>
//!     </Relationships>"#,
//!     RELATIONSHIPS_NAMESPACE
//! );
//! let all = parse_relationships(file.as_bytes(), &XmlLimits::DEFAULT);
//! let all = all.map_err(|why| why.to_string())?;
//! let inside: Vec<&str> =
//!     all.iter().filter(|one| !one.external).map(|one| one.target.as_str()).collect();
//! assert_eq!(inside, ["cover.png"]);
//! let twice = file.replace("R2", "R1");
//! let refused = parse_relationships(twice.as_bytes(), &XmlLimits::DEFAULT);
//! assert_eq!(refused, Err(PackageDefect::Unreadable));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # Why this is a module and not a crate
//!
//! It is close to a leaf by ruling 8's definition — bytes and names in, names
//! and byte ranges out — and the reason it is not one is that it would have
//! exactly one consumer forever: EPUB is **not** OPC. Gap 31's container is OCF
//! with `META-INF/container.xml`, so it reuses `tinker-pdf-xml` and reuses
//! nothing here. The byte-level risk lives in `tinker-pdf-zip` and
//! `tinker-pdf-xml`, which are leaves and are independently fuzzed; what is
//! left here is name arithmetic and graph resolution over already-validated
//! input.
//!
//! # The four things a naive reader gets wrong on the first real file
//!
//! **A part name is not a ZIP item name.** 7.3.4 and 7.3.5 give the mapping in
//! both directions and it is not "prepend a slash": it is RFC 3987's
//! URI-to-IRI conversion, which decodes the percent-escapes that stand for
//! characters *outside* US-ASCII and leaves every other escape alone. That is
//! what makes the mapping a round trip — `%41` decoded to `A` would re-encode
//! to `A`, and the name would have changed.
//!
//! **`[Content_Types].xml` is an item and never a part.** 7.3.7 chose the
//! brackets *because* they violate 6.2.2.2's part-name grammar, so it can never
//! collide with one. [`PartName::from_item`] refuses it for that reason rather
//! than by a special case, and its position in the archive is unconstrained: in
//! all eight packages milestone 1 committed it is the **last** of five to eight
//! items.
//!
//! **Media types are resolved by 7.2.3.5's ordered algorithm, not by
//! extension.** `Override` beats `Default`, and both compare ASCII
//! case-insensitively — which is not decoration: every package in milestone 1's
//! corpus carries `<Default Extension="ODTTF" …>` in upper case against a part
//! named `….ODTTF`, in **both** dialects, and a byte comparison against
//! `odttf` finds nothing.
//!
//! **Targets are relative references and must be resolved against the source
//! part.** Milestone 1 measured both directions in one corpus: WPF writes
//! `Target="../../../Resources/….png"` in a page's relationships part beside
//! `ImageSource="/Resources/….png"` in the page's own markup, and the XPS
//! object model writes `Target="FixedDocumentSequence.fdseq"` — relative — in
//! the *package* relationships part, where WPF writes it absolute. A resolver
//! that handled only one form refuses one of the two producers.
//!
//! # What `tinker-pdf-zip` owes the caller, and what is done about it here
//!
//! That crate's doc comment says it *"neither normalises the path nor resolves
//! `..`, because it never touches a filesystem and inventing a canonical form
//! would be a claim about one"*, which is the right posture for a leaf and puts
//! all four of these here:
//!
//! 1. **There is no lookup by name** — [`Package`] builds its own index, over
//!    normalised names.
//! 2. **`Archive::read` charges the inflation budget on every call and never
//!    refunds it**, so reading `[Content_Types].xml` to decide the format and
//!    again to use it spends it twice. [`Package::read`] caches, and that is a
//!    correctness requirement rather than an optimisation.
//! 3. **A truncated name is kept, not dropped.** A name past
//!    `MAX_ZIP_NAME_LEN` survives with a `Warning::NameTruncated`, which for a
//!    comic is the right leniency and for a package produces a name that
//!    resolves to the wrong part or to none. Such an entry becomes
//!    [`Item::Unresolvable`] — see [`Package::open`] for how it is attributed.
//! 4. **Duplicate names are neither detected nor deduplicated**, and 6.2.2.3
//!    makes that invalid. [`Package::validate`] refuses rather than picking
//!    one, because "whichever came first" is directory order and directory
//!    order is whatever the producing tool walked.
//!
//! # Interleaving: one part out of several items
//!
//! 7.2.4 lets a producer write a part as a sequence of **pieces**, so it can
//! stream several parts at once and interleave them in the archive: the part
//! `/Documents/1/Pages/1.fpage` becomes the items
//! `Documents/1/Pages/1.fpage/[0].piece`, `…/[1].piece`, and finally
//! `…/[2].last.piece`, and the part is those items' bytes in piece-number
//! order. `[Content_Types].xml` may be split the same way. [`Package::open`]
//! groups the pieces by the item name in front of them and, where a group
//! assembles, gives the part one index — the item of piece `[0]` — whose
//! [`Package::read`] joins the pieces; everything above this module sees a part
//! like any other.
//!
//! A group that does not assemble refuses the whole package by name
//! ([`PackageProblem::Interleaved`]) rather than being half-assembled: a
//! piece number missing or repeated, no `.last` piece or one that is not the
//! highest, a number written with a leading zero, or a part stored both whole
//! and in pieces. Each of those is a part whose bytes the package does not
//! determine, and a reader that picked an answer would be choosing a page.
//! The leading zero is the one of these that is this reader's choice rather
//! than a clause read off the page: pieces count 0, 1, 2 …, and `[01]` beside
//! `[1]` would be two spellings of one number, so neither is read.
//!
//! **Where this came from, stated because it differs from the rest of the
//! module.** The joining was written from the piece grammar this module
//! already recognised (`[n].piece`, `[n].last.piece`, numbered from zero, one
//! `.last`) and not from a fresh reading of 7.2.4: the session that wrote it
//! could not fetch ECMA-376 from Ecma. Every rule above refuses rather than
//! guesses where the grammar is silent, so a reading this gets wrong costs a
//! package by name rather than a page drawn from the wrong bytes — with one
//! exception, named: pieces out of number order in the archive are joined by
//! number and not refused, because the numbers are unambiguous about the bytes
//! whatever the archive order was.
//! The joined part is held to the archive's own [`tinker_pdf_zip::Limits`]
//! `max_entry_bytes`, summed over its pieces' declared sizes **before** any of
//! them is read, and each piece is read, checksummed and charged against the
//! inflation total exactly as a whole part is — so interleaving adds no budget
//! and escapes none. The pieces are joined in number order; the order they
//! happen to sit in the archive is not consulted.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashSet};

use tinker_pdf_xml::{Doctype, Event, Limits as XmlLimits, Source};
use tinker_pdf_zip::{Archive, EntryError, Warning as ZipWarning};

// ---- The names OPC fixes ----------------------------------------------------

/// The content-types stream's ZIP item name (7.3.7). An item, never a part.
pub const CONTENT_TYPES_ITEM: &str = "[Content_Types].xml";

/// The package relationships part's ZIP item name (6.5.2).
pub const PACKAGE_RELATIONSHIPS_ITEM: &str = "_rels/.rels";

/// The package relationships part's part name.
pub const PACKAGE_RELATIONSHIPS_PART: &str = "/_rels/.rels";

/// The base a relative target in the *package* relationships part resolves
/// against: the package root, which is not itself a part name.
pub const PACKAGE_ROOT: &str = "/";

/// The namespace `[Content_Types].xml` is written in.
pub const CONTENT_TYPES_NAMESPACE: &str =
    "http://schemas.openxmlformats.org/package/2006/content-types";

/// The namespace every `.rels` part is written in.
pub const RELATIONSHIPS_NAMESPACE: &str =
    "http://schemas.openxmlformats.org/package/2006/relationships";

// ---- Part names -------------------------------------------------------------

/// A part name: 6.2.2.2's grammar, normalised, with 6.2.2.3's equivalence.
///
/// Equality and hashing are **ASCII case-insensitive**, because 6.2.2.3 says a
/// package holding `/a` may not also hold `/A` — the two are one name. The
/// spelling the package used is kept as well, because a report that renamed a
/// part to talk about it would be reporting about a part the package does not
/// have.
#[derive(Clone, Debug, Eq)]
pub struct PartName {
    text: String,
    folded: String,
}

impl PartialEq for PartName {
    fn eq(&self, other: &Self) -> bool {
        self.folded == other.folded
    }
}

impl std::hash::Hash for PartName {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.folded.hash(state);
    }
}

impl core::fmt::Display for PartName {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.text)
    }
}

impl PartName {
    /// 7.3.5: a ZIP item name becomes a part name.
    ///
    /// A leading slash is added and RFC 3987 §3.2's URI-to-IRI conversion is
    /// applied — only the escapes standing for characters outside US-ASCII are
    /// decoded. The result is checked against 6.2.2.2, so an item name that is
    /// not a part name (`[Content_Types].xml`, a directory record, anything
    /// carrying a backslash) answers `None` rather than becoming a part whose
    /// name no package could hold.
    #[must_use]
    pub fn from_item(item: &str) -> Option<PartName> {
        if item.is_empty() || item.starts_with('/') || item.contains('\\') {
            return None;
        }
        PartName::from_absolute(&format!("/{}", percent_decode_non_ascii(item)))
    }

    /// A part name that is already absolute — an `Override`'s `PartName`, or a
    /// resolved relationship target — checked against 6.2.2.2.
    #[must_use]
    pub fn from_absolute(name: &str) -> Option<PartName> {
        if !valid_part_name(name) {
            return None;
        }
        Some(PartName {
            text: name.to_string(),
            folded: name.to_ascii_lowercase(),
        })
    }

    /// 7.3.4: the part name becomes a ZIP item name.
    ///
    /// Every character outside US-ASCII is percent-encoded as its UTF-8 octets
    /// and the leading slash is removed. Composed with [`PartName::from_item`]
    /// in either order this is the identity, which is what
    /// `every_item_name_in_the_inventory_round_trips` asserts over all
    /// fifty-two parts of milestone 1's corpus.
    #[must_use]
    pub fn item_name(&self) -> String {
        const HEX: &[u8; 16] = b"0123456789ABCDEF";
        let mut out = String::with_capacity(self.text.len());
        for c in self.text.chars().skip(1) {
            if c.is_ascii() {
                out.push(c);
                continue;
            }
            let mut buf = [0u8; 4];
            for byte in c.encode_utf8(&mut buf).as_bytes() {
                out.push('%');
                out.push(char::from(HEX[usize::from(byte >> 4)]));
                out.push(char::from(HEX[usize::from(byte & 0x0F)]));
            }
        }
        out
    }

    /// The name as the package spells it, leading slash and all.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// The name folded for 6.2.2.3's comparison. ASCII only — the clause says
    /// ASCII, and a Unicode case fold would be a different rule.
    #[must_use]
    pub fn folded(&self) -> &str {
        &self.folded
    }

    /// 7.2.3.5's extension: everything right of the rightmost dot in the
    /// rightmost segment, or `None` when that segment has no dot.
    #[must_use]
    pub fn extension(&self) -> Option<&str> {
        let last = self.text.rsplit('/').next()?;
        last.rsplit_once('.').map(|(_, extension)| extension)
    }

    /// 6.5.2: `/a/b.xml`'s relationships part is `/a/_rels/b.xml.rels`.
    ///
    /// The `_rels` segment goes *before* the last one and `.rels` is appended
    /// to it — which is the off-by-one-segment a first implementation gets
    /// wrong, and the reason relative targets in this part resolve against the
    /// **source** part rather than against this one.
    #[must_use]
    pub fn relationships_part(&self) -> Option<PartName> {
        let (parent, last) = self.text.rsplit_once('/')?;
        PartName::from_absolute(&format!("{parent}/_rels/{last}.rels"))
    }

    /// Resolves a relative reference against this part name (RFC 3986 §5.2).
    ///
    /// This is what a relationship `Target` and a markup `ImageSource` or
    /// `FontUri` each need, and milestone 1 measured both forms of each in one
    /// corpus.
    #[must_use]
    pub fn resolve(&self, reference: &str) -> Option<PartName> {
        PartName::from_absolute(&resolve_reference(&self.text, reference)?)
    }

    /// Whether this name is *derivable* from `other` under 6.2.2.3: `/a` is
    /// derivable from `/a/b`, and a package may not hold both.
    #[must_use]
    pub fn is_derivable_from(&self, other: &PartName) -> bool {
        other
            .folded
            .strip_prefix(&self.folded)
            .is_some_and(|rest| rest.starts_with('/'))
    }
}

/// RFC 3986 §5.2, for the path-only references a package can hold.
///
/// A reference carrying a scheme, an authority or a query is **not** a part of
/// this package and answers `None` rather than being coerced into one — which
/// is also what makes an `http://` `ImageSource` a refusal rather than an
/// attempt at I/O this engine could not perform anyway.
#[must_use]
pub fn resolve_reference(base: &str, reference: &str) -> Option<String> {
    // A fragment is 9.1.7's face selector on a `FontUri` and is never part of
    // the name; a query has no meaning inside a package at all.
    let reference = reference.split('#').next().unwrap_or("");
    if reference.contains('?') || reference.starts_with("//") {
        return None;
    }
    // §4.2: a relative-path reference may not have a colon in its first
    // segment, because that is how a scheme is spelled.
    let first = reference.split('/').next().unwrap_or("");
    if first.contains(':') {
        return None;
    }

    let merged = if reference.starts_with('/') {
        reference.to_string()
    } else if reference.is_empty() {
        base.to_string()
    } else {
        // §5.2.3's merge: everything up to and including the base's last `/`.
        let cut = base.rfind('/').map_or(0, |at| at + 1);
        format!("{}{reference}", base.get(..cut).unwrap_or(PACKAGE_ROOT))
    };
    Some(remove_dot_segments(&merged))
}

/// RFC 3986 §5.2.4.
///
/// An empty segment other than the leading one is **kept** rather than
/// collapsed: `/a//b` is not a part name, and silently turning it into `/a/b`
/// would resolve a reference to a part the package never named.
fn remove_dot_segments(path: &str) -> String {
    let absolute = path.starts_with('/');
    let mut out: Vec<&str> = Vec::new();
    for (at, segment) in path.split('/').enumerate() {
        match segment {
            "." => {}
            ".." => {
                out.pop();
            }
            "" if at == 0 && absolute => {}
            other => out.push(other),
        }
    }
    let mut text = String::new();
    if absolute {
        text.push('/');
    }
    text.push_str(&out.join("/"));
    text
}

/// 6.2.2.2: `part_name = 1*( "/" isegment-nz )`, with the three prohibitions.
fn valid_part_name(name: &str) -> bool {
    let Some(rest) = name.strip_prefix('/') else {
        return false;
    };
    if rest.is_empty() {
        return false;
    }
    rest.split('/').all(valid_segment)
}

/// One `isegment-nz`, plus 6.2.2.2's prohibitions on what a segment may encode.
fn valid_segment(segment: &str) -> bool {
    // "A segment shall not end with a dot", and shall not be empty.
    if segment.is_empty() || segment.ends_with('.') {
        return false;
    }
    let mut chars = segment.chars();
    while let Some(c) = chars.next() {
        match c {
            '%' => {
                let (Some(hi), Some(lo)) = (
                    chars.next().and_then(hex_value),
                    chars.next().and_then(hex_value),
                ) else {
                    return false;
                };
                let octet = hi * 16 + lo;
                // "shall not contain a percent-encoded unreserved character",
                // and "shall not contain a percent-encoded forward slash or
                // backward slash".
                if is_unreserved(octet) || octet == b'/' || octet == b'\\' {
                    return false;
                }
            }
            // `pchar = unreserved / pct-encoded / sub-delims / ":" / "@"`.
            // This is what refuses `[Content_Types].xml`: `[` is a gen-delim
            // and belongs to no path segment, which is 7.3.7's whole point.
            c if c.is_ascii() => {
                if !is_pchar(c) {
                    return false;
                }
            }
            // RFC 3987's `ucschar`, admitted whole. A control character is not
            // one, and neither is anything a percent-decode produced by
            // accident.
            c => {
                if c.is_control() {
                    return false;
                }
            }
        }
    }
    true
}

fn is_pchar(c: char) -> bool {
    c.is_ascii_alphanumeric() || "-._~!$&'()*+,;=:@".contains(c)
}

fn is_unreserved(octet: u8) -> bool {
    octet.is_ascii_alphanumeric() || matches!(octet, b'-' | b'.' | b'_' | b'~')
}

fn hex_value(c: char) -> Option<u8> {
    c.to_digit(16).and_then(|v| u8::try_from(v).ok())
}

/// RFC 3987 §3.2's URI-to-IRI conversion, restricted to a path.
///
/// Only the escapes that spell a character **outside** US-ASCII are decoded,
/// and only when the run of them is valid UTF-8. `%41` stays `%41`, which is
/// what makes [`PartName::item_name`] the exact inverse — and is separately
/// what lets 6.2.2.2's "no percent-encoded unreserved character" be checked at
/// all, since a decoder that turned `%41` into `A` would have destroyed the
/// evidence.
fn percent_decode_non_ascii(item: &str) -> String {
    let bytes = item.as_bytes();
    let mut out = String::with_capacity(item.len());
    let mut at = 0usize;
    while at < bytes.len() {
        let Some(octet) = escape_at(bytes, at) else {
            let Some(c) = item.get(at..).and_then(|rest| rest.chars().next()) else {
                break;
            };
            out.push(c);
            at += c.len_utf8();
            continue;
        };
        if octet < 0x80 {
            out.push_str(item.get(at..at + 3).unwrap_or(""));
            at += 3;
            continue;
        }
        let start = at;
        let mut raw: Vec<u8> = Vec::new();
        while let Some(octet) = escape_at(bytes, at) {
            if octet < 0x80 {
                break;
            }
            raw.push(octet);
            at += 3;
        }
        match String::from_utf8(raw) {
            Ok(text) => out.push_str(&text),
            // Not UTF-8, so it spells nothing: the escapes stay escapes, and
            // 6.2.2.2 will decide whether the name survives them.
            Err(_) => out.push_str(item.get(start..at).unwrap_or("")),
        }
    }
    out
}

/// The octet a `%XX` at `at` stands for, or `None` when there is not one there.
fn escape_at(bytes: &[u8], at: usize) -> Option<u8> {
    if bytes.get(at).copied()? != b'%' {
        return None;
    }
    let hi = hex_value(char::from(bytes.get(at + 1).copied()?))?;
    let lo = hex_value(char::from(bytes.get(at + 2).copied()?))?;
    Some(hi * 16 + lo)
}

// ---- Content types ----------------------------------------------------------

/// `[Content_Types].xml`, as 7.2.3.5 needs to read it.
#[derive(Clone, Debug, Default)]
pub struct ContentTypes {
    /// `(lower-cased extension, media type)`.
    defaults: Vec<(String, String)>,
    /// `(folded part name, media type)`.
    overrides: Vec<(String, String)>,
}

impl ContentTypes {
    /// Parses the content-types stream.
    ///
    /// # Errors
    /// [`PackageDefect::Unreadable`] for markup that is not well formed, is not
    /// in [`CONTENT_TYPES_NAMESPACE`], holds an element 7.2.3.2 does not define,
    /// or declares one extension or one part name twice — which that clause
    /// forbids and which a reader taking "whichever came first" would resolve
    /// by directory order.
    pub fn parse(bytes: &[u8], limits: &XmlLimits) -> Result<ContentTypes, PackageDefect> {
        let source = Source::new(bytes).map_err(|_| PackageDefect::Unreadable)?;
        let mut types = ContentTypes::default();
        let mut depth = 0usize;
        let mut root = false;
        for event in source.reader_with(limits, Doctype::Refuse) {
            let element = match event.map_err(|_| PackageDefect::Unreadable)? {
                Event::Start(element) => element,
                // An empty-element tag produces a `Start` and then an `End`, so
                // the two are counted against each other and a package with six
                // `Default`s is six elements at depth two rather than one nest
                // six deep. Forgetting this is the whole of gap 30 milestone
                // 3's first failing run.
                Event::End(_) => {
                    depth = depth.saturating_sub(1);
                    continue;
                }
                _ => continue,
            };
            depth += 1;
            root |= depth == 1;
            if element.namespace() != Some(CONTENT_TYPES_NAMESPACE) {
                return Err(PackageDefect::Unreadable);
            }
            match (depth, element.local()) {
                (1, "Types") => {}
                (2, "Default") => {
                    let (Some(extension), Some(media)) = (
                        element.attribute(None, "Extension"),
                        element.attribute(None, "ContentType"),
                    ) else {
                        return Err(PackageDefect::Unreadable);
                    };
                    let folded = extension.to_ascii_lowercase();
                    if types.defaults.iter().any(|(e, _)| *e == folded) {
                        return Err(PackageDefect::Unreadable);
                    }
                    types.defaults.push((folded, media.to_string()));
                }
                (2, "Override") => {
                    let (Some(part), Some(media)) = (
                        element.attribute(None, "PartName"),
                        element.attribute(None, "ContentType"),
                    ) else {
                        return Err(PackageDefect::Unreadable);
                    };
                    let Some(name) = PartName::from_absolute(part) else {
                        return Err(PackageDefect::Unreadable);
                    };
                    if types.overrides.iter().any(|(p, _)| p == name.folded()) {
                        return Err(PackageDefect::Unreadable);
                    }
                    types
                        .overrides
                        .push((name.folded().to_string(), media.to_string()));
                }
                _ => return Err(PackageDefect::Unreadable),
            }
        }
        if !root {
            return Err(PackageDefect::Unreadable);
        }
        Ok(types)
    }

    /// 7.2.3.5's ordered algorithm, in its own order.
    ///
    /// 1. the part name against every `Override`, ASCII case-insensitively;
    /// 2. failing that, the extension against every `Default`, likewise;
    /// 3. failing that, the part has no media type — which is a real answer and
    ///    not a failure.
    #[must_use]
    pub fn media_type(&self, part: &PartName) -> Option<&str> {
        if let Some((_, media)) = self
            .overrides
            .iter()
            .find(|(name, _)| name == part.folded())
        {
            return Some(media);
        }
        let extension = part.extension()?.to_ascii_lowercase();
        self.defaults
            .iter()
            .find(|(e, _)| *e == extension)
            .map(|(_, media)| media.as_str())
    }
}

// ---- Relationships ----------------------------------------------------------

/// One `<Relationship>` of a `.rels` part.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Relationship {
    /// The `Id` attribute, unique within its part (6.5.2).
    pub id: String,
    /// The `Type` attribute. **This is where the dialect is read from**: the
    /// content types are byte-identical across XPS 1.0 and OpenXPS, which
    /// milestone 1 measured, so the namespace here and on the markup's elements
    /// is the only discriminator there is.
    pub kind: String,
    /// The `Target` attribute, exactly as written — absolute or relative, and
    /// milestone 1's corpus carries both in one package.
    pub target: String,
    /// `TargetMode="External"`. Such a target is not a part of this package and
    /// is never resolved against it.
    pub external: bool,
}

/// Parses a `.rels` part.
///
/// # Errors
/// [`PackageDefect::Unreadable`] for markup that is not well formed, is not in
/// [`RELATIONSHIPS_NAMESPACE`], is missing one of the three required
/// attributes, or repeats an `Id`.
pub fn parse_relationships(
    bytes: &[u8],
    limits: &XmlLimits,
) -> Result<Vec<Relationship>, PackageDefect> {
    let source = Source::new(bytes).map_err(|_| PackageDefect::Unreadable)?;
    let mut out: Vec<Relationship> = Vec::new();
    let mut depth = 0usize;
    let mut root = false;
    for event in source.reader_with(limits, Doctype::Refuse) {
        let element = match event.map_err(|_| PackageDefect::Unreadable)? {
            Event::Start(element) => element,
            Event::End(_) => {
                depth = depth.saturating_sub(1);
                continue;
            }
            _ => continue,
        };
        depth += 1;
        root |= depth == 1;
        if element.namespace() != Some(RELATIONSHIPS_NAMESPACE) {
            return Err(PackageDefect::Unreadable);
        }
        match (depth, element.local()) {
            (1, "Relationships") => {}
            (2, "Relationship") => {
                let (Some(id), Some(kind), Some(target)) = (
                    element.attribute(None, "Id"),
                    element.attribute(None, "Type"),
                    element.attribute(None, "Target"),
                ) else {
                    return Err(PackageDefect::Unreadable);
                };
                if out.iter().any(|r| r.id == id) {
                    return Err(PackageDefect::Unreadable);
                }
                out.push(Relationship {
                    id: id.to_string(),
                    kind: kind.to_string(),
                    target: target.to_string(),
                    external: element
                        .attribute(None, "TargetMode")
                        .is_some_and(|mode| mode.eq_ignore_ascii_case("external")),
                });
            }
            _ => return Err(PackageDefect::Unreadable),
        }
    }
    if !root {
        return Err(PackageDefect::Unreadable);
    }
    Ok(out)
}

// ---- The package ------------------------------------------------------------

/// Why one part would not read.
///
/// Three variants rather than one, for gap 29 milestone 2's stated reason: a
/// part that is not in the package, a part the archive would not hand over and
/// a part whose markup is broken are three different sentences, and a test
/// asserting only "it failed" cannot tell a working check from a deleted one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PackageDefect {
    /// No part of that name — or the name was truncated by the archive reader,
    /// which makes it a different name from the one the package holds.
    ///
    /// Remedy: put the part into the package under that name.
    Missing,
    /// The archive refused the entry: encrypted, a checksum failure, a
    /// truncation, a method OPC 7.3.6 forbids anyway.
    Entry(EntryError),
    /// The bytes are not the markup this part must hold.
    ///
    /// Remedy: have the program that made the package write that part again.
    Unreadable,
}

impl core::fmt::Display for PackageDefect {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            PackageDefect::Missing => f.write_str("no part of that name"),
            PackageDefect::Entry(why) => write!(f, "the archive refused the entry: {why}"),
            PackageDefect::Unreadable => f.write_str("the part is not the markup it must be"),
        }
    }
}

impl std::error::Error for PackageDefect {}

/// Why a whole package is refused, before anything is read from it.
///
/// An archive may have two files whose names differ by a letter's case, and a
/// package may not:
///
/// ```
/// # use tinker_pdf_zip::write::{EntryOptions, Writer};
/// # let mut zip = Writer::new(Vec::new());
/// # for name in ["[Content_Types].xml", "cover.png", "Cover.png"] {
/// #     zip.add(name, b"", &EntryOptions::STORED)?;
/// # }
/// # let file = zip.finish()?;
/// use tinker_pdf::cbz::{ZipArchive, ZipLimits};
/// use tinker_pdf::xps::opc::{Package, PackageProblem};
/// use tinker_pdf::XmlLimits;
///
/// let archive = ZipArchive::open(&file[..], &ZipLimits::DEFAULT)?;
/// let package = Package::open(archive, ZipLimits::DEFAULT.max_name_len, XmlLimits::DEFAULT);
/// assert_eq!(package.validate(1000), Err(PackageProblem::AmbiguousPartNames));
/// assert_eq!(package.validate(1), Err(PackageProblem::TooManyParts));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PackageProblem {
    /// Pieces (7.2.4) that do not assemble into a part: a piece number missing
    /// or repeated, no `.last` piece or one that is not the highest, a number
    /// with a leading zero, a piece name that is not one, or a part stored
    /// both whole and in pieces. Refused rather than half-assembled, since the
    /// package does not determine the part's bytes. An interleaved package
    /// whose pieces **do** assemble is read — see the module's header.
    ///
    /// Remedy: have the program that made the package write its parts whole.
    Interleaved,
    /// An item that is not a part name and is not the content-types item.
    ///
    /// Remedy: have the program that made the package name its parts as OPC
    /// does.
    InvalidPartName,
    /// 6.2.2.3: two names equal under ASCII case folding, or one derivable from
    /// another. Refused rather than resolved to whichever came first, because
    /// "whichever came first" is directory order.
    ///
    /// Remedy: have the program that made the package give its parts names that
    /// are not alike.
    AmbiguousPartNames,
    /// More parts than the cap allows.
    ///
    /// Remedy: split the package. One of so many parts may be made to exhaust
    /// its reader.
    TooManyParts,
}

impl core::fmt::Display for PackageProblem {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            PackageProblem::Interleaved => "the pieces of a part do not assemble",
            PackageProblem::InvalidPartName => "an item has a name no part may have",
            PackageProblem::AmbiguousPartNames => "two parts have one name between them",
            PackageProblem::TooManyParts => "the package has more parts than one is read to",
        })
    }
}

impl std::error::Error for PackageProblem {}

/// What one archive entry turned out to be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    /// A part, with its normalised name.
    Part(PartName),
    /// `[Content_Types].xml`: an item and never a part (7.3.7).
    ContentTypes,
    /// A directory record (APPNOTE 4.4.17.1). Holds no bytes and is no part.
    Directory,
    /// A piece of an interleaved part (7.2.4). A part whose pieces assemble
    /// is the [`Item::Part`] at its piece `[0]`, and every other piece of it
    /// stays this.
    Piece,
    /// A part whose name the archive reader **truncated**, so the name in hand
    /// is not the name the package holds. Unresolvable by construction: a
    /// lookup that matched it would be matching a name nobody wrote.
    Unresolvable,
    /// An item name that is not a part name at all.
    NotAPart,
}

/// A ZIP read as an OPC package: an index of parts, and a read-once cache.
pub struct Package<'a> {
    archive: Archive<'a>,
    items: Vec<Item>,
    /// One slot per archive entry. `Some` once the entry has been read, whether
    /// it produced bytes or a refusal — so a second resolution of the same part
    /// spends no more of `Archive`'s inflation budget, which
    /// `resolving_a_part_twice_does_not_inflate_it_twice` asserts through
    /// [`Archive::inflated`].
    cache: Vec<Option<Result<Cow<'a, [u8]>, EntryError>>>,
    /// `[Content_Types].xml`, parsed at most once. The outer `Option` is "not
    /// tried yet" and the inner is "tried and failed".
    types: Option<Result<ContentTypes, PackageDefect>>,
    /// One slot per archive entry, for the entries that are `.rels` parts
    /// (gap 30, milestone 4).
    ///
    /// Milestone 3 cached the *bytes* and not the markup, so asking a part for
    /// its relationships twice parsed twice — recorded there as a decision
    /// rather than left as an oversight, and closed here because the payload
    /// walk asks the same part more than once as soon as anything but the spine
    /// is read.
    ///
    /// **No cap of its own, and the argument is the one `limits.rs` asks
    /// for.** What is retained is a re-shaping of bytes the archive has already
    /// charged against `MAX_ZIP_INFLATED`: the shortest `<Relationship>` an OPC
    /// package can hold is about forty bytes and it becomes three `String`s and
    /// a `bool`, so the cache is a small constant times an already-bounded
    /// number. A constant over it could only ever fire after that one did,
    /// which is gap 18a milestone 8's failure written the other way round.
    relationships: Vec<Option<Result<Vec<Relationship>, PackageDefect>>>,
    /// How many times a part's markup has been parsed.
    ///
    /// The cache above has no other observable: the bytes are already cached,
    /// so `Archive::inflated` does not move whether the markup is parsed once
    /// or a thousand times, and a test written against it would assert
    /// `n == n` and pass with the cache deleted. That is gap 29's
    /// milestone-6 survivor exactly — a loop nothing checked was there — so the
    /// count is published for the same reason `Archive::inflated` is.
    parses: usize,
    xml: XmlLimits,
    /// One slot per archive entry: for the entry that stands for an
    /// interleaved part (its piece `[0]`), the entries of every piece, in
    /// piece-number order.
    pieces: Vec<Option<Vec<usize>>>,
    /// One slot per archive entry: for the same entry, the item name the pieces
    /// were pieces *of*, which is what [`Package::item_index`] is asked for.
    joined: Vec<Option<String>>,
    /// Pieces that do not assemble (7.2.4), which [`Package::validate`]
    /// refuses. Recorded at open and acted on only there, because open refuses
    /// nothing.
    broken_pieces: bool,
    /// Each part name, folded by 6.2.2.3's equivalence, and the entry index
    /// of the **first** item that is that part, built once at
    /// [`Package::open`]: a package resolves a part for every page of its
    /// documents and every resource each page names, so a search of every
    /// entry for each would cost the pages times the parts.
    by_name: BTreeMap<String, usize>,
}

impl<'a> Package<'a> {
    /// Indexes an archive as a package. **Nothing is refused here**, on
    /// purpose.
    ///
    /// The whole point of milestone 3 is that a ZIP is not a format, and the
    /// discrimination has to run *before* any package rule is enforced —
    /// otherwise a comic archive with two entries of one name, or one carrying
    /// a `.piece` in its filename, would be refused as a broken package rather
    /// than paged as the comic it is. [`Package::validate`] is the strict half
    /// and runs only once E.3's three steps have said this is an XPS.
    ///
    /// `zip_name_len` is the archive reader's own [`tinker_pdf_zip::Limits`]
    /// name cap, and it is here for one reason: a truncated name has to be
    /// attributed to the entry it happened to, and `Warning::NameTruncated` is
    /// recorded once per **archive**. A name is truncated on a char boundary at
    /// or below the cap, so a truncated one is always within three bytes of it;
    /// when the archive reports the warning, every entry in that window is
    /// taken as [`Item::Unresolvable`]. That is conservative in the safe
    /// direction — an untruncated 1 024-byte name in an archive that truncated
    /// some *other* name becomes unresolvable too, and a part that resolves to
    /// nothing is visible where a part that resolves to the wrong bytes is not.
    #[must_use]
    pub fn open(archive: Archive<'a>, zip_name_len: usize, xml: XmlLimits) -> Package<'a> {
        let truncated = archive.warnings().contains(&ZipWarning::NameTruncated);
        let mut items: Vec<Item> = archive
            .entries()
            .iter()
            .map(|entry| classify(&entry.name, entry.is_directory(), truncated, zip_name_len))
            .collect();
        let mut pieces = vec![None; items.len()];
        let mut joined = vec![None; items.len()];
        let broken_pieces = assemble(
            &archive,
            &mut items,
            &mut pieces,
            &mut joined,
            truncated,
            zip_name_len,
        );
        let cache = vec![None; items.len()];
        let relationships = vec![None; items.len()];
        let mut by_name = BTreeMap::new();
        for (index, item) in items.iter().enumerate() {
            if let Item::Part(part) = item {
                by_name.entry(part.folded.clone()).or_insert(index);
            }
        }
        Package {
            archive,
            items,
            cache,
            types: None,
            relationships,
            parses: 0,
            xml,
            pieces,
            joined,
            broken_pieces,
            by_name,
        }
    }

    /// The archive back, unread, for a caller that decided this is not a
    /// package after all.
    ///
    /// This is what makes `Document::open` open the archive **once**: the sniff
    /// and the read share one [`Archive`], so there is no window in which two
    /// reads of the same bytes could disagree and no second central directory
    /// walk.
    #[must_use]
    pub fn into_archive(self) -> Archive<'a> {
        self.archive
    }

    /// What each archive entry turned out to be, in the archive's own order.
    #[must_use]
    pub fn items(&self) -> &[Item] {
        &self.items
    }

    /// The archive underneath, for a caller that wants its warnings or its
    /// spend.
    #[must_use]
    pub fn archive(&self) -> &Archive<'a> {
        &self.archive
    }

    /// How many parts the package holds. Not the entry count: the content-types
    /// item, directory records and unresolvable names are not parts.
    #[must_use]
    pub fn part_count(&self) -> usize {
        self.items
            .iter()
            .filter(|item| matches!(item, Item::Part(_)))
            .count()
    }

    /// Every part name, in the archive's own order.
    pub fn parts(&self) -> impl Iterator<Item = &PartName> {
        self.items.iter().filter_map(|item| match item {
            Item::Part(name) => Some(name),
            _ => None,
        })
    }

    /// The entry index of an item, by the name the archive spelled — or, for an
    /// item stored in pieces, the index of its piece `[0]`, by the name in
    /// front of them.
    #[must_use]
    pub fn item_index(&self, item: &str) -> Option<usize> {
        self.archive
            .entries()
            .iter()
            .position(|entry| entry.name == item)
            .or_else(|| {
                self.joined
                    .iter()
                    .position(|name| name.as_deref() == Some(item))
            })
    }

    /// The entry index of a part, by 6.2.2.3's equivalence.
    #[must_use]
    pub fn index_of(&self, name: &PartName) -> Option<usize> {
        self.by_name.get(&name.folded).copied()
    }

    /// Whether a part of that name is in the package.
    #[must_use]
    pub fn has(&self, name: &PartName) -> bool {
        self.index_of(name).is_some()
    }

    /// Reads one entry, **once**.
    ///
    /// # Errors
    /// [`PackageDefect::Entry`] for whatever the archive said, or
    /// [`PackageDefect::Missing`] for an index the archive does not have.
    pub fn read(&mut self, index: usize) -> Result<&[u8], PackageDefect> {
        if !matches!(self.cache.get(index), Some(Some(_))) {
            let read = match self.pieces.get(index).cloned().flatten() {
                Some(pieces) => self.join(&pieces),
                None => self.archive.read(index),
            };
            if let Some(slot) = self.cache.get_mut(index) {
                *slot = Some(read);
            }
        }
        match self.cache.get(index) {
            Some(Some(Ok(data))) => Ok(data),
            Some(Some(Err(why))) => Err(PackageDefect::Entry(*why)),
            _ => Err(PackageDefect::Missing),
        }
    }

    /// An interleaved part: its pieces' bytes, in piece-number order.
    ///
    /// **Bounded before it is believed**, as `tinker-pdf-zip` bounds a single
    /// entry: the pieces' declared sizes are summed and held to the archive's
    /// own `max_entry_bytes` before a byte of any of them is read, because a
    /// part is one object whichever way it was stored and a cap that a producer
    /// could step around by splitting would be no cap. Each piece is then read
    /// through [`Archive::read`] — checksummed, length-checked and charged
    /// against the inflation total like any entry — so the joined bytes are
    /// exactly the sum just checked.
    fn join(&mut self, pieces: &[usize]) -> Result<Cow<'a, [u8]>, EntryError> {
        let cap = self.archive.limits().max_entry_bytes as u64;
        let entries = self.archive.entries();
        let declared = pieces.iter().try_fold(0u64, |sum, &piece| {
            sum.checked_add(entries.get(piece)?.uncompressed_size)
        });
        let total = match declared {
            Some(total) if total < cap => total,
            _ => return Err(EntryError::EntryTooLarge),
        };
        // The sum is a ceiling and a claim, and like `tinker-pdf-zip`'s own
        // declared sizes it is never a length to allocate: a megabyte up front
        // at most, and the pieces' real bytes decide the rest.
        let mut out = Vec::with_capacity(usize::try_from(total.min(1 << 20)).unwrap_or(0));
        for &piece in pieces {
            let bytes = self.archive.read(piece)?;
            out.extend_from_slice(&bytes);
        }
        Ok(Cow::Owned(out))
    }

    /// Reads one part by name, once.
    ///
    /// # Errors
    /// [`PackageDefect::Missing`] when no part has that name, otherwise
    /// whatever [`Package::read`] said.
    pub fn read_part(&mut self, name: &PartName) -> Result<&[u8], PackageDefect> {
        let index = self.index_of(name).ok_or(PackageDefect::Missing)?;
        self.read(index)
    }

    /// The media type of a part, by 7.2.3.5.
    ///
    /// # Errors
    /// [`PackageDefect`] when `[Content_Types].xml` is absent or will not
    /// parse. `Ok(None)` is a different answer and a legitimate one: 7.2.3.5's
    /// third step is that a part may simply have no media type.
    pub fn media_type(&mut self, name: &PartName) -> Result<Option<&str>, PackageDefect> {
        self.parse_content_types()?;
        match &self.types {
            Some(Ok(types)) => Ok(types.media_type(name)),
            Some(Err(why)) => Err(*why),
            None => Err(PackageDefect::Missing),
        }
    }

    /// How many times this package has parsed a part's markup.
    ///
    /// Public because a cache nobody can measure is a cache nobody can check —
    /// `Archive::inflated`'s argument, one layer up. See the field's own
    /// comment for why the archive's budget cannot stand in for it.
    #[must_use]
    pub fn parses(&self) -> usize {
        self.parses
    }

    /// Parses `[Content_Types].xml` if it has not been parsed yet.
    fn parse_content_types(&mut self) -> Result<(), PackageDefect> {
        if let Some(done) = &self.types {
            return done.as_ref().map(|_| ()).map_err(|why| *why);
        }
        let xml = self.xml;
        let parsed = match self.item_index(CONTENT_TYPES_ITEM) {
            None => Err(PackageDefect::Missing),
            Some(index) => match self.read(index) {
                Ok(bytes) => ContentTypes::parse(bytes, &xml),
                Err(why) => Err(why),
            },
        };
        self.parses = self.parses.saturating_add(1);
        let answer = parsed.as_ref().map(|_| ()).map_err(|why| *why);
        self.types = Some(parsed);
        answer
    }

    /// The relationships of a part, or of the package itself, parsed **once**.
    ///
    /// `None` for the package relationships part `/_rels/.rels`; `Some(part)`
    /// for that part's derived `_rels` name. An **absent** relationships part
    /// is `Ok(vec![])` rather than an error: 6.5.2 does not require one, and
    /// most parts of a real package have none.
    ///
    /// The answer is cached against the entry it came from, so a second ask
    /// costs a clone rather than a parse — see the `relationships` field and
    /// [`Package::parses`], which is how a test can tell the two apart at all.
    ///
    /// # Errors
    /// [`PackageDefect`] when the part is there and will not read.
    pub fn relationships(
        &mut self,
        source: Option<&PartName>,
    ) -> Result<Vec<Relationship>, PackageDefect> {
        let name = match source {
            None => {
                PartName::from_absolute(PACKAGE_RELATIONSHIPS_PART).ok_or(PackageDefect::Missing)?
            }
            Some(part) => part.relationships_part().ok_or(PackageDefect::Missing)?,
        };
        let Some(index) = self.index_of(&name) else {
            return Ok(Vec::new());
        };
        if !matches!(self.relationships.get(index), Some(Some(_))) {
            let xml = self.xml;
            let parsed = match self.read(index) {
                Ok(bytes) => parse_relationships(bytes, &xml),
                Err(why) => Err(why),
            };
            self.parses = self.parses.saturating_add(1);
            if let Some(slot) = self.relationships.get_mut(index) {
                *slot = Some(parsed);
            }
        }
        match self.relationships.get(index) {
            Some(Some(Ok(found))) => Ok(found.clone()),
            Some(Some(Err(why))) => Err(*why),
            _ => Err(PackageDefect::Missing),
        }
    }

    /// The strict half of OPC, run **after** the format has been decided.
    ///
    /// # Errors
    /// [`PackageProblem`], one variant per rule, each of them by name.
    pub fn validate(&self, max_parts: usize) -> Result<(), PackageProblem> {
        if self.broken_pieces {
            return Err(PackageProblem::Interleaved);
        }
        if self.items.contains(&Item::NotAPart) {
            return Err(PackageProblem::InvalidPartName);
        }
        if self.part_count() > max_parts {
            return Err(PackageProblem::TooManyParts);
        }

        // 6.2.2.3, both halves. A set rather than a pairwise sweep: 8 192 parts
        // is 33 million comparisons the other way, and the derivability check
        // walks each name's own segment boundaries rather than every other
        // name.
        let mut folded: HashSet<&str> = HashSet::with_capacity(self.items.len());
        for part in self.parts() {
            if !folded.insert(part.folded()) {
                return Err(PackageProblem::AmbiguousPartNames);
            }
        }
        for part in self.parts() {
            let name = part.folded();
            for (at, _) in name.match_indices('/').skip(1) {
                if folded.contains(name.get(..at).unwrap_or("")) {
                    return Err(PackageProblem::AmbiguousPartNames);
                }
            }
        }
        Ok(())
    }
}

/// What one archive entry is, before anything has been read from it.
fn classify(name: &str, directory: bool, truncated: bool, zip_name_len: usize) -> Item {
    if name == CONTENT_TYPES_ITEM {
        return Item::ContentTypes;
    }
    if directory {
        return Item::Directory;
    }
    if is_piece(name) {
        return Item::Piece;
    }
    // See `Package::open` for why a window rather than an exact answer.
    if truncated && name.len().saturating_add(3) >= zip_name_len {
        return Item::Unresolvable;
    }
    match PartName::from_item(name) {
        Some(part) => Item::Part(part),
        None => Item::NotAPart,
    }
}

/// 7.2.4's piece names: `…/[0].piece`, `…/[3].last.piece`.
///
/// A loose test on purpose — anything whose last segment opens with `[` and
/// ends `.piece` in either case — so that a malformed piece name is classified
/// as a piece and refused by [`assemble`] rather than slipping through as a
/// part named like one.
fn is_piece(name: &str) -> bool {
    let last = name.rsplit('/').next().unwrap_or(name);
    last.starts_with('[') && last.to_ascii_lowercase().ends_with(".piece")
}

/// One piece's name, read: the item it is a piece of, its number, and whether
/// it is the `.last` one. `None` for a name that is not exactly
/// `<item>/[<n>].piece` or `<item>/[<n>].last.piece`, with `n` a decimal
/// number written without leading zeros.
fn piece_name(name: &str) -> Option<(&str, u32, bool)> {
    let (base, last) = name.rsplit_once('/')?;
    if base.is_empty() {
        return None;
    }
    let rest = last.strip_prefix('[')?;
    let (digits, suffix) = rest.split_once(']')?;
    let final_piece = if suffix.eq_ignore_ascii_case(".last.piece") {
        true
    } else if suffix.eq_ignore_ascii_case(".piece") {
        false
    } else {
        return None;
    };
    if digits.is_empty()
        || !digits.bytes().all(|b| b.is_ascii_digit())
        || (digits.len() > 1 && digits.starts_with('0'))
    {
        return None;
    }
    Some((base, digits.parse().ok()?, final_piece))
}

/// Groups the pieces of every interleaved part and, where a group assembles,
/// turns its piece `[0]` into the part (7.2.4). Returns whether any piece did
/// **not** assemble, which [`Package::validate`] refuses.
///
/// A group assembles when its numbers are exactly `0` to `n`, each once, and
/// the one `.last` piece is `n`; when no whole item carries the same name; and
/// when no piece's name is in the window where the archive reader may have
/// truncated it. Groups are keyed on the ASCII-folded item name, 6.2.2.3's
/// equivalence, so `[0].piece` of `/A` and `[1].last.piece` of `/a` are pieces
/// of one part — and a whole `/a` beside them is the part stored twice.
fn assemble(
    archive: &Archive<'_>,
    items: &mut [Item],
    pieces: &mut [Option<Vec<usize>>],
    joined: &mut [Option<String>],
    truncated: bool,
    zip_name_len: usize,
) -> bool {
    let entries = archive.entries();
    let mut broken = false;
    let mut groups: BTreeMap<String, Vec<(u32, bool, usize)>> = BTreeMap::new();
    for (index, item) in items.iter().enumerate() {
        if *item != Item::Piece {
            continue;
        }
        let Some(entry) = entries.get(index) else {
            continue;
        };
        let parsed = piece_name(&entry.name)
            .filter(|_| !(truncated && entry.name.len().saturating_add(3) >= zip_name_len));
        match parsed {
            Some((base, number, last)) => groups
                .entry(base.to_ascii_lowercase())
                .or_default()
                .push((number, last, index)),
            None => broken = true,
        }
    }
    if groups.is_empty() {
        return broken;
    }

    let whole: HashSet<String> = entries
        .iter()
        .zip(items.iter())
        .filter(|(_, item)| **item != Item::Piece)
        .map(|(entry, _)| entry.name.to_ascii_lowercase())
        .collect();
    for (folded, mut group) in groups {
        crate::sort::by_key(&mut group, |(number, _, _)| *number);
        let count = group.len();
        let numbered = group
            .iter()
            .enumerate()
            .all(|(at, (number, _, _))| usize::try_from(*number).is_ok_and(|n| n == at));
        let lasts = group.iter().filter(|(_, last, _)| *last).count();
        let last_is_last = group.last().is_some_and(|(_, last, _)| *last);
        if !numbered || lasts != 1 || !last_is_last || count == 0 || whole.contains(&folded) {
            broken = true;
            continue;
        }
        let order: Vec<usize> = group.iter().map(|(_, _, index)| *index).collect();
        let Some(&first) = order.first() else {
            broken = true;
            continue;
        };
        // The part is named as its piece `[0]` spells it.
        let Some(base) = entries
            .get(first)
            .and_then(|entry| piece_name(&entry.name))
            .map(|(base, _, _)| base.to_string())
        else {
            broken = true;
            continue;
        };
        if let Some(slot) = items.get_mut(first) {
            *slot = classify(&base, false, truncated, zip_name_len);
        }
        if let Some(slot) = pieces.get_mut(first) {
            *slot = Some(order);
        }
        if let Some(slot) = joined.get_mut(first) {
            *slot = Some(base);
        }
    }
    broken
}
