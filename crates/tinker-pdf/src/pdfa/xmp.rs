//! The XMP rule group: packet well-formedness and the document information
//! dictionary's agreement with it (milestone 3 of `docs/design/pdfa.md`).
//!
//! # Why this lives in the facade
//!
//! `tinker-pdf-cos` hands the packet over as bytes and refuses to parse it —
//! the `xmp_metadata` amendment in `crates/tinker-pdf-cos/src/outline.rs` says
//! why — and `tinker-pdf-xml` is a leaf crate with no PDF vocabulary in its
//! API (ruling 8). The facade is the one crate that depends on both, so it is
//! the only place the two halves of this rule can meet.
//!
//! # What is read, and what is not
//!
//! The properties are [`XmpPacket`]'s, which reads each of RDF's spellings of
//! one as what it says. A packet that it cannot read as far as an element is a
//! finding rather than a pass, and one that breaks off after that is judged by
//! what stands before.
//!
//! The largest metadata rule in the standard is here **whole**. ISO 19005-1
//! 6.7.2 and ISO 19005-2 6.6.2.3 require every property in the packet to
//! belong to a predefined schema or be described by an extension schema,
//! **and** to carry the value type that schema declares.
//!
//! Both halves read the tables in [`super::xmp_schemas`] — one per revision of
//! the XMP specification, because the parts cite different ones: part 1 the
//! January 2004 revision, parts 2 and 3 the September 2005 one, and part 4
//! none, having dropped the requirement. The membership half also reads
//! [`super::xmp_extension`], which is the exception ISO 19005-1 6.7.8 and ISO
//! 19005-2 6.6.2.3.2 grant: a packet may carry a property no predefined schema
//! defines as long as it describes that property itself. Neither half could
//! land without the other — a membership rule written before the exception was
//! read would report every conforming file that uses one — which is why they
//! arrived in one commit.

use std::collections::{BTreeSet, HashSet};

use tinker_pdf_cos::{decode_text_string, pages, parse_date, CosDocument, Date, Dict, ObjRef};
use tinker_pdf_xml::limits::MAX_XML_NAME_LEN;
use tinker_pdf_xml::{Event, Limits, Source};

use super::xmp_extension::Extensions;
use super::xmp_schemas::Written;
use super::{clauses, FindingKind, Flavour, Machinery, Part, Raw, RuleGroup};

use crate::judged::{Judging, UnreachedPart};
use crate::xmp::read::qualified;
use crate::xmp::{
    XmpArrayKind, XmpDefectKind, XmpEntry, XmpForm, XmpName, XmpPacket, XmpValue, RDF,
};
use crate::Document;

/// The Dublin Core namespace.
const DC: &str = "http://purl.org/dc/elements/1.1/";
/// The XMP basic namespace.
const XMP: &str = "http://ns.adobe.com/xap/1.0/";
/// The Adobe PDF namespace.
const PDF: &str = "http://ns.adobe.com/pdf/1.3/";

/// One `/Info` entry and the XMP property ISO 19005 pairs it with.
///
/// ISO 19005-1 6.7.3 (parts 2 and 3: 6.1.5) requires that where the document
/// information dictionary carries one of these, the packet carries the
/// analogous property with an equivalent value. The pairing is the standard's,
/// not this build's; the equivalence is the part that needs a reading, and
/// [`Pairing::kind`] is where that reading lives.
pub(super) struct Pairing {
    /// The `/Info` key.
    info: &'static [u8],
    /// The XMP property's namespace.
    pub(super) namespace: &'static str,
    /// The conventional prefix, for packets that never bind the namespace.
    pub(super) prefix: &'static str,
    /// The XMP property's local name.
    pub(super) local: &'static str,
    /// How the two values are compared.
    kind: Compare,
}

/// How an `/Info` value and its XMP property are compared.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Compare {
    /// A simple value: the two strings match after trimming.
    Text,
    /// An `rdf:Alt` or `rdf:Seq`: the array must hold **exactly one** member
    /// and it must match.
    ///
    /// A reading, and named as one. The `/Info` entry is a single string, so
    /// an array of two cannot be equivalent to it — there is no single value
    /// for it to equal. A build that wanted to be lenient here would have to
    /// decide which member wins, and nothing in the clause says which.
    Array,
    /// A date: `D:YYYYMMDD…` on one side and ISO 8601 on the other, compared
    /// as instants rather than as strings.
    Instant,
}

/// The eight pairings ISO 19005 defines.
pub(super) const PAIRINGS: &[Pairing] = &[
    Pairing {
        info: b"Title",
        namespace: DC,
        prefix: "dc",
        local: "title",
        kind: Compare::Array,
    },
    Pairing {
        info: b"Author",
        namespace: DC,
        prefix: "dc",
        local: "creator",
        kind: Compare::Array,
    },
    Pairing {
        info: b"Subject",
        namespace: DC,
        prefix: "dc",
        local: "description",
        kind: Compare::Array,
    },
    Pairing {
        info: b"Keywords",
        namespace: PDF,
        prefix: "pdf",
        local: "Keywords",
        kind: Compare::Text,
    },
    Pairing {
        info: b"Creator",
        namespace: XMP,
        prefix: "xmp",
        local: "CreatorTool",
        kind: Compare::Text,
    },
    Pairing {
        info: b"Producer",
        namespace: PDF,
        prefix: "pdf",
        local: "Producer",
        kind: Compare::Text,
    },
    Pairing {
        info: b"CreationDate",
        namespace: XMP,
        prefix: "xmp",
        local: "CreateDate",
        kind: Compare::Instant,
    },
    Pairing {
        info: b"ModDate",
        namespace: XMP,
        prefix: "xmp",
        local: "ModifyDate",
        kind: Compare::Instant,
    },
];

/// Runs the metadata group.
pub(super) fn rules(
    document: &Document,
    machinery: &Machinery,
    flavour: Option<Flavour>,
    judging: &Judging<'_>,
    out: &mut Vec<Raw>,
) {
    // The ask is recorded before anything is built, which is what makes the
    // laziness requirement a counted property rather than a comment.
    if !machinery.reach(RuleGroup::Metadata) {
        return;
    }
    let Some(packet) = crate::stats::xmp(&document.inner, judging.work()) else {
        // `flavour_of` already reported the absence.
        return;
    };

    // 6.7.5 / 6.6.2.1 / 6.7.2.1, in every part and before the packet is
    // read for properties: the header is an instruction ahead of the first
    // element, and a packet whose body does not parse still has one.
    let limits = &crate::limits::of(&document.inner).xml;
    packet_header(&packet, limits, None, out);
    each_page_packet(&document.inner, judging, |page, packet| {
        packet_header(packet, limits, Some(page.reference), out);
    });

    let stated = XmpPacket::read_within(&packet, limits);
    let Some(properties) = Properties::of(&stated) else {
        out.push(Raw::file(
            clauses::METADATA,
            FindingKind::MetadataUnreadable,
        ));
        return;
    };

    // 6.7.2 / 6.6.2.3, on the three parts that carry the requirement. It runs
    // before the `/Info` agreement below because that half is part 1's alone
    // and returns early.
    if let Some(part) = flavour.map(|f| f.part) {
        if part_carries_the_predefined_schema_rule(part) {
            schema_value_types(&stated, part, out);
            predefined_schema_membership(document, (&packet, &stated), part, judging, out);
        }
    }

    // **Part 1 only, and the restriction is a refusal rather than a gap.**
    //
    // ISO 19005-1 6.7.3 is unambiguous: where the document information
    // dictionary carries one of the eight entries, the analogous XMP property
    // shall carry an equivalent value. What this build could not establish
    // from the clause text is whether ISO 19005-2 kept that requirement when
    // it moved the subject from clause 6.7 (metadata) to clause 6.1 (file
    // structure), and PDF/A-4's 6.1.3 all but forbids the dictionary outright
    // rather than constraining its contents.
    //
    // Running the rule anyway on a 60/40 reading would report conforming
    // part 2 files as broken, and a validator that reports a conforming file
    // is worse than one that stays quiet. So it runs where the clause is
    // certain, and `super::STAGED` names where it does not and why.
    if flavour.map(|f| f.part) != Some(Part::One) {
        return;
    }

    let doc = &document.inner;
    let info_ref = doc.trailer().get_ref(doc.intern(b"Info"));
    let info = doc.resolve_key(doc.trailer(), doc.intern(b"Info"));
    let Some(info) = info.as_dict() else {
        return;
    };

    for pairing in PAIRINGS {
        let agreed = match info_entry(doc, info, pairing.info) {
            InfoEntry::Absent => continue,
            // An empty value is no claim to be consistent with.
            InfoEntry::Text(value) if value.is_empty() => continue,
            InfoEntry::Text(value) => agrees(
                &value,
                properties.get(pairing.namespace, pairing.prefix, pairing.local),
                pairing.kind,
            ),
            InfoEntry::NotAString => false,
        };
        if !agreed {
            out.push(Raw {
                rule: clauses::INFO_XMP,
                object: info_ref,
                kind: FindingKind::InfoXmpMismatch {
                    key: String::from_utf8_lossy(pairing.info).into_owned(),
                },
            });
        }
    }
}

