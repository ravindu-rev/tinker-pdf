//! PDF/A conformance (ISO 19005), read.
//!
//! The question is not "is this a PDF/A" but "**which** PDF/A does this file
//! claim to be, and which clauses of that flavour does it break". Those are
//! different questions and only the second is useful: a file that claims
//! PDF/A-2b and breaks one metadata rule is a different problem from a file
//! that claims nothing, and a validator that answers `false` to both has told
//! a caller nothing they can act on.
//!
//! So a verdict is a **list of findings**, each naming its clause and, where
//! there is one, the object it is about. Conformance is the list being empty.
//! There is no boolean that discards the list.
//!
//! # Why the flavour comes from the metadata and not from the structure
//!
//! ISO 19005 puts the claim in an XMP packet: `pdfaid:part` and, for parts 1
//! to 3, `pdfaid:conformance`. Nothing else in a PDF says which flavour it is
//! meant to be, so a validator with no claim to check against has nothing to
//! do — and saying so is the honest answer rather than picking a flavour and
//! reporting against it.
//!
//! Measured over the 4 605 files in the fetched corpora: 3 231 carry an XMP
//! packet and **2 481 declare a `pdfaid:part`** — 839 part 1, 1 075 part 2, 28
//! part 3, 516 part 4. Two do not declare any of those: one says part 9 and
//! one says part 0, neither of which exists, which is why an unknown part is a
//! *finding* rather than an absence.
//!
//! **Part 4 carries no conformance letter**, and the corpus confirms it: 1 941
//! files declare one against 2 459 that declare a part, and the difference is
//! very nearly the 516 part-4 files. So a level on a part-4 file and a missing
//! level on a part-1-to-3 file are both findings, in opposite directions.
//!
//! # What a clean verdict means
//!
//! Milestone 1 of `docs/design/pdfa.md`: the verdict types, the flavour, and
//! the rule table's shape. The rule *groups* — syntax, font, colour, XMP — are
//! milestones 2 to 5, and a clean verdict means "nothing this build checks
//! was broken" rather than "this file conforms".
//! [`Verdict::coverage`] is what says which, and it is not decoration: a
//! validator that cannot say what it did not check is a validator whose empty
//! answer cannot be read.
//!
//! # A document, judged
//!
//! What a file that says nothing of itself lacks first, with the clause that
//! asks for it:
//!
//! ```
//! # let mut builder = tinker_pdf::DocumentBuilder::new();
//! # builder.add_base_font(b"F1", b"Helvetica");
//! # builder.add_page(300.0, 200.0, |page| {
//! #     page.text(b"F1", 12.0, 20.0, 170.0, "Rates");
//! # });
//! # let document = tinker_pdf::Document::open(builder.finish())?;
//! use tinker_pdf::pdfa::{Clause, ConformanceFinding, FindingKind, Verdict};
//!
//! let verdict: Verdict = document.validate_pdfa();
//! assert!(verdict.flavour.is_none() && !verdict.found_nothing());
//! let first: &ConformanceFinding = &verdict.findings[0];
//! assert_eq!(first.kind, FindingKind::MetadataMissing);
//! assert_eq!(first.clause, Clause("6.7.2".to_owned()));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! One that was made for an archive says which part of the standard it is of:
//!
//! ```
//! # let profile = tinker_pdf::ArchivalProfile {
//! #     part: tinker_pdf::ArchivalPart::Two,
//! #     level: Some(tinker_pdf::ArchivalLevel::B),
//! #     destination_profile: tinker_pdf::SRGB_PROFILE.to_vec(),
//! #     destination_space: tinker_pdf::DeviceSpace::Rgb,
//! #     output_condition: "sRGB".to_owned(),
//! #     language: None,
//! # };
//! # let mut builder = tinker_pdf::DocumentBuilder::archival(profile);
//! # builder.set_info(b"Title", "A drawing");
//! # builder.add_page(300.0, 200.0, |page| page.fill_rect(20.0, 20.0, 100.0, 60.0, 0.4));
//! # let document = tinker_pdf::Document::open(builder.finish_archival()?)?;
//! use tinker_pdf::pdfa::{Coverage, Flavour, Level, Part};
//!
//! let verdict = document.validate_pdfa();
//! assert_eq!(verdict.flavour, Some(Flavour { part: Part::Two, level: Some(Level::B) }));
//! // Every group of rules was held to it, and all of it was read.
//! assert!(verdict.found_nothing() && verdict.coverage.is_complete());
//! assert_eq!(verdict.coverage, Coverage::IMPLEMENTED);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! A caller with many files asks the questions that cost little first, and of a
//! file that fails one of them no other:
//!
//! ```
//! # let mut builder = tinker_pdf::DocumentBuilder::new();
//! # builder.add_base_font(b"F1", b"Helvetica");
//! # builder.add_page(300.0, 200.0, |page| {
//! #     page.text(b"F1", 12.0, 20.0, 170.0, "Rates");
//! # });
//! # let document = tinker_pdf::Document::open(builder.finish())?;
//! use tinker_pdf::pdfa::{Coverage, RuleGroup};
//!
//! let groups = [
//!     (RuleGroup::Syntax, Coverage::SYNTAX),
//!     (RuleGroup::Metadata, Coverage::METADATA),
//!     (RuleGroup::Structure, Coverage::STRUCTURE),
//!     (RuleGroup::Fonts, Coverage::FONTS),
//! ];
//! let mut failing = groups.into_iter().filter(|(_, rules)| {
//!     let verdict = document.validate_pdfa_with(*rules);
//!     assert!(!verdict.coverage.is_complete());
//!     !verdict.found_nothing()
//! });
//! assert_eq!(failing.next().map(|(group, _)| group), Some(RuleGroup::Metadata));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # A flavour, by its name
//!
//! ```
//! use tinker_pdf::pdfa::{Flavour, Level, Part};
//!
//! /// What somebody means by `3b` or by `4`, where the standard has it.
//! fn flavour(name: &str) -> Option<Flavour> {
//!     let (part, level) = name.split_at_checked(1)?;
//!     let parts = [Part::One, Part::Two, Part::Three, Part::Four];
//!     let part = parts.into_iter().find(|one| Some(one.number()) == part.parse().ok())?;
//!     let levels = [Level::A, Level::B, Level::U, Level::E, Level::F];
//!     let named = |one: &Level| level.eq_ignore_ascii_case(&one.letter().to_string());
//!     let found = levels.into_iter().find(named);
//!     let is_one = match found {
//!         Some(level) => part.allows(level),
//!         None => level.is_empty() && part.level_optional(),
//!     };
//!     is_one.then_some(Flavour { part, level: found })
//! }
//!
//! assert_eq!(flavour("3b"), Some(Flavour { part: Part::Three, level: Some(Level::B) }));
//! assert_eq!(flavour("4"), Some(Flavour { part: Part::Four, level: None }));
//! // The first part has no level for text in Unicode, and none may go without one.
//! assert_eq!((flavour("1u"), flavour("1")), (None, None));
//! ```
//!
//! # What no finding does not say
//!
//! The rules that are not held to a file yet belong into a report beside its
//! findings:
//!
//! ```
//! use tinker_pdf::pdfa::{StagedRule, STAGED};
//!
//! let line = |one: &StagedRule| format!("{}: {} was not checked", one.clause, one.rule);
//! let lines: Vec<String> = STAGED.iter().map(line).collect();
//! assert!(!lines.is_empty() && lines.iter().all(|line| line.contains("was not checked")));
//! ```

use std::borrow::Cow;
use std::cell::Cell;
use std::sync::Arc;

use tinker_pdf_cos::ObjRef;
use tinker_pdf_xml::{Event, Limits, Source};

use crate::judged::{Judging, Unreached};
use crate::stats::Work;
use crate::Document;

mod annotations;
pub(crate) mod codes;
pub(crate) mod colour;
pub(crate) mod content;
pub(crate) mod fonts;
pub(crate) mod logical;
mod structure;
pub(crate) mod syntax;
mod xmp;
mod xmp_extension;
pub(crate) mod xmp_joined;
mod xmp_schemas;

/// A finding before its clause number is known.
///
/// Rules fire while the flavour is still being read — the metadata group is
/// what finds out which part the file claims, and every other group needs that
/// answer to number its clauses — so a rule names the *rule* and the clause is
/// resolved once, at the end. [`ClauseTable`] is that mapping, and it is data
/// rather than a branch inside each rule, which is what the design doc means
/// by "the mapping table is data, not duplicated rules".
pub(crate) struct Raw {
    /// Which rule fired, as a clause number per part.
    pub(crate) rule: ClauseTable,
    /// The object it is about, when there is one (ruling 10).
    pub(crate) object: Option<ObjRef>,
    /// What was wrong.
    pub(crate) kind: FindingKind,
}

impl Raw {
    /// A finding about the file rather than about an object inside it.
    pub(crate) fn file(rule: ClauseTable, kind: FindingKind) -> Raw {
        Raw {
            rule,
            object: None,
            kind,
        }
    }

    pub(crate) fn resolve(self, part: Option<Part>) -> ConformanceFinding {
        ConformanceFinding {
            clause: Clause(self.rule.of(part).to_string()),
            object: self.object,
            kind: self.kind,
        }
    }
}

/// One rule's clause number in each part that numbers it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ClauseTable {
    one: &'static str,
    two_three: &'static str,
    four: &'static str,
}

impl ClauseTable {
    /// The clause number `part` gives this rule.
    ///
    /// A file that claimed no part is numbered as part 1 would number it,
    /// which is a presentation choice rather than a validation one: the `kind`
    /// is what a caller matches on, and a finding carrying a plausible clause
    /// number beats a finding carrying none.
    fn of(self, part: Option<Part>) -> &'static str {
        match part {
            Some(Part::Two | Part::Three) => self.two_three,
            Some(Part::Four) => self.four,
            _ => self.one,
        }
    }
}

/// Every rule's clause number, per part.
///
/// The same defect is numbered differently by each part — a stream's external
/// file reference is 6.1.7 in part 1, 6.1.7.1 in parts 2 and 3 and 6.1.6 in
/// part 4 — so the number is data about the flavour being checked rather than
/// a property of the check.
pub(crate) mod clauses {
    use super::ClauseTable;

    /// The file header (6.1.2 in every part).
    pub(crate) const FILE_HEADER: ClauseTable = ClauseTable {
        one: "6.1.2",
        two_three: "6.1.2",
        four: "6.1.2",
    };

    /// The file trailer, which is also where part 4 puts its rule about the
    /// document information dictionary.
    pub(crate) const FILE_TRAILER: ClauseTable = ClauseTable {
        one: "6.1.3",
        two_three: "6.1.3",
        four: "6.1.3",
    };

    /// Encryption. Part 4 renumbers the clause that forbids it.
    pub(crate) const ENCRYPTION: ClauseTable = ClauseTable {
        one: "6.1.3",
        two_three: "6.1.3",
        four: "6.1.2",
    };

    /// The cross-reference table's own syntax: the subsection headers, the
    /// twenty-byte entries, and the `trailer` keyword a classic table ends
    /// with. Numbered 6.1.4 in every part.
    pub(crate) const CROSS_REFERENCE: ClauseTable = ClauseTable {
        one: "6.1.4",
        two_three: "6.1.4",
        four: "6.1.4",
    };

    /// Indirect objects and their framing. Parts 2 and 3 renumber it, part 4
    /// puts it back.
    pub(crate) const INDIRECT_OBJECTS: ClauseTable = ClauseTable {
        one: "6.1.8",
        two_three: "6.1.9",
        four: "6.1.8",
    };

    /// Stream objects, including the external-file keys.
    pub(crate) const STREAM_OBJECTS: ClauseTable = ClauseTable {
        one: "6.1.7",
        two_three: "6.1.7.1",
        four: "6.1.6",
    };

    /// Filters.
    pub(crate) const FILTERS: ClauseTable = ClauseTable {
        one: "6.1.10",
        two_three: "6.1.7.1",
        four: "6.1.6",
    };

    /// The permissions dictionary. Part 1 has no rule about it; the number
    /// there is the nearest file-structure clause and is never reached,
    /// because the rule does not run for part 1.
    pub(crate) const PERMISSIONS: ClauseTable = ClauseTable {
        one: "6.1.12",
        two_three: "6.1.12",
        four: "6.1.11",
    };

    /// The document catalog dictionary, which is part 4's clause for the
    /// catalog's `/Version`.
    pub(crate) const CATALOG: ClauseTable = ClauseTable {
        one: "6.1.12",
        two_three: "6.1.13",
        four: "6.1.12",
    };

    /// Embedded files.
    pub(crate) const EMBEDDED_FILES: ClauseTable = ClauseTable {
        one: "6.1.11",
        two_three: "6.8",
        four: "6.9",
    };

    /// Optional content, which part 1 forbids outright.
    pub(crate) const OPTIONAL_CONTENT: ClauseTable = ClauseTable {
        one: "6.1.13",
        two_three: "6.9",
        four: "6.10",
    };

    /// Interactive forms, which is where XFA is refused.
    pub(crate) const INTERACTIVE_FORMS: ClauseTable = ClauseTable {
        one: "6.9",
        two_three: "6.4",
        four: "6.4",
    };

    /// Actions.
    pub(crate) const ACTIONS: ClauseTable = ClauseTable {
        one: "6.6.1",
        two_three: "6.5.1",
        four: "6.6.1",
    };

    /// Trigger events, the additional-actions dictionaries.
    pub(crate) const TRIGGERS: ClauseTable = ClauseTable {
        one: "6.6.2",
        two_three: "6.5.2",
        four: "6.6.3",
    };

    /// The metadata stream itself.
    pub(crate) const METADATA: ClauseTable = ClauseTable {
        one: "6.7.2",
        two_three: "6.6.2.1",
        four: "6.7.2",
    };

    /// The XMP packet header's `bytes` and `encoding` attributes: 6.7.5 in
    /// part 1 ("XMP header"), 6.6.2.1 in parts 2 and 3, 6.7.2.1 in part 4,
    /// as veraPDF's published rules number them (6.7.5-1 and -2, 6.6.2.1-2
    /// and -3, 6.7.2.1-2 and -3).
    pub(crate) const XMP_HEADER: ClauseTable = ClauseTable {
        one: "6.7.5",
        two_three: "6.6.2.1",
        four: "6.7.2.1",
    };

    /// The predefined schemas: which properties a packet may carry, and what
    /// value type each of them declares.
    ///
    /// **One number for both halves of one sentence.** ISO 19005-1 6.7.2 and
    /// ISO 19005-2 6.6.2.3 state a single requirement — a property shall
    /// belong to a predefined schema or to an extension schema, *and* shall
    /// carry the type that schema declares — so membership and value type are
    /// numbered together because the standard numbers them together.
    ///
    /// Part 1 numbers the whole requirement 6.7.2 and gives it no sub-clause,
    /// which is why the part-1 arm here is the same number
    /// [`METADATA`] carries. Parts 2 and 3 split it out as 6.6.2.3, "Schemas",
    /// and the corpus's own directory names are the check on that. Part 4
    /// **dropped the requirement**, so no number is right for it and the rule
    /// does not run there; the `four` arm is part 1's, for a file that claims
    /// no part at all.
    pub(crate) const PREDEFINED_SCHEMAS: ClauseTable = ClauseTable {
        one: "6.7.2",
        two_three: "6.6.2.3",
        four: "6.7.2",
    };

    /// The extension schema description, which is the exception to
    /// [`PREDEFINED_SCHEMAS`].
    ///
    /// Part 1 gives it a clause of its own, 6.7.8 "Extension schemas". Parts 2
    /// and 3 split the subject in two: 6.6.2.3.2 says a property outside the
    /// predefined schemas shall be described in the packet, and 6.6.2.3.3 says
    /// what a description must carry. Every finding numbered here is about the
    /// description itself, so the parts 2 and 3 arm is 6.6.2.3.3 — the
    /// corpus's own directory names are the check, `PDF_A-1b/6.7
    /// Metadata/6.7.8 Extension schemas` against `PDF_A-2b/.../6.6.2.3.3
    /// Extension schema container schemas`. A property with no description at
    /// all is the *rule* rather than the exception and is numbered
    /// [`PREDEFINED_SCHEMAS`]. Part 4 carries no predefined-schema
    /// requirement, so it has no exception to one either.
    pub(crate) const EXTENSION_SCHEMAS: ClauseTable = ClauseTable {
        one: "6.7.8",
        two_three: "6.6.2.3.3",
        four: "6.7.8",
    };

    /// The annotation types a part admits.
    ///
    /// **Part 1 numbers annotations 6.5 where parts 2 to 4 number them 6.3**,
    /// and part 1 gives appearances no sub-clause of their own: its 6.5.3
    /// carries the dictionary requirements and the appearance requirements
    /// together, which is why [`ANNOTATION_DICTS`] and
    /// [`ANNOTATION_APPEARANCES`] share a part-1 arm. The corpus's own
    /// directory names are the check on all three.
    pub(crate) const ANNOTATION_TYPES: ClauseTable = ClauseTable {
        one: "6.5.2",
        two_three: "6.3.1",
        four: "6.3.1",
    };

    /// The annotation dictionary: its flags and its opacity.
    pub(crate) const ANNOTATION_DICTS: ClauseTable = ClauseTable {
        one: "6.5.3",
        two_three: "6.3.2",
        four: "6.3.2",
    };

    /// The annotation's appearance dictionary.
    pub(crate) const ANNOTATION_APPEARANCES: ClauseTable = ClauseTable {
        one: "6.5.3",
        two_three: "6.3.3",
        four: "6.3.3",
    };

    /// An image XObject's own entries.
    ///
    /// The three parts number it differently and the corpus's own directories
    /// are the check: part 1's `6.2 Graphics/6.2.4`, parts 2 and 3's
    /// `6.2.8 Images`, part 4's `6.2.7 Images`.
    pub(crate) const IMAGES: ClauseTable = ClauseTable {
        one: "6.2.4",
        two_three: "6.2.8",
        four: "6.2.7",
    };

    /// A form or PostScript XObject's own entries.
    ///
    /// Part 1 splits them — 6.2.5 for a form's `/OPI`, 6.2.7 for a PostScript
    /// XObject — and parts 2 to 4 put both under one `XObjects` clause. The
    /// part-1 arm is 6.2.5, which is where the `/OPI` fixtures sit; the
    /// PostScript ones are Isartor's 6.2.7 and are reported under the same
    /// heading rather than given a table of their own for one file.
    pub(crate) const XOBJECTS: ClauseTable = ClauseTable {
        one: "6.2.5",
        two_three: "6.2.9",
        four: "6.2.8",
    };

    /// The extended graphics state's transfer functions and halftones.
    pub(crate) const GRAPHICS_STATE: ClauseTable = ClauseTable {
        one: "6.2.8",
        two_three: "6.2.5",
        four: "6.2.5",
    };

    /// Annex C's implementation limits.
    pub(crate) const IMPLEMENTATION_LIMITS: ClauseTable = ClauseTable {
        one: "6.1.12",
        two_three: "6.1.13",
        four: "6.1.12",
    };

    /// Version and conformance level identification: the `pdfaid` claim.
    pub(crate) const FLAVOUR_ID: ClauseTable = ClauseTable {
        one: "6.7.11",
        two_three: "6.6.4",
        four: "6.7.3",
    };

    /// The document information dictionary's agreement with the XMP.
    pub(crate) const INFO_XMP: ClauseTable = ClauseTable {
        one: "6.7.3",
        two_three: "6.1.5",
        four: "6.1.3",
    };

    // ---- the font group (milestone 5) ------------------------------------
    //
    // Part 1 gives fonts a clause of their own at 6.3. Parts 2 to 4 moved them
    // *inside* graphics — 6.2.11 in parts 2 and 3, 6.2.10 in part 4 — so the
    // same rule is numbered three ways and the sub-clause tails line up one
    // for one under each head. The corpus's own directory names are the check
    // on this table: `PDF_A-1b/6.3 Fonts/6.3.5 Font subsets` and
    // `PDF_A-2b/6.2 Graphics/6.2.11 Fonts/6.2.11.4 Embedding` are the same
    // subject filed under two numbers.

    /// Embedding: every font program present in the file (6.3.4 / 6.2.11.4.1 /
    /// 6.2.10.4.1).
    pub(crate) const FONT_EMBEDDING: ClauseTable = ClauseTable {
        one: "6.3.4",
        two_three: "6.2.11.4.1",
        four: "6.2.10.4.1",
    };

    /// Font subsets: the six-letter tag and the descriptor's own name
    /// (6.3.5 / 6.2.11.4.2 / 6.2.10.4.1).
    pub(crate) const FONT_SUBSETS: ClauseTable = ClauseTable {
        one: "6.3.5",
        two_three: "6.2.11.4.2",
        four: "6.2.10.4.1",
    };

    /// Character encodings (6.3.7 / 6.2.11.6 / 6.2.10.6).
    pub(crate) const FONT_ENCODINGS: ClauseTable = ClauseTable {
        one: "6.3.7",
        two_three: "6.2.11.6",
        four: "6.2.10.6",
    };

    /// Unicode character maps (6.3.8 / 6.2.11.7 / 6.2.10.7).
    pub(crate) const FONT_UNICODE: ClauseTable = ClauseTable {
        one: "6.3.8",
        two_three: "6.2.11.7",
        four: "6.2.10.7",
    };

    /// Font metrics: the dictionary's widths against the program's (6.3.6 /
    /// 6.2.11.5 / 6.2.10.5).
    pub(crate) const FONT_METRICS: ClauseTable = ClauseTable {
        one: "6.3.6",
        two_three: "6.2.11.5",
        four: "6.2.10.5",
    };

    /// Composite fonts: the CIDFont dictionary (6.3.3.2 / 6.2.11.3.2 /
    /// 6.2.10.3.2).
    pub(crate) const CID_FONTS: ClauseTable = ClauseTable {
        one: "6.3.3.2",
        two_three: "6.2.11.3.2",
        four: "6.2.10.3.2",
    };

    /// Composite fonts: the CIDFont's character collection against its
    /// CMap's (6.3.3.1 / 6.2.11.3.1 / 6.2.10.3.1, as veraPDF's published
    /// rules number them).
    pub(crate) const CID_SYSTEM_INFO: ClauseTable = ClauseTable {
        one: "6.3.3.1",
        two_three: "6.2.11.3.1",
        four: "6.2.10.3.1",
    };

    /// Composite fonts: the CMap embedded, its `/WMode`, its references
    /// (6.3.3.3 / 6.2.11.3.3 / 6.2.10.3.3).
    pub(crate) const CMAPS: ClauseTable = ClauseTable {
        one: "6.3.3.3",
        two_three: "6.2.11.3.3",
        four: "6.2.10.3.3",
    };

    // ---- the colour group (milestone 5) ----------------------------------

    /// Separation and DeviceN colour spaces: colorants described, and every
    /// `/Separation` of one name the same (6.2.4.4 in parts 2 to 4; part 1
    /// states neither rule, so its arm is never reached).
    pub(crate) const SEPARATIONS: ClauseTable = ClauseTable {
        one: "6.2.3.4",
        two_three: "6.2.4.4",
        four: "6.2.4.4",
    };

    /// Content streams: the operators they may use (6.2.10 in part 1, 6.2.2
    /// in parts 2 to 4, as veraPDF's published rules number them).
    pub(crate) const CONTENT_STREAMS: ClauseTable = ClauseTable {
        one: "6.2.10",
        two_three: "6.2.2",
        four: "6.2.2",
    };

    /// The output intent (6.2.2 in part 1, 6.2.3 in parts 2 to 4).
    pub(crate) const OUTPUT_INTENT: ClauseTable = ClauseTable {
        one: "6.2.2",
        two_three: "6.2.3",
        four: "6.2.3",
    };

    /// ICCBased colour spaces (6.2.3.2 / 6.2.4.2).
    pub(crate) const ICC_SPACES: ClauseTable = ClauseTable {
        one: "6.2.3.2",
        two_three: "6.2.4.2",
        four: "6.2.4.2",
    };

    /// The uncalibrated - device - colour spaces (6.2.3.3 / 6.2.4.3).
    pub(crate) const DEVICE_SPACES: ClauseTable = ClauseTable {
        one: "6.2.3.3",
        two_three: "6.2.4.3",
        four: "6.2.4.3",
    };

    /// Rendering intents (6.2.9 in part 1, 6.2.6 in parts 2 and 3, and part
    /// 4's extended-graphics-state clause, which is where it puts them).
    pub(crate) const RENDERING_INTENTS: ClauseTable = ClauseTable {
        one: "6.2.9",
        two_three: "6.2.6",
        four: "6.2.5",
    };

    /// Transparency, which part 1 forbids outright at 6.4 and parts 2 to 4
    /// constrain at 6.2.10 and 6.2.9.
    pub(crate) const TRANSPARENCY: ClauseTable = ClauseTable {
        one: "6.4",
        two_three: "6.2.10",
        four: "6.2.9",
    };

    // ---- level A's logical structure -------------------------------------
    //
    // **Part 1 numbers logical structure 6.8 and parts 2 and 3 number it
    // 6.7**, and the corpus's own directory names are the check on every row
    // below: `PDF_A-1a/6.8 Logical structure/6.8.2 Tagged PDF/6.8.2.2 Mark
    // information dictionary` against `PDF_A-2a/6.7 Logical structure/6.7.2
    // Tagged PDF/6.7.2.2 Mark information dictionary` is one subject filed
    // under two numbers, and so is each of the three rows that follow.
    //
    // **The `four` arm of all four rows is never reached.** ISO 19005-4
    // defines no conformance level A — [`super::Part::allows`] admits only `E`
    // and `F` there — and every rule below runs only for a file that claimed
    // level A, so a part 4 file never resolves one of these numbers. The arm
    // carries part 1's for the same reason [`PERMISSIONS`] does: a table with
    // a hole in it is a table somebody has to remember is holed.

    /// The mark information dictionary: `/MarkInfo` and its `/Marked`
    /// (6.8.2.2 / 6.7.2.2).
    pub(crate) const TAGGED_PDF: ClauseTable = ClauseTable {
        one: "6.8.2.2",
        two_three: "6.7.2.2",
        four: "6.8.2.2",
    };

    /// The structure hierarchy: the catalog's `/StructTreeRoot`
    /// (6.8.3.3 / 6.7.3.3).
    pub(crate) const STRUCTURE_HIERARCHY: ClauseTable = ClauseTable {
        one: "6.8.3.3",
        two_three: "6.7.3.3",
        four: "6.8.3.3",
    };

    /// Structure types: an element's `/S` after the `/RoleMap`
    /// (6.8.3.4 / 6.7.3.4).
    pub(crate) const STRUCTURE_TYPES: ClauseTable = ClauseTable {
        one: "6.8.3.4",
        two_three: "6.7.3.4",
        four: "6.8.3.4",
    };

    /// Natural language specification: a `/Lang` entry's own spelling
    /// (6.8.4 / 6.7.4).
    pub(crate) const NATURAL_LANGUAGE: ClauseTable = ClauseTable {
        one: "6.8.4",
        two_three: "6.7.4",
        four: "6.8.4",
    };
}

/// One rule this build does not run yet, and what it is waiting for.
///
/// A staged rule is a **named refusal** rather than a silent pass.
/// [`Coverage`] says which rule *groups* ran; this says which rules inside a
/// group that did run are still missing, which is the difference between "we
/// checked and it was fine" and "we did not check". Milestone 4's ledger
/// classifies a disagreement against this list, so a ledger row claiming "a
/// known staged rule" has to name one that is actually here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StagedRule {
    /// The clause it would cite, as parts 1 to 3 number it.
    pub clause: &'static str,
    /// What the rule would check.
    pub rule: &'static str,
    /// Why it is not running.
    pub because: &'static str,
}