/// An `/Info` entry, resolved through an indirect reference.
///
/// Three answers rather than two, because the clause distinguishes three
/// cases and a rule that collapsed them missed a corpus fixture for each:
/// the entry is absent and there is nothing to require, the entry is a string
/// and it must match, or **the entry is there and is not a string** — which
/// is a mismatch by itself, since a value that is not text cannot be
/// equivalent to an XMP property. One fixture's `/Title` is an indirect
/// reference to a font program, and reading that as "absent" passed a file
/// the clause fails.
///
/// The value is **not trimmed**. Padding a value with spaces makes it a
/// different value, and trimming it here hid a fixture whose `/Author` is
/// ` veraPDF Consortium ` against an XMP `veraPDF Consortium`.
enum InfoEntry {
    Absent,
    Text(String),
    NotAString,
}

fn info_entry(doc: &tinker_pdf_cos::CosDocument, info: &Dict, key: &[u8]) -> InfoEntry {
    let value = doc.resolve_key(info, doc.intern(key));
    if value.is_null() {
        return InfoEntry::Absent;
    }
    match value.as_string() {
        Some(string) => InfoEntry::Text(decode_text_string(&string.bytes)),
        None => InfoEntry::NotAString,
    }
}

/// Whether an `/Info` value and the XMP members found for it agree.
fn agrees(info: &str, found: Option<&[String]>, kind: Compare) -> bool {
    let Some(found) = found else {
        // The clause requires the property to be there when the `/Info` entry
        // is. An absent property is a mismatch, not a pass.
        return false;
    };
    match kind {
        // Compared as written on both sides. Padding a value with spaces
        // makes it a different value, and trimming here hid a fixture whose
        // `/Author` is ` veraPDF Consortium ` against an XMP
        // `veraPDF Consortium`. What whitespace an XMP element's content
        // really carries is decided in `normalise`, once, where the packet is
        // read — not here, where the difference would be silently forgiven.
        Compare::Text | Compare::Array => found.len() == 1 && found[0] == info,
        Compare::Instant => {
            found.len() == 1
                && match (parse_date(info), parse_date(&normalise_iso8601(&found[0]))) {
                    (Some(a), Some(b)) => same_instant(a, b),
                    _ => false,
                }
        }
    }
}

/// Whether two packets' values of a property that is paired say the same: the text of one is
/// the other's, or a date is the same moment.
pub(super) fn same(theirs: &str, ours: &str, pairing: &Pairing) -> bool {
    let instant = |date: &str| parse_date(&normalise_iso8601(date));
    match pairing.kind {
        Compare::Text | Compare::Array => theirs == ours,
        Compare::Instant => match (instant(theirs), instant(ours)) {
            (Some(theirs), Some(ours)) => same_instant(theirs, ours),
            _ => false,
        },
    }
}

/// Rewrites an ISO 8601 timestamp into the digit run `parse_date` reads.
///
/// XMP writes `2015-03-10T17:19:21+01:00` and a PDF date string writes
/// `D:20150310171921+01'00'`. The two are the same instant spelled twice, so
/// the punctuation is removed and the zone is left where `parse_date` looks
/// for it. A truncated XMP date (`2015`, `2015-03`) survives: the parser fills
/// the missing components with the defaults ISO 32000-1 7.9.4 gives them, and
/// so does the standard.
fn normalise_iso8601(text: &str) -> String {
    let text = text.trim();
    let mut out = String::with_capacity(text.len() + 2);
    let mut zone = String::new();
    let mut in_zone = false;
    for (i, ch) in text.chars().enumerate() {
        match ch {
            '-' | '+' if i >= 8 => {
                // A sign this far in is the zone offset, not a date separator.
                in_zone = true;
                zone.push(ch);
            }
            'Z' => {
                in_zone = true;
                zone.push('Z');
            }
            _ if in_zone => {
                if ch.is_ascii_digit() {
                    zone.push(ch);
                }
            }
            c if c.is_ascii_digit() => out.push(c),
            // `-`, `:`, `T` and the fractional-second `.` are punctuation.
            _ => {}
        }
    }
    // `parse_date` wants the minutes at offset 18 (after an apostrophe) or 17.
    // Pad the digit run to fourteen so the zone lands where it looks.
    while out.len() < 14 {
        out.push('0');
    }
    out.truncate(14);
    out.push_str(&zone);
    out
}

/// Whether two dates name the same instant.
///
/// Where both carry a zone the comparison is of instants, so `12:00+01:00` and
/// `11:00Z` agree — they are the same moment written twice, and a rule that
/// called them different would report a producer's timezone as a conformance
/// defect. Where either omits its zone there is nothing to reconcile with, so
/// the fields are compared as written.
fn same_instant(a: Date, b: Date) -> bool {
    if a.utc_offset_minutes.is_some() && b.utc_offset_minutes.is_some() {
        return a.unix_seconds() == b.unix_seconds();
    }
    let as_written = |date: Date| Date {
        utc_offset_minutes: None,
        ..date
    };
    as_written(a) == as_written(b)
}

// ---- reading the packet ---------------------------------------------------

/// The properties this build reads out of a packet.
///
/// One slot per pairing, each holding the array members found for it. An empty
/// slot and a slot holding one empty string are different: the first says the
/// property was absent and the second says it was there and blank.
pub(super) struct Properties {
    values: Vec<Option<Vec<String>>>,
}

impl Properties {
    /// What `packet` says of the eight, or `None` where it is no XML as far as
    /// its first element.
    pub(super) fn of(packet: &XmpPacket) -> Option<Properties> {
        if !packet.is_xml() {
            return None;
        }
        let members = |pairing| {
            let mut all = packet.properties().iter().enumerate();
            let (at, its) = all.find(|(_, property)| matches(&property.name, pairing))?;
            Some(members(&its.value, packet.is_an_attribute(at)))
        };
        Some(Properties {
            values: PAIRINGS.iter().map(members).collect(),
        })
    }

    pub(super) fn get(&self, namespace: &str, prefix: &str, local: &str) -> Option<&[String]> {
        let index = PAIRINGS
            .iter()
            .position(|p| p.namespace == namespace && p.prefix == prefix && p.local == local)?;
        self.values.get(index)?.as_deref()
    }
}

/// The texts a value has: its own, or one for each item of an array, which is
/// empty for an item that is no text.
fn members(value: &XmpValue, is_an_attribute: bool) -> Vec<String> {
    match &value.form {
        // Verbatim: an attribute value carries no layout whitespace to strip,
        // so a space in it is part of the value the packet declares.
        XmpForm::Text(text) if is_an_attribute => vec![text.clone()],
        XmpForm::Text(text) => {
            let text = Some(normalise(text));
            text.filter(|text| !text.is_empty()).into_iter().collect()
        }
        XmpForm::Array { items, .. } => {
            let items = items.iter();
            let texts = items.map(|item| normalise(item.as_text().unwrap_or_default()));
            texts.collect()
        }
        XmpForm::Uri(_) | XmpForm::Structure(_) => Vec::new(),
    }
}

/// An XMP element's text, with a pretty-printer's layout removed and nothing
/// else.
///
/// A packet written on one line means what it says: `<pdf:Producer>Acme 1.0 </`
/// declares a trailing space, and a reader that trimmed it would forgive a
/// `/Info` entry that does not carry one. A packet written across lines has
/// indentation that belongs to the file's layout rather than to the value, and
/// a reader that kept it would report every pretty-printed conforming file.
///
/// A newline is what tells the two apart. It is a heuristic and it is named as
/// one; the alternative is to pick one of the two failures and always make it.
fn normalise(text: &str) -> String {
    if text.contains('\n') || text.contains('\r') {
        text.trim().to_string()
    } else {
        text.to_string()
    }
}

/// Whether a name is the property `pairing` wants.
///
/// The prefix **or** the resolved namespace, for the reason milestone 1 gives
/// for `pdfaid`: a packet that binds the URI to an unconventional prefix is
/// legal RDF, and a packet that uses the conventional prefix without a visible
/// binding is what real files do. Requiring both would reject half the corpus;
/// requiring neither would let another standard's `title` through.
pub(super) fn matches(name: &XmpName, pairing: &Pairing) -> bool {
    name.local == pairing.local
        && (*name.prefix == *pairing.prefix || *name.namespace == *pairing.namespace)
}

// ---- the predefined schemas ------------------------------------------------
//
// ISO 19005-1 6.7.2 and ISO 19005-2 6.6.2.3 are one sentence with two halves,
// and both are here.
//
// **Membership.** Every top-level property belongs to a predefined schema of
// the revision the part cites, or the packet describes it in an extension
// schema of its own. `xmp_schemas.rs` carries the revisions and argues which
// part cites which; `xmp_extension.rs` reads the descriptions and argues what
// one must contain.
//
// **Value type.** A property the cited revision's table *does* name is one
// that revision printed a value type for. A packet that writes
// `xmpDM:projectRef` as a string where the schema declares a structure has not
// written that property; it has written something else under its name, which
// is precisely what the clause exists to stop.
//
// Part 4 is excluded from both, and the exclusion is evidence rather than
// caution: the conformance suite has `PDF_A-1b/6.7 Metadata/6.7.2 Properties`
// and `PDF_A-2b/6.6 Metadata/6.6.2 Metadata streams/6.6.2.3 Schemas`, and
// there is no counterpart anywhere under `PDF_A-4` - ISO 19005-4 dropped the
// restriction rather than renumbering it.

/// As much as is kept of a namespace, to tell it from others by and to show in a finding: as many
/// bytes as the reader takes for a name. A packet may declare a longer one once and have any
/// number of properties in it.
pub(super) fn kept(namespace: &str) -> &str {
    let mut end = namespace.len().min(MAX_XML_NAME_LEN);
    while !namespace.is_char_boundary(end) {
        end -= 1;
    }
    &namespace[..end]
}

/// The properties of a packet that the clauses are about: every one it states
/// but `rdf:type`, which is RDF's own and no schema's, and none of a packet
/// that is no XML or has its RDF in another namespace than RDF's, which states
/// none.
fn judged_of(packet: &XmpPacket) -> impl Iterator<Item = &XmpEntry> {
    let is_read = packet.is_xml() && packet.is_of_rdf();
    let properties = if is_read { packet.properties() } else { &[] };
    let properties = properties.iter();
    properties.filter(|property| *property.name.namespace != *RDF)
}

/// How a value is written, for a schema to ask. A value that is qualified is
/// what it is without its qualifiers (ISO 16684-1 6.4).
fn written(value: &XmpValue) -> Written {
    match &value.form {
        XmpForm::Text(_) | XmpForm::Uri(_) => Written::Simple,
        XmpForm::Structure(_) => Written::Structure,
        XmpForm::Array { kind, items } => match kind {
            XmpArrayKind::Bag => Written::Bag,
            XmpArrayKind::Seq => Written::Seq,
            // An `rdf:Alt` is a language alternative only if its items say so.
            XmpArrayKind::Alt if items.iter().any(|item| item.language.is_some()) => {
                Written::LangAlt
            }
            XmpArrayKind::Alt => Written::Alt,
        },
    }
}

/// The text of each value a property carries: one for a simple value, one for
/// each item of an array, empty where that is no text, and none for a
/// structure.
fn texts(value: &XmpValue) -> impl Iterator<Item = &str> {
    let items = value.items().iter();
    let items = items.map(|item| item.as_text().unwrap_or_default());
    value.as_text().into_iter().chain(items)
}

/// Whether a part requires every property to belong to a predefined schema.
///
/// Parts 1, 2 and 3 do; **part 4 does not**, and that is a change in the
/// standard rather than a gap here. The evidence is the conformance suite's
/// own tree: `PDF_A-1b/6.7 Metadata/6.7.2 Properties` and `PDF_A-2b/6.6
/// Metadata/6.6.2 Metadata streams/6.6.2.3 Schemas` are directories full of
/// annotated fixtures, and there is no counterpart anywhere under `PDF_A-4` —
/// ISO 19005-4 dropped the restriction rather than renumbering it, and a build
/// that ran the rule there would be inventing a requirement.
fn part_carries_the_predefined_schema_rule(part: Part) -> bool {
    match part {
        Part::One | Part::Two | Part::Three => true,
        Part::Four => false,
    }
}

/// Reports every top-level property whose value disagrees with the type its
/// predefined schema declares, in either of the two ways it can.
///
/// The two halves run in order and at most one fires per property, because the
/// second is only a question once the first is answered: asking whether the
/// text of an `rdf:Bag` is an integer, when an integer was declared and a bag
/// is already the finding, reports the same defect twice and says the second
/// thing about a value that was never meant to be read on its own.
fn schema_value_types(packet: &XmpPacket, part: Part, out: &mut Vec<Raw>) {
    let defects = packet.defects().iter();
    let irregular = defects.filter(|defect| defect.kind == XmpDefectKind::Irregular);
    let irregular: HashSet<&str> = irregular.map(|defect| &*defect.what).collect();
    // A value whose element has other properties as attributes. The model has
    // them qualify it, and RDF has nothing in such an element: they make it a
    // structure, and that is what is judged.
    let has_both = |name: &XmpName, value: &XmpValue| {
        !value.qualifiers.is_empty() && irregular.contains(&*qualified(name))
    };
    for XmpEntry { name, value } in judged_of(packet) {
        let Some((shape, item)) =
            super::xmp_schemas::value_type(&name.namespace, &name.local, part)
        else {
            // Not a property this revision's table names, so it has no
            // declared type to disagree with. Whether the packet was allowed
            // to carry it at all is the membership half's question, below.
            continue;
        };
        let written = match has_both(name, value) {
            true => Written::Structure,
            false => written(value),
        };
        if !super::xmp_schemas::satisfies(written, shape, item) {
            out.push(Raw::file(
                // One table for every part. `ClauseTable::of` routes by part
                // already, and `PREDEFINED_SCHEMAS` carries part 1's own
                // number in its `one` arm — which is `METADATA`'s number too,
                // because part 1 gives the whole of 6.7.2 one clause and no
                // sub-clause.
                clauses::PREDEFINED_SCHEMAS,
                FindingKind::XmpValueTypeMismatch {
                    property: name_of(name),
                    expected: super::xmp_schemas::wanted(shape, item).describe(),
                    found: written.describe(),
                },
            ));
            continue;
        }
        let Some(judged) = item.judged() else {
            continue;
        };
        if value_is_not_read(&name.namespace, &name.local) {
            continue;
        }
        for text in texts(value) {
            let text = text.trim();
            if judged.admits(text) {
                continue;
            }
            out.push(Raw::file(
                clauses::PREDEFINED_SCHEMAS,
                FindingKind::XmpValueNotOfDeclaredType {
                    property: name_of(name),
                    expected: judged.describe(),
                    found: text.to_string(),
                },
            ));
            // One finding per property, not one per item. An array whose every
            // item is the wrong type is one defect in one property, and the
            // fixtures that carry it say so by carrying one expected message.
            break;
        }
    }
}