/// Every rule the syntax and metadata groups know they are not running.
///
/// This list is deliberately uncomfortable to read. Each entry is a place
/// where a clean verdict means less than it looks like it means, and the
/// alternative — leaving them out — is a validator whose silence cannot be
/// interpreted.
pub const STAGED: &[StagedRule] = &[
    StagedRule {
        clause: "6.6.2.3",
        rule: "the predefined schemas' value types that have no published \
               grammar, or that have one and no fixture: Rational, URI, URL, \
               GPSCoordinate, XPath, Locale, MIMEType, ProperName, AgentName, \
               RenditionClass, and a structure's own fields",
        because: "the shape of the serialisation is read against `Shape`, and \
                  the text of a value is read against `Item` for the four \
                  types the corpus exercises - Integer, Real, Boolean, Date, \
                  each against the grammar the XMP specification prints. The \
                  types above are not read: of the 468 `-fail-` fixtures under \
                  the two clause directories this rule serves, 467 are \
                  reported on without them, so there is nothing left for such \
                  a rule to catch. A grammar written against no test is a \
                  guess, and a guess that is too strict reports conforming \
                  files - which is the one direction this rule group may not \
                  move",
    },
    StagedRule {
        clause: "6.6.2.1",
        rule: "the `bytes` and `encoding` attributes of the header of an XMP \
               packet in a metadata stream that is neither the catalog's nor \
               a page's - a font's, an image's, a form XObject's",
        because: "the rule runs over the two packets this group already reads: \
                  the catalog's and every page's. A metadata stream attached \
                  anywhere else is a packet this group does not open, and \
                  finding every one of them is an object-graph walk over every \
                  stream's /Metadata that the metadata group, keyed to the XML \
                  parser, does not make",
    },
    StagedRule {
        clause: "6.7.2",
        rule: "part 1: a `/Filter` on a metadata stream other than the \
               catalog's - a font's, an image's, a page's",
        because: "the two statements of the rule in hand disagree about its \
                  scope. veraPDF's published profile (070d39f) judges the \
                  catalog's metadata stream only; its older wiki statement \
                  (109b482) tests every metadata stream, and its working \
                  group's note says the clause requires all of them \
                  unfiltered. The catalog's is judged; the wider reading is \
                  the stricter one, and until the corpus measures it a rule \
                  read that way could report conforming files",
    },
    StagedRule {
        clause: "6.7.8",
        rule: "an extension schema's custom value types: whether a value type \
               a property names is described, and whether a type with fields \
               is used where a simple value is declared",
        because: "the description's own required entries are checked and the \
                  membership rule reads the properties it describes. What is \
                  not checked is the second hop - `pdfaProperty:valueType` \
                  naming a type, and that type being either one XMP defines or \
                  one `pdfaSchema:valueType` describes. The names are not what \
                  is missing: both revisions this build transcribes its \
                  predefined property tables from print them (January 2004's \
                  \"Property Value Types\" from p. 62, September 2005's from \
                  p. 73), and the transcription is work not yet done. What no \
                  source in hand states is how a declared type string is \
                  matched against that list - the array forms and their \
                  letter case, the Choice forms, a structure type's prefix - \
                  which veraPDF's published rule 6.7.8-9 leaves to an \
                  `isValueTypeDefined` it does not define, and a matcher \
                  guessed too strict reports conforming files. Four Isartor \
                  fixtures turn on it",
    },
    StagedRule {
        clause: "6.1.6",
        rule: "string objects: hexadecimal strings with an odd digit count or \
               a non-hexadecimal character",
        because: "the lexer normalises both away before a rule could see them; \
                  catching it needs a second pass over the raw bytes of every \
                  string, which is a lexer change rather than a rule",
    },
    StagedRule {
        clause: "6.1.8",
        rule: "indirect objects: the EOL markers around obj, endobj, \
                stream and endstream",
        because: "the parser has consumed the whitespace by the time an object \
                   exists to have a rule applied to it. The object's header is \
                   checked now, since the structure group reports the strict \
                   validator holding every cross-reference entry to the byte it \
                   names; what is left is the whitespace around it",
    },
    StagedRule {
        clause: "6.1.12",
        rule: "implementation limits: string length, name length, integer and \
               real magnitude, dictionary size, nesting depth",
        because: "the limits differ per part and several of them are `should` \
                  rather than `shall`; a rule guessed at the wrong side of \
                  that line reports conforming files as broken",
    },
    StagedRule {
        clause: "6.5.2",
        rule: "trigger events for part 4",
        because: "ISO 19005-4 6.6.3 permits some additional-action entries and \
                  forbids others rather than forbidding the entry, and this \
                  build has not read that list closely enough to enforce it",
    },
    StagedRule {
        clause: "6.8",
        rule: "part 2: an embedded file must itself be PDF/A",
        because: "it needs a recursive validation of the attachment, which is \
                  a validator calling itself on untrusted bytes and wants its \
                  own depth bound before it exists",
    },
    StagedRule {
        clause: "6.1.5",
        rule: "parts 2 and 3: the document information dictionary's agreement                with the XMP packet",
        because: "ISO 19005-1 6.7.3 states the requirement plainly and the rule                   runs there. Whether ISO 19005-2 kept it when it moved the                   subject from clause 6.7 to clause 6.1 could not be                   established from the clause text available here, and running                   it on an uncertain reading reports conforming files as broken",
    },
    StagedRule {
        clause: "6.6.1",
        rule: "part 4 level E: the forbidden-action list",
        because: "PDF/A-4e is the engineering level and exists to permit 3D                   artwork and rich media that the other levels forbid. How far                   that relaxation reaches into the action list is not                   established here, so the prohibition does not run for level E                   rather than running on a guess",
    },
    StagedRule {
        clause: "6.1.10",
        rule: "the LZWDecode filter inside an inline image",
        because: "an inline image's dictionary lives inside a content stream,                   and opening one is the interpreter's job rather than this                   group's — the rule covers every filter reachable from the                   cross-reference table and no filter that is not",
    },
    StagedRule {
        clause: "6.2.2",
        rule: "the destination profile's own conformance past its header: \
               whether its tag table, its required tags and their types are \
               a well-formed profile of the ICC revision its version names \
               (the version, the device class and the data colour space are \
               read from the header and run)",
        because: "tinker-pdf-color's icc::Profile::parse is a transform \
                  builder, not a validator. It refuses a profile it cannot \
                  build a transform from - a printer profile larger than the \
                  2 MiB it reads, for one, which a 33-point grid over four \
                  inks makes - and such a profile conforms to ICC.1 perfectly \
                  well. Reporting every one of them would report conforming \
                  files, so a profile this build cannot read leaves the \
                  intent's colour space unknown and the rules that need it \
                  do not fire",
    },
    StagedRule {
        clause: "6.2.4",
        rule: "images: the /Interpolate prohibition, /Alternates, /OPI, the \
               JPEG2000 constraints parts 2 to 4 add, and under part 1 an \
               image that PDF 1.4 does not have: one behind /JPXDecode, or of \
               sixteen bits a component",
        because: "an image's colour space is judged with every other colour \
                  space. These are separate prohibitions on the image \
                  dictionary, and the JPEG2000 half needs the codestream's \
                  own header rather than the PDF's. Part 1 takes its images \
                  from the PDF Reference it is written over, whose version \
                  has neither the filter nor the depth, and how it means a \
                  file that uses something later than that version is not \
                  established from the clause text available",
    },
    StagedRule {
        clause: "6.2.5",
        rule: "form and reference XObjects: /Ref, PostScript XObjects, /OPI, \
               and the /Subtype2 that makes a reference XObject one",
        because: "prohibitions on an XObject dictionary rather than on a \
                  colour, filed under the graphics clause because that is \
                  where the standard files them. Not written",
    },
    StagedRule {
        clause: "6.2.8",
        rule: "the extended graphics state beyond transparency: /TR, /TR2, \
               /HTP and the halftone constraints",
        because: "the transparency keys of an /ExtGState are read for part 1 \
                  and the rendering intent for every part. The transfer \
                  function and halftone prohibitions are a separate list this \
                  build has not established from the clause text available",
    },
    StagedRule {
        clause: "6.2.10",
        rule: "content streams: a stream that names a resource has an \
               explicitly associated /Resources dictionary (parts 2 to 4, \
               6.2.2)",
        because: "the operator half runs: an operator outside ISO 32000's \
                  Table A.1 is a finding whatever its operands, which a \
                  tokenizer decides. Whether a form or an appearance stream \
                  that names a font or an image is relying on resources it \
                  inherited is a question about which dictionary was in scope \
                  where, and the walk resolves an inherited dictionary without \
                  recording that it did",
    },
    StagedRule {
        clause: "6.4",
        rule: "transparency in parts 2 to 4: the blending colour space a \
               group declares, isolation and knockout, and the soft masks \
               those parts permit",
        because: "part 1 forbids transparency outright and that rule runs. \
                  Parts 2 to 4 permit it and constrain it, and the \
                  constraints are about what a group composites in rather \
                  than about whether it exists - the same reading of 11.6.6 \
                  this group already uses to excuse a device colour space, \
                  turned into a rule, which is a larger step than reusing it",
    },
    StagedRule {
        clause: "6.3.6",
        rule: "font metrics where the glyph is not one the font maps the \
               code to by index: a Type 1 program, and a code a reader \
               reaches only by 9.6.6.4's closing guess",
        because: "a TrueType or CFF program's advance is judged now, for every \
                  drawn code, through the glyph the renderer and the subsetter \
                  themselves select (PageResources::selection) - a symbolic \
                  face through its (3, 0) subtable, a composite one through \
                  /CIDToGIDMap. A Type 1 program addresses its charstrings by \
                  name through its own encoding vector, which that selection \
                  does not answer as an index, and a glyph reached by guess is \
                  not one the font stated: a width compared against it would \
                  report conforming files whenever two readers guess apart",
    },
    StagedRule {
        clause: "6.3.3",
        rule: "composite fonts: a predefined CMap's character collection \
               against the CIDFont's /CIDSystemInfo, in the parts that let a \
               file use one unembedded",
        because: "the rest of the CMap clauses run: a CMap embedded unless the \
                  part admits its name (only Identity-H and Identity-V under \
                  part 1, Table 118's sixty-one under parts 2 to 4, the names \
                  carried as validation data independent of any feature), an \
                  embedded CMap's /WMode against its program, a reference off \
                  the list, and an embedded CMap's collection against the \
                  CIDFont's. A predefined CMap's own collection is in its \
                  table, which this build carries behind the cmap-predefined \
                  feature, and a conformance verdict that depended on a cargo \
                  feature would not be a verdict",
    },
    StagedRule {
        clause: "6.3.2",
        rule: "font types: which of ISO 32000's font subtypes each part \
               admits, and part 4's prohibition on Type 3",
        because: "part 1 admits Type 3 and part 4 does not, and the clause \
                  that says so also carries the conditions under which each \
                  of the others is admitted. This build checks what a font \
                  carries rather than whether its kind is on the list",
    },
    StagedRule {
        clause: "6.3.8",
        rule: "Unicode character maps: whether the glyph names an /Encoding \
               dictionary's /Differences array introduces are on the Adobe \
               Glyph List, and whether the page drew one that is not",
        because: "the corpus settles this one rather than the clause text: \
                  6-3-8-t01-fail-b.pdf and 6-3-8-t01-pass-e.pdf carry the same \
                  two Type 1 fonts, the same /Encoding dictionary and no \
                  /ToUnicode on either, and are annotated fail and pass. What \
                  separates them is not in the font dictionary at all, so no \
                  rule over font dictionaries can find it — it needs the \
                  glyphs the content stream drew, read against the glyph \
                  list. The half that *is* in the dictionary runs",
    },
    StagedRule {
        clause: "6.3.9",
        rule: "the .notdef glyph, and /ActualText where a mapping is absent",
        because: "both are about what a content stream draws rather than \
                  about what a font dictionary carries, and finding out what \
                  is drawn is the interpreter's job rather than this group's",
    },
    StagedRule {
        clause: "6.1.4",
        rule: "what is left of the cross-reference table's own syntax: \
                subsection header spacing, the prohibition on a \
                cross-reference stream in a part 1 file, and \
                hybrid-reference files",
        because: "the structure group joined the strict validator, so the \
                   per-section bytes are read now and the twenty-byte entry, the \
                   subsection header and the trailer keyword are rules that run. \
                   These three are not among them: the first is a spelling the \
                   strict tier tolerates, and the other two are about which kind \
                   of table a part permits rather than about how one is written",
    },
    StagedRule {
        clause: "6.1.7",
        rule: "stream objects: the EOL after the stream keyword and the \
                endstream keyword's own EOL",
        because: "Length against the actual byte count is a rule now: the \
                   structure group reports the strict validator's \
                   StreamLengthNotExact under this clause, and part 4's row in \
                   the ledger closed on it. The two EOL markers are still the \
                   parser's, consumed by the time a stream object exists",
    },
    StagedRule {
        clause: "6.1.9",
        rule: "inline image dictionaries",
        because: "an inline image lives inside a content stream, and \
                   opening one is the interpreter's job rather than this \
                   group's. Every filter reachable from the cross- \
                   reference table is checked; no filter that is not",
    },
    StagedRule {
        clause: "6.1.12",
        rule: "the contents of a permissions dictionary: what the DocMDP \
                transform inside Perms says",
        because: "this build checks which keys Perms carries, which is \
                   the clause's first sentence, and not what the \
                   signature reference dictionary under DocMDP permits",
    },
    StagedRule {
        clause: "6.3.1",
        rule: "annotations: the two requirements no fixture exercises - a \
               /Popup's /Parent back-reference, and the /AS that says which \
               state a sub-dictionary appearance is showing",
        because: "the rest of the clause runs. What is left is what the \
                  conformance suite does not test anywhere, under any part, so a \
                  rule for it would be this build's reading of the clause text \
                  held to nothing. The suite tests the subtypes, the flag word, \
                  the opacity and the appearance dictionary, and those run",
    },
    StagedRule {
        clause: "6.3.2",
        rule: "an annotation's own /C and /IC against the output intent, \
               outside part 1",
        because: "the four fixtures that test it are Isartor's, under ISO \
                  19005-1 6.5.3, and the rule runs there. No later part has a \
                  counterpart, and running it on part 4 anyway reported \
                  6-3-3-t01-pass-d: a Projection annotation carrying /C [1 0 0] \
                  in a file with no output intent at all, annotated pass. What \
                  ISO 19005-4 does with an annotation's own colour is not what \
                  part 1 does, and this build has not established what it is",
    },
    StagedRule {
        clause: "6.9",
        rule: "a widget annotation's /A in parts 2 to 4",
        because: "the appearance half of this row landed with the annotation \
                  group and its four part 1 fixtures now agree. What is left is \
                  one requirement the forms clause makes and the action rules do \
                  not: 6-4-1-t01-fail-a says in its own words that a widget \
                  annotation dictionary contains the A key, which is a forms rule \
                  rather than an annotation one and belongs to that ledger class",
    },
    StagedRule {
        clause: "6.6.3",
        rule: "part 4's trigger events",
        because: "ISO 19005-4 6.6.3 permits some additional-action \
                   entries and forbids others rather than forbidding the \
                   entry. The same refusal as the 6.5.2 row, under part \
                   4's clause number",
    },
    StagedRule {
        clause: "6.7.4",
        rule: "level A's natural language specification where the /Lang is \
                inside a marked-content property list rather than on the \
                catalog or a structure element",
        because: "the rest of level A landed: /MarkInfo, the structure tree \
                   root, the structure types after the role map, and every \
                   /Lang the object graph carries are rules that run, and 19 \
                   of the 21 logical-structure fixtures agree now. These two \
                   - 6-8-4-t01-fail-c and 6-7-4-t01-fail-c, one per numbering \
                   - write `/Span <</Lang <feff0430043d002d04210410>>> BDC` in \
                   a page's content stream and nowhere else. Reading that \
                   needs pdfa::content's walk, which is the machinery the font \
                   and colour groups reach for, and this group is keyed to the \
                   object graph: making it a third consumer changes what \
                   Coverage::STRUCTURE costs, which is a decision for the \
                   design doc's laziness section rather than for a rule",
    },
    StagedRule {
        clause: "6.2.11.7.3",
        rule: "level A's Unicode rule: a character mapped into a Private Use \
                Area needs an /ActualText for that character",
        because: "the ten fixtures say `for this character` and mean it - \
                   `-fail-b` and `-fail-c` carry an /ActualText for a \
                   different character in the same run, and `-pass-c` carries \
                   one for a sequence the character is part of. Deciding that \
                   needs the code-to-glyph mapping of every code a Tj drew and \
                   the marked-content sequence it was drawn inside, which is \
                   the interpreter rather than a tokenizer. Five fixtures are \
                   annotated fail and this build reports nothing about them",
    },
    StagedRule {
        clause: "6.7.11",
        rule: "version identification beyond the part, level and \
                revision: whether the packet's pdfaid schema is described \
                where the part requires a description",
        because: "this build reads the claim and checks it against the \
                   part's own table of levels. What it does not do is \
                   check the claim against the schema description the \
                   packet is supposed to carry for it",
    },
    StagedRule {
        clause: "6.8",
        rule: "embedded files: the AF back-reference from a document, \
                page or annotation to the file specification, and the \
                MIME type an embedded file stream declares",
        because: "this build checks the keys a file specification must \
                   carry. The reference to it from elsewhere in the \
                   document, and whether the attachment is itself PDF/A, \
                   are separate walks",
    },
    StagedRule {
        clause: "6.10",
        rule: "optional content configuration: the entries a part 2-to-4 \
                file's OCProperties may carry",
        because: "part 1 forbids optional content outright and that rule \
                   runs. The parts that permit it constrain the \
                   configuration dictionary, which is a rule about D and \
                   AS this build has not written",
    },
    StagedRule {
        clause: "6.11",
        rule: "alternate presentations and page transitions",
        because: "two fixtures and no rule. The clause is short and the \
                   rule is simply not written, which is a gap rather than \
                   a difficulty",
    },
    StagedRule {
        clause: "6.12",
        rule: "the document requirements dictionary",
        because: "one fixture and no rule. The same gap as the 6.11 row, \
                   and the same honest answer",
    },
    StagedRule {
        clause: "6.9",
        rule: "part 1's interactive form rules, and part 4's embedded \
                files",
        because: "part 1's 6.9 needs the appearance and font machinery \
                   its fixtures turn on, and part 4's 6.9 is the \
                   embedded-file row under part 4's clause number",
    },
];

/// Which machinery a reach is for.
///
/// Public because the counter that records reaches is what makes the design
/// doc's laziness requirement a property rather than a comment, and a private
/// enum whose variants nothing constructs is a dead-code warning rather than a
/// guard.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RuleGroup {
    /// The XMP pull parser.
    Metadata,
    /// The COS document, which every group has.
    Syntax,
    /// A second parse of the whole file with the leniency ladder off, and the
    /// bounded walk of the logical structure tree level A is about.
    ///
    /// Two walks under one name because both are *the file's structure judged
    /// a second time*: one over the bytes the reader already normalised away,
    /// one over a `/K` graph a rule engine keyed to dictionaries would have to
    /// re-derive. Neither is paid for by a syntax-only sweep, which is what
    /// the flag is for.
    Structure,
    /// `tinker-pdf-font`.
    Fonts,
    /// `tinker-pdf-color`.
    Colour,
}

/// The machinery a rule group may reach for, built lazily per group.
///
/// The design doc's requirement is that a syntax-only sweep over 2 907 files
/// "never parses a font program it does not need". That is a property of the
/// code rather than of a comment, so it is **counted**: every reach past the
/// COS document goes through [`Machinery::reach`], which records the ask
/// whether or not it yields anything, and a syntax-only validation of a
/// document that embeds a font must leave the font and colour counters at
/// zero.
///
/// The counter is not vacuous. The metadata group reaches for the XML parser
/// on every packet, so the mechanism is exercised on nearly every document in
/// the corpus, and the unit tests assert both directions: the metadata reach
/// happens and the font reach does not.
#[derive(Debug, Default)]
pub(crate) struct Machinery {
    groups: Coverage,
    metadata: Cell<u32>,
    fonts: Cell<u32>,
    colour: Cell<u32>,
    structure: Cell<u32>,
}

impl Machinery {
    /// Machinery for the groups `groups` asks for, with every counter at zero.
    ///
    /// `pub(crate)` because the PDF/UA validator counts its reaches with the
    /// same instrument (`docs/design/pdfua.md`, "the kernel shared"), and a
    /// second counter would be a second claim about laziness nobody checks.
    pub(crate) fn new(groups: Coverage) -> Machinery {
        Machinery {
            groups,
            ..Machinery::default()
        }
    }

    /// Records a reach for `group`'s machinery and says whether it is there.
    ///
    /// A rule calls this *before* building anything, so a rule in a group that
    /// was not asked for costs the ask and nothing else.
    pub(crate) fn reach(&self, group: RuleGroup) -> bool {
        let (counter, enabled) = match group {
            RuleGroup::Metadata => (&self.metadata, self.groups.metadata),
            RuleGroup::Syntax => return self.groups.syntax,
            RuleGroup::Structure => (&self.structure, self.groups.structure),
            RuleGroup::Fonts => (&self.fonts, self.groups.fonts),
            RuleGroup::Colour => (&self.colour, self.groups.colour),
        };
        counter.set(counter.get().saturating_add(1));
        enabled
    }

    /// How many times each group's machinery was reached for.
    pub(crate) fn reaches(&self) -> (u32, u32, u32) {
        (self.metadata.get(), self.fonts.get(), self.colour.get())
    }
}

/// Which part of ISO 19005 a file claims.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Part {
    /// ISO 19005-1, on PDF 1.4.
    One,
    /// ISO 19005-2, on PDF 1.7.
    Two,
    /// ISO 19005-3, which is part 2 plus arbitrary embedded files.
    Three,
    /// ISO 19005-4, on PDF 2.0. It has no conformance levels.
    Four,
}

impl Part {
    /// The `pdfaid:part` value.
    #[must_use]
    pub fn number(self) -> u8 {
        match self {
            Part::One => 1,
            Part::Two => 2,
            Part::Three => 3,
            Part::Four => 4,
        }
    }

    pub(crate) fn from_number(value: i64) -> Option<Part> {
        match value {
            1 => Some(Part::One),
            2 => Some(Part::Two),
            3 => Some(Part::Three),
            4 => Some(Part::Four),
            _ => None,
        }
    }

    /// Whether this part defines the level.
    ///
    /// Parts 1 to 3 have the accessibility and basic levels, parts 2 and 3 add
    /// Unicode, and **part 4 has its own two**: `E` for engineering and `F`
    /// for embedded files. Part 4 is also the only one where declaring no
    /// level at all is correct — plain PDF/A-4 is a flavour.
    ///
    /// This table was wrong when it was written. It said part 4 had no levels,
    /// on a reading of the part's name rather than of its clauses, and the
    /// corpus census disagreed immediately: 16 files declare `E` and 10
    /// declare `F`, in directories the veraPDF suite calls `PDF_A-4e` and
    /// `PDF_A-4f`.
    #[must_use]
    pub fn allows(self, level: Level) -> bool {
        matches!(
            (self, level),
            (Part::One, Level::A | Level::B)
                | (Part::Two | Part::Three, Level::A | Level::B | Level::U)
                | (Part::Four, Level::E | Level::F)
        )
    }

    /// Whether omitting the level is correct for this part.
    #[must_use]
    pub fn level_optional(self) -> bool {
        self == Part::Four
    }
}

/// The conformance level, for the parts that have one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Level {
    /// Accessible: level B plus a tagged structure tree and Unicode mapping.
    A,
    /// Basic: the file renders the same way everywhere.
    B,
    /// Unicode: level B plus every glyph mapped to Unicode. Parts 2 and 3.
    U,
    /// Engineering: part 4 only, permitting 3D and rich media.
    E,
    /// Embedded files: part 4 only, permitting arbitrary attachments.
    F,
}

impl Level {
    /// The `pdfaid:conformance` letter.
    #[must_use]
    pub fn letter(self) -> char {
        match self {
            Level::A => 'A',
            Level::B => 'B',
            Level::U => 'U',
            Level::E => 'E',
            Level::F => 'F',
        }
    }

    fn from_letter(text: &str) -> Option<Level> {
        match text.trim() {
            "A" | "a" => Some(Level::A),
            "B" | "b" => Some(Level::B),
            "U" | "u" => Some(Level::U),
            "E" | "e" => Some(Level::E),
            "F" | "f" => Some(Level::F),
            _ => None,
        }
    }
}

/// What a file claims to be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Flavour {
    /// The part.
    pub part: Part,
    /// The level, absent for part 4 and for a part 1-to-3 file that omitted
    /// it — [`FindingKind::LevelMissing`] is what distinguishes the two.
    pub level: Option<Level>,
}

impl core::fmt::Display for Flavour {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self.level {
            Some(level) => write!(f, "PDF/A-{}{}", self.part.number(), level.letter()),
            None => write!(f, "PDF/A-{}", self.part.number()),
        }
    }
}

/// The clause a finding is about.
///
/// A string rather than an enum because the clause numbering differs between
/// parts for the same rule — a file-structure rule is 6.1.x in parts 1 to 3
/// and elsewhere in part 4 — so the number is data about the flavour being
/// checked rather than a variant of the check.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Clause(pub String);

impl core::fmt::Display for Clause {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.0)
    }
}