/// Whether a property's value is left unread although its declared type has a
/// grammar this build knows.
///
/// **One property, and the conformance suite is the reason.** September 2005
/// p. 41 declares `xmp:Rating` a `Closed Choice of Integer`, so the table says
/// `Integer` and the grammar would refuse `1.0`. `PDF_A-2b` `6.6.2.3.1
/// General` `6-6-2-3-1-t07-pass-m` writes exactly `1.0` into `xmp:Rating`, is
/// annotated **pass**, and has no failing twin anywhere in the suite. That is
/// a published statement that the value is admissible standing against a
/// published statement that the type is an integer, and ruling 13 settles
/// which this build follows: where the suite calls a file conforming, this
/// build does not report it.
///
/// The exception lives here rather than in the table because the table is a
/// transcription — changing a cell there to something no page prints would
/// make the transcription a lie, and the next person to check it against the
/// specification would "fix" it back. It is one namespace and one name wide,
/// and `xmp_rating_is_not_read` is the fixture that holds it to that.
fn value_is_not_read(namespace: &str, local: &str) -> bool {
    namespace == "http://ns.adobe.com/xap/1.0/" && local == "Rating"
}

/// The property as a reader would write it.
///
/// The **preferred prefix** of the schema that declares the namespace, which
/// is what `xmp_schemas::prefix_of` exists for: a reader who knows XMP knows
/// `dc:title` and does not know which namespace URI Dublin Core has.
///
/// A property in a namespace **no** predefined schema declares has no
/// preferred prefix, and it is the membership half's whole subject, so the
/// fallback is not a corner case. It is the namespace in braces —
/// `{http://example.invalid/ns/}Machine` — the notation the XML
/// specifications use for a name there is no prefix for, and the packet's own
/// prefix is deliberately **not** used in its place.
///
/// That is a decision and the corpus is why. `PDF_A-2b` `6-6-4-t01-fail-a`
/// binds the prefix `pdfaid` to a namespace that is not the PDF/A
/// identification schema's, which is the defect the fixture is for. Named by
/// the prefix the packet wrote, the finding reads `pdfaid:part is described
/// nowhere` — which names a schema ISO 19005 defines and this rule exempts,
/// and so reads as a contradiction. Named by the namespace, it says the thing
/// that is actually wrong. The braces cost a long line in the one case where
/// a short one would be a lie.
fn name_of(name: &XmpName) -> String {
    match super::xmp_schemas::prefix_of(&name.namespace) {
        Some(prefix) => format!("{prefix}:{}", name.local),
        None => format!("{{{}}}{}", kept(&name.namespace), name.local),
    }
}

/// Reports every top-level property that belongs to no predefined schema of
/// the revision `part` cites and that no extension schema describes, and every
/// defect in the descriptions themselves.
///
/// # Which packets are read, and why it is not just the catalog's
///
/// Every packet the document carries through its pages: the catalog's, and
/// each page's own `/Metadata`. The clause is about the properties a
/// conforming file specifies in XMP rather than about one stream.
///
/// The value-type half above reads the catalog's packet alone. That asymmetry
/// is deliberate, and it is a measurement rather than a reading: that half was
/// delivered and its movement counted over the catalog's packet, and widening
/// its input in the same commit that adds this one would leave neither number
/// attributable. Widening it is its own row.
///
/// # Part 2's extra term
///
/// veraPDF's profiles differ structurally between the parts, and not because
/// of the revision: part 1 asks `isPredefinedInXMP2004 ||
/// isDefinedInCurrentPackage`, and part 2 asks `isPredefinedInXMP2005 ||
/// isDefinedInMainPackage || isDefinedInCurrentPackage`. So under parts 2 and
/// 3 the **catalog's** packet may describe a property a **page's** packet
/// uses, and under part 1 it may not. `6-6-2-3-2-t01-pass-b` is the fixture
/// that asserts it, in its own words: *"The Catalog metadata defines custom
/// property, which is used in the page metadata"*, annotated conforming under
/// part 2. Part 1 has no counterpart fixture and no such term.
fn predefined_schema_membership(
    document: &Document,
    (catalog, stated): (&[u8], &XmpPacket),
    part: Part,
    judging: &Judging<'_>,
    out: &mut Vec<Raw>,
) {
    let limits = &crate::limits::of(&document.inner).xml;
    let main = super::xmp_extension::read(catalog, limits);
    if judge_packet(stated, None, &main, &main, part, out) {
        judging.miss(UnreachedPart::Packet, None, None);
    }
    each_page_packet(&document.inner, judging, |page, packet| {
        let current = super::xmp_extension::read(packet, limits);
        let packet = XmpPacket::read_within(packet, limits);
        if judge_packet(&packet, Some(page.reference), &current, &main, part, out) {
            judging.miss(UnreachedPart::Packet, Some(page.index), None);
        }
    });
}

/// ISO 19005-1 6.7.5, ISO 19005-2/3 6.6.2.1, ISO 19005-4 6.7.2.1: "The
/// bytes attribute shall not be used in the header of an XMP packet" and
/// "The encoding attribute shall not be used in the header of an XMP
/// packet", as veraPDF's published rules quote all three parts.
///
/// The header is the `<?xpacket begin=… ?>` instruction ahead of the first
/// element; the trailer `<?xpacket end=…?>` carries no `begin` and is not a
/// header. Its value is pseudo-attributes, which an XML reader hands over as
/// one string, so they are split here — by name, never by a substring
/// search, which would read an `id` containing the letters `bytes` as the
/// attribute.
fn packet_header(packet: &[u8], limits: &Limits, object: Option<ObjRef>, out: &mut Vec<Raw>) {
    let packet = super::readable(packet);
    let Ok(source) = Source::new(&packet) else {
        return;
    };
    for event in source.reader(limits) {
        match event {
            Ok(Event::Instruction {
                target: "xpacket",
                value,
            }) => {
                let names = pseudo_attributes(&value);
                if !names.contains(&"begin") {
                    continue;
                }
                for attribute in ["bytes", "encoding"] {
                    if names.contains(&attribute) {
                        out.push(Raw {
                            rule: clauses::XMP_HEADER,
                            object,
                            kind: FindingKind::XmpPacketHeaderAttribute {
                                attribute: attribute.to_string(),
                            },
                        });
                    }
                }
                return;
            }
            // The header precedes the first element; past it there is none.
            Ok(Event::Start(_)) | Err(_) => return,
            Ok(_) => {}
        }
    }
}

/// The names of an instruction's `name="value"` pseudo-attributes, in order.
///
/// XML 1.0 §2.6 gives a processing instruction no attribute syntax, and the
/// XMP specification writes its header in the attribute style the XML
/// declaration uses (§2.8), so this reads that style: a name, `=`, and a
/// value in matching quotes. A value that never closes ends the read.
fn pseudo_attributes(value: &str) -> Vec<&str> {
    let mut names = Vec::new();
    let mut rest = value;
    loop {
        rest = rest.trim_start();
        let Some(equals) = rest.find('=') else {
            break;
        };
        let name = rest[..equals].trim();
        rest = rest[equals + 1..].trim_start();
        let Some(quote) = rest.chars().next().filter(|c| *c == '"' || *c == '\'') else {
            break;
        };
        let after = &rest[quote.len_utf8()..];
        let Some(close) = after.find(quote) else {
            break;
        };
        if !name.is_empty() {
            names.push(name);
        }
        rest = &after[close + quote.len_utf8()..];
    }
    names
}

/// Hands `read` every page's own `/Metadata` stream, with the page it belongs to:
/// one of the verdict's walks, which notes where it stopped.
///
/// The page rather than the stream, because ruling 10 asks a finding to name
/// an object a reader can find, and a metadata stream is reached through the
/// page that owns it. A stream that several pages have is read once, as the
/// first one's.
fn each_page_packet(
    doc: &CosDocument,
    judging: &Judging<'_>,
    mut read: impl FnMut(&pages::Page, &[u8]),
) {
    judging.begin();
    let mut met = BTreeSet::new();
    for page in &judging.pages(doc) {
        judging.looks();
        if judging.is_spent() {
            judging.miss(UnreachedPart::Metadata, Some(page.index), None);
            return;
        }
        let Ok(dict) = doc.get(page.reference) else {
            continue;
        };
        let Some(dict) = dict.as_dict() else {
            continue;
        };
        let Some(stream) = dict.get_ref(doc.intern(b"Metadata")) else {
            continue;
        };
        if !met.insert(stream) {
            continue;
        }
        if let Some(packet) = judging.decoded(doc, stream, Some(page.index)) {
            read(page, &packet);
        } else if judging.is_spent() {
            judging.miss(UnreachedPart::Metadata, Some(page.index), None);
            return;
        }
    }
}