/// What was wrong.
///
/// Closed, like `WarningKind`: a caller can match every variant and a new one
/// is a compile error where it is handled rather than a string nobody reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FindingKind {
    /// No XMP packet at all, so there is no claim to check.
    MetadataMissing,
    /// An XMP packet with no `pdfaid:part`.
    NoFlavourClaimed,
    /// `pdfaid:part` names a part ISO 19005 does not define.
    PartUnknown {
        /// What the file said.
        declared: String,
    },
    /// `pdfaid:conformance` names a letter the part does not define.
    LevelUnknown {
        /// What the file said.
        declared: String,
    },
    /// A part 1-to-3 file with no conformance level.
    LevelMissing,
    /// A part 4 file with no `pdfaid:rev`.
    ///
    /// ISO 19005-4 identifies its amendment by a four-digit year alongside the
    /// part, which parts 1 to 3 have no equivalent of. A part 4 file without
    /// one has not said which PDF/A-4 it is.
    RevisionMissing,
    /// A `pdfaid:rev` that is not the four-digit year the part asks for.
    RevisionMalformed {
        /// What the file said.
        declared: String,
    },
    /// A conformance level that exists, on a part that does not define it —
    /// `U` on part 1, or `B` on part 4.
    LevelNotInPart {
        /// What the file said.
        declared: String,
    },
    /// The XMP packet is there and will not parse.
    MetadataUnreadable,
    /// A property in a predefined XMP schema, written with a value of a
    /// different type from the one that schema declares (ISO 19005-1 6.7.2,
    /// ISO 19005-2 6.6.2.3).
    ///
    /// The finding is about the *shape* of the serialisation — a string where
    /// a structure is declared, an `rdf:Bag` where an `rdf:Seq` is — because
    /// that is what can be judged without reading the value. What the text of
    /// the value itself says is [`FindingKind::XmpValueNotOfDeclaredType`]. A
    /// property no predefined schema of the cited revision names is reported
    /// by [`FindingKind::XmpPropertyUndescribed`] instead, because there is no
    /// declared type there for it to disagree with.
    XmpValueTypeMismatch {
        /// The property, written with its schema's preferred prefix.
        property: String,
        /// The form the schema declares.
        expected: &'static str,
        /// The form the packet used.
        found: &'static str,
    },
    /// A property in a predefined XMP schema whose value is serialised in the
    /// declared shape, but whose *text* is not an instance of the declared
    /// value type (ISO 19005-1 6.7.2, ISO 19005-2 6.6.2.3).
    ///
    /// The other half of [`FindingKind::XmpValueTypeMismatch`], and a separate
    /// kind because it is answered from different input: the shape is settled
    /// by the element names, and this is settled by reading the characters
    /// against the grammar the XMP specification prints for the type. Only the
    /// types that have such a grammar and that the corpus exercises are read —
    /// `xmp_schemas::Item::judged` is the list, and says what is left alone
    /// and why.
    XmpValueNotOfDeclaredType {
        /// The property, written with its schema's preferred prefix.
        property: String,
        /// The value type the schema declares, in the specification's word.
        expected: &'static str,
        /// The text the packet wrote, as written but for surrounding
        /// whitespace.
        found: String,
    },
    /// A top-level XMP property belonging to no predefined schema of the
    /// revision the part cites, and described by no extension schema the
    /// packet carries (ISO 19005-1 6.7.2, ISO 19005-2 6.6.2.3.1).
    ///
    /// The membership half of the sentence
    /// [`FindingKind::XmpValueTypeMismatch`] checks the other half of. Two
    /// kinds rather than one, because they are different defects: a property
    /// written in the wrong form is a producer misusing a schema everybody
    /// agrees on, and this is a producer using a schema the file never says
    /// what is in.
    XmpPropertyUndescribed {
        /// The property as a reader would write it. The preferred prefix of
        /// the schema that declares it where there is one, the prefix the
        /// packet itself bound where there is not, and the namespace in
        /// braces where the packet bound none.
        property: String,
    },
    /// A PDF/A extension schema written with a namespace prefix other than
    /// the one ISO 19005 fixes for it (ISO 19005-1 6.7.8, ISO 19005-2
    /// 6.6.2.3.3).
    ///
    /// The five prefixes are `pdfaExtension`, `pdfaSchema`, `pdfaProperty`,
    /// `pdfaType` and `pdfaField`, and the requirement is about the spelling
    /// rather than about the namespace: every corpus fixture for it binds the
    /// wrong prefix to the right namespace URI.
    XmpExtensionPrefix {
        /// The prefix the standard fixes.
        expected: &'static str,
        /// The prefix the packet wrote, empty where it bound none.
        found: String,
    },
    /// An entry a PDF/A extension schema description must carry and does not
    /// (ISO 19005-1 6.7.8, ISO 19005-2 6.6.2.3.3).
    XmpExtensionEntryMissing {
        /// The entry, qualified as the standard writes it:
        /// `pdfaSchema:namespaceURI`.
        entry: String,
    },
    /// An annotation whose subtype the part's reference specification does
    /// not define at all (ISO 19005-1 6.5.2, ISO 19005-2 6.3.1).
    ///
    /// Separate from [`FindingKind::AnnotationTypeForbidden`] because the two
    /// are different defects: a standard type the part excludes is a producer
    /// using a feature archiving forbids, and a type nobody defines is a
    /// producer inventing one. The corpus's own fixtures name them
    /// differently too.
    AnnotationTypeNonStandard {
        /// The `/Subtype` as written, empty where there was none.
        subtype: String,
    },
    /// An annotation of a standard type the part excludes (ISO 19005-1 6.5.2,
    /// ISO 19005-2 6.3.1, ISO 19005-4 6.3.1).
    AnnotationTypeForbidden {
        /// The `/Subtype` as written.
        subtype: String,
    },
    /// A part 4 level E `3D` annotation whose artwork stream is neither U3D
    /// nor PRC (ISO 19005-4 6.3.1).
    ThreeDArtworkFormat {
        /// The artwork stream's `/Subtype` as written, empty where there was
        /// none.
        declared: String,
    },
    /// An annotation dictionary with no `/F` at all (ISO 19005-1 6.5.3, ISO
    /// 19005-2 6.3.2).
    ///
    /// A `Popup` is exempt and reports nothing: the conformance suite
    /// annotates a popup with no `/F` as conforming, under two parts.
    AnnotationFlagsMissing,
    /// An annotation flag that must be set and is not, or must be clear and
    /// is not (ISO 19005-1 6.5.3, ISO 19005-2 6.3.2).
    AnnotationFlag {
        /// The flag's name in ISO 32000-1 table 165.
        flag: &'static str,
        /// How the file had it.
        set: bool,
    },
    /// An annotation whose `/CA` is not 1.0 (ISO 19005-1 6.5.3, ISO 19005-2
    /// 6.3.2).
    ///
    /// The value is deliberately not carried: `FindingKind` derives `Eq` so a
    /// caller can match and compare findings, and an `f64` in it would give
    /// that up for a number the clause makes binary anyway.
    AnnotationNotOpaque,
    /// An annotation that needs an appearance stream and has none, or whose
    /// `/AP` has no `/N` (ISO 19005-1 6.5.3, ISO 19005-2 6.3.3).
    AnnotationAppearanceMissing,
    /// An `/AP` carrying a key other than `/N` (ISO 19005-1 6.5.3, ISO
    /// 19005-2 6.3.3).
    ///
    /// A down or rollover appearance is a second appearance, and which of them
    /// a reader shows is the reader's decision rather than the file's.
    AnnotationAppearanceExtraState {
        /// The key that should not be there.
        key: String,
    },
    /// An `/AP` whose `/N` is not a stream, on an annotation whose `/N` should
    /// be one (ISO 19005-1 6.5.3, ISO 19005-2 6.3.3).
    AnnotationAppearanceNotAStream,
    /// A push-button widget whose `/N` is a stream rather than the
    /// sub-dictionary of states `/AS` selects from (ISO 19005-2 6.3.3).
    AnnotationAppearanceNotStates,
    /// A page that blends states no blending colour space, in a file that
    /// also names no destination (ISO 19005-2 6.2.10, ISO 19005-4 6.2.9).
    ///
    /// Both halves, because either alone is ordinary: a real file carries an
    /// output intent, and most transparent pages carry no `/Group`. Together
    /// they are a page whose composited colours nobody can reproduce.
    BlendingSpaceMissing,
    /// A page whose blending colour space is a device one, in a file that
    /// names no destination.
    BlendingSpaceWithoutOutputIntent {
        /// The space the page's transparency group declared.
        space: String,
    },
    /// A page whose blending colour space is a device one the output intent's
    /// profile cannot reproduce.
    BlendingSpaceNotInOutputIntent {
        /// The space the page's transparency group declared.
        space: String,
        /// The destination profile's own colour space.
        profile: String,
    },
    /// An image or form XObject naming content held outside the file:
    /// `/OPI`, or an image's `/Alternates` (ISO 19005-1 6.2.4, 6.2.5).
    ///
    /// The key is carried because the two are different things to fix, and a
    /// caller reading a list of findings should not have to guess which.
    ExternalContentForbidden {
        /// The entry that should not be there.
        key: String,
    },
    /// A PostScript XObject, by `/Subtype /PS` or by the `/Subtype2` that
    /// makes a form one (ISO 19005-1 6.2.7; under PDF/X, AN 2.26).
    PostScriptXObjectForbidden,
    /// An image asking to be smoothed on the way up (ISO 19005-1 6.2.4).
    ImageInterpolated,
    /// A transfer function in an extended graphics state (ISO 19005-1 6.2.8).
    TransferFunctionForbidden {
        /// `TR` or `TR2`.
        key: String,
    },
    /// One of Annex C's implementation limits, exceeded (ISO 19005-1 6.1.12,
    /// ISO 19005-2 6.1.13).
    ///
    /// The limit is named rather than enumerated because the list is Annex C's
    /// and not this build's, and a caller reading "the length of a name" knows
    /// what to look for without a table.
    LimitExceeded {
        /// Which limit, in words.
        limit: &'static str,
        /// What the file measured.
        measured: u64,
    },
    /// The document is encrypted. Every part of ISO 19005 forbids it: a file
    /// nobody can open without a key is not archival. So does every PDF/X
    /// level this build validates (AN 2.11).
    Encrypted,

    // ---- the syntax group (milestone 2) ----------------------------------
    //
    // Each of these cites the ISO 19005 clause it comes from in
    // `pdfa/syntax.rs`, beside the reading of that clause it implements.
    /// No `%PDF-` header anywhere near the front of the file (6.1.2).
    HeaderMissing,
    /// The header is present but not at byte zero (6.1.2).
    HeaderNotAtStart {
        /// Where it actually starts.
        at: u64,
    },
    /// The header names a version the claimed part does not admit (6.1.2).
    HeaderVersionNotInPart {
        /// What the header said.
        declared: String,
    },
    /// The header line does not end at a single EOL marker — trailing spaces,
    /// or a blank line before the comment (6.1.2).
    HeaderNotFollowedBySingleEol,
    /// No comment line after the header line (6.1.2).
    HeaderCommentMissing,
    /// The comment after the header does not begin with four bytes above 127,
    /// so a transfer program sniffing the file calls it text (6.1.2).
    HeaderCommentNotBinary,
    /// The trailer has no `/ID` (6.1.3).
    FileIdentifierMissing,
    /// The trailer's `/ID` is not the two strings ISO 32000-1 14.4 defines
    /// (6.1.3).
    FileIdentifierMalformed,
    /// A stream whose data lives in another file (6.1.7).
    ExternalStream {
        /// Which of `/F`, `/FFilter`, `/FDecodeParms` was there.
        key: String,
    },
    /// A filter the part forbids by name — `LZWDecode` (6.1.10); under the
    /// 2003 PDF/X levels `JBIG2Decode` as well (AN 2.8).
    FilterForbidden {
        /// The filter, as the file spelled it.
        filter: String,
    },
    /// A filter outside the set ISO 32000-2 defines, in a part that admits
    /// only those (6.1.6).
    FilterNotStandard {
        /// The filter, as the file spelled it.
        filter: String,
    },
    /// A `/Crypt` filter naming something other than `/Identity` (6.1.10).
    CryptFilterNotIdentity,
    /// An action of a type the part forbids (6.6.1 / 6.5.1).
    ActionForbidden {
        /// The `/S` value.
        action: String,
    },
    /// A `/Named` action outside the four page-navigation ones (6.6.1).
    NamedActionForbidden {
        /// The `/N` value, empty when there was none.
        name: String,
    },
    /// An additional-actions dictionary (6.6.2 / 6.5.2).
    TriggerEventsForbidden,
    /// An embedded file in a part that admits none (6.1.11).
    EmbeddedFileForbidden,
    /// A file specification without a key its part requires (6.8 / 6.9).
    EmbeddedFileKeyMissing {
        /// Which key.
        key: String,
    },
    /// The catalog's `/Perms` carries a key the part does not admit (6.1.12).
    PermissionsEntryForbidden {
        /// Which key.
        key: String,
    },
    /// Optional content in a part that forbids it (6.1.13).
    OptionalContentForbidden,
    /// An XFA form (6.9 / 6.4).
    XfaForbidden,
    /// A catalog asking a reader to render an XFA form (6.9 / 6.4).
    NeedsRenderingForbidden,
    /// Part 4: a document information dictionary with no `/PieceInfo` to
    /// justify it (6.1.3).
    InfoDictionaryForbidden,
    /// Part 4: an `/Info` entry other than `/ModDate` (6.1.3).
    InfoEntryForbidden {
        /// Which entry.
        key: String,
    },
    /// Part 4: the catalog's `/Version` is not `2.n` (6.1.12).
    CatalogVersionMalformed {
        /// What the catalog said.
        declared: String,
    },

    // ---- the metadata group (milestone 3) --------------------------------
    /// An `/Info` entry that the XMP packet does not carry, or carries with a
    /// different value (6.7.3 in part 1, 6.1.5 in parts 2 and 3).
    InfoXmpMismatch {
        /// The `/Info` key, which names its XMP property in the clause table.
        key: String,
    },

    // ---- the font group (milestone 5) ------------------------------------
    //
    // Each cites the clause it comes from in `pdfa/fonts.rs`, beside this
    // build's reading of that clause.
    /// A font with no embedded program. The standard 14 are not an exception:
    /// ISO 19005 has no such list (6.3.4 / 6.2.11.4.1).
    FontNotEmbedded {
        /// The font dictionary's `/Subtype`, so a caller can tell a missing
        /// `/FontFile2` from a missing `/FontFile`.
        subtype: String,
    },
    /// The descriptor carries a font-file key the font's `/Subtype` does not
    /// admit, or a `/FontFile3` whose own `/Subtype` is outside the set
    /// (6.3.4 / 6.2.11.4.1).
    FontProgramSubtypeMismatch {
        /// Which font-file key.
        key: String,
        /// What was declared, either by the font or by the program stream.
        declared: String,
    },
    /// The embedded program will not parse as the format its key declares
    /// (6.3.4 / 6.2.11.4.1).
    FontProgramUnreadable {
        /// Which font-file key.
        key: String,
    },
    /// A subset tag that is not six upper-case letters and a `+`
    /// (6.3.5 / 6.2.11.4.2).
    SubsetTagMalformed {
        /// The `/BaseFont` name as the file spelled it.
        declared: String,
    },
    /// No `/ToUnicode`, where the level requires one (6.3.8 / 6.2.11.7).
    ToUnicodeMissing,
    /// A symbolic TrueType font carrying an `/Encoding` (6.3.7 / 6.2.11.6).
    SymbolicFontHasEncoding,
    /// A non-symbolic TrueType font whose `/Encoding` is outside the two the
    /// clause admits (6.3.7 / 6.2.11.6).
    EncodingNotStandard {
        /// What the font said.
        declared: String,
    },
    /// An `/Encoding` dictionary carrying `/Differences` where the part
    /// forbids it (6.3.7).
    EncodingDifferencesForbidden,
    /// A CIDFont without a complete `/CIDSystemInfo` (6.3.3.2 / 6.2.11.3.2).
    CidSystemInfoIncomplete {
        /// Which key was missing or of the wrong type; `CIDSystemInfo` when
        /// the dictionary itself was absent.
        key: String,
    },
    /// A `/CIDFontType2` whose `/CIDToGIDMap` is neither `/Identity` nor a
    /// stream (6.3.3.2 / 6.2.11.3.2).
    CidToGidMapMalformed {
        /// What the font said, empty when the entry was absent.
        declared: String,
    },

    // ---- the structural group --------------------------------------------
    /// A defect the **strict structural validator** found in the bytes, under
    /// the ISO 19005 clause it belongs to.
    ///
    /// Carried as the strict validator's own kind rather than flattened to a
    /// string, so a caller can match it exhaustively and so the two validators
    /// cannot drift apart in their names for one defect. It is already on the
    /// facade, behind [`crate::Document::validate`].
    Structural {
        /// What the strict validator called it.
        defect: tinker_pdf_cos::DefectKind,
    },

    // ---- level A's logical structure --------------------------------------
    //
    // Every kind below is reported **only for a file that claimed conformance
    // level A**. Levels B and U require none of this and part 4 has no level
    // A at all, so a level B file with no structure tree is silent here and
    // that silence is correct rather than a gap.
    /// The document catalog carries no `/MarkInfo` dictionary
    /// (6.8.2.2 / 6.7.2.2).
    ///
    /// Distinct from [`FindingKind::NotMarkedAsTagged`] because the corpus
    /// distinguishes them: `6-8-2-2-t01-fail-a` says "the document catalog
    /// dictionary does not contain a MarkInfo dictionary", where `-fail-b` and
    /// `-fail-c` say the dictionary is there and its `/Marked` is wrong.
    MarkInfoMissing,
    /// `/MarkInfo` is there and does not say `/Marked true`
    /// (6.8.2.2 / 6.7.2.2).
    ///
    /// One kind for two fixtures on purpose. `6-8-2-2-t01-fail-b` writes
    /// `/Marked false` and `-fail-c` omits `/Marked` altogether, and
    /// ISO 32000-1 14.7.1 Table 321 gives the entry a default of `false` — so
    /// the two files say the same thing about the document and splitting them
    /// would be splitting a spelling rather than a defect.
    NotMarkedAsTagged,
    /// The document catalog carries no `/StructTreeRoot`
    /// (6.8.3.3 / 6.7.3.3).
    StructureTreeMissing,
    /// A structure element whose `/S`, after the `/RoleMap`, is not one of the
    /// standard structure types (6.8.3.4 / 6.7.3.4).
    StructureTypeNotStandard {
        /// `/S` exactly as the file wrote it.
        declared: String,
        /// What the `/RoleMap` made of it, which equals `declared` when the
        /// role map does not mention it.
        mapped: String,
    },
    /// A drawn code whose width the font dictionary states and the embedded
    /// program states differently, by more than one thousandth of an em
    /// (6.3.6 / 6.2.11.5 / 6.2.10.5).
    GlyphWidthInconsistent {
        /// The character code.
        code: u32,
        /// The dictionary's width, in 1/1000 em, rounded.
        dictionary: i64,
        /// The program's advance, in 1/1000 em, rounded.
        program: i64,
    },
    /// Two `/Separation` arrays of one colorant name with different
    /// alternate spaces or tint transforms, compared as objects (6.2.4.4).
    SeparationsDisagree {
        /// The colorant.
        colorant: String,
    },
    /// A spot colorant a `/DeviceN` space names that its `/Colorants`
    /// dictionary does not describe (6.2.4.4).
    ColorantUndescribed {
        /// The colorant.
        colorant: String,
    },
    /// An ICC profile whose header says it is not a profile the clause
    /// admits: its version, its device class or its data colour space (the
    /// output intent's 6.2.2 / 6.2.3; an `ICCBased` space's 6.2.3.2 /
    /// 6.2.4.2), or a header too short to say.
    IccProfileHeader {
        /// `version`, `device class`, `colour space`, or `header` when the
        /// profile is shorter than the twenty bytes those three occupy.
        field: String,
        /// What the header says, as text: `4.2`, `scnr`, `Lab `.
        found: String,
    },
    /// A content stream using an operator ISO 32000 does not define, inside
    /// `BX`/`EX` or not (6.2.10 / 6.2.2).
    OperatorUndefined {
        /// The operator, as written.
        operator: String,
    },
    /// Part 1: a metadata stream whose dictionary carries `/Filter` (6.7.2:
    /// "Metadata object stream dictionaries shall not contain the Filter
    /// key"), which keeps a packet readable by a tool that reads no PDF.
    MetadataStreamFiltered,
    /// An XMP packet header (`<?xpacket begin=…?>`) carrying the `bytes` or
    /// the `encoding` attribute, which every part forbids (6.7.5 / 6.6.2.1 /
    /// 6.7.2.1).
    XmpPacketHeaderAttribute {
        /// `bytes` or `encoding`.
        attribute: String,
    },
    /// A `/Lang` entry whose value is not a language identifier
    /// (6.8.4 / 6.7.4).
    LanguageMalformed {
        /// The value, decoded as the text string 7.9.2.2 makes it.
        declared: String,
    },

    // ---- the colour group (milestone 5) ----------------------------------
    /// `/OutputIntents` is not an array of dictionaries, or an entry is
    /// missing a key its clause requires (6.2.2 / 6.2.3).
    OutputIntentMalformed {
        /// Which key, or `OutputIntents` for the array itself.
        key: String,
    },
    /// A `GTS_PDFA1` output intent with no `/DestOutputProfile`
    /// (6.2.2 / 6.2.3); or a `GTS_PDFX` one that embeds no profile and names
    /// no registered characterization, or that a PDF/X-3 file's
    /// device-independent colour needs a profile in (AN 2.16).
    DestOutputProfileMissing,
    /// Two `GTS_PDFA1` output intents naming different destination profiles
    /// (6.2.2 / 6.2.3).
    OutputIntentsDisagree,
    /// A device colour space used in a file with no PDF/A output intent and no
    /// `/Default…` space standing in for it (6.2.3.3 / 6.2.4.3).
    DeviceColourWithoutOutputIntent {
        /// `DeviceGray`, `DeviceRGB` or `DeviceCMYK`.
        space: String,
    },
    /// A device colour space used under an output intent whose destination
    /// profile is for a different kind of device (6.2.3.3 / 6.2.4.3).
    DeviceColourNotInOutputIntent {
        /// `DeviceRGB` or `DeviceCMYK`.
        space: String,
        /// The destination profile's data colour space, as its ICC signature.
        profile: String,
    },
    /// An `ICCBased` stream whose `/N` is absent, or disagrees with the number
    /// of channels its profile declares (6.2.3.2 / 6.2.4.2).
    IccStreamMalformed {
        /// What was wrong, as the key it is about.
        key: String,
    },
    /// A rendering intent outside the four ISO 32000-1 8.6.5.8 defines
    /// (6.2.9 / 6.2.6).
    RenderingIntentUnknown {
        /// What the file said.
        declared: String,
    },
    /// Transparency in a part 1 file, which forbids it outright (6.4) — and
    /// in a 2003 PDF/X file, which does too (AN 2.25).
    TransparencyForbidden {
        /// Which construct: the group, the soft mask, the blend mode or the
        /// constant alpha.
        feature: String,
    },

    // ---- PDF/UA (ISO 14289), behind `Document::validate_pdfua` ------------
    //
    // One closed enum for both standards, which is `docs/design/pdfua.md`'s
    // decision: a finding kind is a statement about the file, and the clause
    // is the statement about which standard asked. Where ISO 14289 asks what
    // ISO 19005 already asks — an unembedded font, a structure tree that is
    // not there — the kind above is reused and only the clause differs. The
    // kinds below are the ones ISO 19005 has no rule for.
    /// No `pdfuaid:part` in the catalog's XMP packet (ISO 14289-1 5,
    /// ISO 14289-2 5), so the file does not say it is a PDF/UA file at all.
    PdfUaIdentifierMissing,
    /// `pdfuaid:part` names a part ISO 14289 does not define.
    PdfUaPartUnknown {
        /// What the file said.
        declared: String,
    },
    /// A part 2 claim with no `pdfuaid:rev` (ISO 14289-2 5).
    PdfUaRevisionMissing,
    /// A `pdfuaid:rev` that is not a four-digit year (ISO 14289-2 5).
    PdfUaRevisionMalformed {
        /// What the file said.
        declared: String,
    },
    /// An identification property written under a prefix other than the
    /// `pdfuaid` the identification schema fixes (ISO 14289-1 5, ISO 14289-2
    /// 5).
    PdfUaIdentifierPrefix {
        /// The property's local name: `part`, `rev`, `amd` or `corr`.
        property: String,
        /// The prefix the packet bound, empty where it bound none.
        found: String,
    },
    /// `/MarkInfo /Suspects true`: the producer says its own tagging may be
    /// wrong (ISO 14289-1 7.1).
    MarkedSuspects,
    /// A structure element whose content is not text — a `Figure` or a
    /// `Formula` — with no alternative description (ISO 14289-1 7.3, 7.7,
    /// ISO 14289-2 8.2.5.28.2).
    AlternativeDescriptionMissing {
        /// The element's standard type, after the role map.
        structure_type: String,
    },
    /// A numbered heading that skips a level on the way down, or a first
    /// heading that is not `H1` (ISO 14289-1 7.4.2).
    HeadingLevelSkipped {
        /// The level of the heading before it in reading order, 0 for none.
        previous: u8,
        /// This heading's level.
        level: u8,
    },
    /// The document states no natural language anywhere it could — not on
    /// the catalog and not on any structure element (ISO 14289-1 7.2).
    NaturalLanguageMissing,
    /// The structure tree's `/K` graph could not be walked as written: a
    /// cycle, a role-map loop, an unreadable kid (ISO 14289-1 7.1,
    /// ISO 14289-2 8.2.1). A tree that cannot be walked cannot be the
    /// hierarchy either clause asks for.
    StructureTreeUnwalkable,
    /// A structure element whose `/S` is one of ISO 32000-1 14.8.4's standard
    /// types and which the `/RoleMap` maps to another type (ISO 14289-1 7.1:
    /// "standard tags … shall not be remapped").
    StandardTypeRemapped {
        /// The standard type the element names.
        declared: String,
        /// What the role map resolves it to.
        mapped: String,
    },
    /// A structure element dictionary with no `/P` (ISO 14289-1 7.1,
    /// ISO 14289-2 8.2.1, citing ISO 32000 14.7.2's table of entries).
    StructureParentMissing,
    /// The catalog's packet carries no `dc:title` (ISO 14289-1 7.1,
    /// ISO 14289-2 8.11.1).
    DocumentTitleMissing,
    /// The catalog's `/ViewerPreferences` does not set `/DisplayDocTitle
    /// true` (ISO 14289-1 7.1, ISO 14289-2 8.11.2), so a viewer's title bar
    /// shows a file name rather than the document's title.
    DisplayDocTitleNotSet,
    /// The catalog's `/Metadata` is not a stream with `/Type /Metadata` and
    /// `/Subtype /XML` (ISO 14289-1 7.1, ISO 14289-2 8.11.1).
    MetadataStreamMalformed {
        /// The entry that is missing or wrong: `Type` or `Subtype`.
        key: String,
    },
    /// Part 2: the catalog has no `/Lang`, or an empty one (ISO 14289-2
    /// 8.4.4: the default natural language "shall be specified using the
    /// Lang entry, with a non-empty value, in the catalog dictionary").
    CatalogLanguageMissing,
    /// An optional content configuration dictionary with no `/Name`, or an
    /// empty one (ISO 14289-1 7.10, ISO 14289-2 8.7).
    OptionalContentConfigUnnamed,
    /// An optional content configuration dictionary carrying `/AS`
    /// (ISO 14289-1 7.10, ISO 14289-2 8.7).
    OptionalContentConfigAutoState,
    /// A form XObject carrying `/Ref`, which makes it a reference XObject
    /// (ISO 14289-1 7.20).
    ReferenceXObjectForbidden,
    /// An encryption dictionary whose `/P` is absent or leaves bit 10 clear,
    /// so assistive technology may not extract the text (ISO 14289-1 7.16,
    /// ISO 32000-1 7.6.3.2 Table 22).
    AccessibilityPermissionWithheld {
        /// The `/P` value, or `None` where the dictionary carries none.
        permissions: Option<i64>,
    },
    /// A composite font whose `/Encoding` names a CMap that is neither one of
    /// ISO 32000-1 9.7.5.2 Table 118's predefined CMaps nor embedded
    /// (ISO 14289-1 7.21.3.3, ISO 14289-2 8.4.5.4).
    CMapNotEmbedded {
        /// The name the font gave.
        name: String,
    },
    /// An embedded CMap whose stream dictionary's `/WMode` and the `/WMode`
    /// its own program defines differ (ISO 14289-1 7.21.3.3, ISO 14289-2
    /// 8.4.5.4). Both default to 0, horizontal.
    CMapWritingModeMismatch {
        /// The stream dictionary's value.
        dictionary: i64,
        /// The program's value.
        program: i64,
    },
    /// An embedded CMap whose `/UseCMap` names a CMap outside Table 118
    /// (ISO 14289-1 7.21.3.3, ISO 14289-2 8.4.5.4).
    CMapReferenceNotStandard {
        /// The referenced CMap's name, or its `/CMapName` where the
        /// reference is a stream.
        name: String,
    },
    /// A composite font whose CIDFont and embedded CMap name different
    /// character collections, or whose CIDFont's `/Supplement` exceeds the
    /// CMap's (ISO 14289-1 7.21.3.1, ISO 14289-2 8.4.5.3.1).
    CidSystemInfoMismatch {
        /// Which entry disagrees: `Registry`, `Ordering` or `Supplement`.
        key: String,
    },
    /// A code a page draws that the font's `/ToUnicode` maps to U+0000,
    /// U+FEFF or U+FFFE (ISO 14289-1 7.21.7, ISO 14289-2 8.4.5.8).
    ToUnicodeValueForbidden {
        /// The character code.
        code: u32,
        /// The forbidden scalar value it maps to.
        value: u32,
    },
    /// A structure element of a type ISO 32000-1 14.8.4 places — a row, a
    /// cell, a list item, a TOC item — under a parent that type may not sit
    /// in (ISO 14289-1 7.2).
    StructureParentNotAdmitted {
        /// The element's standard type.
        element: String,
        /// Its parent's standard type, or `StructTreeRoot`.
        parent: String,
    },
    /// A structure element whose kids include one its type may not contain
    /// (ISO 14289-1 7.2): the first such kid.
    StructureKidNotAdmitted {
        /// The element's standard type.
        element: String,
        /// The kid's standard type.
        kid: String,
    },
    /// A structure element with more kids of one type than it may have: a
    /// second `THead`, `TFoot` or `Caption` in a `Table` (ISO 14289-1 7.2), a
    /// second `H` under any node (7.4.4).
    StructureKidRepeated {
        /// The element's standard type.
        element: String,
        /// The repeated kid's standard type.
        kid: String,
        /// How many there are.
        count: u32,
    },
    /// A `Caption` where its container may not have one: between a table's
    /// first and last kids, after a list's or a TOC's first (ISO 14289-1 7.2).
    CaptionMisplaced {
        /// `Table`, `L` or `TOC`.
        element: String,
    },
    /// A `Table` with a `THead` or a `TFoot` and no `TBody` (ISO 14289-1 7.2).
    TableBodyMissing {
        /// `THead` or `TFoot`.
        beside: String,
    },
    /// Unnumbered `H` and numbered `Hn` headings in one document (ISO 14289-1
    /// 7.4.4): "either strongly or weakly structured, but not both".
    HeadingKindsMixed,
    /// A `Note` with no `/ID`, or an empty one (ISO 14289-1 7.9).
    NoteIdMissing,
    /// A `Note` whose `/ID` another `Note` already carries (ISO 14289-1 7.9).
    NoteIdDuplicate {
        /// The identifier, as text.
        id: String,
    },

    /// An annotation not in the structure element its kind belongs in — an
    /// `Annot`, a `Form` for a widget, a `Link` for a link (ISO 14289-1
    /// 7.18.1, 7.18.4, 7.18.5).
    AnnotationNotEnclosed {
        /// The annotation's `/Subtype`.
        subtype: String,
        /// The standard type it belongs in.
        expected: String,
        /// The standard type of the element it is in, or `None` for none.
        enclosing: Option<String>,
    },
    /// A visible annotation with neither `/Contents` nor an `/Alt` on its
    /// element — for a widget, neither its field's `/TU` nor the `/Alt`
    /// (ISO 14289-1 7.18.1).
    AnnotationDescriptionMissing {
        /// The annotation's `/Subtype`.
        subtype: String,
    },
    /// A visible annotation of a subtype the claimed part forbids: `TrapNet`
    /// (ISO 14289-1 7.18.2).
    AnnotationForbidden {
        /// The annotation's `/Subtype`.
        subtype: String,
    },
    /// A page with annotations whose `/Tabs` is not `/S` (ISO 14289-1
    /// 7.18.3).
    TabOrderNotStructure {
        /// The `/Tabs` value, or `None` for none.
        found: Option<String>,
    },
    /// A visible link annotation with no `/Contents` (ISO 14289-1 7.18.5).
    LinkContentsMissing,
    /// A visible `PrinterMark` annotation inside the structure tree, which
    /// makes it content rather than the artifact it is (ISO 14289-1 7.18.8).
    PrinterMarkInStructure,

    // ---- PDF/X (ISO 15930), behind `Document::validate_pdfx` -------------
    //
    // The same decision PDF/UA took: where ISO 15930 asks what ISO 19005
    // already asks — no encryption, no LZW, no transparency, no PostScript,
    // every font embedded, a device colour the output intent can reproduce —
    // the kind above is reused and only the clause differs. The kinds below
    // are the ones ISO 19005 has no rule for. Each cites the section of the
    // CGATS application notes it is transcribed from (`crate::pdfx`).
    /// No `/Trapped` in the document information dictionary (AN 2.17).
    TrappedMissing,
    /// `/Trapped` present as anything but the name `/True` or `/False`
    /// (AN 2.17): `/Unknown`, a boolean, a string.
    TrappedInvalid {
        /// What was there: the name with its slash, `true` or `false` for a
        /// boolean, or a word for anything else.
        found: String,
    },
    /// A page with no box the standard requires — `/MediaBox`, its own or
    /// inherited (AN 2.10).
    PageBoxMissing {
        /// The box's key.
        key: String,
    },
    /// A page carrying neither a `/TrimBox` nor an `/ArtBox` (AN 2.10).
    TrimOrArtBoxMissing,
    /// A page carrying both a `/TrimBox` and an `/ArtBox` (AN 2.10: "either
    /// an ArtBox or TrimBox, but not both").
    TrimAndArtBox,
    /// A page's trim or art box extending beyond its bleed or crop box
    /// (AN 2.10).
    PageBoxOutside {
        /// `TrimBox` or `ArtBox`.
        inner: String,
        /// `BleedBox` or `CropBox`.
        outer: String,
    },
    /// An annotation whose `/Rect` shares area with the box it must stay
    /// outside (AN 2.28).
    AnnotationInsideBox {
        /// The annotation's `/Subtype`.
        subtype: String,
        /// The box: `BleedBox`, or `TrimBox` or `ArtBox`.
        boundary: String,
    },
    /// The `PS` operator in a content stream the pages render (AN 2.26).
    PostScriptOperatorForbidden,
    /// No output intent of the subtype the claimed standard requires
    /// (AN 2.16).
    OutputIntentMissing {
        /// The `/S` value looked for: `GTS_PDFX`.
        subtype: String,
    },
    /// A private document information entry whose value is not a text string
    /// (AN 2.29).
    InfoValueNotText {
        /// The entry's key.
        key: String,
    },
}

/// One thing wrong with the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConformanceFinding {
    /// Which clause.
    pub clause: Clause,
    /// The object it is about, where there is one.
    pub object: Option<ObjRef>,
    /// What was wrong.
    pub kind: FindingKind,
}

impl core::fmt::Display for ConformanceFinding {
    /// `6.1.2 object 12 0: <what was wrong>`, or the same without the object.
    ///
    /// The clause comes first because it is what a reader looks for: a person
    /// reading a list of findings is checking them against a standard, and the
    /// standard is organised by clause. The object is omitted rather than
    /// printed as `none` when there is none, because a rule about the file as
    /// a whole has no object and saying so on every line is noise.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}", self.clause)?;
        if let Some(object) = self.object {
            write!(f, " object {} {}", object.num, object.gen)?;
        }
        write!(f, ": {:?}", self.kind)
    }
}

/// Which rule groups a verdict actually ran.
///
/// Not decoration. A verdict with no findings from a validator that checked
/// one group of four means "nothing in that group was broken", and a caller
/// told only "no findings" would read it as "conforms". This is the difference,
/// made impossible to ignore by being in the same struct.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Coverage {
    /// The flavour claim and the XMP packet around it.
    pub metadata: bool,
    /// File structure: encryption, version, filters, actions, annotations.
    pub syntax: bool,
    /// The strict structural validator joined under ISO 19005's clauses, and
    /// level A's logical structure rules.
    ///
    /// Its own flag rather than part of `syntax` because it **parses the file a
    /// second time** with the leniency ladder off, which is the most expensive
    /// thing here after the font group. The design doc requires a syntax-only
    /// sweep over the corpus to build no machinery it did not ask for, and a
    /// second parse is machinery.
    ///
    /// Level A's rules are here for the same reason: they walk a `/K` graph
    /// bounded only by its own caps, which a sweep that asked for the file's
    /// syntax did not ask for either. They run only on a file that claimed
    /// conformance level A, so the cost is paid by the files it is about.
    pub structure: bool,
    /// Fonts: embedding, widths, Unicode mapping.
    pub fonts: bool,
    /// Colour: output intents and device spaces.
    pub colour: bool,
}