/// Judges one packet against the schemas `current` describes and, under parts
/// 2 and 3, the ones `main` describes. Says whether the packet has more than
/// was judged of it.
fn judge_packet(
    packet: &XmpPacket,
    object: Option<ObjRef>,
    current: &Extensions,
    main: &Extensions,
    part: Part,
    out: &mut Vec<Raw>,
) -> bool {
    for kind in &current.defects {
        out.push(Raw {
            rule: clauses::EXTENSION_SCHEMAS,
            object,
            kind: kind.clone(),
        });
    }
    for property in judged_of(packet) {
        if is_a_member(&property.name, part, current, main) {
            continue;
        }
        out.push(Raw {
            rule: clauses::PREDEFINED_SCHEMAS,
            object,
            kind: FindingKind::XmpPropertyUndescribed {
                property: name_of(&property.name),
            },
        });
    }
    packet.is_cut()
}

/// The XMP media management namespace, which the one exception below is in.
const XMP_MM: &str = "http://ns.adobe.com/xap/1.0/mm/";

/// Whether the clause admits this property.
fn is_a_member(property: &XmpName, part: Part, current: &Extensions, main: &Extensions) -> bool {
    // ISO 19005 defines `pdfaid` and the extension-schema vocabularies itself
    // and requires a conforming file to carry the first of them. No revision
    // of the XMP specification names either, so a rule that judged them would
    // report nearly every conforming file there is: the suite's 831 `pass`
    // files carry 1 646 `pdfaid` properties between them, and only seven of
    // them describe any extension schema at all. Whether the packet describes
    // `pdfaid` where the part asks it to is clause 6.7.11's question, and
    // `super::STAGED` still carries that row.
    if super::xmp_extension::is_an_iso_19005_namespace(&property.namespace) {
        return true;
    }
    if super::xmp_schemas::value_type(&property.namespace, &property.local, part).is_some() {
        return true;
    }
    // **`xmpMM:InstanceID` under part 1, and it is a disagreement between two
    // published sources rather than a table with a hole in it.**
    //
    // The string does not occur anywhere in the 94 pages of the January 2004
    // XMP specification, which is the revision ISO 19005-1 cites; September
    // 2005 introduces it with an editorial marker its own author left in the
    // file. `xmp_schemas.rs` records that, and the 2004 table is right not to
    // carry a row the document never printed.
    //
    // The veraPDF suite says the opposite, from both sides: `PDF_A-1b`
    // `6-7-2-t09-pass-q` writes `xmpMM:InstanceID`, says in its own outline
    // *"The property InstanceID is permitted in XMP Media Management Schema in
    // XMP 2004"*, and is annotated **conforming**; `6-7-2-t09-fail-q` writes
    // the same property and is annotated non-conforming for its value type.
    //
    // So one of two published sources has to lose, and which way the mistake
    // falls settles it. Reading the table strictly reports a file a
    // conformance suite calls conforming, which is the one outcome this rule
    // group is held to avoid. Admitting the property costs only the ability to
    // report `6-7-2-t09-fail-q`, which this build cannot report anyway: the
    // value-type half needs a declared type, and the document that would have
    // declared one never printed the row. So the exception is membership-only,
    // it lives here rather than in the table where it would be a forgery, and
    // the fail file it forgives keeps its ledger row.
    if part == Part::One && *property.namespace == *XMP_MM && property.local == "InstanceID" {
        return true;
    }
    if current.describes(&property.namespace, &property.local) {
        return true;
    }
    // Parts 2 and 3 only: see `predefined_schema_membership`.
    matches!(part, Part::Two | Part::Three) && main.describes(&property.namespace, &property.local)
}

#[cfg(test)]
mod tests {
    use super::super::xmp_schemas;
    use super::super::xmp_schemas::{Item, Shape};
    use super::*;

    fn read(packet: &str) -> Option<Properties> {
        Properties::of(&XmpPacket::read(packet.as_bytes()))
    }