impl core::fmt::Display for Coverage {
    /// The groups that ran, comma-separated, or `nothing`.
    ///
    /// Named groups rather than a count, because "3 of 4 groups" does not tell
    /// a caller *which* rules a clean verdict is silent about — and that is the
    /// whole reason this type exists.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let mut first = true;
        for (ran, name) in [
            (self.metadata, "metadata"),
            (self.syntax, "syntax"),
            (self.structure, "structure"),
            (self.fonts, "fonts"),
            (self.colour, "colour"),
        ] {
            if !ran {
                continue;
            }
            if !first {
                f.write_str(", ")?;
            }
            f.write_str(name)?;
            first = false;
        }
        if first {
            f.write_str("nothing")?;
        }
        Ok(())
    }
}

impl Coverage {
    /// Every group this build has rules for.
    ///
    /// The default `Document::validate_pdfa` request. Not `ALL`: asking for
    /// a group with no rules and being told it ran is the one answer a
    /// verdict must never give.
    pub const IMPLEMENTED: Coverage = Coverage {
        metadata: true,
        syntax: true,
        structure: true,
        fonts: true,
        colour: true,
    };

    /// The font group alone.
    ///
    /// The expensive sweep, and the one the laziness counter exists to keep
    /// out of the others: asking for this is asking for every embedded font
    /// program in the file to be parsed.
    pub const FONTS: Coverage = Coverage {
        metadata: false,
        syntax: false,
        structure: false,
        fonts: true,
        colour: false,
    };

    /// The syntax group alone.
    ///
    /// The sweep the design doc requires to be cheap: not one font program
    /// parsed, not one ICC profile read, nothing but the COS document and the
    /// rules that need only it.
    ///
    /// The **flavour claim is still read**, and that is not an exception to
    /// the rule so much as a statement of what the rule is about. Which part
    /// a file claims decides which syntax rules apply and what clause number
    /// each finding cites, so a syntax sweep that skipped it would be
    /// enforcing no particular standard. It costs one pull-parse of a packet
    /// measured in kilobytes; a font program is what the requirement is
    /// about, and the counter behind [`Machinery`] is what proves the
    /// difference rather than asserting it.
    pub const SYNTAX: Coverage = Coverage {
        metadata: false,
        syntax: true,
        structure: false,
        fonts: false,
        colour: false,
    };

    /// The metadata group alone.
    pub const METADATA: Coverage = Coverage {
        metadata: true,
        syntax: false,
        structure: false,
        fonts: false,
        colour: false,
    };

    /// The structural group alone.
    ///
    /// The whole file parsed a second time with the ladder off, and level A's
    /// walk of the logical structure tree — the sweep that answers "is this
    /// file laid out the way ISO 19005 requires, and does it say what it is"
    /// without reading a font program or an ICC profile.
    pub const STRUCTURE: Coverage = Coverage {
        metadata: false,
        syntax: false,
        structure: true,
        fonts: false,
        colour: false,
    };

    /// Whether every group ran, which is the only state in which an empty
    /// finding list means the file conforms.
    #[must_use]
    pub fn is_complete(self) -> bool {
        self.metadata && self.syntax && self.structure && self.fonts && self.colour
    }
}

/// What the validator made of a document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verdict {
    /// What the file claims to be, when it claims anything.
    pub flavour: Option<Flavour>,
    /// Everything wrong that this build looked for.
    pub findings: Vec<ConformanceFinding>,
    /// Which rule groups ran.
    pub coverage: Coverage,
    /// What the groups that ran did not get to, so that no finding is of it.
    /// Empty where they went through the whole document, as they do any whose
    /// pages have their own content, however many there are.
    pub unreached: Vec<Unreached>,
}

impl Verdict {
    /// Whether the groups that ran went through the whole document and found
    /// nothing wrong.
    ///
    /// **Not** "the file conforms" — see [`Verdict::coverage`]. Named for what
    /// it is so that a caller reaching for a boolean gets the honest one. False
    /// for a document that was not read to its end ([`Verdict::unreached`]),
    /// whatever was found.
    #[must_use]
    pub fn found_nothing(&self) -> bool {
        self.findings.is_empty() && self.unreached.is_empty()
    }
}

/// Validates `document` against the flavour it claims, running `groups`.
///
/// The flavour is read whatever groups were asked for, because every other
/// group numbers its clauses by the part and a rule that does not know which
/// standard it is enforcing is not enforcing one. Only the findings *about the
/// claim itself* belong to the metadata group.
///
/// `work` is the validation door's tally, when it is counting: every walk of
/// the page tree a rule makes counts into it.
pub(crate) fn validate(document: &Document, groups: Coverage, work: Option<&Arc<Work>>) -> Verdict {
    validate_counting(document, groups, work).0
}

/// [`validate`], also returning what each group's machinery was reached for.
///
/// The counts are the design doc's laziness requirement made checkable: a
/// syntax-only sweep must leave the font and colour counters at zero, and the
/// unit tests assert it on a document that embeds a font program. Not exposed
/// on the facade — a caller has no use for it and [`Coverage`] is the answer
/// to the question they do ask.
pub(crate) fn validate_counting(
    document: &Document,
    groups: Coverage,
    work: Option<&Arc<Work>>,
) -> (Verdict, (u32, u32, u32)) {
    judge(document, groups, &Judging::of(&document.inner, work))
}

/// [`validate_counting`], whose walks go as far as `judging` has them go.
pub(crate) fn judge(
    document: &Document,
    groups: Coverage,
    judging: &Judging<'_>,
) -> (Verdict, (u32, u32, u32)) {
    let machinery = Machinery::new(groups);
    let mut raw: Vec<Raw> = Vec::new();

    // The claim is read whatever was asked for, and the ask is counted: it is
    // an XML parse of a small packet, and a counter that did not record it
    // would be telling a comfortable story rather than what happened.
    machinery.reach(RuleGroup::Metadata);
    let mut claim = Vec::new();
    let flavour = flavour_of(document, judging.work(), &mut claim);
    if groups.metadata {
        raw.append(&mut claim);
    }

    // 6.1.3 in parts 1 to 3, 6.1.2 in part 4: an encrypted file is not
    // archival, whatever else is right about it. Reported before any other
    // rule because a file nobody can open without a key is the one finding
    // worth having, and checked here rather than in `syntax` because it needs
    // no machinery at all.
    if groups.syntax && document.is_encrypted() {
        raw.push(Raw::file(clauses::ENCRYPTION, FindingKind::Encrypted));
    }
    syntax::rules(&document.inner, &machinery, flavour, judging, &mut raw);
    // Guarded at the call site for the same reason the font group is: a second
    // parse of the whole file is exactly the machinery the laziness
    // requirement is about, and `reach` records the ask whether or not it is
    // granted.
    if groups.structure {
        structure::rules(&document.inner, &machinery, flavour, &mut raw);
        logical::rules(document, &machinery, flavour, judging, &mut raw);
    }
    // Guarded at the call site rather than inside, and that is the laziness
    // requirement rather than a style: [`Machinery::reach`] records the *ask*
    // whether or not it is granted, so a group whose entry point is called
    // unconditionally would move its counter on every syntax-only sweep in the
    // corpus. The metadata group is called the same way for the same reason.
    //
    // Injection, counted: dropping this `if` fails 1 of the workspace's 3 581
    // tests, `a_syntax_only_sweep_never_reaches_for_a_font_program`, which is
    // the only test that reads the counter for a group it did not ask for.
    if groups.fonts {
        fonts::rules(&document.inner, &machinery, flavour, judging, &mut raw);
    }
    if groups.colour {
        colour::rules(&document.inner, &machinery, flavour, judging, &mut raw);
    }
    if groups.metadata {
        xmp::rules(document, &machinery, flavour, judging, &mut raw);
    }

    let part = flavour.map(|f| f.part);
    let verdict = Verdict {
        flavour,
        findings: raw.into_iter().map(|r| r.resolve(part)).collect(),
        coverage: Coverage {
            metadata: groups.metadata,
            syntax: groups.syntax,
            structure: groups.structure,
            fonts: groups.fonts,
            colour: groups.colour,
        },
        unreached: judging.unreached(),
    };
    (verdict, machinery.reaches())
}

/// The part of ISO 19005 a document claims in its XMP packet, whether or not
/// it holds to it: `None` for one that claims none, or a part there is not.
pub(crate) fn claimed_part(document: &tinker_pdf_cos::CosDocument) -> Option<Part> {
    let packet = crate::stats::xmp(document, None)?;
    let claimed = claimed(&packet, &crate::limits::of(document).xml)?;
    Some(claimed.part)
}

/// Reads `pdfaid:part` and `pdfaid:conformance` out of the XMP packet.
fn flavour_of(
    document: &Document,
    work: Option<&Arc<Work>>,
    findings: &mut Vec<Raw>,
) -> Option<Flavour> {
    let Some(packet) = crate::stats::xmp(&document.inner, work) else {
        findings.push(Raw::file(clauses::METADATA, FindingKind::MetadataMissing));
        return None;
    };

    let limits = &crate::limits::of(&document.inner).xml;
    let Some((part_text, level_text, revision_text)) = pdfaid(&packet, limits) else {
        findings.push(Raw::file(
            clauses::FLAVOUR_ID,
            if packet.is_empty() {
                FindingKind::MetadataMissing
            } else {
                FindingKind::NoFlavourClaimed
            },
        ));
        return None;
    };

    let Some(part) = part_text
        .trim()
        .parse::<i64>()
        .ok()
        .and_then(Part::from_number)
    else {
        findings.push(Raw::file(
            clauses::FLAVOUR_ID,
            FindingKind::PartUnknown {
                declared: part_text,
            },
        ));
        return None;
    };

    let level = match level_text {
        Some(text) => match Level::from_letter(&text) {
            Some(level) if part.allows(level) => Some(level),
            Some(_) => {
                findings.push(Raw::file(
                    clauses::FLAVOUR_ID,
                    FindingKind::LevelNotInPart { declared: text },
                ));
                None
            }
            None => {
                findings.push(Raw::file(
                    clauses::FLAVOUR_ID,
                    FindingKind::LevelUnknown { declared: text },
                ));
                None
            }
        },
        None if part.level_optional() => None,
        None => {
            findings.push(Raw::file(clauses::FLAVOUR_ID, FindingKind::LevelMissing));
            None
        }
    };

    // ISO 19005-4 6.7.3 identifies the amendment as well as the part:
    // `pdfaid:rev` is a four-digit year, and parts 1 to 3 have no equivalent
    // of it. A part 4 file that omits it, or writes something that is not a
    // year, has not finished saying which standard it claims.
    if part == Part::Four {
        match revision_text {
            Some(text)
                if text.trim().len() == 4 && text.trim().bytes().all(|b| b.is_ascii_digit()) => {}
            Some(text) => findings.push(Raw::file(
                clauses::FLAVOUR_ID,
                FindingKind::RevisionMalformed { declared: text },
            )),
            None => findings.push(Raw::file(clauses::FLAVOUR_ID, FindingKind::RevisionMissing)),
        }
    }

    Some(Flavour { part, level })
}

/// What an XMP packet claims its document to be, which is not judged: for a
/// merge, which holds the claims of two documents against each other.
pub(crate) fn claimed(packet: &[u8], limits: &Limits) -> Option<Flavour> {
    let (part, level, _) = pdfaid(packet, limits)?;
    let part = Part::from_number(part.trim().parse().ok()?)?;
    let level = level.and_then(|level| Level::from_letter(&level));
    Some(Flavour {
        part,
        level: level.filter(|level| part.allows(*level)),
    })
}

/// `pdfaid:part` and `pdfaid:conformance`, wherever RDF put them.
///
/// XMP is RDF/XML and RDF admits the same statement as an attribute or as a
/// child element — `<rdf:Description pdfaid:part="2">` and
/// `<rdf:Description><pdfaid:part>2</pdfaid:part></rdf:Description>` say the
/// same thing. Both forms are in the corpus, so both are read; a reader that
/// handled one would report thousands of files as claiming nothing.
///
/// # The namespace check, and why the first attempt was wrong
///
/// This matched on the **local name** alone, on the argument that real files
/// bind the `pdfaid` prefix in a parent element the packet does not always
/// carry, and that "nothing else in an XMP packet is called `part`".
///
/// The corpus census disagreed within a minute: **PDF/UA declares
/// `pdfuaid:part`**, an entirely different standard's version number in an
/// entirely different namespace, and 434 of the corpus's files were read as
/// claiming a PDF/A part they say nothing about. The local name was never
/// distinctive; it only looked that way from inside PDF/A.
///
/// So the prefix must be `pdfaid`, **or** the resolved namespace must be
/// `http://www.aiim.org/pdfa/ns/id/`. Either alone is too strict — a packet
/// that binds the URI to some other prefix is legal RDF, and a packet that
/// uses the conventional prefix without a visible binding is what real files
/// do — and together they reject `pdfuaid` while accepting both.
const PDFA_ID_NAMESPACE: &str = "http://www.aiim.org/pdfa/ns/id/";

/// Whether a name is in the PDF/A identification schema.
fn is_pdfaid(name: &tinker_pdf_xml::Name<'_>) -> bool {
    is_the_claims(name.prefix(), name.namespace())
}

/// [`is_pdfaid`], of a name with `prefix` in `namespace`.
fn is_the_claims(prefix: Option<&str>, namespace: Option<&str>) -> bool {
    prefix == Some("pdfaid") || namespace == Some(PDFA_ID_NAMESPACE)
}

/// The prefix that a schema is known by: the one ISO 19005 fixes for each of its own, and
/// for the predefined ones what the XMP specification prefers.
pub(crate) fn prefix_of(namespace: &str) -> Option<&'static str> {
    xmp_extension::prefix_of(namespace).or_else(|| xmp_schemas::prefix_of(namespace))
}

/// An XMP packet's bytes, in an encoding the XML reader can take.
///
/// # Why this exists, and it is a bug fix rather than a nicety
///
/// XMP (ISO 16684-1) permits a packet in UTF-8, UTF-16 **or UTF-32**, in
/// either byte order, with or without a byte order mark. `tinker-pdf-xml`
/// decodes UTF-8 and UTF-16, which is everything XML 1.0 requires of a
/// conforming processor and is therefore the right line for a general XML
/// reader to draw. It is the wrong line here: a PDF/A file whose packet is
/// UTF-32 conforms, and reading it as unparseable reported eight conforming
/// files in the veraPDF corpus as broken metadata.
///
/// So the transcode happens in the facade, where the bytes are known to be an
/// XMP packet, rather than in the leaf, where they are known only to be XML.
/// Ruling 8's line — format semantics stay in the facade — is the same line.
///
/// Returns the packet unchanged when it is not UTF-32, which is nearly always.
///
/// Shared with the PDF/UA identification reader, which has the same packet in
/// the same encodings and the same reason to read it.
pub(crate) fn readable(packet: &[u8]) -> Cow<'_, [u8]> {
    match utf32_endianness(packet) {
        Some(big_endian) => Cow::Owned(from_utf32(packet, big_endian)),
        None => Cow::Borrowed(packet),
    }
}