    const HEAD: &str = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF
 xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"
 xmlns:dc="http://purl.org/dc/elements/1.1/"
 xmlns:xmp="http://ns.adobe.com/xap/1.0/"
 xmlns:pdf="http://ns.adobe.com/pdf/1.3/"><rdf:Description rdf:about="">"#;
    const TAIL: &str = "</rdf:Description></rdf:RDF></x:xmpmeta>";
    /// [`HEAD`] with the `rdf:Description` still open, so a test can hang
    /// attributes on it.
    const HEAD_OPEN: &str = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF
 xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"
 xmlns:dc="http://purl.org/dc/elements/1.1/"
 xmlns:xmp="http://ns.adobe.com/xap/1.0/"
 xmlns:pdf="http://ns.adobe.com/pdf/1.3/"><rdf:Description rdf:about="""#;

    #[test]
    fn an_alt_array_yields_its_one_member() {
        let packet = format!(
            "{HEAD}<dc:title><rdf:Alt><rdf:li xml:lang=\"x-default\">A book\
             </rdf:li></rdf:Alt></dc:title>{TAIL}"
        );
        let properties = read(&packet).expect("parses");
        assert_eq!(
            properties.get(DC, "dc", "title"),
            Some(&["A book".to_string()][..])
        );
    }

    /// Two members cannot be equivalent to one `/Info` string, and the rule
    /// says so by counting rather than by picking one.
    #[test]
    fn a_seq_with_two_members_is_two_members() {
        let packet = format!(
            "{HEAD}<dc:creator><rdf:Seq><rdf:li>Ada</rdf:li><rdf:li>Grace\
             </rdf:li></rdf:Seq></dc:creator>{TAIL}"
        );
        let properties = read(&packet).expect("parses");
        let found = properties.get(DC, "dc", "creator").expect("present");
        assert_eq!(found.len(), 2);
        assert!(!agrees("Ada", Some(found), Compare::Array));
    }

    /// RDF admits the same statement as an attribute or as a child element,
    /// and real packets use both. A reader that handled one would miss the
    /// property in half the corpus and report a mismatch against `/Info`.
    #[test]
    fn the_attribute_form_and_the_element_form_say_the_same_thing() {
        let attribute = read(&format!(
            "{HEAD_OPEN} pdf:Producer=\"Acme 1.0\"/></rdf:RDF></x:xmpmeta>"
        ))
        .expect("parses");
        assert_eq!(
            attribute.get(PDF, "pdf", "Producer"),
            Some(&["Acme 1.0".to_string()][..])
        );

        let element = read(&format!(
            "{HEAD}<pdf:Producer>Acme 1.0</pdf:Producer>{TAIL}"
        ))
        .expect("parses");
        assert_eq!(
            element.get(PDF, "pdf", "Producer"),
            Some(&["Acme 1.0".to_string()][..])
        );
    }

    #[test]
    fn a_packet_that_will_not_parse_at_all_is_unreadable() {
        assert!(read("").is_none());
        assert!(Properties::of(&XmpPacket::read(&[0xFF, 0xFE, 0x00])).is_none());
    }

    /// The same moment written two ways is one moment.
    #[test]
    fn a_zone_offset_is_reconciled_rather_than_compared_as_text() {
        assert!(agrees(
            "D:20150310171921+01'00'",
            Some(&["2015-03-10T16:19:21Z".to_string()]),
            Compare::Instant
        ));
        assert!(!agrees(
            "D:20150310171921+01'00'",
            Some(&["2015-03-10T17:19:21Z".to_string()]),
            Compare::Instant
        ));
    }

    #[test]
    fn an_absent_property_does_not_agree_with_a_present_info_entry() {
        assert!(!agrees("A book", None, Compare::Array));
        assert!(!agrees("Acme", None, Compare::Text));
    }

    // ---- the predefined schemas' value types ------------------------------

    /// The packet these tests vary, with `body` dropped in as the properties.
    fn packet(body: &str) -> String {
        format!(
            "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\
             <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\
             {body}\
             </rdf:RDF></x:xmpmeta>"
        )
    }

    /// The findings the value-type rule makes about `body`, under `part`.
    fn types(body: &str, part: Part) -> Vec<String> {
        let mut out = Vec::new();
        schema_value_types(&XmpPacket::read(packet(body).as_bytes()), part, &mut out);
        out.into_iter()
            .map(|raw| match raw.kind {
                FindingKind::XmpValueTypeMismatch {
                    property,
                    expected,
                    found,
                } => format!("{property}: {expected} declared, {found} written"),
                other => format!("unexpected {other:?}"),
            })
            .collect()
    }

    /// A structure written as a string is the shape the corpus's largest
    /// family is made of, and it is what the rule exists to catch.
    ///
    /// `xmpDM:projectRef` is a `ProjectLink`. Written with
    /// `rdf:parseType="Resource"` it is that structure; written with text
    /// between its tags it is a different property wearing the name, which is
    /// the thing ISO 19005-1 6.7.2 forbids.
    #[test]
    fn a_structure_written_as_a_string_is_reported_and_the_structure_is_not() {
        const NS: &str = "xmlns:xmpDM=\"http://ns.adobe.com/xmp/1.0/DynamicMedia/\"";
        let wrong = format!(
            "<rdf:Description {NS} rdf:about=\"\">\
             <xmpDM:projectRef>http://example.invalid/</xmpDM:projectRef>\
             </rdf:Description>"
        );
        assert_eq!(
            types(&wrong, Part::Two),
            ["xmpDM:projectRef: a structure declared, a simple value written"],
        );

        let right = format!(
            "<rdf:Description {NS} rdf:about=\"\">\
             <xmpDM:projectRef rdf:parseType=\"Resource\">\
             <xmpDM:type>custom</xmpDM:type>\
             </xmpDM:projectRef></rdf:Description>"
        );
        assert!(types(&right, Part::Two).is_empty(), "{right}");
    }

    /// The attribute shorthand for a structure is a structure.
    ///
    /// `<xmpDM:projectRef xmpDM:type="custom"/>` serialises the same value as
    /// the `parseType` form. A rule that only knew `parseType` would report a
    /// conforming file, which is the failure mode this whole rule group is
    /// held to avoid.
    #[test]
    fn the_attribute_shorthand_for_a_structure_is_a_structure() {
        let body = "<rdf:Description \
                    xmlns:xmpDM=\"http://ns.adobe.com/xmp/1.0/DynamicMedia/\" rdf:about=\"\">\
                    <xmpDM:projectRef xmpDM:type=\"custom\"/></rdf:Description>";
        assert!(types(body, Part::Two).is_empty());
    }

    /// A language alternative is an `rdf:Alt` **whose items carry
    /// `xml:lang`**, and the corpus is what settled that it is strict.
    ///
    /// Reading a bare `rdf:Alt` as satisfying a Lang Alt agrees with **four
    /// fewer** corpus files — two under `PDF_A-1b/6.7 Metadata` and two under
    /// `PDF_A-2b/6.6 Metadata`, the bar 1 948 to 1 944 — and gains no
    /// conforming file, so the leniency was measured and declined rather than
    /// assumed.
    #[test]
    fn a_language_alternative_needs_a_language_on_its_items() {
        const NS: &str = "xmlns:dc=\"http://purl.org/dc/elements/1.1/\"";
        let bare = format!(
            "<rdf:Description {NS} rdf:about=\"\"><dc:title><rdf:Alt>\
             <rdf:li>A title</rdf:li></rdf:Alt></dc:title></rdf:Description>"
        );
        assert_eq!(
            types(&bare, Part::One),
            ["dc:title: a language alternative declared, an alternative array written"],
        );

        let tagged = format!(
            "<rdf:Description {NS} rdf:about=\"\"><dc:title><rdf:Alt>\
             <rdf:li xml:lang=\"x-default\">A title</rdf:li></rdf:Alt></dc:title>\
             </rdf:Description>"
        );
        assert!(types(&tagged, Part::One).is_empty(), "{tagged}");
    }

    /// A structure's **fields** are not top-level properties.
    ///
    /// `stRef:instanceID` inside an `xmpMM:DerivedFrom` is a field of a
    /// `ResourceRef`, not a property of the document. A walk that matched on
    /// `rdf:Description` alone would judge it as one — and a structure value
    /// is serialised as a nested `rdf:Description`, so that walk would judge
    /// every field of every structure in the packet.
    #[test]
    fn a_structures_fields_are_not_judged_as_properties() {
        let body = "<rdf:Description \
                    xmlns:xmpMM=\"http://ns.adobe.com/xap/1.0/mm/\" \
                    xmlns:stRef=\"http://ns.adobe.com/xap/1.0/sType/ResourceRef#\" \
                    rdf:about=\"\"><xmpMM:DerivedFrom rdf:parseType=\"Resource\">\
                    <stRef:instanceID>uuid:1</stRef:instanceID>\
                    <stRef:documentID>uuid:2</stRef:documentID>\
                    </xmpMM:DerivedFrom></rdf:Description>";
        assert!(types(body, Part::One).is_empty());
        let packet = XmpPacket::read(packet(body).as_bytes());
        let found: Vec<_> = judged_of(&packet).collect();
        assert_eq!(found.len(), 1, "only the one property is top-level");
        assert_eq!(found[0].name.local, "DerivedFrom");
    }

    /// A property the cited revision's table does not name is **not**
    /// reported.
    ///
    /// This is the membership half staying staged, asserted rather than
    /// described. `pdf:Trapped` is the sharp case: the veraPDF suite has a
    /// fixture saying in as many words that it is "not permitted in Adobe PDF
    /// Schema in XMP 2004", and the string "Trapped" appears in neither
    /// revision — so a membership rule would report it and the value-type rule
    /// says nothing about it at all.
    #[test]
    fn a_property_this_table_does_not_name_is_not_a_finding() {
        for body in [
            "<rdf:Description xmlns:pdf=\"http://ns.adobe.com/pdf/1.3/\" rdf:about=\"\">\
             <pdf:Trapped>False</pdf:Trapped></rdf:Description>",
            "<rdf:Description xmlns:zz=\"http://example.invalid/ns/\" rdf:about=\"\">\
             <zz:whatever>x</zz:whatever></rdf:Description>",
        ] {
            assert!(types(body, Part::One).is_empty(), "{body}");
        }
    }

    /// The packet's wrapper is optional, and a rule keyed to depth misses
    /// every property when it is present.
    ///
    /// `x:xmpmeta` is what a `/Metadata` stream normally carries and a bare
    /// `<rdf:RDF>` is equally legal. The first build of this rule matched a
    /// property at a fixed depth of two, which is the bare form's depth, and
    /// the whole corpus moved by **zero files** because every real packet has
    /// the wrapper. Both are asserted so it cannot happen the other way round.
    #[test]
    fn the_xmpmeta_wrapper_is_optional() {
        const INNER: &str = "<rdf:Description \
                             xmlns:xmpDM=\"http://ns.adobe.com/xmp/1.0/DynamicMedia/\" \
                             rdf:about=\"\"><xmpDM:projectRef>x</xmpDM:projectRef>\
                             </rdf:Description>";
        let wrapped = packet(INNER);
        let bare = format!(
            "<rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\
             {INNER}</rdf:RDF>"
        );
        for form in [wrapped.as_str(), bare.as_str()] {
            let packet = XmpPacket::read(form.as_bytes());
            let found: Vec<_> = judged_of(&packet).collect();
            assert_eq!(found.len(), 1, "{form}");
            assert_eq!(written(&found[0].value), Written::Simple);
        }
    }

    /// Part 4 dropped the requirement, so the rule does not run there — and
    /// the evidence is the conformance suite's own directory tree, which has
    /// `6.7.2 Properties` under part 1 and `6.6.2.3 Schemas` under part 2 and
    /// nothing of the kind anywhere under `PDF_A-4`.
    ///
    /// Asserted on the predicate rather than on the walk, because the part is
    /// decided before the walk is reached and handing the walk a `Part::Four`
    /// would assert the opposite of the thing that matters.
    #[test]
    fn part_four_is_not_judged_on_predefined_schemas() {
        assert!(!part_carries_the_predefined_schema_rule(Part::Four));
        for part in [Part::One, Part::Two, Part::Three] {
            assert!(part_carries_the_predefined_schema_rule(part), "{part:?}");
        }
        // And a part that does carry it reports, so the line above is a
        // restriction rather than a rule that never fires anywhere.
        let body = "<rdf:Description \
                    xmlns:xmpDM=\"http://ns.adobe.com/xmp/1.0/DynamicMedia/\" rdf:about=\"\">\
                    <xmpDM:projectRef>x</xmpDM:projectRef></rdf:Description>";
        assert_eq!(types(body, Part::Two).len(), 1);
    }

    /// And the table router gives part 4 **nothing**, rather than a revision
    /// part 4 does not cite.
    ///
    /// This exists because of a measured zero. The walk above never asks
    /// `value_form` for part 4, so routing part 4 to the September 2005 table
    /// failed **no test at all** when it was injected: the arm was a sentence
    /// in a comment and not a claim anything held. ISO 19005-4 is drafted
    /// against ISO 16684-1, which neither table transcribes, so `None` — "no
    /// table here can judge this" — is the only honest answer, and it is also
    /// the only one that cannot report a conforming file if some later rule
    /// does reach here.
    #[test]
    fn the_table_router_gives_part_four_nothing() {
        // `dc:title` is in both revisions, so this is the router answering and
        // not a name neither table carries.
        const DC: &str = "http://purl.org/dc/elements/1.1/";
        assert_eq!(
            xmp_schemas::value_type(DC, "title", Part::One),
            Some((Shape::LangAlt, Item::Text))
        );
        assert_eq!(
            xmp_schemas::value_type(DC, "title", Part::Two),
            Some((Shape::LangAlt, Item::Text))
        );
        assert_eq!(xmp_schemas::value_type(DC, "title", Part::Four), None);
    }

    /// The one property whose **form** the two revisions disagree about, from
    /// both sides and under both parts.
    ///
    /// `photoshop:SupplementalCategories` is Text in the revision PDF/A-1
    /// cites and an unordered array in the one parts 2 and 3 cite, and the
    /// veraPDF suite asserts the conforming and the non-conforming spelling
    /// under each. Four assertions, because a table applied to the wrong part
    /// reports a conforming file — which is exactly what the hand-written
    /// override these tables replaced did before the part was added to it.
    #[test]
    fn the_one_form_the_two_revisions_disagree_on_holds_under_both_parts() {
        const NS: &str = "xmlns:photoshop=\"http://ns.adobe.com/photoshop/1.0/\"";
        let text = format!(
            "<rdf:Description {NS} rdf:about=\"\">\
             <photoshop:SupplementalCategories>c</photoshop:SupplementalCategories>\
             </rdf:Description>"
        );
        let bag = format!(
            "<rdf:Description {NS} rdf:about=\"\">\
             <photoshop:SupplementalCategories><rdf:Bag><rdf:li>c</rdf:li></rdf:Bag>\
             </photoshop:SupplementalCategories></rdf:Description>"
        );
        // Part 1: text conforms, an array does not.
        assert!(types(&text, Part::One).is_empty());
        assert_eq!(types(&bag, Part::One).len(), 1);
        // Parts 2 and 3: exactly the other way round.
        assert!(types(&bag, Part::Two).is_empty());
        assert_eq!(types(&text, Part::Two).len(), 1);
        assert!(types(&bag, Part::Three).is_empty());
        assert_eq!(types(&text, Part::Three).len(), 1);
    }

    /// Both revision tables are sorted, which is what makes the lookup a
    /// binary search and the iteration one order on every target (ruling 4).
    ///
    /// A generator that emitted an unsorted schema would make `value_form`
    /// miss properties silently — a binary search over unsorted data returns
    /// `Err` rather than failing — so the property is checked rather than
    /// trusted to the script that emitted the rows.
    #[test]
    fn both_revision_tables_are_sorted_and_have_no_duplicate_property() {
        for (label, table, want_schemas, want_properties) in [
            ("January 2004", xmp_schemas::PREDEFINED_2004, 11, 169),
            ("September 2005", xmp_schemas::PREDEFINED_2005, 14, 274),
        ] {
            let mut schemas = 0;
            let mut properties = 0;
            let mut previous_uri = "";
            for schema in table {
                assert!(
                    previous_uri < schema.uri,
                    "{label}: {} is out of order after {previous_uri}",
                    schema.uri
                );
                previous_uri = schema.uri;
                schemas += 1;
                let mut previous = "";
                for (name, _, _) in schema.properties {
                    assert!(
                        previous < *name,
                        "{label}: {name} in {} is out of order after {previous}",
                        schema.uri
                    );
                    previous = name;
                    properties += 1;
                }
            }
            assert_eq!(schemas, want_schemas, "{label}: schemas");
            assert_eq!(properties, want_properties, "{label}: properties");
        }
    }

    /// The two tables differ **where the two specifications differ**, and
    /// agree everywhere else.
    ///
    /// A table emitted by a script needs a check that the script's output is
    /// what the specifications say, and a count alone does not give one: two
    /// tables of the right size could still be the same table twice, or the
    /// same table shifted. So the differences the transcription found are
    /// named one by one — the three schemas September 2005 added, the two
    /// `xmp` properties it added, the one `exif` property it dropped, and the
    /// one value form it changed — and everything else is asserted to be
    /// identical, property for property.
    #[test]
    fn the_two_tables_differ_exactly_where_the_two_specifications_do() {
        use xmp_schemas::Schema;

        fn form(table: &'static [Schema], uri: &str, local: &str) -> Option<(Shape, Item)> {
            let schema = table.iter().find(|schema| schema.uri == uri)?;
            let index = schema
                .properties
                .binary_search_by(|(name, _, _)| (*name).cmp(local))
                .ok()?;
            let (_, shape, item) = schema.properties[index];
            Some((shape, item))
        }
        fn has(table: &'static [Schema], uri: &str) -> bool {
            table.iter().any(|schema| schema.uri == uri)
        }
        const OLD: &[Schema] = xmp_schemas::PREDEFINED_2004;
        const NEW: &[Schema] = xmp_schemas::PREDEFINED_2005;

        // Three whole schemas, added in June 2005 by the 2005 document's own
        // changelog: Camera Raw, the additional Exif properties, and Dynamic
        // Media.
        for uri in [
            "http://ns.adobe.com/camera-raw-settings/1.0/",
            "http://ns.adobe.com/exif/1.0/aux/",
            "http://ns.adobe.com/xmp/1.0/DynamicMedia/",
        ] {
            assert!(!has(OLD, uri), "{uri} is not in the January 2004 revision");
            assert!(has(NEW, uri), "{uri} is in the September 2005 revision");
        }

        // `xmp:Label` and `xmp:Rating`, added to the XMP Basic schema.
        const XMP: &str = "http://ns.adobe.com/xap/1.0/";
        for local in ["Label", "Rating"] {
            assert_eq!(form(OLD, XMP, local), None, "xmp:{local} in 2004");
            assert!(
                matches!(form(NEW, XMP, local), Some((Shape::One, _))),
                "xmp:{local} in 2005"
            );
        }

        // And the other direction, so this is not simply "2005 has more".
        const EXIF: &str = "http://ns.adobe.com/exif/1.0/";
        assert_eq!(form(OLD, EXIF, "MakerNote"), Some((Shape::One, Item::Text)));
        assert_eq!(form(NEW, EXIF, "MakerNote"), None);

        // The one property whose form moved.
        const PHOTOSHOP: &str = "http://ns.adobe.com/photoshop/1.0/";
        assert_eq!(
            form(OLD, PHOTOSHOP, "SupplementalCategories"),
            Some((Shape::One, Item::Text))
        );
        assert_eq!(
            form(NEW, PHOTOSHOP, "SupplementalCategories"),
            Some((Shape::Bag, Item::Text))
        );

        // Everything else agrees, and "everything else" is now the whole
        // declared value type rather than the serialised form alone. 168
        // properties are printed in both documents; **exactly two** declare a
        // different type in the two, and both are named above:
        // `photoshop:SupplementalCategories`, whose change the September 2005
        // changelog records, and `exif:GPSMeasureMode`, whose does not appear
        // in any changelog and which both pages state plainly — January 2004
        // p. 57 prints `Closed Choice of Integer` and September 2005 p. 68
        // prints `Text`.
        //
        // Only the first of the two moves a *form*, which is why the table
        // this replaced could carry one disagreement and be right about the
        // rule it ran: `Closed Choice of Integer` and `Text` are both one
        // element with text in it. Reading the value is what makes the second
        // one visible at all.
        let mut disagreements = Vec::new();
        let mut shared = 0;
        for schema in OLD {
            for (name, shape, item) in schema.properties {
                if let Some(new) = form(NEW, schema.uri, name) {
                    shared += 1;
                    if new != (*shape, *item) {
                        disagreements.push(format!("{}:{name}", schema.prefix));
                    }
                }
            }
        }
        assert_eq!(shared, 168, "properties printed in both documents");
        disagreements.sort();
        assert_eq!(
            disagreements,
            ["exif:GPSMeasureMode", "photoshop:SupplementalCategories"]
        );
    }
    // ---- the predefined schemas' membership ------------------------------

    /// The membership findings `body` makes under `part`, with `main` as the
    /// catalog packet's extension schemas.
    fn members(body: &str, part: Part, main: &Extensions) -> Vec<String> {
        let packet = packet(body);
        let current = super::super::xmp_extension::read(packet.as_bytes(), &Limits::DEFAULT);
        let mut out = Vec::new();
        let packet = XmpPacket::read(packet.as_bytes());
        judge_packet(&packet, None, &current, main, part, &mut out);
        out.into_iter()
            .map(|raw| match raw.kind {
                FindingKind::XmpPropertyUndescribed { property } => property,
                other => format!("unexpected {other:?}"),
            })
            .collect()
    }

    /// A packet describing one custom property, for use as a main package.
    fn describing(namespace: &str, name: &str) -> Extensions {
        let body = format!(
            "<rdf:Description rdf:about=\"\" \
             xmlns:pdfaExtension=\"http://www.aiim.org/pdfa/ns/extension/\" \
             xmlns:pdfaSchema=\"http://www.aiim.org/pdfa/ns/schema#\" \
             xmlns:pdfaProperty=\"http://www.aiim.org/pdfa/ns/property#\">\
             <pdfaExtension:schemas><rdf:Bag><rdf:li rdf:parseType=\"Resource\">\
             <pdfaSchema:schema>An example schema</pdfaSchema:schema>\
             <pdfaSchema:namespaceURI>{namespace}</pdfaSchema:namespaceURI>\
             <pdfaSchema:prefix>ex</pdfaSchema:prefix>\
             <pdfaSchema:property><rdf:Seq><rdf:li rdf:parseType=\"Resource\">\
             <pdfaProperty:name>{name}</pdfaProperty:name>\
             <pdfaProperty:valueType>Text</pdfaProperty:valueType>\
             <pdfaProperty:category>external</pdfaProperty:category>\
             <pdfaProperty:description>a machine</pdfaProperty:description>\
             </rdf:li></rdf:Seq></pdfaSchema:property></rdf:li></rdf:Bag>\
             </pdfaExtension:schemas></rdf:Description>"
        );
        super::super::xmp_extension::read(packet(&body).as_bytes(), &Limits::DEFAULT)
    }

    /// The **main package** term, which parts 2 and 3 have and part 1 does
    /// not.
    ///
    /// Asserted on the rule rather than on a document, because the shape being
    /// tested is a packet judged against another packet's descriptions and
    /// that is exactly the pair `judge_packet` takes. The document-level twin
    /// is `pdfa_metadata.rs`'s
    /// `only_parts_two_and_three_read_the_main_packages_descriptions`.
    #[test]
    fn the_main_package_term_belongs_to_parts_two_and_three() {
        const NS: &str = "http://example.invalid/ns/";
        let body = "<rdf:Description rdf:about=\"\" xmlns:ex=\"http://example.invalid/ns/\">\
                    <ex:Machine>M17</ex:Machine></rdf:Description>";
        let main = describing(NS, "Machine");
        let empty = Extensions::none();

        for part in [Part::Two, Part::Three] {
            assert!(members(body, part, &main).is_empty(), "{part:?}");
        }
        assert_eq!(
            members(body, Part::One, &main),
            [format!("{{{NS}}}Machine")],
            "part 1 has no main-package term"
        );
        // And with nothing describing it anywhere, every part reports it — so
        // the two silences above are the description and not the part.
        for part in [Part::One, Part::Two, Part::Three] {
            assert_eq!(
                members(body, part, &empty),
                [format!("{{{NS}}}Machine")],
                "{part:?}"
            );
        }
    }

    /// A packet's **own** description is read under every part, including the
    /// one with no main-package term.
    #[test]
    fn a_packets_own_description_is_read_under_every_part() {
        const NS: &str = "http://example.invalid/ns/";
        let body = format!(
            "<rdf:Description rdf:about=\"\" xmlns:ex=\"{NS}\">\
             <ex:Machine>M17</ex:Machine></rdf:Description>{}",
            DESCRIPTION
        );
        for part in [Part::One, Part::Two, Part::Three] {
            assert!(
                members(&body, part, &Extensions::none()).is_empty(),
                "{part:?}"
            );
        }
    }

    /// The description [`a_packets_own_description_is_read_under_every_part`]
    /// carries, as a second top-level `rdf:Description`.
    const DESCRIPTION: &str = "<rdf:Description rdf:about=\"\" \
        xmlns:pdfaExtension=\"http://www.aiim.org/pdfa/ns/extension/\" \
        xmlns:pdfaSchema=\"http://www.aiim.org/pdfa/ns/schema#\" \
        xmlns:pdfaProperty=\"http://www.aiim.org/pdfa/ns/property#\">\
        <pdfaExtension:schemas><rdf:Bag><rdf:li rdf:parseType=\"Resource\">\
        <pdfaSchema:schema>An example schema</pdfaSchema:schema>\
        <pdfaSchema:namespaceURI>http://example.invalid/ns/</pdfaSchema:namespaceURI>\
        <pdfaSchema:prefix>ex</pdfaSchema:prefix>\
        <pdfaSchema:property><rdf:Seq><rdf:li rdf:parseType=\"Resource\">\
        <pdfaProperty:name>Machine</pdfaProperty:name>\
        <pdfaProperty:valueType>Text</pdfaProperty:valueType>\
        <pdfaProperty:category>external</pdfaProperty:category>\
        <pdfaProperty:description>a machine</pdfaProperty:description>\
        </rdf:li></rdf:Seq></pdfaSchema:property></rdf:li></rdf:Bag>\
        </pdfaExtension:schemas></rdf:Description>";

    /// How a finding writes a property's name, in both directions.
    ///
    /// The preferred prefix when a predefined schema declares the namespace,
    /// and the namespace in braces when none does. The second is the one the
    /// corpus forced: `PDF_A-2b` `6-6-4-t01-fail-a` binds the prefix `pdfaid`
    /// to a namespace that is **not** the identification schema's, and a
    /// finding named by the packet's own prefix would read
    /// `pdfaid:part is described nowhere` about a schema this rule exempts.
    #[test]
    fn a_property_is_named_by_its_schema_or_by_its_namespace() {
        let known = XmpName::new("http://purl.org/dc/elements/1.1/", "title");
        assert_eq!(name_of(&known), "dc:title");

        let unknown = XmpName::new("http://www.aiim.org/pdfa/ns/id-but-not-really/", "part");
        assert_eq!(
            name_of(&unknown),
            "{http://www.aiim.org/pdfa/ns/id-but-not-really/}part"
        );
    }
}