/// Whether `packet` is UTF-32, and if so whether it is big-endian.
///
/// The byte order marks come first, because `FF FE 00 00` is a UTF-32LE mark
/// and its first two bytes are a *UTF-16LE* mark — a reader that checked two
/// bytes would decode a UTF-32 packet as UTF-16 and produce a string of NULs.
/// Without a mark, XMP's own rule is used: the first character of a packet is
/// `<`, so the null padding around it says the width and the order.
fn utf32_endianness(packet: &[u8]) -> Option<bool> {
    match packet.get(..4)? {
        [0x00, 0x00, 0xFE, 0xFF] => Some(true),
        [0xFF, 0xFE, 0x00, 0x00] => Some(false),
        [0x00, 0x00, 0x00, b] if *b != 0 => Some(true),
        [b, 0x00, 0x00, 0x00] if *b != 0 => Some(false),
        _ => None,
    }
}

/// Transcodes UTF-32 to UTF-8, dropping the byte order mark and anything that
/// is not a scalar value.
///
/// A code unit outside Unicode, or a surrogate, becomes nothing rather than a
/// replacement character: the packet is about to be parsed as XML, and a
/// replacement character inside an element name would turn a decoding problem
/// into a parse error that named the wrong thing.
fn from_utf32(packet: &[u8], big_endian: bool) -> Vec<u8> {
    let mut out = String::with_capacity(packet.len() / 4);
    for unit in packet.chunks_exact(4) {
        let bytes = [unit[0], unit[1], unit[2], unit[3]];
        let value = if big_endian {
            u32::from_be_bytes(bytes)
        } else {
            u32::from_le_bytes(bytes)
        };
        // U+FEFF is the mark, which XML does not want to see as content.
        if value == 0xFEFF {
            continue;
        }
        if let Some(ch) = char::from_u32(value) {
            out.push(ch);
        }
    }
    out.into_bytes()
}

/// Whether an XMP packet says that its document conforms to a part of PDF/A.
pub(crate) fn is_claimed(packet: &[u8], limits: &Limits) -> bool {
    pdfaid(packet, limits).is_some()
}

fn pdfaid(packet: &[u8], limits: &Limits) -> Option<(String, Option<String>, Option<String>)> {
    let packet = readable(packet);
    let source = Source::new(&packet).ok()?;
    // An XMP packet carries no doctype and has no business carrying one, so
    // the strict mode is right here — unlike an XHTML content document, which
    // is why `Doctype::SkipExternalId` exists elsewhere in this crate.
    let reader = source.reader(limits);

    let (mut part, mut level, mut revision) = (None, None, None);
    // Which element's text is being collected, if any.
    let mut collecting: Option<&'static str> = None;

    for event in reader {
        let Ok(event) = event else {
            break;
        };
        match event {
            Event::Start(element) => {
                for attribute in element.attributes() {
                    if !is_pdfaid(attribute.name()) {
                        continue;
                    }
                    match attribute.name().local() {
                        "part" if part.is_none() => part = Some(attribute.value().to_string()),
                        "conformance" if level.is_none() => {
                            level = Some(attribute.value().to_string());
                        }
                        "rev" if revision.is_none() => {
                            revision = Some(attribute.value().to_string());
                        }
                        _ => {}
                    }
                }
                collecting = if is_pdfaid(element.name()) {
                    match element.local() {
                        "part" if part.is_none() => Some("part"),
                        "conformance" if level.is_none() => Some("conformance"),
                        "rev" if revision.is_none() => Some("rev"),
                        _ => None,
                    }
                } else {
                    None
                };
            }
            Event::Text(text) | Event::Cdata(text) => {
                let trimmed = text.trim();
                if trimmed.is_empty() {
                    continue;
                }
                match collecting {
                    Some("part") => part = Some(trimmed.to_string()),
                    Some("conformance") => level = Some(trimmed.to_string()),
                    Some("rev") => revision = Some(trimmed.to_string()),
                    _ => {}
                }
            }
            Event::End(_) => collecting = None,
            _ => {}
        }
    }

    part.map(|part| (part, level, revision))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(packet: &str) -> Option<(String, Option<String>)> {
        pdfaid(packet.as_bytes(), &Limits::DEFAULT).map(|(part, level, _)| (part, level))
    }

    #[test]
    fn the_attribute_form_and_the_element_form_say_the_same_thing() {
        let attributes = read(
            r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="r">
               <rdf:Description xmlns:pdfaid="p" pdfaid:part="2"
                                pdfaid:conformance="B"/></rdf:RDF></x:xmpmeta>"#,
        );
        assert_eq!(attributes, Some(("2".into(), Some("B".into()))));

        let elements = read(
            r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="r">
               <rdf:Description xmlns:pdfaid="p"><pdfaid:part>2</pdfaid:part>
               <pdfaid:conformance>B</pdfaid:conformance></rdf:Description>
               </rdf:RDF></x:xmpmeta>"#,
        );
        assert_eq!(elements, attributes, "RDF admits both and both are read");
    }

    #[test]
    fn a_packet_with_no_claim_reads_as_no_claim_rather_than_as_a_guess() {
        assert_eq!(
            read(r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="r"/></x:xmpmeta>"#),
            None
        );
    }

    #[test]
    fn markup_that_will_not_parse_yields_nothing_rather_than_half_an_answer() {
        assert_eq!(read("<x:xmpmeta><unclosed>"), None);
        assert_eq!(read(""), None);
        assert_eq!(pdfaid(&[0xFF, 0xFE, 0x00], &Limits::DEFAULT), None);
    }

    /// The level table, which was wrong when it was first written: it said
    /// part 4 had none, and the corpus census found 26 files declaring one.
    #[test]
    fn each_part_admits_exactly_the_levels_iso_19005_gives_it() {
        for (part, allowed) in [
            (Part::One, &[Level::A, Level::B][..]),
            (Part::Two, &[Level::A, Level::B, Level::U]),
            (Part::Three, &[Level::A, Level::B, Level::U]),
            (Part::Four, &[Level::E, Level::F]),
        ] {
            for level in [Level::A, Level::B, Level::U, Level::E, Level::F] {
                assert_eq!(
                    part.allows(level),
                    allowed.contains(&level),
                    "{part:?} and {level:?}"
                );
            }
        }
        // And part 4 is the only one where declaring none is correct.
        assert!(Part::Four.level_optional());
        for part in [Part::One, Part::Two, Part::Three] {
            assert!(!part.level_optional(), "{part:?}");
        }
    }

    #[test]
    fn a_flavour_renders_the_way_the_standard_names_it() {
        assert_eq!(
            Flavour {
                part: Part::Two,
                level: Some(Level::B)
            }
            .to_string(),
            "PDF/A-2B"
        );
        assert_eq!(
            Flavour {
                part: Part::Four,
                level: None
            }
            .to_string(),
            "PDF/A-4"
        );
    }

    #[test]
    fn every_part_number_round_trips() {
        for part in [Part::One, Part::Two, Part::Three, Part::Four] {
            assert_eq!(Part::from_number(i64::from(part.number())), Some(part));
        }
        // The two the corpus actually contains, and neither exists.
        assert_eq!(Part::from_number(9), None);
        assert_eq!(Part::from_number(0), None);
    }

    #[test]
    fn a_verdict_that_checked_one_group_does_not_claim_conformance() {
        let partial = Coverage {
            metadata: true,
            ..Coverage::default()
        };
        assert!(!partial.is_complete());
        assert!(Coverage {
            metadata: true,
            syntax: true,
            structure: true,
            fonts: true,
            colour: true
        }
        .is_complete());
    }

    // ---- the laziness requirement, counted -------------------------------

    /// A document that embeds a font program, an ICC profile and an XMP
    /// packet, so a rule that reached for any of the three would have
    /// something to reach for.
    ///
    /// The font bytes are a real `sfnt` header — the four-byte tag, the table
    /// count and a directory entry — rather than filler, because a parser that
    /// rejected them at the first byte would not have been reached far enough
    /// to count as having been reached.
    fn document_with_a_font_program() -> crate::Document {
        let packet = br#"<?xpacket begin="" id="W5M0MpCehiHzreSzNTczkc9d"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF
 xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
<rdf:Description rdf:about="" xmlns:pdfaid="http://www.aiim.org/pdfa/ns/id/"
 pdfaid:part="2" pdfaid:conformance="B"/></rdf:RDF></x:xmpmeta><?xpacket end="w"?>"#;
        let sfnt: &[u8] = &[
            0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x10, 0x00, 0x03, 0x00, 0x04, b'h', b'e',
            b'a', b'd', 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x1C, 0x00, 0x00, 0x00, 0x36,
        ];

        let mut objects: Vec<(u32, Vec<u8>)> = vec![
            (
                1,
                b"<< /Type /Catalog /Pages 2 0 R /Metadata 4 0 R >>".to_vec(),
            ),
            (2, b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec()),
            (
                3,
                b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] \
                   /Resources << /Font << /F1 5 0 R >> >> >>"
                    .to_vec(),
            ),
        ];
        let mut metadata = format!(
            "<< /Type /Metadata /Subtype /XML /Length {} >>\nstream\n",
            packet.len()
        )
        .into_bytes();
        metadata.extend_from_slice(packet);
        metadata.extend_from_slice(b"\nendstream");
        objects.push((4, metadata));
        objects.push((
            5,
            b"<< /Type /Font /Subtype /TrueType /BaseFont /Acme \
               /FontDescriptor 6 0 R >>"
                .to_vec(),
        ));
        objects.push((
            6,
            b"<< /Type /FontDescriptor /FontName /Acme /Flags 4 /FontFile2 7 0 R >>".to_vec(),
        ));
        let mut program = format!(
            "<< /Length {} /Length1 {} >>\nstream\n",
            sfnt.len(),
            sfnt.len()
        )
        .into_bytes();
        program.extend_from_slice(sfnt);
        program.extend_from_slice(b"\nendstream");
        objects.push((7, program));

        let mut out = b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec();
        let mut offsets = vec![0u64; objects.len() + 1];
        for (num, body) in &objects {
            offsets[*num as usize] = out.len() as u64;
            out.extend_from_slice(format!("{num} 0 obj\n").as_bytes());
            out.extend_from_slice(body);
            out.extend_from_slice(b"\nendobj\n");
        }
        let xref_at = out.len() as u64;
        out.extend_from_slice(
            format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
        );
        for entry in offsets.iter().skip(1) {
            out.extend_from_slice(format!("{entry:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R /ID [<0102> <0304>] >>\nstartxref\n\
                 {xref_at}\n%%EOF\n",
                objects.len() + 1
            )
            .as_bytes(),
        );
        crate::Document::open(out).expect("the fixture opens")
    }

    /// The design doc's laziness requirement, as a measurement.
    ///
    /// *"Machinery is built lazily per group, so a syntax-only sweep over
    /// 2 907 files never parses a font program it does not need."* Every reach
    /// past the COS document is counted, so the requirement is the font and
    /// colour counters staying at zero on a document that has both a font
    /// program and a resource dictionary pointing at it.
    ///
    /// **Injection, counted.** A rule was added to `syntax::dictionary` that
    /// reaches for [`RuleGroup::Fonts`] on any dictionary carrying a
    /// `/FontFile2` and calls `tinker_pdf_font::Sfnt::parse`. It fails
    /// **four of the workspace's 3 375 tests** and no others: this one,
    /// [`the_full_request_reaches_no_further_than_the_short_one`],
    /// [`asking_for_a_group_with_no_rules_does_not_make_it_have_run`], and
    /// `pdfa_syntax.rs`'s
    /// `the_syntax_group_names_no_font_or_colour_machinery`, which catches the
    /// import rather than the call and so fires even for a reach that is never
    /// executed.
    ///
    /// The first attempt at that injection fired **nothing**, and the reason is
    /// worth keeping: it tested `is_stream && dict.contains_key(FontFile2)`,
    /// and a `/FontFile2` lives in the font *descriptor*, which is a plain
    /// dictionary. An injection that misses is not evidence the guard works —
    /// it is evidence the injection was wrong — and the difference is only
    /// visible because the count was taken rather than assumed.
    #[test]
    fn a_syntax_only_sweep_never_reaches_for_a_font_program() {
        let document = document_with_a_font_program();
        let (verdict, (metadata, fonts, colour)) =
            validate_counting(&document, Coverage::SYNTAX, None);

        assert_eq!(fonts, 0, "the syntax group parsed a font program");
        assert_eq!(colour, 0, "the syntax group read a colour profile");
        // Not vacuous: the counter does move, for the one parse a syntax sweep
        // genuinely needs — the flavour claim, which decides which rules apply.
        assert_eq!(metadata, 1, "the flavour claim is read, and counted");
        assert!(verdict.coverage.syntax);
        assert!(!verdict.coverage.fonts);
    }

    /// The full request reaches for each group's machinery exactly as often as
    /// it has rules to run, and no oftener.
    ///
    /// Milestone 5 changed this test's numbers and that is the point of having
    /// it: before the font group existed the font counter was zero here, and a
    /// counter that stayed at zero once the group landed would have meant the
    /// group was not running.
    #[test]
    fn the_full_request_reaches_each_group_it_asked_for_once() {
        let document = document_with_a_font_program();
        let (_, (metadata, fonts, colour)) =
            validate_counting(&document, Coverage::IMPLEMENTED, None);
        assert_eq!(
            metadata, 2,
            "once for the claim and once for the properties"
        );
        assert_eq!(fonts, 1, "the font group runs, and asks once");
        assert_eq!(colour, 1, "and so does the colour group");
    }

    /// Milestone 5 closed the last group, and this is what that means.
    ///
    /// The earlier version of this test asserted that a group *asked for* with
    /// no rules must not report itself as having run — first about fonts, then
    /// about colour. With four groups of four implemented that property has
    /// nothing left to be about, so it is replaced rather than deleted by the
    /// one that outlives it: the coverage a verdict reports is the request it
    /// was given, and a group's machinery is reached only where the request
    /// asked for it.
    ///
    /// This is also the first commit at which an empty finding list from
    /// [`Coverage::IMPLEMENTED`] can mean "this file conforms" rather than
    /// "nothing this build checks was broken", which is what
    /// [`Coverage::is_complete`] says and why it is asserted here.
    #[test]
    fn coverage_reports_the_request_and_the_counters_agree_with_it() {
        let document = document_with_a_font_program();
        assert!(Coverage::IMPLEMENTED.is_complete());
        let (verdict, _) = validate_counting(&document, Coverage::IMPLEMENTED, None);
        assert!(verdict.coverage.is_complete());

        // One group at a time: asking for fonts alone leaves the colour
        // counter at zero and does not claim colour ran.
        let (verdict, (_, fonts, colour)) = validate_counting(&document, Coverage::FONTS, None);
        assert_eq!((fonts, colour), (1, 0));
        assert!(verdict.coverage.fonts);
        assert!(!verdict.coverage.colour);
        assert!(!verdict.coverage.is_complete());
    }
}
