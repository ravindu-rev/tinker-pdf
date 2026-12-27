//! The strict validator (ruling 13): a file re-read with the leniency ladder
//! **off**, plus the structures the tolerant reader never consults.
//!
//! [`crate::doc`]'s ladder exists so that a damaged document still opens. That
//! is the right posture for reading the world and the wrong one for judging
//! what this engine wrote: every default the reader supplies is a mistake the
//! writer is allowed to make. `read_shading` defaults a missing `/Extend`,
//! `parse_function` defaults a missing `/Domain`, the page walker invents US
//! Letter for a missing `/MediaBox` — a file built out of those omissions
//! round-trips through this crate perfectly and is not a PDF anybody else can
//! read.
//!
//! So nothing here reads through a typed reader, and nothing here reads the
//! *merged* cross-reference table either. [`CosDocument::xref`] is what the
//! ladder decided rather than what the file says: an entry whose generation is
//! wrong is normalised on the way in, and an offset pointing six bytes before
//! its object is accepted because the header lookup lexes forward. Both open
//! at [`LadderLevel::Trust`] with no warning. This module therefore walks the
//! cross-reference **sections** out of the bytes, one `/Prev` link at a time,
//! and holds every entry to the byte it names; the merged table only names the
//! streams that walk did not reach, which are decoded all the same (7.4).
//!
//! # Two tiers, because a rewrite has two authors
//!
//! [`Tier::Structure`] is what the writer owns whatever it was handed: the
//! header, the sections, the offsets, the stream extents, the trailer. A
//! rewrite of *any* document — including one this project never authored —
//! must be clean here, which is what makes a corpus-wide pass mean something.
//!
//! [`Tier::Semantics`] is what the document says: page-tree back-links,
//! outline chains, resource dictionaries, font and shading structure. A defect
//! there in a rewrite of somebody else's file is usually that file's, so it is
//! reported and never ratcheted.
//!
//! # What this cannot do
//!
//! It cannot establish that anybody else accepts these files. It is this
//! project's own reader applied strictly, so a clause misread here and in the
//! writer agrees with itself. `docs/verification.md` states that in its own
//! voice; it is the property that left with the oracles.

#[doc(hidden)]
pub mod grammar;
pub(crate) mod hints;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use crate::doc::{CosDocument, LadderLevel};
use crate::ends::{End, Ends, Within};
use crate::headers::{Headers, Placed};
use crate::lexer::is_whitespace;
use crate::limits;
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object, StreamObj};
use crate::parse::{parse_indirect_at, parse_object_at};
use crate::resolve::{array_at, integer_at, Resolve};
use crate::source::Bytes;
use crate::warn::{ParseSteps, WarningKind, WarningSink};
use crate::work::Work;

/// Which half of the verdict a rule belongs to.
///
/// The split is a claim about *whose* defect it is, not about severity.
///
/// A program that writes files answers for how they are written, and not for what it was given:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     validate, CosDocument, DocumentBuilder, DocumentEditor, Object, Tier, WriteOptions,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # editor.set_entry("/Root/Pages/Count", Object::Int(7))?;
/// # let document = CosDocument::open(editor.save(&WriteOptions::default()))?;
/// let defects = validate(&document);
/// // The document says that it has seven pages, and is written as it should be.
/// let of = |tier: Tier| defects.iter().filter(|defect| defect.kind.tier() == tier).count();
/// assert_eq!((of(Tier::Structure), of(Tier::Semantics)), (0, 1));
/// assert_eq!(Tier::Semantics.as_str(), "semantics");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Tier {
    /// File structure the writer owns whatever it was handed.
    Structure,
    /// Document semantics, which a rewrite inherits from its source.
    Semantics,
}

impl Tier {
    /// A short stable identifier for a report.
    pub fn as_str(self) -> &'static str {
        match self {
            Tier::Structure => "structure",
            Tier::Semantics => "semantics",
        }
    }
}

/// The part of a file that a rule is about, so that a verdict answers one question of a file by
/// itself: whether its cross-reference leads to its objects, whether its streams are as long as
/// they say. Every rule is about one of them ([`DefectKind::category`]).
///
/// They are in the order in which one explains the next: where the objects are cannot be told of
/// a file of a broken table, and what the document says is read last. `tpdf check --strict` exits
/// by the first of them that has a defect.
///
/// ```
/// # use tinker_pdf_cos::{validate, CosDocument, DefectCategory, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.raw(b"0 0 100 50 re f"));
/// # let file = builder.finish();
/// # let at = file.windows(10).position(|bytes| bytes == b"/Length 16").ok_or("no length")?;
/// # let mut file = file.clone();
/// # file[at..at + 10].copy_from_slice(b"/Length 99");
/// # let document = CosDocument::open(file)?;
/// // A line for each part of a file, of one whose content is not as long as it says.
/// let defects = validate(&document);
/// let lines: Vec<String> = DefectCategory::ALL.into_iter().map(|category| {
///     let is_sound = defects.iter().all(|defect| defect.kind.category() != category);
///     format!("{}: {}", category.as_str(), if is_sound { "sound" } else { "broken" })
/// }).collect();
/// assert_eq!(lines[..2], ["cross-reference: sound", "stream-lengths: broken"]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DefectCategory {
    /// Where the objects are: `startxref`, the cross-reference tables and streams and the chain
    /// of them, and each entry against the object it leads to (7.5.4, 7.5.6, 7.5.8).
    CrossReference,
    /// How long a stream is: its `/Length`, and the `endstream` it leads to (7.3.8).
    StreamLengths,
    /// What the file says of how it is encrypted (7.6).
    Encryption,
    /// Linearization: the parameter dictionary and the hint tables (Annex F).
    Linearization,
    /// The object streams: their headers, and the objects in them (7.5.7).
    ObjectStreams,
    /// The page tree: its nodes, how many pages each has, and the box that a page has to have
    /// (7.7.3).
    PageTree,
    /// The header, the end of the file, and the trailer (7.5.2, 7.5.5).
    FileFrame,
    /// How an object is written, and that what it refers to is there (7.3).
    Objects,
    /// What the filters of a stream make of its data (7.4).
    StreamData,
    /// What the document says: its catalog, its outline, its annotations and actions, its
    /// attachments, and what its pages draw with.
    Document,
}

impl DefectCategory {
    /// Every category, in their order.
    pub const ALL: [DefectCategory; 10] = [
        DefectCategory::CrossReference,
        DefectCategory::StreamLengths,
        DefectCategory::Encryption,
        DefectCategory::Linearization,
        DefectCategory::ObjectStreams,
        DefectCategory::PageTree,
        DefectCategory::FileFrame,
        DefectCategory::Objects,
        DefectCategory::StreamData,
        DefectCategory::Document,
    ];

    /// A short stable identifier for a report.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            DefectCategory::CrossReference => "cross-reference",
            DefectCategory::StreamLengths => "stream-lengths",
            DefectCategory::Encryption => "encryption",
            DefectCategory::Linearization => "linearization",
            DefectCategory::ObjectStreams => "object-streams",
            DefectCategory::PageTree => "page-tree",
            DefectCategory::FileFrame => "file-frame",
            DefectCategory::Objects => "objects",
            DefectCategory::StreamData => "stream-data",
            DefectCategory::Document => "document",
        }
    }
}

/// One finding, addressed to the object or the byte that caused it.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     validate, CosDocument, Defect, DocumentBuilder, DocumentEditor, WriteOptions,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # editor.remove_entry("/Root/Pages/Kids/0/MediaBox")?;
/// # let document = CosDocument::open(editor.save(&WriteOptions::default()))?;
/// // A page that says of no size what it is.
/// let defects: Vec<Defect> = validate(&document);
/// let page = tinker_pdf_cos::pages::references(&document)[0];
/// assert_eq!(defects.len(), 1);
/// assert_eq!(defects[0].object, Some(page));
/// // As a line of a report, which begins with the object.
/// assert!(defects[0].to_string().contains(&page.to_string()));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Defect {
    /// The indirect object it was found in, when the rule has one.
    pub object: Option<ObjRef>,
    /// Offset into the document buffer, when the rule has one.
    pub offset: Option<u64>,
    /// What is wrong.
    pub kind: DefectKind,
}

impl core::fmt::Display for Defect {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match (self.object, self.offset) {
            (Some(r), Some(at)) => write!(f, "{at}: {} {} R: {}", r.num, r.gen, self.kind),
            (Some(r), None) => write!(f, "{} {} R: {}", r.num, r.gen, self.kind),
            (None, Some(at)) => write!(f, "{at}: {}", self.kind),
            (None, None) => write!(f, "{}", self.kind),
        }
    }
}

/// The closed set of rules this validator can fail.
///
/// Closed for the reason [`WarningKind`] is: a new rule is a deliberate change
/// to what "valid" means here, and every consumer that matches exhaustively —
/// the corpus report's per-kind counts among them — should be made to notice.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     validate, CosDocument, DefectCategory, DefectKind, DocumentBuilder, DocumentEditor,
/// #     Object, Tier, WriteOptions,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # editor.set_entry("/Root/Pages/Count", Object::Int(7))?;
/// # let document = CosDocument::open(editor.save(&WriteOptions::default()))?;
/// let kind: DefectKind = validate(&document).first().ok_or("it is sound")?.kind;
/// assert!(matches!(kind, DefectKind::PageCountWrong { .. }));
/// // What it is called, for a report to be searched by, and what it is about.
/// assert_eq!(kind.as_str(), "page-count-wrong");
/// assert_eq!((kind.category(), kind.tier()), (DefectCategory::PageTree, Tier::Semantics));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DefectKind {
    // ---- the ladder itself, which is the first rule -----------------------
    /// The document did not open on [`LadderLevel::Trust`]: an offset lied, or
    /// the tables were discarded entirely.
    ///
    /// Remedy: write the file anew with `DocumentEditor::save` or
    /// `tpdf repair`, which writes tables that have every object.
    OpenedLenient(LadderLevel),
    /// The reader performed a leniency while opening. One per distinct kind.
    Repaired(WarningKind),
    /// The reader performed a leniency while this validation read the file —
    /// a stream that only decodes with a repair, a CMap that needed one.
    /// Separate from [`DefectKind::Repaired`] because opening is lazy and
    /// these are the repairs no reader sees until it reads that far.
    RepairedWhileReading(WarningKind),

    // ---- the file frame (7.5.2, 7.5.5) ------------------------------------
    /// 7.5.2: no `%PDF-` at byte zero.
    ///
    /// Remedy: write the file anew with `DocumentEditor::save` or
    /// `tpdf repair`, which begins it with one.
    HeaderMissing,
    /// 7.5.2: the header is there but its version is not `N.M`.
    ///
    /// Remedy: write the file anew with `DocumentEditor::save` or
    /// `tpdf repair`, which states the version.
    HeaderVersionUnreadable,
    /// 7.5.2: no comment line of four bytes above 127 follows the header, so
    /// transfer software may treat the file as text.
    ///
    /// Remedy: write the file anew with `DocumentEditor::save` or
    /// `tpdf repair`, which has the comment.
    BinaryCommentMissing,
    /// 7.5.5: the file does not end with `%%EOF`.
    ///
    /// Remedy: write the file anew with `DocumentEditor::save` or
    /// `tpdf repair`, which ends it so. Look first whether the file is whole.
    EofMissing,
    /// 7.5.5: bytes other than end-of-line follow the final `%%EOF`.
    ///
    /// Remedy: write the file anew with `DocumentEditor::save` or
    /// `tpdf repair`, which leaves them out.
    BytesAfterEof {
        /// How many.
        count: u64,
    },
    /// 7.5.5: no `startxref` near the end of the file.
    ///
    /// Remedy: write the file anew with `DocumentEditor::save` or
    /// `tpdf repair`, which has one. Look first whether the file is whole.
    StartxrefMissing,
    /// 7.5.5: `startxref` names an offset that is neither a cross-reference
    /// table nor a cross-reference stream.
    ///
    /// Remedy: write the file anew with `DocumentEditor::save` or
    /// `tpdf repair`, which names its own table.
    StartxrefNotASection,

    // ---- the cross-reference sections (7.5.4, 7.5.6, 7.5.8) ---------------
    /// 7.5.4/7.5.8: a `/Prev` or `/XRefStm` link names no section.
    ///
    /// Remedy: write the file anew with `DocumentEditor::save` or
    /// `tpdf repair`, which has one table in place of the chain.
    SectionUnreadable,
    /// 7.5.6: a `/Prev` chain revisits a section it has already read.
    ///
    /// Remedy: write the file anew with `DocumentEditor::save` or
    /// `tpdf repair`, which has one table in place of the chain.
    PrevCycle,
    /// 7.5.4: a subsection header is not `first count`.
    ///
    /// Remedy: write the file anew with `DocumentEditor::save` or
    /// `tpdf repair`, which writes the table.
    SubsectionMalformed,
    /// 7.5.4: an entry is not the twenty bytes the clause requires — ten
    /// digits, a space, five digits, a space, `n` or `f`, and a two-byte
    /// end-of-line.
    ///
    /// Remedy: write the file anew with `DocumentEditor::save` or
    /// `tpdf repair`, which writes the table.
    EntryNotTwentyBytes,
    /// 7.5.4: a classic table is not followed by `trailer`.
    ///
    /// Remedy: write the file anew with `DocumentEditor::save` or
    /// `tpdf repair`, which writes the trailer.
    TableTrailerMissing,
    /// 7.5.8.2: `/W` is absent or is not three or more non-negative integers.
    ///
    /// Remedy: write the file anew with `DocumentEditor::save` or
    /// `tpdf repair`, which writes the table.
    XrefStreamWidthsBad,
    /// 7.5.8.2: `/Index` is present and is not an even-length array of
    /// non-negative integers.
    ///
    /// Remedy: write the file anew with `DocumentEditor::save` or
    /// `tpdf repair`, which writes the table.
    XrefStreamIndexBad,
    /// 7.5.8: the decoded stream is not exactly the declared number of rows.
    ///
    /// Remedy: write the file anew with `DocumentEditor::save` or
    /// `tpdf repair`, which writes the table.
    XrefStreamRowsWrong {
        /// Rows `/Index` (or `/Size`) accounts for.
        declared: u64,
        /// Rows the data holds.
        actual: u64,
    },
    /// 7.5.8.3: an entry type other than 0, 1 or 2.
    ///
    /// Remedy: write the file anew with `DocumentEditor::save` or
    /// `tpdf repair`, which writes the table. The entry may be of a later
    /// version of PDF than this engine reads.
    XrefStreamTypeUnknown {
        /// The type field's value.
        kind: u64,
    },

    // ---- the trailer (7.5.5 Table 15) -------------------------------------
    /// Table 15: no `/Root`.
    ///
    /// Remedy: write the file anew with `DocumentEditor::save` or
    /// `tpdf repair`, which names the catalog.
    TrailerRootMissing,
    /// Table 15: no `/Size`.
    ///
    /// Remedy: write the file anew with `DocumentEditor::save` or
    /// `tpdf repair`, which states the size.
    TrailerSizeMissing,
    /// 7.7.2: `/Root` does not resolve to a `/Type /Catalog` dictionary.
    ///
    /// Remedy: get a whole copy of the file, or have the program that made the
    /// document write its catalog again.
    RootNotACatalog,
    /// Table 15: `/Encrypt` is present and `/ID` is not.
    ///
    /// Remedy: write the file anew with `DocumentEditor::save` or
    /// `tpdf repair`, which writes the identifier. The document has to be
    /// opened with its password first.
    EncryptWithoutId,
    /// Table 15: `/ID` is present but is not two non-empty strings.
    ///
    /// Remedy: write the file anew with `DocumentEditor::save` or
    /// `tpdf repair`, which writes the identifier.
    IdMalformed,
    /// Table 15: `/Size` is not greater than the highest object number.
    ///
    /// Remedy: write the file anew with `DocumentEditor::save` or
    /// `tpdf repair`, which states the size.
    SizeTooSmall {
        /// What the trailer claims.
        declared: i64,
        /// The highest number any cross-reference entry defines.
        highest: u32,
    },

    // ---- the entries themselves (7.5.4) -----------------------------------
    /// 7.5.4: object zero is not present as the head of the free list.
    ///
    /// Remedy: write the file anew with `DocumentEditor::save` or
    /// `tpdf repair`, which writes the table.
    FreeHeadMissing,
    /// 7.5.4: object zero's generation is not 65535.
    ///
    /// Remedy: write the file anew with `DocumentEditor::save` or
    /// `tpdf repair`, which writes the table.
    FreeHeadGeneration {
        /// What the entry says.
        gen: u16,
    },
    /// 7.5.4: a free entry's `next` names an object that is in use.
    ///
    /// Remedy: write the file anew with `DocumentEditor::save` or
    /// `tpdf repair`, which writes the table.
    FreeNextNotFree {
        /// The object number it names.
        next: u32,
    },
    /// 7.5.5: an entry defines an object number at or above `/Size`, which a
    /// conforming reader must then ignore.
    ///
    /// Remedy: write the file anew with `DocumentEditor::save` or
    /// `tpdf repair`, which states a size that has the object.
    EntryPastSize {
        /// What the trailer claims.
        declared: i64,
    },
    /// 7.5.4: the bytes at the entry's offset are not an `N G obj` header.
    ///
    /// Remedy: write the file anew with `DocumentEditor::save` or
    /// `tpdf repair`, which has each object where its table says.
    ObjectHeaderAbsent,
    /// 7.5.4: the header at the entry's offset spells a different object.
    ///
    /// Remedy: write the file anew with `DocumentEditor::save` or
    /// `tpdf repair`, which has each object where its table says.
    ObjectHeaderMismatch {
        /// What the header spells.
        found: ObjRef,
    },
    /// 7.3.10: the object refers to another by a generation that one is not at,
    /// which is a reference to nothing and reads as null. This reader goes by
    /// the number alone.
    ///
    /// Remedy: write the file anew with `DocumentEditor::save` or
    /// `tpdf repair`, which has every object, and every reference to one, at
    /// generation zero.
    ReferenceGenerationWrong {
        /// The first such reference in it.
        to: ObjRef,
        /// The generation the object of that number is at.
        held: u16,
    },
    /// 7.3: re-parsing the object at its own offset needed a repair.
    ObjectRepaired(WarningKind),

    // ---- object streams (7.5.7) -------------------------------------------
    /// A type-2 entry names a container that is not a `/Type /ObjStm` stream.
    ///
    /// Remedy: write the file anew with `DocumentEditor::save` or
    /// `tpdf repair`, which packs the objects anew or leaves them by
    /// themselves.
    ObjStmNotAStream {
        /// The container it names.
        container: u32,
    },
    /// 7.5.7: the container has no direct `/N` and `/First`.
    ///
    /// Remedy: write the file anew with `DocumentEditor::save` or
    /// `tpdf repair`, which packs the objects anew or leaves them by
    /// themselves.
    ObjStmHeaderMissing {
        /// The container.
        container: u32,
    },
    /// 7.5.7: the entry's index is at or above the container's `/N`.
    ///
    /// Remedy: write the file anew with `DocumentEditor::save` or
    /// `tpdf repair`, which packs the objects anew or leaves them by
    /// themselves.
    ObjStmIndexOutOfRange {
        /// The container.
        container: u32,
        /// The index the entry names.
        index: u32,
    },
    /// 7.5.7: the pair at that index names a different object number.
    ///
    /// Remedy: write the file anew with `DocumentEditor::save` or
    /// `tpdf repair`, which packs the objects anew or leaves them by
    /// themselves.
    ObjStmNumberMismatch {
        /// The container.
        container: u32,
        /// The number the pair carries.
        found: u32,
    },
    /// 7.5.7: a pair's offset falls outside the decompressed stream.
    ///
    /// Remedy: write the file anew with `DocumentEditor::save` or
    /// `tpdf repair`, which packs the objects anew or leaves them by
    /// themselves.
    ObjStmOffsetOutOfRange {
        /// The container.
        container: u32,
    },

    // ---- the page tree (7.7.3) --------------------------------------------
    /// 7.7.3.2: a node reached from `/Kids` is neither `/Page` nor `/Pages`.
    ///
    /// Remedy: give the node its `/Type` with `DocumentEditor::set_entry`.
    PageNodeUntyped,
    /// 7.7.3.2: a node's `/Parent` does not name the node that reached it.
    /// The reader walks downwards only, so nothing else here ever looks.
    ///
    /// Remedy: give the node the `/Parent` that has it among its `/Kids`, with
    /// `DocumentEditor::set_entry`.
    PageParentWrong {
        /// What the node names, when it names anything.
        found: Option<ObjRef>,
    },
    /// 7.7.3.2: `/Count` is not the number of leaves below the node.
    ///
    /// Remedy: give the node its `/Count` with `DocumentEditor::set_entry`: the
    /// pages below it.
    PageCountWrong {
        /// What the node claims.
        declared: i64,
        /// What its subtree holds.
        actual: u64,
    },
    /// 7.7.3.2: `/Kids` is absent, or is not an array of references.
    ///
    /// Remedy: give the node the references of its pages with
    /// `DocumentEditor::set_entry`, or have the program that made the document
    /// write it again.
    KidsMalformed,
    /// 7.7.3.2: the tree reaches a node it has already visited.
    ///
    /// Remedy: take the node out of the second of the `/Kids` that have it,
    /// with `DocumentEditor::set_entry`.
    PageTreeCycle,
    /// 7.7.3.3: no `/MediaBox` on the page or any ancestor. The reader assumes
    /// US Letter and warns; nobody else has to.
    ///
    /// Remedy: give the page its size with `DocumentEditor::set_page_boundary`.
    MediaBoxAbsent,
    /// 7.7.3.3: `/MediaBox` is not four numbers, or encloses no area.
    ///
    /// Remedy: give the page its size with `DocumentEditor::set_page_boundary`.
    MediaBoxDegenerate,

    // ---- the outline (12.3.3) ---------------------------------------------
    /// 12.3.3: an item's `/Parent` does not name the node that reached it.
    ///
    /// Remedy: write the outline again with `DocumentEditor::set_outline`, from
    /// what `Document::outline` reads.
    OutlineParentWrong,
    /// 12.3.3: the sibling chain runs both ways, and this item's `/Prev` does
    /// not name the item before it. A reader that walks forward only — which
    /// this one does — cannot tell.
    ///
    /// Remedy: write the outline again with `DocumentEditor::set_outline`, from
    /// what `Document::outline` reads.
    OutlinePrevWrong,
    /// 12.3.3: an item's `/Next` does not name the item after it.
    ///
    /// Remedy: write the outline again with `DocumentEditor::set_outline`, from
    /// what `Document::outline` reads.
    OutlineNextWrong,
    /// 12.3.3: `/First` or `/Last` does not name the chain's own ends.
    ///
    /// Remedy: write the outline again with `DocumentEditor::set_outline`, from
    /// what `Document::outline` reads.
    OutlineEndsWrong,
    /// 12.3.3 Table 152: `/Count` is not the number of items the node exposes,
    /// negated when the node is closed.
    ///
    /// Remedy: write the outline again with `DocumentEditor::set_outline`, from
    /// what `Document::outline` reads.
    OutlineCountWrong {
        /// What the node claims.
        declared: i64,
        /// What it exposes.
        actual: i64,
    },
    /// 12.3.3: an item has no `/Title`.
    ///
    /// Remedy: write the outline again with `DocumentEditor::set_outline`, each
    /// entry with a title.
    OutlineTitleMissing,

    // ---- the resource graph (8.4, 8.7, 9.7) -------------------------------
    //
    // Every rule below names the entry at fault rather than getting a variant
    // of its own: they are one family — a dictionary this writer emits that
    // somebody else has to read — and a report wants to count the family and
    // read the entry.
    /// 7.8.3: a name in a resource dictionary resolves to nothing.
    ///
    /// Remedy: add the resource under that name with
    /// `DocumentEditor::add_resource`, or take the name out of what draws it.
    ResourceUnresolved,
    /// 11.6.4.4/11.3.5: a graphics state parameter dictionary entry is not
    /// what its table says.
    ///
    /// Remedy: give the entry a value that ISO 32000-2 Table 57 has for it,
    /// with `DocumentEditor::set_entry`.
    ExtGStateMalformed {
        /// The entry at fault.
        entry: &'static str,
    },
    /// 11.6.6: a transparency group's own dictionary.
    ///
    /// Remedy: mend the group's dictionary with `DocumentEditor::set_entry`, as
    /// 11.6.6 has it.
    GroupMalformed {
        /// The entry at fault.
        entry: &'static str,
    },
    /// 8.7.4.5: a shading dictionary.
    ///
    /// Remedy: mend the shading's dictionary with `DocumentEditor::set_entry`,
    /// as 8.7.4.5 has it. What it paints is left out or wrong until then.
    ShadingMalformed {
        /// The entry at fault.
        entry: &'static str,
    },
    /// 7.10: a function dictionary.
    ///
    /// Remedy: mend the function's dictionary with `DocumentEditor::set_entry`,
    /// as 7.10 has it. What it colours is wrong until then.
    FunctionMalformed {
        /// The entry at fault.
        entry: &'static str,
    },
    /// 8.7.3: a pattern dictionary.
    ///
    /// Remedy: mend the pattern's dictionary with `DocumentEditor::set_entry`,
    /// as 8.7.3 has it. What it paints is left out or wrong until then.
    PatternMalformed {
        /// The entry at fault.
        entry: &'static str,
    },
    /// 9.5–9.7: a font dictionary.
    ///
    /// Remedy: mend the font's dictionary with `DocumentEditor::set_entry`, as
    /// 9.5 has it, or have the program that made the document embed the font
    /// again.
    FontMalformed {
        /// The entry at fault.
        entry: &'static str,
    },
    /// 8.9/8.10: an image or form XObject.
    ///
    /// Remedy: mend the dictionary of the image or the form with
    /// `DocumentEditor::set_entry`, as 8.9 or 8.10 has it.
    XObjectMalformed {
        /// The entry at fault.
        entry: &'static str,
    },

    // ---- annotations (12.5) -----------------------------------------------
    /// 12.5.2 Table 164: an annotation with no `/Subtype`.
    ///
    /// Remedy: give the annotation its `/Subtype` with
    /// `DocumentEditor::set_entry`, or remove it.
    AnnotSubtypeMissing,
    /// 12.5.2: `/Rect` is not four numbers.
    ///
    /// Remedy: give the annotation a `/Rect` of four numbers with
    /// `DocumentEditor::set_entry`.
    AnnotRectMalformed,
    /// 12.5.2: `/Rect`'s corners are not in increasing order, so a viewer that
    /// takes them as given draws an inverted or empty hot spot.
    ///
    /// Remedy: give the annotation its `/Rect` with the lower left corner
    /// first, with `DocumentEditor::set_entry`.
    AnnotRectUnordered,
    /// 12.5.6.5: a link annotation names neither `/Dest` nor `/A`.
    ///
    /// Remedy: give the link a target with `DocumentEditor::set_link_target`,
    /// or remove it.
    LinkWithoutTarget,

    // ---- linearization (Annex F) ------------------------------------------
    /// F.3.3: a parameter dictionary that is not what it declares — `/L`
    /// against the file's own length, `/N` against the pages, `/O` against the
    /// first page's object, `/T` against the main table's first entry.
    ///
    /// Remedy: save the document again with `WriteOptions::linearize`, as
    /// `tpdf linearize` does, or without it.
    LinearizedParameterWrong {
        /// The entry at fault.
        entry: &'static str,
    },
    /// F.3/F.4: the primary hint stream cannot be read at all — no stream at
    /// `/H`, no `/S`, or a table that runs out mid-field.
    ///
    /// Remedy: save the document again with `WriteOptions::linearize`, as
    /// `tpdf linearize` does, or without it.
    HintStreamUnreadable,
    /// F.3/F.4: a hint table states a number the file's own object extents
    /// contradict.
    ///
    /// Remedy: save the document again with `WriteOptions::linearize`, as
    /// `tpdf linearize` does, or without it.
    HintValueWrong {
        /// What the number describes.
        entry: &'static str,
    },

    // ---- stream extents and filters (7.3.8, 7.4) --------------------------
    /// 7.3.8.2: `/Length` is absent, or indirect and unresolvable.
    ///
    /// Remedy: write the file anew with `DocumentEditor::save` or
    /// `tpdf repair`, which states the length.
    StreamLengthUnresolved,
    /// 7.3.8.1: the declared length does not reach `endstream`.
    ///
    /// Remedy: write the file anew with `DocumentEditor::save` or
    /// `tpdf repair`, which states the length.
    StreamLengthNotExact {
        /// What `/Length` claims.
        declared: u64,
        /// Where `endstream` actually is, measured from the first data byte,
        /// or `None` when the stream has none of its own.
        actual: Option<u64>,
    },
    /// 7.4: the filter chain refused the data.
    ///
    /// Remedy: have the program that made the document write the stream again:
    /// what it was to hold is not read, by any reader.
    StreamDoesNotDecode,

    // ---- the list of defects ----------------------------------------------
    /// More defects were found than a list has room for
    /// ([`crate::limits::ObjectLimits::max_warnings`]). Those before this one
    /// are the first that were found, and behind them one of each kind, each
    /// part of the file and each tier that is not among them: every rule that
    /// is broken is named, and how often is not told.
    ///
    /// Remedy: mend what the list names and look again, or open the document
    /// with a higher limit.
    DefectCapReached,
}

impl DefectKind {
    /// Which half of the verdict this rule belongs to.
    pub fn tier(self) -> Tier {
        match self {
            // Every rule so far is a property of the bytes the writer laid
            // down, so a rewrite of any document at all must be clean here.
            // The semantic tier arrives with the rules that read the
            // document's own dictionaries.
            // A repair is tiered by what it repaired: a rewrite re-serialises
            // every object and owns the result, but it copies stream *bytes*
            // and page dictionaries from its source, so a sloppy filter tail
            // or a page tree that loops is the source document's.
            DefectKind::Repaired(kind)
            | DefectKind::RepairedWhileReading(kind)
            | DefectKind::ObjectRepaired(kind) => repair_tier(kind),

            DefectKind::OpenedLenient(_)
            | DefectKind::HeaderMissing
            | DefectKind::HeaderVersionUnreadable
            | DefectKind::BinaryCommentMissing
            | DefectKind::EofMissing
            | DefectKind::BytesAfterEof { .. }
            | DefectKind::StartxrefMissing
            | DefectKind::StartxrefNotASection
            | DefectKind::SectionUnreadable
            | DefectKind::PrevCycle
            | DefectKind::SubsectionMalformed
            | DefectKind::EntryNotTwentyBytes
            | DefectKind::TableTrailerMissing
            | DefectKind::XrefStreamWidthsBad
            | DefectKind::XrefStreamIndexBad
            | DefectKind::XrefStreamRowsWrong { .. }
            | DefectKind::XrefStreamTypeUnknown { .. }
            | DefectKind::TrailerRootMissing
            | DefectKind::TrailerSizeMissing
            | DefectKind::EncryptWithoutId
            | DefectKind::IdMalformed
            | DefectKind::SizeTooSmall { .. }
            | DefectKind::FreeHeadMissing
            | DefectKind::FreeHeadGeneration { .. }
            | DefectKind::FreeNextNotFree { .. }
            | DefectKind::ReferenceGenerationWrong { .. }
            | DefectKind::EntryPastSize { .. }
            | DefectKind::ObjectHeaderAbsent
            | DefectKind::ObjectHeaderMismatch { .. }
            | DefectKind::ObjStmNotAStream { .. }
            | DefectKind::ObjStmHeaderMissing { .. }
            | DefectKind::ObjStmIndexOutOfRange { .. }
            | DefectKind::ObjStmNumberMismatch { .. }
            | DefectKind::ObjStmOffsetOutOfRange { .. }
            | DefectKind::StreamLengthUnresolved
            | DefectKind::StreamLengthNotExact { .. }
            | DefectKind::StreamDoesNotDecode
            | DefectKind::LinearizedParameterWrong { .. }
            | DefectKind::HintStreamUnreadable
            | DefectKind::HintValueWrong { .. } => Tier::Structure,

            // What the document says rather than how the file is laid out. A
            // rewrite inherits every one of these from its source, which is
            // why they are reported and never ratcheted.
            // The trailer is the writer's and `/Root` being *there* is its
            // business; what the object it names says about itself is the
            // document's, and a rewrite copies it through.
            DefectKind::RootNotACatalog
            | DefectKind::PageNodeUntyped
            | DefectKind::PageParentWrong { .. }
            | DefectKind::PageCountWrong { .. }
            | DefectKind::KidsMalformed
            | DefectKind::PageTreeCycle
            | DefectKind::MediaBoxAbsent
            | DefectKind::MediaBoxDegenerate
            | DefectKind::OutlineParentWrong
            | DefectKind::OutlinePrevWrong
            | DefectKind::OutlineNextWrong
            | DefectKind::OutlineEndsWrong
            | DefectKind::OutlineCountWrong { .. }
            | DefectKind::OutlineTitleMissing
            | DefectKind::AnnotSubtypeMissing
            | DefectKind::AnnotRectMalformed
            | DefectKind::AnnotRectUnordered
            | DefectKind::LinkWithoutTarget
            | DefectKind::ResourceUnresolved
            | DefectKind::ExtGStateMalformed { .. }
            | DefectKind::GroupMalformed { .. }
            | DefectKind::ShadingMalformed { .. }
            | DefectKind::FunctionMalformed { .. }
            | DefectKind::PatternMalformed { .. }
            | DefectKind::FontMalformed { .. }
            | DefectKind::XObjectMalformed { .. }
            // The writer's own are listed one of each kind at least.
            | DefectKind::DefectCapReached => Tier::Semantics,
        }
    }

    /// The part of the file that this rule is about. Each has one, and the match has no arm for
    /// the rest, so that a rule that comes is given its own.
    #[must_use]
    pub fn category(self) -> DefectCategory {
        match self {
            // What the reader repaired is a defect of the part that it repaired.
            DefectKind::Repaired(kind)
            | DefectKind::RepairedWhileReading(kind)
            | DefectKind::ObjectRepaired(kind) => repair_category(kind),

            // An offset was not its object's, or the tables led nowhere.
            DefectKind::OpenedLenient(_)
            | DefectKind::StartxrefMissing
            | DefectKind::StartxrefNotASection
            | DefectKind::SectionUnreadable
            | DefectKind::PrevCycle
            | DefectKind::SubsectionMalformed
            | DefectKind::EntryNotTwentyBytes
            | DefectKind::TableTrailerMissing
            | DefectKind::XrefStreamWidthsBad
            | DefectKind::XrefStreamIndexBad
            | DefectKind::XrefStreamRowsWrong { .. }
            | DefectKind::XrefStreamTypeUnknown { .. }
            // `/Size` is of the table, though the trailer has it (Table 15).
            | DefectKind::SizeTooSmall { .. }
            | DefectKind::EntryPastSize { .. }
            | DefectKind::FreeHeadMissing
            | DefectKind::FreeHeadGeneration { .. }
            | DefectKind::FreeNextNotFree { .. }
            | DefectKind::ObjectHeaderAbsent
            | DefectKind::ObjectHeaderMismatch { .. } => DefectCategory::CrossReference,

            DefectKind::StreamLengthUnresolved | DefectKind::StreamLengthNotExact { .. } => {
                DefectCategory::StreamLengths
            }

            DefectKind::EncryptWithoutId => DefectCategory::Encryption,

            DefectKind::LinearizedParameterWrong { .. }
            | DefectKind::HintStreamUnreadable
            | DefectKind::HintValueWrong { .. } => DefectCategory::Linearization,

            DefectKind::ObjStmNotAStream { .. }
            | DefectKind::ObjStmHeaderMissing { .. }
            | DefectKind::ObjStmIndexOutOfRange { .. }
            | DefectKind::ObjStmNumberMismatch { .. }
            | DefectKind::ObjStmOffsetOutOfRange { .. } => DefectCategory::ObjectStreams,

            DefectKind::PageNodeUntyped
            | DefectKind::PageParentWrong { .. }
            | DefectKind::PageCountWrong { .. }
            | DefectKind::KidsMalformed
            | DefectKind::PageTreeCycle
            | DefectKind::MediaBoxAbsent
            | DefectKind::MediaBoxDegenerate => DefectCategory::PageTree,

            DefectKind::HeaderMissing
            | DefectKind::HeaderVersionUnreadable
            | DefectKind::BinaryCommentMissing
            | DefectKind::EofMissing
            | DefectKind::BytesAfterEof { .. }
            | DefectKind::TrailerRootMissing
            | DefectKind::TrailerSizeMissing
            | DefectKind::IdMalformed => DefectCategory::FileFrame,

            DefectKind::ReferenceGenerationWrong { .. } => DefectCategory::Objects,

            DefectKind::StreamDoesNotDecode => DefectCategory::StreamData,

            DefectKind::RootNotACatalog
            | DefectKind::OutlineParentWrong
            | DefectKind::OutlinePrevWrong
            | DefectKind::OutlineNextWrong
            | DefectKind::OutlineEndsWrong
            | DefectKind::OutlineCountWrong { .. }
            | DefectKind::OutlineTitleMissing
            | DefectKind::AnnotSubtypeMissing
            | DefectKind::AnnotRectMalformed
            | DefectKind::AnnotRectUnordered
            | DefectKind::LinkWithoutTarget
            | DefectKind::ResourceUnresolved
            | DefectKind::ExtGStateMalformed { .. }
            | DefectKind::GroupMalformed { .. }
            | DefectKind::ShadingMalformed { .. }
            | DefectKind::FunctionMalformed { .. }
            | DefectKind::PatternMalformed { .. }
            | DefectKind::FontMalformed { .. }
            | DefectKind::XObjectMalformed { .. }
            | DefectKind::DefectCapReached => DefectCategory::Document,
        }
    }

    /// A short stable identifier, for a report's per-kind counts.
    pub fn as_str(self) -> &'static str {
        match self {
            DefectKind::OpenedLenient(_) => "opened-lenient",
            DefectKind::Repaired(_) => "repaired",
            DefectKind::RepairedWhileReading(_) => "repaired-while-reading",
            DefectKind::HeaderMissing => "header-missing",
            DefectKind::HeaderVersionUnreadable => "header-version-unreadable",
            DefectKind::BinaryCommentMissing => "binary-comment-missing",
            DefectKind::EofMissing => "eof-missing",
            DefectKind::BytesAfterEof { .. } => "bytes-after-eof",
            DefectKind::StartxrefMissing => "startxref-missing",
            DefectKind::StartxrefNotASection => "startxref-not-a-section",
            DefectKind::SectionUnreadable => "section-unreadable",
            DefectKind::PrevCycle => "prev-cycle",
            DefectKind::SubsectionMalformed => "subsection-malformed",
            DefectKind::EntryNotTwentyBytes => "entry-not-twenty-bytes",
            DefectKind::TableTrailerMissing => "table-trailer-missing",
            DefectKind::XrefStreamWidthsBad => "xref-stream-widths-bad",
            DefectKind::XrefStreamIndexBad => "xref-stream-index-bad",
            DefectKind::XrefStreamRowsWrong { .. } => "xref-stream-rows-wrong",
            DefectKind::XrefStreamTypeUnknown { .. } => "xref-stream-type-unknown",
            DefectKind::TrailerRootMissing => "trailer-root-missing",
            DefectKind::TrailerSizeMissing => "trailer-size-missing",
            DefectKind::RootNotACatalog => "root-not-a-catalog",
            DefectKind::EncryptWithoutId => "encrypt-without-id",
            DefectKind::IdMalformed => "id-malformed",
            DefectKind::SizeTooSmall { .. } => "size-too-small",
            DefectKind::FreeHeadMissing => "free-head-missing",
            DefectKind::FreeHeadGeneration { .. } => "free-head-generation",
            DefectKind::FreeNextNotFree { .. } => "free-next-not-free",
            DefectKind::ReferenceGenerationWrong { .. } => "reference-generation-wrong",
            DefectKind::EntryPastSize { .. } => "entry-past-size",
            DefectKind::ObjectHeaderAbsent => "object-header-absent",
            DefectKind::ObjectHeaderMismatch { .. } => "object-header-mismatch",
            DefectKind::ObjectRepaired(_) => "object-repaired",
            DefectKind::ObjStmNotAStream { .. } => "objstm-not-a-stream",
            DefectKind::ObjStmHeaderMissing { .. } => "objstm-header-missing",
            DefectKind::ObjStmIndexOutOfRange { .. } => "objstm-index-out-of-range",
            DefectKind::ObjStmNumberMismatch { .. } => "objstm-number-mismatch",
            DefectKind::ObjStmOffsetOutOfRange { .. } => "objstm-offset-out-of-range",
            DefectKind::StreamLengthUnresolved => "stream-length-unresolved",
            DefectKind::StreamLengthNotExact { .. } => "stream-length-not-exact",
            DefectKind::StreamDoesNotDecode => "stream-does-not-decode",
            DefectKind::LinearizedParameterWrong { .. } => "linearized-parameter-wrong",
            DefectKind::HintStreamUnreadable => "hint-stream-unreadable",
            DefectKind::HintValueWrong { .. } => "hint-value-wrong",
            DefectKind::PageNodeUntyped => "page-node-untyped",
            DefectKind::PageParentWrong { .. } => "page-parent-wrong",
            DefectKind::PageCountWrong { .. } => "page-count-wrong",
            DefectKind::KidsMalformed => "kids-malformed",
            DefectKind::PageTreeCycle => "page-tree-cycle",
            DefectKind::MediaBoxAbsent => "media-box-absent",
            DefectKind::MediaBoxDegenerate => "media-box-degenerate",
            DefectKind::OutlineParentWrong => "outline-parent-wrong",
            DefectKind::OutlinePrevWrong => "outline-prev-wrong",
            DefectKind::OutlineNextWrong => "outline-next-wrong",
            DefectKind::OutlineEndsWrong => "outline-ends-wrong",
            DefectKind::OutlineCountWrong { .. } => "outline-count-wrong",
            DefectKind::OutlineTitleMissing => "outline-title-missing",
            DefectKind::AnnotSubtypeMissing => "annot-subtype-missing",
            DefectKind::AnnotRectMalformed => "annot-rect-malformed",
            DefectKind::AnnotRectUnordered => "annot-rect-unordered",
            DefectKind::LinkWithoutTarget => "link-without-target",
            DefectKind::ResourceUnresolved => "resource-unresolved",
            DefectKind::ExtGStateMalformed { .. } => "ext-gstate-malformed",
            DefectKind::GroupMalformed { .. } => "group-malformed",
            DefectKind::ShadingMalformed { .. } => "shading-malformed",
            DefectKind::FunctionMalformed { .. } => "function-malformed",
            DefectKind::PatternMalformed { .. } => "pattern-malformed",
            DefectKind::FontMalformed { .. } => "font-malformed",
            DefectKind::XObjectMalformed { .. } => "xobject-malformed",
            DefectKind::DefectCapReached => "defect-cap-reached",
        }
    }
}

impl core::fmt::Display for DefectKind {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            DefectKind::OpenedLenient(level) => {
                write!(f, "the document opened at {level:?} rather than Trust")
            }
            DefectKind::Repaired(kind) => write!(f, "the reader repaired: {kind}"),
            DefectKind::RepairedWhileReading(kind) => {
                write!(f, "reading the file needed a repair: {kind}")
            }
            DefectKind::HeaderMissing => f.write_str("no %PDF- header at byte zero (7.5.2)"),
            DefectKind::HeaderVersionUnreadable => f.write_str("the header states no version"),
            DefectKind::BinaryCommentMissing => {
                f.write_str("no binary comment follows the header (7.5.2)")
            }
            DefectKind::EofMissing => f.write_str("the file does not end with %%EOF (7.5.5)"),
            DefectKind::BytesAfterEof { count } => {
                write!(f, "{count} bytes follow the final %%EOF (7.5.5)")
            }
            DefectKind::StartxrefMissing => f.write_str("no startxref near the end (7.5.5)"),
            DefectKind::StartxrefNotASection => {
                f.write_str("startxref names no cross-reference section (7.5.5)")
            }
            DefectKind::SectionUnreadable => {
                f.write_str("no cross-reference section at that offset (7.5.4)")
            }
            DefectKind::PrevCycle => f.write_str("the /Prev chain returns to a section (7.5.6)"),
            DefectKind::SubsectionMalformed => {
                f.write_str("a subsection header is not `first count` (7.5.4)")
            }
            DefectKind::EntryNotTwentyBytes => {
                f.write_str("an entry is not the twenty bytes 7.5.4 requires")
            }
            DefectKind::TableTrailerMissing => {
                f.write_str("the table is not followed by `trailer` (7.5.4)")
            }
            DefectKind::XrefStreamWidthsBad => {
                f.write_str("/W is not three non-negative integers (7.5.8.2)")
            }
            DefectKind::XrefStreamIndexBad => {
                f.write_str("/Index is not pairs of non-negative integers (7.5.8.2)")
            }
            DefectKind::XrefStreamRowsWrong { declared, actual } => write!(
                f,
                "the stream holds {actual} rows where /Index accounts for {declared} (7.5.8)"
            ),
            DefectKind::XrefStreamTypeUnknown { kind } => {
                write!(f, "entry type {kind} is not 0, 1 or 2 (7.5.8.3)")
            }
            DefectKind::TrailerRootMissing => f.write_str("the trailer has no /Root (Table 15)"),
            DefectKind::TrailerSizeMissing => f.write_str("the trailer has no /Size (Table 15)"),
            DefectKind::RootNotACatalog => f.write_str("/Root is not a /Type /Catalog (7.7.2)"),
            DefectKind::EncryptWithoutId => {
                f.write_str("/Encrypt is present and /ID is not (Table 15)")
            }
            DefectKind::IdMalformed => f.write_str("/ID is not two non-empty strings (Table 15)"),
            DefectKind::SizeTooSmall { declared, highest } => write!(
                f,
                "/Size {declared} does not cover object {highest} (Table 15)"
            ),
            DefectKind::FreeHeadMissing => f.write_str("object zero heads no free list (7.5.4)"),
            DefectKind::FreeHeadGeneration { gen } => {
                write!(f, "object zero's generation is {gen}, not 65535 (7.5.4)")
            }
            DefectKind::FreeNextNotFree { next } => {
                write!(f, "the free list points at {next}, which is in use (7.5.4)")
            }
            DefectKind::EntryPastSize { declared } => {
                write!(f, "this object is at or above /Size {declared} (Table 15)")
            }
            DefectKind::ReferenceGenerationWrong { to, held } => write!(
                f,
                "a reference to {} {} R names nothing: object {} is at generation {held} (7.3.10)",
                to.num, to.gen, to.num
            ),
            DefectKind::ObjectHeaderAbsent => {
                f.write_str("no N G obj header at the offset the table names (7.5.4)")
            }
            DefectKind::ObjectHeaderMismatch { found } => {
                write!(f, "the header at that offset spells {found} (7.5.4)")
            }
            DefectKind::ObjectRepaired(kind) => {
                write!(f, "re-parsing the object needed a repair: {kind}")
            }
            DefectKind::ObjStmNotAStream { container } => {
                write!(
                    f,
                    "object stream {container} is not a /Type /ObjStm (7.5.7)"
                )
            }
            DefectKind::ObjStmHeaderMissing { container } => {
                write!(f, "object stream {container} has no /N and /First (7.5.7)")
            }
            DefectKind::ObjStmIndexOutOfRange { container, index } => write!(
                f,
                "index {index} is past the end of object stream {container} (7.5.7)"
            ),
            DefectKind::ObjStmNumberMismatch { container, found } => write!(
                f,
                "object stream {container} carries {found} at that index (7.5.7)"
            ),
            DefectKind::ObjStmOffsetOutOfRange { container } => write!(
                f,
                "a pair of object stream {container} points outside it (7.5.7)"
            ),
            DefectKind::StreamLengthUnresolved => {
                f.write_str("/Length is absent or does not resolve (7.3.8.2)")
            }
            DefectKind::StreamLengthNotExact { declared, actual } => match actual {
                Some(actual) => write!(
                    f,
                    "/Length {declared} does not reach endstream, which is at {actual} (7.3.8.1)"
                ),
                None => write!(
                    f,
                    "/Length {declared} and no endstream of its own (7.3.8.1)"
                ),
            },
            DefectKind::StreamDoesNotDecode => f.write_str("the filter chain refused it (7.4)"),
            DefectKind::LinearizedParameterWrong { entry } => {
                write!(f, "the linearization dictionary's {entry} (Table F.1)")
            }
            DefectKind::HintStreamUnreadable => {
                f.write_str("the primary hint stream cannot be read (F.3)")
            }
            DefectKind::HintValueWrong { entry } => {
                write!(
                    f,
                    "the hint tables' {entry} is not what the file holds (F.3)"
                )
            }
            DefectKind::PageNodeUntyped => {
                f.write_str("a node in the page tree is neither /Page nor /Pages (7.7.3.2)")
            }
            DefectKind::PageParentWrong { found } => match found {
                Some(found) => write!(f, "/Parent names {found}, not the node above (7.7.3.2)"),
                None => f.write_str("no /Parent at all (7.7.3.2)"),
            },
            DefectKind::PageCountWrong { declared, actual } => write!(
                f,
                "/Count {declared} against {actual} leaves below it (7.7.3.2)"
            ),
            DefectKind::KidsMalformed => {
                f.write_str("/Kids is not an array of references (7.7.3.2)")
            }
            DefectKind::PageTreeCycle => f.write_str("the page tree loops (7.7.3.2)"),
            DefectKind::MediaBoxAbsent => {
                f.write_str("no /MediaBox on the page or any ancestor (7.7.3.3)")
            }
            DefectKind::MediaBoxDegenerate => {
                f.write_str("/MediaBox is not four numbers enclosing an area (7.7.3.3)")
            }
            DefectKind::OutlineParentWrong => {
                f.write_str("/Parent does not name the node above (12.3.3)")
            }
            DefectKind::OutlinePrevWrong => {
                f.write_str("/Prev does not name the item before (12.3.3)")
            }
            DefectKind::OutlineNextWrong => {
                f.write_str("/Next does not name the item after (12.3.3)")
            }
            DefectKind::OutlineEndsWrong => {
                f.write_str("/First and /Last do not name the chain's ends (12.3.3)")
            }
            DefectKind::OutlineCountWrong { declared, actual } => write!(
                f,
                "/Count {declared} where the node exposes {actual} (Table 152)"
            ),
            DefectKind::OutlineTitleMissing => {
                f.write_str("an outline item has no /Title (12.3.3)")
            }
            DefectKind::AnnotSubtypeMissing => {
                f.write_str("an annotation has no /Subtype (Table 164)")
            }
            DefectKind::AnnotRectMalformed => f.write_str("/Rect is not four numbers (12.5.2)"),
            DefectKind::AnnotRectUnordered => {
                f.write_str("/Rect's corners are not in increasing order (12.5.2)")
            }
            DefectKind::LinkWithoutTarget => {
                f.write_str("a link names neither /Dest nor /A (12.5.6.5)")
            }
            DefectKind::ResourceUnresolved => {
                f.write_str("a name in a resource dictionary resolves to nothing (7.8.3)")
            }
            DefectKind::ExtGStateMalformed { entry } => {
                write!(f, "the graphics state's {entry} (11.6.4.4)")
            }
            DefectKind::GroupMalformed { entry } => {
                write!(f, "the transparency group's {entry} (11.6.6)")
            }
            DefectKind::ShadingMalformed { entry } => {
                write!(f, "the shading's {entry} (8.7.4.5)")
            }
            DefectKind::FunctionMalformed { entry } => write!(f, "the function's {entry} (7.10)"),
            DefectKind::PatternMalformed { entry } => write!(f, "the pattern's {entry} (8.7.3)"),
            DefectKind::FontMalformed { entry } => write!(f, "the font's {entry} (9.7)"),
            DefectKind::XObjectMalformed { entry } => write!(f, "the XObject's {entry} (8.8)"),
            DefectKind::DefectCapReached => f.write_str("more defects were found than are listed"),
        }
    }
}

/// How many defects of each tier a verdict holds.
///
/// ```
/// # use tinker_pdf_cos::{tier_counts, validate, CosDocument, DocumentBuilder, Tier};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let document = CosDocument::open(builder.finish())?;
/// let counts = tier_counts(&validate(&document));
/// // A sound file has none of either, and each is told all the same.
/// assert_eq!((counts[&Tier::Structure], counts[&Tier::Semantics]), (0, 0));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[must_use]
pub fn tier_counts(defects: &[Defect]) -> BTreeMap<Tier, usize> {
    let mut out = BTreeMap::new();
    out.insert(Tier::Structure, 0);
    out.insert(Tier::Semantics, 0);
    for defect in defects {
        *out.entry(defect.kind.tier()).or_default() += 1;
    }
    out
}

/// How many defects of each category a verdict holds, those with none among them.
///
/// ```
/// # use tinker_pdf_cos::{category_counts, validate, CosDocument, DefectCategory, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let file = builder.finish();
/// // Without its end a file says nothing of where its objects are.
/// let cut = CosDocument::open(&file[..file.len() - 60])?;
/// let counts = category_counts(&validate(&cut));
/// assert!(counts[&DefectCategory::CrossReference] > 0);
/// assert_eq!(counts[&DefectCategory::PageTree], 0, "its page is there");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[must_use]
pub fn category_counts(defects: &[Defect]) -> BTreeMap<DefectCategory, usize> {
    let mut out = BTreeMap::from(DefectCategory::ALL.map(|category| (category, 0)));
    for defect in defects {
        *out.entry(defect.kind.category()).or_default() += 1;
    }
    out
}

/// How many defects of each kind a verdict holds, by label.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     kind_counts, validate, CosDocument, DocumentBuilder, DocumentEditor, WriteOptions,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # for _ in 0..3 {
/// #     builder.add_page(200.0, 100.0, |_| {});
/// # }
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # for page in 0..2 {
/// #     editor.remove_entry(&format!("/Root/Pages/Kids/{page}/MediaBox"))?;
/// # }
/// # let document = CosDocument::open(editor.save(&WriteOptions::default()))?;
/// // Two of three pages do not say how large they are.
/// let counts = kind_counts(&validate(&document));
/// assert_eq!(counts.into_iter().collect::<Vec<_>>(), [("media-box-absent", 2)]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[must_use]
pub fn kind_counts(defects: &[Defect]) -> BTreeMap<&'static str, usize> {
    let mut out = BTreeMap::new();
    for defect in defects {
        *out.entry(defect.kind.as_str()).or_default() += 1;
    }
    out
}

/// Validates an open document.
///
/// An encrypted document should already be authenticated: a stream this
/// validator cannot decrypt reads as one that does not decode, which is the
/// honest answer to being handed a locked file.
///
/// Of a document with more defects than its limits let be listed
/// ([`crate::limits::ObjectLimits::max_warnings`]) these are the first, with
/// one at least of every kind there is, so that [`kind_counts`],
/// [`category_counts`] and [`tier_counts`] name all that there are, and
/// [`DefectKind::DefectCapReached`] is the last of them.
#[must_use]
pub fn validate(doc: &CosDocument) -> Vec<Defect> {
    let mut v = Validator::of(doc, usize::MAX);
    v.go_through();
    v.out
}

/// [`validate`], counting into `work` what it went through: the rows of the
/// cross-reference, the tokens and the objects of its own parses, and the bytes
/// that it looked through ([`Stats::bytes_scanned`](crate::Stats)), with one step
/// more for each resource and each annotation of a page that it held to the
/// rules, and for each defect of one that it told another that has it.
///
/// Plumbing, for what holds that work to a bound.
#[doc(hidden)]
#[must_use]
pub fn validate_counted(doc: &CosDocument, work: &Work) -> Vec<Defect> {
    let mut v = Validator::of(doc, usize::MAX);
    v.go_through();
    v.steps.scanned = v.steps.scanned.saturating_add(v.headers.gone());
    v.steps.tally(work);
    v.out
}

/// One entry exactly as a section spells it, before any merge or repair.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum RawEntry {
    Free { next: u32, gen: u16 },
    Offset { offset: u64, gen: u16 },
    InStream { container: u32, index: u32 },
}

/// One cross-reference section, read from the bytes rather than from the
/// document's merged view of them.
struct Section {
    /// Where its `xref` keyword or its stream object begins. Annex F's `/T`
    /// names a byte inside the main one, so the offset has to survive the read.
    at: u64,
    entries: Vec<(u32, RawEntry)>,
    trailer: Dict,
}

/// How a section of the cross-reference is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SectionKind {
    /// A table, and a trailer behind it (7.5.4).
    Table,
    /// A stream, whose dictionary is its trailer (7.5.8).
    Stream,
}

/// A section of the cross-reference, as the file spells it.
#[derive(Clone, Debug, PartialEq)]
pub struct XrefSection {
    /// Where it stands.
    pub offset: u64,
    /// How it is written.
    pub kind: SectionKind,
    /// What it says of each object that it speaks of, by its number, in its order.
    pub entries: Vec<(u32, crate::XrefEntry)>,
    /// Its trailer.
    pub trailer: Dict,
}

/// The sections of the cross-reference of the file `doc` is read from, the newest first, each as
/// the file spells it and not as it is read: no entry is mended and none is left out for a newer
/// one. The chain is followed as far as it can be read; a file whose sections lead nowhere has
/// none. `None` for one that has more than `most` entries in them all, of which there is no use:
/// an entry may be a byte, and a million of them a thousand.
///
/// Plumbing, for what tells a person or a tool what a file says.
#[doc(hidden)]
#[must_use]
pub fn xref_sections(doc: &CosDocument, most: usize) -> Option<Vec<XrefSection>> {
    let mut reading = Validator::of(doc, most);
    let entry = |entry: RawEntry| match entry {
        RawEntry::Free { next, gen } => crate::XrefEntry::Free { next, gen },
        RawEntry::Offset { offset, gen } => crate::XrefEntry::Offset { offset, gen },
        RawEntry::InStream { container, index } => crate::XrefEntry::InStream {
            stream_num: container,
            idx: index,
        },
    };
    let sections = reading.sections();
    if reading.is_cut {
        return None;
    }
    let stated = sections.into_iter().map(|section| XrefSection {
        offset: section.at,
        kind: match header_at(doc.bytes(), section.at) {
            Some(_) => SectionKind::Stream,
            None => SectionKind::Table,
        },
        entries: section
            .entries
            .into_iter()
            .map(|(num, raw)| (num, entry(raw)))
            .collect(),
        trailer: section.trailer,
    });
    Some(stated.collect())
}

/// Which tier a repair belongs to, by what was repaired.
///
/// The file's syntax and its tables are the writer's whatever it was handed:
/// a rewrite re-serialises every object, so a lexical repair in the *output*
/// is this engine's own. Stream content and font programs are copied through,
/// and the page and outline trees are the source's dictionaries — a rewrite of
/// a document whose page tree loops produces a rewrite whose page tree loops.
fn repair_tier(kind: WarningKind) -> Tier {
    match kind {
        WarningKind::PageTreeCycle
        | WarningKind::PageTreeTruncated
        | WarningKind::MediaBoxMissing
        | WarningKind::PageCountMismatch
        | WarningKind::ContentTruncated
        | WarningKind::TreeCycle
        | WarningKind::TreeTruncated
        | WarningKind::TreeOddEntries
        | WarningKind::OutlineCycle
        | WarningKind::OutlineTruncated
        | WarningKind::PageLabelsTruncated
        | WarningKind::ArticleBroken
        | WarningKind::BeadUnplaced
        | WarningKind::PortfolioBroken
        | WarningKind::FieldTreeTruncated
        | WarningKind::ActionCycle
        | WarningKind::ActionsTruncated
        | WarningKind::FilterUnknown
        | WarningKind::FilterParamsBad
        | WarningKind::ImageCodecNotDecoded
        | WarningKind::Filter(_)
        | WarningKind::CMap(_)
        | WarningKind::PredefinedCMapUnknown(_)
        | WarningKind::PredefinedCMapApproximate(_)
        | WarningKind::MultipleMasterInstance(_)
        | WarningKind::Type42Program(_)
        | WarningKind::CalculatorTokenRefused(..)
        | WarningKind::EmbeddedFileChecksum
        | WarningKind::EmbeddedFileSize
        | WarningKind::FontWidthsTruncated => Tier::Semantics,
        _ => Tier::Structure,
    }
}

/// The part of the file that a repair was of, each by itself: none is left to an arm for the
/// rest.
fn repair_category(kind: WarningKind) -> DefectCategory {
    match kind {
        WarningKind::StartxrefMissing
        | WarningKind::StartxrefUnusable
        | WarningKind::XrefUnreadable
        | WarningKind::XrefSubsectionMalformed
        | WarningKind::XrefEntryMalformed
        | WarningKind::XrefTrailerMissing
        | WarningKind::XrefStreamWidthsBad
        | WarningKind::XrefStreamIndexBad
        | WarningKind::XrefStreamTruncated
        | WarningKind::XrefStreamUnknownType
        | WarningKind::XrefPrevCycle
        | WarningKind::XrefPrevBad
        | WarningKind::XrefChainCapHit
        | WarningKind::HybridXrefStmUnreadable
        | WarningKind::ObjectHeaderMismatch
        | WarningKind::ObjectRepaired
        | WarningKind::ObjectMissing
        | WarningKind::DocumentRescanned => DefectCategory::CrossReference,

        WarningKind::StreamKeywordBadEol
        | WarningKind::StreamLengthMissing
        | WarningKind::StreamLengthRecovered { .. }
        | WarningKind::StreamEndstreamMissing
        | WarningKind::StreamLengthNotAnInteger => DefectCategory::StreamLengths,

        WarningKind::SecurityHandler(_) => DefectCategory::Encryption,

        WarningKind::LinearizedLengthMismatch
        | WarningKind::LinearizedParametersUnusable
        | WarningKind::LinearizedHintsUnusable
        | WarningKind::LinearizedPageHintRejected => DefectCategory::Linearization,

        WarningKind::ObjStmNotAStream
        | WarningKind::ObjStmHeaderBad
        | WarningKind::ObjStmPairsTruncated
        | WarningKind::ObjStmEntryOutOfRange
        | WarningKind::ObjStmIndexMismatch
        | WarningKind::ObjStmEntryIsStream => DefectCategory::ObjectStreams,

        WarningKind::PageTreeCycle
        | WarningKind::PageTreeTruncated
        | WarningKind::MediaBoxMissing
        | WarningKind::PageCountMismatch => DefectCategory::PageTree,

        WarningKind::HeaderNotAtStart
        | WarningKind::HeaderMissing
        | WarningKind::TrailerSynthesized
        | WarningKind::RootSynthesized
        | WarningKind::RootMissing
        // No defect of any file, but of how one came ([`is_a_defect`]).
        | WarningKind::WholeFileFetched => DefectCategory::FileFrame,

        WarningKind::UnterminatedString
        | WarningKind::UnterminatedHexString
        | WarningKind::NonHexInHexString
        | WarningKind::BadNameEscape
        | WarningKind::NameTruncated
        | WarningKind::IntOverflowClamped
        | WarningKind::RealOverflowClamped
        | WarningKind::DoubledSign
        | WarningKind::ExponentNumber
        | WarningKind::MalformedNumberPrefix
        | WarningKind::StreamWithoutDict
        | WarningKind::DepthCapHit
        | WarningKind::ArrayCapHit
        | WarningKind::DictCapHit
        | WarningKind::UnterminatedArray
        | WarningKind::UnterminatedDict
        | WarningKind::MismatchedClose
        | WarningKind::DictKeyNotName
        | WarningKind::MissingDictValue
        | WarningKind::DuplicateDictKey
        | WarningKind::UnexpectedKeyword
        | WarningKind::UnexpectedToken
        | WarningKind::MissingEndobj
        | WarningKind::WarningCapReached
        | WarningKind::ObjectCycle
        | WarningKind::LoadDepthCapHit
        | WarningKind::ResolveDepthCapHit => DefectCategory::Objects,

        WarningKind::FilterUnknown
        | WarningKind::FilterParamsBad
        | WarningKind::ImageCodecNotDecoded
        | WarningKind::Filter(_) => DefectCategory::StreamData,

        WarningKind::ContentTruncated
        | WarningKind::TreeCycle
        | WarningKind::TreeTruncated
        | WarningKind::TreeOddEntries
        | WarningKind::OutlineCycle
        | WarningKind::OutlineTruncated
        | WarningKind::PageLabelsTruncated
        | WarningKind::ArticleBroken
        | WarningKind::BeadUnplaced
        | WarningKind::PortfolioBroken
        | WarningKind::FieldTreeTruncated
        | WarningKind::ActionCycle
        | WarningKind::ActionsTruncated
        | WarningKind::CMap(_)
        | WarningKind::PredefinedCMapUnknown(_)
        | WarningKind::PredefinedCMapApproximate(_)
        | WarningKind::MultipleMasterInstance(_)
        | WarningKind::Type42Program(_)
        | WarningKind::CalculatorTokenRefused(..)
        | WarningKind::FieldCharacterUnrepresentable { .. }
        | WarningKind::RichText(_)
        | WarningKind::EmbeddedFileChecksum
        | WarningKind::EmbeddedFileSize
        | WarningKind::FontWidthsTruncated => DefectCategory::Document,
    }
}

/// Whether a leniency the reader performed is a defect in the *file*.
///
/// Three are not, and say something about this build, or about how the file came
/// to it, rather than about the document:
///
/// - [`WarningKind::ImageCodecNotDecoded`] is 7.4.9 working. A JPEG stays a
///   JPEG until something wants pixels, and asking a DCT stream for bytes is
///   how the validator checks that the chain resolves at all.
/// - [`WarningKind::PredefinedCMapApproximate`] means the registry defines the
///   CMap and this build did not compile its table in. The file is right; the
///   binary is short. [`WarningKind::PredefinedCMapUnknown`] — no such CMap —
///   stays a defect, because that one is the document's.
/// - [`WarningKind::WholeFileFetched`] is a streamed file asked for whole, which
///   the validator itself does.
fn is_a_defect(kind: WarningKind) -> bool {
    !matches!(
        kind,
        WarningKind::ImageCodecNotDecoded
            | WarningKind::PredefinedCMapApproximate(_)
            | WarningKind::WholeFileFetched
    )
}

struct Validator<'a> {
    doc: &'a CosDocument,
    buf: &'a [u8],
    out: Vec<Defect>,
    /// Warning kinds already reported, so a file with ten thousand repairs of
    /// one kind produces one defect rather than ten thousand. The report wants
    /// to know which rules a corpus breaks, not every instance of one.
    seen_repairs: BTreeSet<&'static str>,
    /// Resources already checked. One font shared by a thousand pages is one
    /// font, and a pattern whose own resources name it back is a loop.
    visited: BTreeSet<ObjRef>,
    /// The page objects, in page order, as this module's own walk found them.
    /// Annex F's tables are stated per page, so they need the same order.
    pages: Vec<ObjRef>,
    /// How many defects are listed, beside one of each kind.
    most_listed: usize,
    /// The kinds of those that were found, each with its part of the file and
    /// its tier: a repair's are its warning's.
    kinds: BTreeSet<(DefectCategory, Tier, &'static str)>,
    /// Whether more were found than are listed.
    is_more: bool,
    /// How many entries of the cross-reference are gone through yet.
    room: usize,
    /// Whether there were more of them.
    is_cut: bool,
    /// The resources of forms and patterns that stood too deep within others to
    /// be gone into there, each with the object that a defect in them names.
    waiting: Vec<(Option<ObjRef>, Held)>,
    /// What several pages, forms or patterns may have, as far as it was gone
    /// through ([`Validator::go_over`]).
    shared: BTreeMap<Run, Shared>,
    /// What of that an entry is being held to its rules of, for what is found to
    /// be remembered.
    telling: Option<Telling>,
    /// How many resources stood in what is shared, in a pattern there.
    within: usize,
    /// The resources that were gone into, each with what has them, and whether
    /// they are being gone into yet.
    had: BTreeMap<(Whose, Option<ObjRef>), bool>,
    /// How often they were gone into again for what had them before.
    again: u32,
    /// What is remembered of where the entries lead.
    headers: Headers,
    /// What was read of the objects that entries for others lead to, by where the
    /// generation of each stands ([`Validator::body`]).
    led_to: BTreeMap<u64, Body>,
    /// What is remembered of where streams end whose lengths do not say so.
    ends: Mutex<Ends>,
    /// What this went through, for [`validate_counted`].
    steps: ParseSteps,
    /// Whether what is shared is gone through again for each that has it, which
    /// is what the tests hold it to.
    #[cfg(test)]
    is_plain: bool,
}

/// What it is that several pages, forms or patterns may have, for knowing it
/// when it is met again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Whose {
    /// The object that it is.
    Own(ObjRef),
    /// The resources that stand in a node of the page tree, which the pages
    /// below it have (7.7.3.4).
    Below(ObjRef),
    /// The nth resources that stand in something that is shared, and so are.
    Within(usize),
}

/// What is gone over in one go: the resources of one kind, or the annotations
/// of a page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Run {
    whose: Whose,
    /// Whether it stands in that, and is not that itself.
    is_within: bool,
    kind: Name,
}

/// The resources of a page, a form or a pattern (7.8.3): a dictionary, and
/// which one it is where another may have it too.
#[derive(Clone)]
struct Held {
    whose: Option<Whose>,
    is: Arc<Object>,
}

/// What a [`Run`] is over.
struct Shared {
    /// What was not held to the rules yet, the next of it last.
    left: Vec<Object>,
    /// What was found of the rest, which whoever has it is told.
    told: Vec<Told>,
}

/// What everyone is told who has something.
#[derive(Clone)]
enum Told {
    /// A defect, of an object or of whoever has it.
    Defect(Option<ObjRef>, DefectKind),
    /// The resources of a pattern that stands in it, which are to be gone into.
    Resources(Held),
}

/// An entry of something shared that is being held to its rules, for the first
/// that has it.
struct Telling {
    run: Run,
    /// What a defect of it names, where that is whoever has it: of an object it
    /// names that.
    at: Option<ObjRef>,
    /// How much was found of it.
    found: usize,
}

/// What an entry is told of the object it leads to, which is the same for every
/// one that leads there.
#[derive(Clone, Copy)]
struct Body {
    /// The first reference in it to an object that is at another generation.
    astray: Option<(ObjRef, u16)>,
    /// Of a stream, where its data begins and what is wrong of its length.
    data: Option<(u64, Option<DefectKind>)>,
}

impl Validator<'_> {
    /// One of `doc` that has said nothing yet, and that goes through `most` entries of its
    /// cross-reference.
    fn of(doc: &CosDocument, most: usize) -> Validator<'_> {
        Validator {
            doc,
            buf: doc.bytes(),
            out: Vec::new(),
            seen_repairs: BTreeSet::new(),
            visited: BTreeSet::new(),
            pages: Vec::new(),
            most_listed: doc.limits().objects.max_warnings,
            kinds: BTreeSet::new(),
            is_more: false,
            room: most,
            is_cut: false,
            waiting: Vec::new(),
            shared: BTreeMap::new(),
            telling: None,
            within: 0,
            had: BTreeMap::new(),
            again: 0,
            headers: Headers::default(),
            led_to: BTreeMap::new(),
            ends: Mutex::default(),
            steps: ParseSteps::default(),
            #[cfg(test)]
            is_plain: false,
        }
    }

    /// Holds the document to every rule.
    fn go_through(&mut self) {
        let before = self.doc.warnings().len();
        self.ladder();
        self.frame();
        let sections = self.sections();
        self.trailer(&sections);
        self.entries(&sections);
        self.semantics();
        self.linearization(&sections);
        self.repairs_raised_while_reading(before);
        if self.is_more {
            self.out.push(Defect {
                object: None,
                offset: None,
                kind: DefectKind::DefectCapReached,
            });
        }
    }

    /// Goes on to one more entry of the cross-reference: whether there is room for it.
    fn goes_on(&mut self) -> bool {
        self.steps.entries = self.steps.entries.saturating_add(1);
        self.is_cut |= self.room == 0;
        self.room = self.room.saturating_sub(1);
        !self.is_cut
    }

    fn report(&mut self, object: Option<ObjRef>, offset: Option<u64>, kind: DefectKind) {
        // The next that has it is told of itself what this one is of itself.
        let at = self.telling.as_ref().and_then(|telling| telling.at);
        self.remember(Told::Defect(object.filter(|_| object != at), kind));
        let of = (kind.category(), kind.tier(), kind.as_str());
        let is_first = self.kinds.insert(of);
        if self.out.len() >= self.most_listed && !is_first {
            self.is_more = true;
            return;
        }
        self.out.push(Defect {
            object,
            offset,
            kind,
        });
    }

    /// Remembers what was found of the entry of something shared that is being
    /// held to its rules, if one is.
    fn remember(&mut self, told: Told) {
        if let Some(telling) = &mut self.telling {
            if let Some(shared) = self.shared.get_mut(&telling.run) {
                shared.told.push(told);
                telling.found += 1;
            }
        }
    }

    // ---- the ladder --------------------------------------------------------

    /// Rule zero: the document opened without help.
    ///
    /// Everything else here reads structures. This reads the *reading* — a
    /// file whose offsets had to be repaired to be found is not one this
    /// engine may claim to have written correctly, whatever the repaired
    /// version then says.
    fn ladder(&mut self) {
        let level = self.doc.ladder_level();
        if level != LadderLevel::Trust {
            self.report(None, None, DefectKind::OpenedLenient(level));
        }
        for warning in self.doc.warnings() {
            if is_a_defect(warning.kind) && self.seen_repairs.insert(warning.kind.as_str()) {
                self.report(
                    warning.object,
                    Some(warning.offset),
                    DefectKind::Repaired(warning.kind),
                );
            }
        }
    }

    /// The repairs that only happen when somebody reads that far.
    ///
    /// Opening is lazy: a stream whose filter chain needs a leniency warns
    /// when it is decoded, not when the file opens. Validating decodes every
    /// stream, so the warnings the document gained in the meantime belong to
    /// the verdict — and they are the ones an ordinary open never shows.
    fn repairs_raised_while_reading(&mut self, before: usize) {
        for warning in self.doc.warnings().into_iter().skip(before) {
            if is_a_defect(warning.kind) && self.seen_repairs.insert(warning.kind.as_str()) {
                self.report(
                    warning.object,
                    Some(warning.offset),
                    DefectKind::RepairedWhileReading(warning.kind),
                );
            }
        }
    }

    // ---- the file frame ----------------------------------------------------

    fn frame(&mut self) {
        self.header();
        self.eof();
    }

    /// 7.5.2: `%PDF-N.M` at byte zero, then a comment of four bytes above 127.
    fn header(&mut self) {
        if !self.buf.starts_with(b"%PDF-") {
            self.report(None, Some(0), DefectKind::HeaderMissing);
            return;
        }
        let first_line_end = self
            .buf
            .iter()
            .position(|b| *b == b'\n' || *b == b'\r')
            .unwrap_or(self.buf.len());
        let version = self.buf.get(5..first_line_end).unwrap_or_default();
        let shaped = match version.iter().position(|b| *b == b'.') {
            Some(at) => {
                let (major, minor) = version.split_at(at);
                !major.is_empty()
                    && major.iter().all(u8::is_ascii_digit)
                    && minor.len() > 1
                    && minor.iter().skip(1).all(u8::is_ascii_digit)
            }
            None => false,
        };
        if !shaped {
            self.report(None, Some(5), DefectKind::HeaderVersionUnreadable);
        }

        // The comment line, wherever the header's end-of-line put it. Four
        // bytes above 127 is what 7.5.2 asks for and what transfer software
        // looks at; without them a well-meaning gateway rewrites the line
        // endings of a binary file and every offset in it moves.
        let mut at = first_line_end;
        while matches!(self.buf.get(at), Some(b'\r' | b'\n')) {
            at += 1;
        }
        let second_line_end = self
            .buf
            .iter()
            .skip(at)
            .position(|b| *b == b'\n' || *b == b'\r')
            .map_or(self.buf.len(), |p| at + p);
        let comment = self.buf.get(at..second_line_end).unwrap_or_default();
        let binary = comment.first() == Some(&b'%')
            && comment.iter().skip(1).filter(|b| **b > 127).count() >= 4;
        if !binary {
            self.report(None, Some(at as u64), DefectKind::BinaryCommentMissing);
        }
    }

    /// 7.5.5: the file ends `%%EOF`, and nothing but end-of-line follows it.
    fn eof(&mut self) {
        let mut end = self.buf.len();
        while let Some(byte) = end.checked_sub(1).and_then(|i| self.buf.get(i)) {
            if matches!(byte, b'\r' | b'\n' | b' ' | b'\t' | 0) {
                end -= 1;
            } else {
                break;
            }
        }
        if self.buf.get(end.saturating_sub(5)..end) == Some(&b"%%EOF"[..]) {
            return;
        }

        // A file that ends with something else may still hold a `%%EOF`
        // further back with a tail appended, and the two are worth telling
        // apart: one is a truncation, the other is somebody's concatenation.
        let window_start = self.buf.len().saturating_sub(limits::STARTXREF_SCAN_MAX);
        let window = self.buf.get(window_start..).unwrap_or_default();
        match rfind(window, b"%%EOF") {
            Some(at) => {
                let count = (window.len() - (at + 5)) as u64;
                self.report(
                    None,
                    Some((window_start + at) as u64),
                    DefectKind::BytesAfterEof { count },
                );
            }
            None => self.report(None, None, DefectKind::EofMissing),
        }
    }

    // ---- the cross-reference sections, read from the bytes -----------------

    /// Every section the file chains together, newest first.
    ///
    /// This is the part that cannot be borrowed from [`CosDocument`]: its
    /// table is merged, repaired and normalised, and several of the things
    /// this module most wants to check are exactly what that hides.
    fn sections(&mut self) -> Vec<Section> {
        let Some(start) = self.startxref() else {
            return Vec::new();
        };
        if !self.section_begins_at(start) {
            self.report(None, Some(start), DefectKind::StartxrefNotASection);
            return Vec::new();
        }

        let mut out = Vec::new();
        let mut visited: BTreeSet<u64> = BTreeSet::new();
        let mut chained = 0;
        let mut next = Some(start);
        while let Some(at) = next {
            if self.is_cut {
                break;
            }
            if !visited.insert(at) {
                self.report(None, Some(at), DefectKind::PrevCycle);
                break;
            }
            // No further than one past the document's own walk, whose limits
            // are then this one's: what stopped that walk is read here too.
            if chained > self.doc.sections() {
                break;
            }
            chained += 1;
            let Some(section) = self.section_at(at) else {
                self.report(None, Some(at), DefectKind::SectionUnreadable);
                break;
            };

            // 7.5.8.4: a hybrid file hangs a cross-reference stream off the
            // classic table, and the objects only it names are invisible to a
            // reader that ignores it.
            let hybrid = nonnegative(section.trailer.get_int(Name::XREF_STM));
            let prev = nonnegative(section.trailer.get_int(Name::PREV));
            out.push(section);
            if let Some(hybrid) = hybrid {
                if visited.insert(hybrid) {
                    match self.section_at(hybrid) {
                        Some(section) => out.push(section),
                        None => self.report(None, Some(hybrid), DefectKind::SectionUnreadable),
                    }
                }
            }
            next = prev;
        }
        out
    }

    /// 7.5.5: the offset the last `startxref` names.
    fn startxref(&mut self) -> Option<u64> {
        let window_start = self.buf.len().saturating_sub(limits::STARTXREF_SCAN_MAX);
        let window = self.buf.get(window_start..).unwrap_or_default();
        let Some(at) = rfind(window, b"startxref") else {
            self.report(None, None, DefectKind::StartxrefMissing);
            return None;
        };
        let digits: Vec<u8> = window
            .iter()
            .skip(at + 9)
            .skip_while(|b| matches!(b, b'\r' | b'\n' | b' ' | b'\t'))
            .take_while(|b| b.is_ascii_digit())
            .copied()
            .collect();
        match core::str::from_utf8(&digits)
            .ok()
            .and_then(|t| t.parse().ok())
        {
            Some(offset) => Some(offset),
            None => {
                self.report(
                    None,
                    Some((window_start + at) as u64),
                    DefectKind::StartxrefMissing,
                );
                None
            }
        }
    }

    /// Whether either spelling of a section begins exactly at `offset`.
    fn section_begins_at(&self, offset: u64) -> bool {
        let Ok(at) = usize::try_from(offset) else {
            return false;
        };
        if self.buf.get(at..).is_some_and(|r| r.starts_with(b"xref")) {
            return true;
        }
        header_at(self.buf, offset).is_some()
    }

    /// One section, whichever spelling it uses.
    fn section_at(&mut self, offset: u64) -> Option<Section> {
        let at = usize::try_from(offset).ok()?;
        if self.buf.get(at..).is_some_and(|r| r.starts_with(b"xref")) {
            self.classic_at(at)
        } else {
            self.xref_stream_at(offset)
        }
    }

    /// A classic table (7.5.4), entry by twenty-byte entry.
    fn classic_at(&mut self, at: usize) -> Option<Section> {
        let mut cursor = skip_space(self.buf, at + 4);
        let _ = at;
        let mut entries = Vec::new();

        loop {
            if self
                .buf
                .get(cursor..)
                .is_some_and(|r| r.starts_with(b"trailer"))
            {
                let mut sink = self.doc.sink();
                let parsed = parse_object_at(
                    self.buf,
                    (cursor + b"trailer".len()) as u64,
                    self.doc.names_table(),
                    &mut sink,
                );
                self.repairs(None, sink);
                let trailer = parsed.object.as_dict().cloned().unwrap_or_default();
                return Some(Section {
                    at: at as u64,
                    entries,
                    trailer,
                });
            }

            let Some((first, used)) = ascii_int(self.buf, cursor) else {
                self.report(None, Some(cursor as u64), DefectKind::TableTrailerMissing);
                return Some(Section {
                    at: at as u64,
                    entries,
                    trailer: Dict::new(),
                });
            };
            let spaced = skip_space(self.buf, cursor + used);
            let Some((count, used)) = ascii_int(self.buf, spaced) else {
                self.report(None, Some(cursor as u64), DefectKind::SubsectionMalformed);
                return Some(Section {
                    at: at as u64,
                    entries,
                    trailer: Dict::new(),
                });
            };
            cursor = skip_eol(self.buf, spaced + used);

            for index in 0..count {
                if !self.goes_on() {
                    return None;
                }
                let Some(row) = self.buf.get(cursor..cursor.saturating_add(20)) else {
                    self.report(None, Some(cursor as u64), DefectKind::EntryNotTwentyBytes);
                    return Some(Section {
                        at: at as u64,
                        entries,
                        trailer: Dict::new(),
                    });
                };
                match twenty_byte_entry(row) {
                    Some(entry) => {
                        if let Ok(number) = u32::try_from(first.saturating_add(index)) {
                            entries.push((number, entry));
                        }
                    }
                    None => self.report(None, Some(cursor as u64), DefectKind::EntryNotTwentyBytes),
                }
                cursor += 20;
            }
            cursor = skip_space(self.buf, cursor);
        }
    }

    /// A cross-reference stream (7.5.8), unpacked by its own `/W`.
    fn xref_stream_at(&mut self, offset: u64) -> Option<Section> {
        let reference = header_at(self.buf, offset)?;
        let mut sink = self.doc.sink();
        let parsed = parse_indirect_at(self.buf, offset, self.doc.names_table(), &mut sink)?;
        self.repairs(Some(reference), sink);
        let dict = parsed.object.as_stream()?.dict.clone();
        let xref = self.doc.intern(b"XRef");
        if dict.get_name(Name::TYPE) != Some(xref) {
            return None;
        }

        let widths: Option<Vec<usize>> = dict.get_array(Name::W).and_then(|w| {
            if w.len() < 3 {
                return None;
            }
            w.iter()
                .map(|value| {
                    value
                        .as_int()
                        .and_then(|v| usize::try_from(v).ok())
                        .filter(|v| *v <= 8)
                })
                .collect::<Option<Vec<usize>>>()
        });
        let Some(widths) = widths.filter(|w| w.iter().sum::<usize>() > 0) else {
            self.report(
                Some(reference),
                Some(offset),
                DefectKind::XrefStreamWidthsBad,
            );
            return Some(Section {
                at: offset,
                entries: Vec::new(),
                trailer: dict,
            });
        };

        let Ok(data) = self.doc.stream_decoded(reference) else {
            self.report(
                Some(reference),
                Some(offset),
                DefectKind::StreamDoesNotDecode,
            );
            return Some(Section {
                at: offset,
                entries: Vec::new(),
                trailer: dict,
            });
        };

        let row = widths.iter().take(3).sum::<usize>();
        let ranges: Vec<(u64, u64)> = match dict.get_array(Name::INDEX) {
            Some(index) => {
                let pairs: Option<Vec<u64>> = if index.len() % 2 == 0 {
                    index
                        .iter()
                        .map(|value| value.as_int().and_then(|v| u64::try_from(v).ok()))
                        .collect::<Option<Vec<u64>>>()
                } else {
                    None
                };
                match pairs {
                    Some(pairs) => pairs.chunks(2).map(|p| (p[0], p[1])).collect(),
                    None => {
                        self.report(
                            Some(reference),
                            Some(offset),
                            DefectKind::XrefStreamIndexBad,
                        );
                        Vec::new()
                    }
                }
            }
            // 7.5.8.2: the default is one range covering every object.
            None => match nonnegative(dict.get_int(Name::SIZE)) {
                Some(size) => vec![(0, size)],
                None => Vec::new(),
            },
        };

        let declared: u64 = ranges.iter().map(|(_, count)| *count).sum();
        let actual = (data.len() / row) as u64;
        if declared != actual {
            self.report(
                Some(reference),
                Some(offset),
                DefectKind::XrefStreamRowsWrong { declared, actual },
            );
        }

        let mut entries = Vec::new();
        let mut cursor = 0usize;
        for (first, count) in ranges {
            for index in 0..count {
                let Some(bytes) = data.get(cursor..cursor.saturating_add(row)) else {
                    break;
                };
                if !self.goes_on() {
                    return None;
                }
                cursor += row;
                // 7.5.8.2: a zero-width first field means every entry is
                // type 1, which is the one default this format has.
                let kind = if widths[0] == 0 {
                    1
                } else {
                    be(bytes, 0, widths[0])
                };
                let second = be(bytes, widths[0], widths[1]);
                let third = be(bytes, widths[0] + widths[1], widths[2]);
                let Ok(number) = u32::try_from(first.saturating_add(index)) else {
                    continue;
                };
                let entry = match kind {
                    0 => RawEntry::Free {
                        next: u32::try_from(second).unwrap_or(0),
                        gen: u16::try_from(third).unwrap_or(u16::MAX),
                    },
                    1 => RawEntry::Offset {
                        offset: second,
                        gen: u16::try_from(third).unwrap_or(0),
                    },
                    2 => RawEntry::InStream {
                        container: u32::try_from(second).unwrap_or(0),
                        index: u32::try_from(third).unwrap_or(0),
                    },
                    other => {
                        self.report(
                            Some(reference),
                            Some(offset),
                            DefectKind::XrefStreamTypeUnknown { kind: other },
                        );
                        continue;
                    }
                };
                entries.push((number, entry));
            }
        }

        Some(Section {
            at: offset,
            entries,
            trailer: dict,
        })
    }

    /// Parse-time repairs, one defect per distinct kind.
    fn repairs(&mut self, object: Option<ObjRef>, mut sink: WarningSink) {
        self.steps.add(sink.steps());
        for warning in sink.take() {
            if is_a_defect(warning.kind) && self.seen_repairs.insert(warning.kind.as_str()) {
                self.report(
                    object.or(warning.object),
                    Some(warning.offset),
                    DefectKind::ObjectRepaired(warning.kind),
                );
            }
        }
    }

    // ---- the trailer -------------------------------------------------------

    /// The newest section's trailer is the one a reader reads first, so it is
    /// the one held to Table 15.
    ///
    /// A file with no section has no trailer of its own to hold, and the
    /// ladder has already said its structure failed. What the object its
    /// root names says about itself is the document's whatever the file's
    /// structure (7.7.2), and a rewrite copies it through, so the root the
    /// document reads — its trailer as the repair scanner found it — is held
    /// to being a catalog all the same.
    fn trailer(&mut self, sections: &[Section]) {
        let Some(section) = sections.first() else {
            let doc = self.doc;
            if doc.trailer().contains_key(Name::ROOT) && !self.names_a_catalog(doc.trailer()) {
                self.report(None, None, DefectKind::RootNotACatalog);
            }
            return;
        };
        let trailer = &section.trailer;

        if trailer.contains_key(Name::ROOT) {
            if !self.names_a_catalog(trailer) {
                self.report(None, None, DefectKind::RootNotACatalog);
            }
        } else {
            self.report(None, None, DefectKind::TrailerRootMissing);
        }

        // 7.5.5 Table 15: /ID is required whenever /Encrypt is present. This
        // is the rule an outside reader found broken in this engine's output
        // and no test here did, which is why it is spelled out rather than
        // folded into a general required-keys loop.
        let has_id = trailer.contains_key(Name::ID);
        if trailer.contains_key(Name::ENCRYPT) && !has_id {
            self.report(None, None, DefectKind::EncryptWithoutId);
        }
        if has_id {
            let shaped = trailer.get_array(Name::ID).is_some_and(|id| {
                id.len() == 2
                    && id
                        .iter()
                        .all(|part| part.as_string().is_some_and(|s| !s.bytes.is_empty()))
            });
            if !shaped {
                self.report(None, None, DefectKind::IdMalformed);
            }
        }

        let highest = sections
            .iter()
            .flat_map(|s| s.entries.iter().map(|(num, _)| *num))
            .max()
            .unwrap_or(0);
        match trailer.get_int(Name::SIZE) {
            Some(declared) => {
                if declared <= i64::from(highest) {
                    self.report(None, None, DefectKind::SizeTooSmall { declared, highest });
                }
            }
            None => self.report(None, None, DefectKind::TrailerSizeMissing),
        }
    }

    /// Whether `trailer`'s `/Root` names a dictionary of `/Type /Catalog`
    /// (7.7.2), as this document resolves it.
    fn names_a_catalog(&self, trailer: &Dict) -> bool {
        let root = self.doc.resolve_key(trailer, Name::ROOT);
        let kind = root
            .as_dict()
            .and_then(|root| self.doc.resolve_key(root, Name::TYPE).as_name());
        kind == Some(self.doc.intern(b"Catalog"))
    }

    // ---- the entries, one object at a time ---------------------------------

    fn entries(&mut self, sections: &[Section]) {
        let mut reached = BTreeSet::new();
        if !sections.is_empty() {
            self.section_entries(sections, &mut reached);
        }
        self.streams_off_the_walk(&reached);
    }

    /// Every entry the sections spell, each held to the byte it names, and the
    /// objects the walk reached itself put in `reached`.
    fn section_entries(&mut self, sections: &[Section], reached: &mut BTreeSet<u32>) {
        let declared_size = sections
            .first()
            .and_then(|section| section.trailer.get_int(Name::SIZE));

        // Newest first, first writer wins — the same merge 7.5.6 requires of
        // a reader, performed here over sections this module read itself.
        let mut merged: BTreeMap<u32, RawEntry> = BTreeMap::new();
        for section in sections {
            for (num, entry) in &section.entries {
                merged.entry(*num).or_insert(*entry);
            }
        }

        // 7.5.4: object zero is always the head of the free list, at
        // generation 65535. A table without it is one several readers refuse
        // outright, and nothing in an ordinary read ever looks at it.
        match merged.get(&0) {
            Some(RawEntry::Free { gen, .. }) if *gen == u16::MAX => {}
            Some(RawEntry::Free { gen, .. }) => {
                let gen = *gen;
                self.report(None, None, DefectKind::FreeHeadGeneration { gen });
            }
            _ => self.report(None, None, DefectKind::FreeHeadMissing),
        }

        // Every distinct entry any section spells, deduplicated: a linearized
        // file names its first page's objects in two tables and there is no
        // reason to check them twice, but an *older* revision's entry still
        // has to point at a real header.
        let distinct: BTreeSet<(u32, RawEntry)> = crate::sort::set(
            sections
                .iter()
                .flat_map(|section| section.entries.iter().copied()),
        );
        // The generation each object is at that its entry and its own header
        // agree on, which is what a reference to it states (7.3.10).
        let mut held: BTreeMap<u32, u16> = BTreeMap::new();
        for (num, entry) in distinct {
            let is_read = merged.get(&num) == Some(&entry);
            match entry {
                RawEntry::Offset { offset, gen } => {
                    if self.entry_header(num, gen, offset) && is_read {
                        held.insert(num, gen);
                    }
                }
                RawEntry::InStream { .. } if is_read => {
                    held.insert(num, 0);
                }
                _ => {}
            }
        }
        if let Some(section) = sections.first() {
            let mut stated = section.trailer.iter();
            let astray = stated.find_map(|(_, value)| astray(value, &held, 0));
            self.references(None, None, astray);
        }

        let mut packed: BTreeMap<u32, Vec<(u32, u32)>> = BTreeMap::new();
        for (num, entry) in &merged {
            if let RawEntry::InStream { container, index } = *entry {
                packed.entry(container).or_default().push((*num, index));
            }
        }
        let mut misplaced: BTreeMap<u32, Vec<(ObjRef, DefectKind)>> = BTreeMap::new();

        let merged_entries: Vec<(u32, RawEntry)> =
            merged.iter().map(|(num, entry)| (*num, *entry)).collect();
        for (num, entry) in merged_entries {
            if let Some(declared) = declared_size {
                if i64::from(num) >= declared {
                    self.report(
                        Some(ObjRef::new(num, 0)),
                        None,
                        DefectKind::EntryPastSize { declared },
                    );
                }
            }
            match entry {
                RawEntry::Free { next, .. } => {
                    // The chain must stay inside the free entries. A `next` of
                    // zero is the terminator, and an object number with no
                    // entry at all reads as free (7.5.4), so only a number
                    // that is defined and in use is a broken link.
                    let in_use = matches!(
                        merged.get(&next),
                        Some(RawEntry::Offset { .. } | RawEntry::InStream { .. })
                    );
                    if next != 0 && in_use {
                        self.report(
                            Some(ObjRef::new(num, 0)),
                            None,
                            DefectKind::FreeNextNotFree { next },
                        );
                    }
                }
                RawEntry::Offset { offset, gen } => {
                    if self.body(num, gen, offset, &held) {
                        reached.insert(num);
                    }
                }
                RawEntry::InStream { container, .. } => {
                    // A container is read where the first entry that names it
                    // stands, for all of them: one holds as many objects as
                    // its writer liked, and its numbers are read whole.
                    if let Some(members) = packed.remove(&container) {
                        misplaced.extend(self.in_container(container, &members));
                    }
                    for (r, kind) in misplaced.remove(&num).unwrap_or_default() {
                        self.report(Some(r), None, kind);
                    }
                    let r = ObjRef::new(num, 0);
                    if let Ok(object) = self.doc.get(r) {
                        self.references(Some(r), None, astray(&object, &held, 0));
                    }
                }
            }
        }
    }

    /// 7.4: every stream the reader found decodes, whether or not the walk of
    /// the sections reached it.
    ///
    /// The walk holds each entry to the byte it names, so it reads an object
    /// only where a section says it is. A document the reader opened by
    /// scanning has no section to walk, and an entry that names a byte that
    /// is not its object leaves the object unread there; the reader found
    /// those objects all the same, and a reader decodes their streams as it
    /// decodes any other. So this does too, through the reader's own table,
    /// and the repairs a decode needs are this reading's like any other's
    /// ([`Validator::repairs_raised_while_reading`]). Without it a verdict
    /// would say nothing of a stream's data whose tables it could not walk,
    /// and a rewrite that copies the stream through, whose tables it can, would
    /// be held to an input that never read it.
    fn streams_off_the_walk(&mut self, reached: &BTreeSet<u32>) {
        let unreached: Vec<(ObjRef, u64)> =
            self.doc
                .xref()
                .iter()
                .filter(|(num, _)| !reached.contains(num))
                .filter_map(|(num, entry)| match entry {
                    crate::xref::XrefEntry::Offset { offset, gen } => {
                        Some((ObjRef::new(num, gen), offset))
                    }
                    // 7.5.7: an object stream holds no stream, and a free entry
                    // holds nothing.
                    crate::xref::XrefEntry::InStream { .. }
                    | crate::xref::XrefEntry::Free { .. } => None,
                })
                .collect();
        for (r, offset) in unreached {
            let is_stream = self
                .doc
                .get(r)
                .is_ok_and(|object| object.as_stream().is_some());
            if is_stream && self.doc.stream_decoded(r).is_err() {
                self.report(Some(r), Some(offset), DefectKind::StreamDoesNotDecode);
            }
        }
    }

    /// The header must begin at that byte, not near it.
    ///
    /// This is the rule the tolerant reader cannot have: its own header lookup
    /// lexes, so it skips whitespace and comments first, and an entry pointing
    /// at the binary comment six bytes before object 1 opens at Trust with no
    /// warning at all. 7.5.4 says the entry is the offset *of* the object, and
    /// a table of nearly-right offsets is a file that only opens because
    /// everybody's reader searches. Whether it is there.
    fn entry_header(&mut self, num: u32, gen: u16, offset: u64) -> bool {
        let r = ObjRef::new(num, gen);
        let placed = self.placed(offset);
        let kind = match exact_header(self.buf, offset, placed) {
            Some(found) if found == r => return true,
            Some(found) => DefectKind::ObjectHeaderMismatch { found },
            None => DefectKind::ObjectHeaderAbsent,
        };
        self.report(Some(r), Some(offset), kind);
        false
    }

    /// What [`astray`] found in one object, or in the trailer.
    fn references(&mut self, r: Option<ObjRef>, offset: Option<u64>, found: Option<(ObjRef, u16)>) {
        if let Some((to, held)) = found {
            self.report(r, offset, DefectKind::ReferenceGenerationWrong { to, held });
        }
    }

    /// The object body at a type-1 entry, and its stream extent; and whether
    /// the walk reached the object itself there — its stream, which
    /// [`Validator::stream`] decodes as the reader has it, or a body that is
    /// not a stream under the object's own header.
    ///
    /// Any number of entries may lead to an object that is another's, from the
    /// white space before it or from its first byte. It is read once for them.
    fn body(&mut self, num: u32, gen: u16, offset: u64, held: &BTreeMap<u32, u16>) -> bool {
        let r = ObjRef::new(num, gen);
        let Some(placed) = self.placed(offset).filter(|placed| placed.is_whole) else {
            return false;
        };
        let is_its_own = exact_header(self.buf, offset, Some(placed)) == Some(r);
        let known = self.led_to.get(&placed.gen_at).filter(|_| !is_its_own);
        let body = match known.copied() {
            Some(body) => body,
            None => {
                let Some(body) = self.read(r, offset, held) else {
                    return false;
                };
                if !is_its_own {
                    self.led_to.insert(placed.gen_at, body);
                }
                body
            }
        };
        self.references(Some(r), Some(offset), body.astray);
        let Some((data_start, extent)) = body.data else {
            return is_its_own;
        };
        self.stream(r, data_start, extent);
        true
    }

    /// The header behind `offset`, wherever it stands. However many entries lead
    /// into one, what is before it and in it is gone over once.
    fn placed(&mut self, offset: u64) -> Option<Placed> {
        let mut buf = self.buf;
        let Ok(placed) = self.headers.placed(&mut buf, offset);
        placed
    }

    /// The object that the entry for `r` leads to at `offset`, if one is there,
    /// with the repairs that the reading of it took told.
    fn read(&mut self, r: ObjRef, offset: u64, held: &BTreeMap<u32, u16>) -> Option<Body> {
        let mut sink = self.doc.sink();
        let parsed = parse_indirect_at(self.buf, offset, self.doc.names_table(), &mut sink)?;
        count::body();
        self.repairs(Some(r), sink);
        let stream = parsed.object.as_stream();
        Some(Body {
            astray: astray(&parsed.object, held, 0),
            data: stream.map(|stream| (stream.data_start, self.extent(stream))),
        })
    }

    /// The stream `r`, whose data begins at `data_start`: what is wrong of its
    /// length, and whether its chain decodes.
    fn stream(&mut self, r: ObjRef, data_start: u64, extent: Option<DefectKind>) {
        if let Some(kind) = extent {
            self.report(Some(r), Some(data_start), kind);
        }
        if extent == Some(DefectKind::StreamLengthUnresolved) {
            return;
        }

        // 7.4: the bytes are what the filter chain says they are. An image codec
        // handing its data back still encoded is not a failure — 7.4.9 leaves a
        // JPEG a JPEG until something wants pixels — so this asks the decoder for
        // an error rather than for a size.
        if self.doc.stream_decoded(r).is_err() {
            self.report(Some(r), Some(data_start), DefectKind::StreamDoesNotDecode);
        }
    }

    /// What is wrong of the length of `stream`: 7.3.8 has it reach `endstream`
    /// exactly.
    fn extent(&mut self, stream: &StreamObj) -> Option<DefectKind> {
        // 7.3.8.2: an indirect /Length is legal, so it is resolved here — but
        // through the store's plain lookup, never through a recovery.
        let declared = match stream.len_hint {
            Some(len) => Some(len),
            None => stream
                .dict
                .get_ref(Name::LENGTH)
                .and_then(|at| self.doc.get(at).ok())
                .and_then(|value| value.as_int())
                .and_then(|value| u64::try_from(value).ok()),
        };
        let Some(declared) = declared else {
            return Some(DefectKind::StreamLengthUnresolved);
        };

        // Where `endstream` must be: immediately after the data, give or take
        // the end-of-line 7.3.8.1 permits. This is the check the reader
        // performs *and repairs*; here the repair is the defect.
        let start = usize::try_from(stream.data_start).unwrap_or(usize::MAX);
        let claimed_end = usize::try_from(stream.data_start.saturating_add(declared))
            .unwrap_or(usize::MAX)
            .min(self.buf.len());
        let mut at = claimed_end;
        let mut skipped = 0usize;
        while skipped < limits::MAX_STREAM_EOL_SKIP
            && matches!(self.buf.get(at), Some(b'\r' | b'\n' | b' ' | b'\t'))
        {
            at += 1;
            skipped += 1;
        }
        let behind = self.buf.get(at..).unwrap_or_default();
        (!behind.starts_with(b"endstream")).then(|| {
            // Any number of streams may have none of their own.
            let view = Bytes::Whole(self.buf);
            let mut within = Within::all(&view, &self.ends);
            let start = start as u64;
            let actual = match within.end_of(start) {
                Ok(End::Endstream(at)) => Some(at - start),
                _ => None,
            };
            self.steps.scanned = self.steps.scanned.saturating_add(within.gone());
            DefectKind::StreamLengthNotExact { declared, actual }
        })
    }

    /// The type-2 entries that name `container`, each an object's number and
    /// the index the table gives it: the container is real and carries that
    /// object at that index. What is wrong of each, by its number.
    ///
    /// 7.5.7's prologue is read here rather than through `objstm`, which
    /// recovers pairs by lexing until they stop making sense. A container
    /// whose `/N` is a lie is exactly what that recovery hides.
    fn in_container(
        &self,
        container: u32,
        members: &[(u32, u32)],
    ) -> Vec<(u32, Vec<(ObjRef, DefectKind)>)> {
        count::container();
        let holder = ObjRef::new(container, 0);
        let every = |kind: DefectKind| {
            let each = members.iter();
            each.map(|&(num, _)| (num, vec![(ObjRef::new(num, 0), kind)]))
                .collect()
        };

        let obj_stm = self.doc.intern(b"ObjStm");
        let object = self.doc.get(holder).ok();
        let stream = object.as_deref().and_then(Object::as_stream);
        let Some(dict) = stream
            .map(|stream| &stream.dict)
            .filter(|dict| dict.get_name(Name::TYPE) == Some(obj_stm))
        else {
            return every(DefectKind::ObjStmNotAStream { container });
        };
        let (count, first) = match (dict.get_int(Name::N), dict.get_int(Name::FIRST)) {
            (Some(n), Some(first)) if n >= 0 && first >= 0 => (n as u64, first as u64),
            _ => return every(DefectKind::ObjStmHeaderMissing { container }),
        };

        // Decoded only for an entry the count lets through.
        let is_there = |index: u32| u64::from(index) < count;
        let data = match members.iter().any(|&(_, index)| is_there(index)) {
            true => self.doc.stream_decoded(holder).ok(),
            false => Some(Vec::new()),
        };
        let first = usize::try_from(first).unwrap_or(usize::MAX);
        let pairs = integers(
            data.as_deref()
                .and_then(|data| data.get(..first))
                .unwrap_or(&[]),
        );

        let mut out = Vec::new();
        for &(num, index) in members {
            let r = ObjRef::new(num, 0);
            let mut wrong = Vec::new();
            let wanted = usize::try_from(index)
                .unwrap_or(usize::MAX)
                .saturating_mul(2);
            let pair = (pairs.get(wanted), pairs.get(wanted.saturating_add(1)));
            match (&data, pair) {
                _ if !is_there(index) => {
                    wrong.push((r, DefectKind::ObjStmIndexOutOfRange { container, index }));
                }
                (None, _) => wrong.push((holder, DefectKind::StreamDoesNotDecode)),
                (Some(data), _) if first > data.len() => {
                    wrong.push((r, DefectKind::ObjStmOffsetOutOfRange { container }));
                }
                (Some(data), (Some(found), Some(at))) => {
                    if *found != i64::from(num) {
                        let found = u32::try_from(*found).unwrap_or(u32::MAX);
                        wrong.push((r, DefectKind::ObjStmNumberMismatch { container, found }));
                    }
                    let body = first.saturating_add(usize::try_from(*at).unwrap_or(usize::MAX));
                    if body >= data.len() {
                        wrong.push((r, DefectKind::ObjStmOffsetOutOfRange { container }));
                    }
                }
                _ => wrong.push((r, DefectKind::ObjStmIndexOutOfRange { container, index })),
            }
            if !wrong.is_empty() {
                out.push((num, wrong));
            }
        }
        out
    }
}

/// How many containers a validation read the numbers of, and how many objects
/// it read where an entry leads, which the unit tests hold.
#[cfg(test)]
pub(crate) mod count {
    use core::cell::Cell;

    std::thread_local! {
        static CONTAINERS: Cell<u64> = const { Cell::new(0) };
        static BODIES: Cell<u64> = const { Cell::new(0) };
    }

    /// One container's numbers read.
    pub(crate) fn container() {
        CONTAINERS.with(|containers| containers.set(containers.get() + 1));
    }

    /// One object read.
    pub(crate) fn body() {
        BODIES.with(|bodies| bodies.set(bodies.get() + 1));
    }

    /// The containers read on this thread since the last call.
    pub(crate) fn take() -> u64 {
        CONTAINERS.with(Cell::take)
    }

    /// The objects read on this thread since the last call.
    pub(crate) fn take_bodies() -> u64 {
        BODIES.with(Cell::take)
    }
}

#[cfg(not(test))]
mod count {
    pub(super) fn container() {}
    pub(super) fn body() {}
}

/// The names the semantic rules need beyond the pre-interned set.
///
/// Interned once rather than per node: a page tree is walked whole, and a
/// thousand-page document would otherwise take the intern table's lock ten
/// thousand times to ask the same eleven questions.
struct SemNames {
    page: Name,
    resources: Name,
    font: Name,
    x_object: Name,
    ext_g_state: Name,
    shading: Name,
    pattern: Name,
    group: Name,
    s: Name,
    cs: Name,
    transparency: Name,
    ca_lower: Name,
    ca_upper: Name,
    bm: Name,
    smask: Name,
    none: Name,
    g: Name,
    alpha: Name,
    luminosity: Name,
    shading_type: Name,
    coords: Name,
    function: Name,
    function_type: Name,
    domain: Name,
    range: Name,
    c0: Name,
    c1: Name,
    n_key: Name,
    functions: Name,
    bounds: Name,
    encode: Name,
    size: Name,
    bits_per_sample: Name,
    pattern_type: Name,
    paint_type: Name,
    tiling_type: Name,
    bbox: Name,
    x_step: Name,
    y_step: Name,
    form: Name,
    image: Name,
    width: Name,
    height: Name,
    color_space: Name,
    bits_per_component: Name,
    image_mask: Name,
    type0: Name,
    type3: Name,
    encoding: Name,
    descendant_fonts: Name,
    cid_system_info: Name,
    registry: Name,
    ordering: Name,
    supplement: Name,
    cid_to_gid_map: Name,
    widths_key: Name,
    font_descriptor: Name,
    flags: Name,
    to_unicode: Name,
    base_font: Name,
    annots: Name,
    subtype: Name,
    rect: Name,
    link: Name,
    dest: Name,
    action: Name,
    outlines: Name,
    last: Name,
    next: Name,
    title: Name,
}

impl SemNames {
    fn new(doc: &CosDocument) -> SemNames {
        SemNames {
            page: doc.intern(b"Page"),
            resources: Name::RESOURCES,
            font: doc.intern(b"Font"),
            x_object: doc.intern(b"XObject"),
            ext_g_state: doc.intern(b"ExtGState"),
            shading: doc.intern(b"Shading"),
            pattern: doc.intern(b"Pattern"),
            group: doc.intern(b"Group"),
            s: doc.intern(b"S"),
            cs: doc.intern(b"CS"),
            transparency: doc.intern(b"Transparency"),
            ca_lower: doc.intern(b"ca"),
            ca_upper: doc.intern(b"CA"),
            bm: doc.intern(b"BM"),
            smask: doc.intern(b"SMask"),
            none: doc.intern(b"None"),
            g: doc.intern(b"G"),
            alpha: doc.intern(b"Alpha"),
            luminosity: doc.intern(b"Luminosity"),
            shading_type: doc.intern(b"ShadingType"),
            coords: doc.intern(b"Coords"),
            function: doc.intern(b"Function"),
            function_type: doc.intern(b"FunctionType"),
            domain: doc.intern(b"Domain"),
            range: doc.intern(b"Range"),
            c0: doc.intern(b"C0"),
            c1: doc.intern(b"C1"),
            n_key: doc.intern(b"N"),
            functions: doc.intern(b"Functions"),
            bounds: doc.intern(b"Bounds"),
            encode: doc.intern(b"Encode"),
            size: doc.intern(b"Size"),
            bits_per_sample: doc.intern(b"BitsPerSample"),
            pattern_type: doc.intern(b"PatternType"),
            paint_type: doc.intern(b"PaintType"),
            tiling_type: doc.intern(b"TilingType"),
            bbox: doc.intern(b"BBox"),
            x_step: doc.intern(b"XStep"),
            y_step: doc.intern(b"YStep"),
            form: doc.intern(b"Form"),
            image: doc.intern(b"Image"),
            width: doc.intern(b"Width"),
            height: doc.intern(b"Height"),
            color_space: doc.intern(b"ColorSpace"),
            bits_per_component: doc.intern(b"BitsPerComponent"),
            image_mask: doc.intern(b"ImageMask"),
            type0: doc.intern(b"Type0"),
            type3: doc.intern(b"Type3"),
            encoding: doc.intern(b"Encoding"),
            descendant_fonts: doc.intern(b"DescendantFonts"),
            cid_system_info: doc.intern(b"CIDSystemInfo"),
            registry: doc.intern(b"Registry"),
            ordering: doc.intern(b"Ordering"),
            supplement: doc.intern(b"Supplement"),
            cid_to_gid_map: doc.intern(b"CIDToGIDMap"),
            widths_key: Name::W,
            font_descriptor: doc.intern(b"FontDescriptor"),
            flags: doc.intern(b"Flags"),
            to_unicode: doc.intern(b"ToUnicode"),
            base_font: doc.intern(b"BaseFont"),
            annots: doc.intern(b"Annots"),
            subtype: doc.intern(b"Subtype"),
            rect: doc.intern(b"Rect"),
            link: doc.intern(b"Link"),
            dest: doc.intern(b"Dest"),
            action: doc.intern(b"A"),
            outlines: doc.intern(b"Outlines"),
            last: doc.intern(b"Last"),
            next: doc.intern(b"Next"),
            title: doc.intern(b"Title"),
        }
    }
}

/// How deep within each other the resources of forms and patterns are gone into
/// at once. What is deeper waits until the walk is back ([`Validator::waiting`]):
/// a file may have any number of them within each other, and a thread's stack
/// has room for so many.
const MAX_WALK_DEPTH: u32 = 64;

/// How often in a document a page, a form or a pattern is told again of the
/// resources that it was told of before. It is where several patterns that stand
/// in its own have them, for each of those; and as each may lead to several more,
/// a small file may lead it there without end.
const TOLD_AGAIN: u32 = 1 << 16;

/// A node of the page tree whose kids are being gone through.
struct OpenNode {
    node: ObjRef,
    dict: Dict,
    /// What a page below it takes from it and from what is above it.
    inherited: Inherited,
    kids: std::vec::IntoIter<Object>,
    /// The pages below it that were met.
    leaves: u64,
}

/// A chain of the outline's items (12.3.3) that is being gone along.
struct OpenChain {
    /// The item that they are below, or the outline's root.
    parent: ObjRef,
    first: Option<ObjRef>,
    /// The one that comes next.
    next: Option<ObjRef>,
    last: Option<ObjRef>,
    /// The one whose own are being gone along.
    item: Option<(ObjRef, Dict)>,
    /// How many it exposes so far, with those of the open ones among them.
    exposed: i64,
}

impl OpenChain {
    fn of(parent: ObjRef, first: Option<ObjRef>) -> OpenChain {
        OpenChain {
            parent,
            first,
            next: first,
            last: None,
            item: None,
            exposed: 0,
        }
    }

    /// How many items it exposes, and its two ends.
    fn found(&self) -> (i64, (Option<ObjRef>, Option<ObjRef>)) {
        (self.exposed, (self.first, self.last))
    }
}

impl Validator<'_> {
    /// The document's own structures, as against the file's layout.
    ///
    /// Everything here is [`Tier::Semantics`]: a rewrite copies these
    /// dictionaries from whatever it was handed, so a defect found in the
    /// rewrite of somebody else's file is that file's and is reported rather
    /// than ratcheted.
    fn semantics(&mut self) {
        let Some(catalog) = self.doc.catalog() else {
            return;
        };
        let names = SemNames::new(self.doc);

        if let Some(root) = catalog.get_ref(Name::PAGES) {
            self.page_tree(&names, root);
        }
        if let Some(root) = catalog.get_ref(names.outlines) {
            self.outline_root(&names, root);
        }
    }

    /// The page tree from `root` down, each node of it once and however deep it
    /// stands: how many pages are below one is held to its `/Count` once all of
    /// its kids were gone through.
    fn page_tree(&mut self, names: &SemNames, root: ObjRef) {
        let mut seen = BTreeSet::new();
        let mut open: Vec<OpenNode> = Vec::new();
        let mut below = self.page_node(names, root, &mut seen, &mut open);
        while let Some(above) = open.last_mut() {
            above.leaves += below.take().unwrap_or(0);
            let node = above.node;
            match above.kids.next() {
                Some(Object::Ref(kid)) => {
                    below = self.page_node(names, kid, &mut seen, &mut open);
                }
                Some(_) => self.report(Some(node), None, DefectKind::KidsMalformed),
                None => below = open.pop().map(|node| self.page_count(&node)),
            }
        }
    }

    /// One node of the page tree, which is below the last of `open`: how many
    /// pages it is. One that has kids is put on `open` for them to be gone
    /// through, and says nothing yet.
    fn page_node(
        &mut self,
        names: &SemNames,
        node: ObjRef,
        seen: &mut BTreeSet<ObjRef>,
        open: &mut Vec<OpenNode>,
    ) -> Option<u64> {
        const NO_PAGE: Option<u64> = Some(0);
        if !seen.insert(node) {
            self.report(Some(node), None, DefectKind::PageTreeCycle);
            return NO_PAGE;
        }
        let Ok(object) = self.doc.get(node) else {
            return NO_PAGE;
        };
        let Some(dict) = object.as_dict().cloned() else {
            self.report(Some(node), None, DefectKind::PageNodeUntyped);
            return NO_PAGE;
        };
        let above = open.last();
        let parent = above.map(|above| above.node);
        let inherited = above.map(|above| above.inherited.clone());
        let inherited = inherited.unwrap_or_default();

        // 7.7.3.2: every node but the root names the node above it. The reader
        // walks downwards and never asks, so a tree with every `/Parent`
        // deleted paginates, renders and round-trips — and a viewer that walks
        // up from a page, which is how "which chapter is this" is answered,
        // finds nothing.
        if parent.is_some() {
            let declared = dict.get_ref(Name::PARENT);
            if declared != parent {
                self.report(
                    Some(node),
                    None,
                    DefectKind::PageParentWrong { found: declared },
                );
            }
        }

        // 7.7.3.3: inheritable, so a page with none is only wrong if no
        // ancestor had one either.
        let own_box = dict.contains_key(Name::MEDIA_BOX);
        if own_box {
            self.media_box(node, &dict);
        }
        // 7.7.3.4: `/Resources` is inheritable too, and a page that names none
        // uses the nearest ancestor's rather than having none. Those that stand
        // in a node are every page's below it, and those in a page its own.
        let kind = self.doc.resolve_key(&dict, Name::TYPE).as_name();
        let below = (kind != Some(names.page)).then_some(Whose::Below(node));
        let own = self.resources_of(names, &dict);
        let own = own.map(|own| Held {
            whose: own.whose.or(below),
            ..own
        });
        let inherited = Inherited {
            media_box: own_box || inherited.media_box,
            resources: own.or(inherited.resources),
        };

        if kind == Some(names.page) {
            if !inherited.media_box {
                self.report(Some(node), None, DefectKind::MediaBoxAbsent);
            }
            self.pages.push(node);
            self.annotations(names, node, &dict);
            if let Some(resources) = inherited.resources {
                self.resources(names, Some(node), &resources, 0);
                while let Some((at, resources)) = self.waiting.pop() {
                    self.resources(names, at, &resources, 0);
                }
            }
            return Some(1);
        }
        if kind != Some(Name::PAGES) {
            self.report(Some(node), None, DefectKind::PageNodeUntyped);
            return NO_PAGE;
        }

        // 7.7.3.2: kids are indirect references, which is what lets a tree be
        // shared and a page be found twice. The list of them is written here
        // or is an object of its own (7.3.10), whose kids are under the first
        // node that names it.
        let mut held = None;
        let Some((list, kids)) = array_at(self.doc, &dict, Name::KIDS, &mut held) else {
            self.report(Some(node), None, DefectKind::KidsMalformed);
            return NO_PAGE;
        };
        if list.is_some_and(|list| !seen.insert(list)) {
            self.report(Some(node), None, DefectKind::PageTreeCycle);
            return NO_PAGE;
        }
        let kids = kids.to_vec();
        open.push(OpenNode {
            node,
            dict,
            inherited,
            kids: kids.into_iter(),
            leaves: 0,
        });
        None
    }

    /// 7.7.3.2: how many pages are below `node`, all of whose kids were gone
    /// through, against what it says.
    fn page_count(&mut self, node: &OpenNode) -> u64 {
        let declared = integer_at(self.doc, &node.dict, Name::COUNT);
        let actual = node.leaves;
        if declared != Some(i64::try_from(actual).unwrap_or(i64::MAX)) {
            let declared = declared.unwrap_or(0);
            let kind = DefectKind::PageCountWrong { declared, actual };
            self.report(Some(node.node), None, kind);
        }
        actual
    }

    /// 7.7.3.3: four numbers, and an area rather than a line. Each of them may be an
    /// object of its own (7.3.10).
    fn media_box(&mut self, node: ObjRef, dict: &Dict) {
        let value = self.doc.resolve_key(dict, Name::MEDIA_BOX);
        let number = |corner| self.doc.resolve(corner).as_number();
        let numbers: Option<Vec<f64>> = value
            .as_array()
            .filter(|corners| corners.len() == 4)
            .and_then(|corners| corners.iter().map(number).collect());
        let Some(numbers) = numbers else {
            self.report(Some(node), None, DefectKind::MediaBoxDegenerate);
            return;
        };
        let width = (numbers[2] - numbers[0]).abs();
        let height = (numbers[3] - numbers[1]).abs();
        if !(width.is_finite() && height.is_finite()) || width <= 0.0 || height <= 0.0 {
            self.report(Some(node), None, DefectKind::MediaBoxDegenerate);
        }
    }

    /// 12.5: the annotations a page carries.
    fn annotations(&mut self, names: &SemNames, page: ObjRef, dict: &Dict) {
        let Some(stated) = dict.get(names.annots) else {
            return;
        };
        let run = self.doc.object_named(stated).map(|list| Run {
            whose: Whose::Own(list),
            is_within: false,
            kind: names.annots,
        });
        let doc = self.doc;
        let list = || {
            let list = doc.resolve(stated);
            list.as_array().map(<[Object]>::to_vec).unwrap_or_default()
        };
        self.go_over(names, Some(page), (names.annots, run), list, 0);
    }

    /// One entry of `page`'s annotations.
    fn annotation(&mut self, names: &SemNames, page: Option<ObjRef>, entry: &Object) {
        let resolved = self.doc.resolve(entry);
        let Some(annot) = resolved.as_dict() else {
            return;
        };
        let at = entry.as_objref().or(page);

        // 7.3.10: each entry may be an object of its own, and each number of
        // the rectangle.
        let subtype = self.doc.resolve_key(annot, names.subtype).as_name();
        if subtype.is_none() {
            self.report(at, None, DefectKind::AnnotSubtypeMissing);
        }

        let apart;
        let rect = match annot.get(names.rect) {
            Some(rect @ Object::Ref(_)) => {
                apart = self.doc.resolve(rect);
                apart.as_array()
            }
            own => own.and_then(Object::as_array),
        };
        match rect {
            Some(rect) if rect.len() == 4 => {
                let numbers: Option<Vec<f64>> = rect
                    .iter()
                    .map(|corner| self.doc.resolve(corner).as_number())
                    .collect();
                match numbers {
                    // 12.5.2: the corners are stated lower-left then
                    // upper-right, and a viewer that takes them as written
                    // draws an inverted hot spot from a reversed pair. Our
                    // own reader normalises them on the way out, which is
                    // exactly why nothing else here notices.
                    Some(numbers) => {
                        if numbers[0] > numbers[2] || numbers[1] > numbers[3] {
                            self.report(at, None, DefectKind::AnnotRectUnordered);
                        }
                    }
                    None => self.report(at, None, DefectKind::AnnotRectMalformed),
                }
            }
            _ => self.report(at, None, DefectKind::AnnotRectMalformed),
        }

        // 12.5.6.5: a link with neither a destination nor an action is a
        // rectangle that does nothing.
        if subtype == Some(names.link)
            && !annot.contains_key(names.dest)
            && !annot.contains_key(names.action)
        {
            self.report(at, None, DefectKind::LinkWithoutTarget);
        }
    }

    /// 12.3.3: the outline's root, and the chain below it.
    fn outline_root(&mut self, names: &SemNames, root: ObjRef) {
        let Ok(object) = self.doc.get(root) else {
            return;
        };
        let Some(dict) = object.as_dict().cloned() else {
            return;
        };

        let (visible, ends) = self.outline_items(names, dict.get_ref(Name::FIRST), root);

        // The root states every item the tree exposes, and is the one node
        // that cannot be closed.
        if let Some(declared) = integer_at(self.doc, &dict, Name::COUNT) {
            if declared != visible {
                self.report(
                    Some(root),
                    None,
                    DefectKind::OutlineCountWrong {
                        declared,
                        actual: visible,
                    },
                );
            }
        }
        if ends != (dict.get_ref(Name::FIRST), dict.get_ref(names.last)) {
            self.report(Some(root), None, DefectKind::OutlineEndsWrong);
        }
    }

    /// The items below the outline's `root`, from `first` on, each of them once
    /// and however deep it stands: how many the first chain exposes, and its two
    /// ends. An item's own are gone along before the one after it.
    fn outline_items(
        &mut self,
        names: &SemNames,
        first: Option<ObjRef>,
        root: ObjRef,
    ) -> (i64, (Option<ObjRef>, Option<ObjRef>)) {
        let mut seen = BTreeSet::new();
        let mut above: Vec<OpenChain> = Vec::new();
        let mut chain = OpenChain::of(root, first);
        loop {
            if let Some((item, dict)) = self.outline_item(names, &chain, &mut seen) {
                let own = OpenChain::of(item, dict.get_ref(Name::FIRST));
                chain.item = Some((item, dict));
                above.push(core::mem::replace(&mut chain, own));
                continue;
            }
            let found = chain.found();
            match above.pop() {
                Some(outer) => chain = outer,
                None => return found,
            }
            self.outline_below(names, &mut chain, found);
        }
    }

    /// The next item of `chain`: what it says of itself, but of what is below it.
    /// `None` at the end of the chain, which may be where a `/Next` leads astray.
    fn outline_item(
        &mut self,
        names: &SemNames,
        chain: &OpenChain,
        seen: &mut BTreeSet<ObjRef>,
    ) -> Option<(ObjRef, Dict)> {
        let item = chain.next?;
        // A `/Next` that names an item already visited, or something that
        // is not an outline item at all, is a chain a reader walks off the
        // end of. Reported against the item that named it.
        let object = seen.insert(item).then(|| self.doc.get(item).ok()).flatten();
        let Some(dict) = object.and_then(|object| object.as_dict().cloned()) else {
            self.report(chain.last, None, DefectKind::OutlineNextWrong);
            return None;
        };

        if !dict.contains_key(names.title) {
            self.report(Some(item), None, DefectKind::OutlineTitleMissing);
        }
        if dict.get_ref(Name::PARENT) != Some(chain.parent) {
            self.report(Some(item), None, DefectKind::OutlineParentWrong);
        }
        // The back half of the chain. Deleting every `/Prev` survives every
        // round trip this repository had before the validator existed: the
        // reader walks `/Next` forward, which is enough to build the tree,
        // and a viewer walking up from a selected entry is the only thing
        // that ever notices.
        if dict.get_ref(Name::PREV) != chain.last {
            self.report(Some(item), None, DefectKind::OutlinePrevWrong);
        }
        Some((item, dict))
    }

    /// What the item of `chain` whose own were gone along says of them: they
    /// expose `below` items, and `ends` are the two ends of their chain. The
    /// chain goes on with the item after it.
    fn outline_below(
        &mut self,
        names: &SemNames,
        chain: &mut OpenChain,
        (below, ends): (i64, (Option<ObjRef>, Option<ObjRef>)),
    ) {
        let Some((item, dict)) = chain.item.take() else {
            return;
        };
        if dict.contains_key(Name::FIRST) || dict.contains_key(names.last) {
            if ends != (dict.get_ref(Name::FIRST), dict.get_ref(names.last)) {
                self.report(Some(item), None, DefectKind::OutlineEndsWrong);
            }
            // Table 152: an open item states how many items it exposes, a
            // closed one states the negative of that, and either way the
            // magnitude is the same number.
            match integer_at(self.doc, &dict, Name::COUNT) {
                Some(declared) if declared.abs() == below => {
                    if declared > 0 {
                        chain.exposed += below;
                    }
                }
                declared => self.report(
                    Some(item),
                    None,
                    DefectKind::OutlineCountWrong {
                        declared: declared.unwrap_or(0),
                        actual: below,
                    },
                ),
            }
        }
        chain.exposed += 1;
        chain.last = Some(item);
        chain.next = dict.get_ref(names.next);
    }
}

/// How many items the array `value` has, where each is a number; each may be an object of
/// its own (7.3.10).
fn numbers_in(doc: &CosDocument, value: &Object) -> Option<usize> {
    let is_number = |item: &Object| doc.resolve(item).as_number().is_some();
    let items = value.as_array()?;
    items.iter().all(is_number).then_some(items.len())
}

/// What 7.7.3.4 lets a page take from the node above it.
#[derive(Clone, Default)]
struct Inherited {
    media_box: bool,
    resources: Option<Held>,
}

/// 11.3.5's separable and non-separable blend modes, and nothing else.
const BLEND_MODES: &[&[u8]] = &[
    b"Normal",
    b"Compatible",
    b"Multiply",
    b"Screen",
    b"Overlay",
    b"Darken",
    b"Lighten",
    b"ColorDodge",
    b"ColorBurn",
    b"HardLight",
    b"SoftLight",
    b"Difference",
    b"Exclusion",
    b"Hue",
    b"Saturation",
    b"Color",
    b"Luminosity",
];

impl Validator<'_> {
    /// Holds `entries`, which are `of` one kind, to their rules, for the page,
    /// the form or the pattern `at` that has them: each of them once, however many
    /// have them, where they are of a run that others may go over too.
    ///
    /// What is found of an object is told once, of that. What is found of an entry
    /// that stands in the dictionary or the list itself is told of whoever has
    /// this, so it is remembered, and the next to come is told it in the order it
    /// was found in. A form may have the resources that name it, and then comes to
    /// them while another goes over them. It is told what was found by then and
    /// goes on from there, and the other is told after it what was found of the
    /// rest. An entry goes into resources of its own only once all else was found
    /// of it, so none is come to of which something is still to be found.
    fn go_over(
        &mut self,
        names: &SemNames,
        at: Option<ObjRef>,
        of: (Name, Option<Run>),
        entries: impl FnOnce() -> Vec<Object>,
        depth: u32,
    ) {
        let (kind, run) = of;
        #[cfg(test)]
        let run = run.filter(|_| !self.is_plain);
        let Some(run) = run else {
            for entry in entries() {
                self.one(names, at, kind, &entry, depth);
            }
            return;
        };
        self.shared.entry(run).or_insert_with(|| {
            let mut left = entries();
            left.reverse();
            let told = Vec::new();
            Shared { left, told }
        });
        let mut said = 0;
        while let Some(shared) = self.shared.get_mut(&run) {
            if self.is_more {
                // None of it would be listed. One of its kind is, since the
                // first that has it was told.
                said = shared.told.len();
            }
            if let Some(told) = shared.told.get(said).cloned() {
                said += 1;
                self.steps.scanned = self.steps.scanned.saturating_add(1);
                match told {
                    Told::Defect(object, kind) => self.report(object.or(at), None, kind),
                    Told::Resources(own) => self.resources(names, at, &own, depth + 1),
                }
                continue;
            }
            let Some(entry) = shared.left.pop() else {
                shared.left.shrink_to_fit();
                break;
            };
            self.telling = Some(Telling {
                run,
                at: at.filter(|_| entry.as_objref().is_none()),
                found: 0,
            });
            self.one(names, at, kind, &entry, depth);
            said += self.telling.take().map_or(0, |telling| telling.found);
        }
    }

    /// Holds one entry of what is of `kind` to its rules, for `at` that has it.
    fn one(
        &mut self,
        names: &SemNames,
        at: Option<ObjRef>,
        kind: Name,
        entry: &Object,
        depth: u32,
    ) {
        self.steps.scanned = self.steps.scanned.saturating_add(1);
        if kind == names.annots {
            return self.annotation(names, at, entry);
        }
        let Some(own) = entry.as_objref() else {
            return self.resource(names, at, kind, entry, depth);
        };
        if self.visited.insert(own) {
            // It is told of itself, once.
            let telling = self.telling.take();
            self.resource(names, Some(own), kind, entry, depth);
            self.telling = telling;
        }
    }

    /// Goes into the resources that the form or the pattern `at` states in
    /// `dict`, or the pattern that stands in what `at` has.
    fn own_resources(&mut self, names: &SemNames, at: Option<ObjRef>, dict: &Dict, depth: u32) {
        let Some(mut own) = self.resources_of(names, dict) else {
            return;
        };
        if self.telling.is_some() {
            if own.whose.is_none() {
                own.whose = Some(Whose::Within(self.within));
                self.within += 1;
            }
            self.remember(Told::Resources(own.clone()));
        }
        let telling = self.telling.take();
        self.resources(names, at, &own, depth + 1);
        self.telling = telling;
    }

    /// The resources that `dict` states, where they are a dictionary.
    fn resources_of(&self, names: &SemNames, dict: &Dict) -> Option<Held> {
        let stated = dict.get(names.resources)?;
        let is = self.doc.resolve(stated);
        is.as_dict()?;
        let whose = self.doc.object_named(stated).map(Whose::Own);
        Some(Held { whose, is })
    }

    /// One resource dictionary, and everything it names (7.8.3).
    ///
    /// The tolerant reader consults a *form's* resources nowhere at all, which
    /// `features/rendering.md` records as a gap; this walks them, because a
    /// dictionary nothing reads is a dictionary nothing checks.
    fn resources(&mut self, names: &SemNames, at: Option<ObjRef>, res: &Held, depth: u32) {
        if depth > MAX_WALK_DEPTH {
            self.waiting.push((at, res.clone()));
            return;
        }
        let Some(dict) = res.is.as_dict() else {
            return;
        };
        let had = res.whose.map(|whose| (whose, at));
        if let Some(had) = had {
            match self.had.get(&had) {
                // A pattern that stands in them has them for its own.
                Some(true) => return,
                Some(false) if self.again == TOLD_AGAIN => return,
                Some(false) => self.again += 1,
                None => {}
            }
            self.had.insert(had, true);
        }
        for kind in [
            names.font,
            names.x_object,
            names.ext_g_state,
            names.shading,
            names.pattern,
        ] {
            let Some(stated) = dict.get(kind) else {
                continue;
            };
            let own = self.doc.object_named(stated);
            let whose = own.map(Whose::Own).or(res.whose);
            let run = whose.map(|whose| Run {
                whose,
                is_within: own.is_none(),
                kind,
            });
            let doc = self.doc;
            let entries = || {
                let dict = doc.resolve(stated);
                let dict = dict.as_dict().map(Dict::entries).unwrap_or_default();
                dict.iter().map(|(_, entry)| entry.clone()).collect()
            };
            self.go_over(names, at, (kind, run), entries, depth);
        }
        if let Some(had) = had {
            self.had.insert(had, false);
        }
    }

    /// One resource of `kind`, which is told of `at`.
    fn resource(
        &mut self,
        names: &SemNames,
        at: Option<ObjRef>,
        kind: Name,
        entry: &Object,
        depth: u32,
    ) {
        let resolved = self.doc.resolve(entry);
        let Some(item) = resolved.as_dict().cloned() else {
            // 7.8.3: a name that resolves to nothing is a name the
            // content stream will use and the reader will skip.
            return self.report(at, None, DefectKind::ResourceUnresolved);
        };
        if kind == names.font {
            self.font(names, at, &item, depth);
        } else if kind == names.x_object {
            self.xobject(names, at, &resolved, &item, depth);
        } else if kind == names.ext_g_state {
            self.ext_gstate(names, at, &item, depth);
        } else if kind == names.shading {
            self.shading(names, at, &item);
        } else {
            self.pattern(names, at, &resolved, &item, depth);
        }
    }

    /// 11.6.4.4 and 11.3.5: the graphics state parameters.
    fn ext_gstate(&mut self, names: &SemNames, at: Option<ObjRef>, dict: &Dict, depth: u32) {
        for (key, entry) in [(names.ca_lower, "/ca"), (names.ca_upper, "/CA")] {
            if let Some(value) = dict.get(key) {
                let alpha = self.doc.resolve(value).as_number();
                if !alpha.is_some_and(|a| (0.0..=1.0).contains(&a)) {
                    self.report(at, None, DefectKind::ExtGStateMalformed { entry });
                }
            }
        }

        if let Some(value) = dict.get(names.bm) {
            let known = |name: Name| {
                self.doc
                    .name_bytes(name)
                    .is_some_and(|bytes| BLEND_MODES.contains(&&bytes[..]))
            };
            let ok = match self.doc.resolve(value).as_ref() {
                Object::Name(name) => known(*name),
                // 11.6.4.4: an array of names, first supported one wins.
                Object::Array(names) => names
                    .iter()
                    .all(|value| self.doc.resolve(value).as_name().is_some_and(known)),
                _ => false,
            };
            if !ok {
                self.report(at, None, DefectKind::ExtGStateMalformed { entry: "/BM" });
            }
        }

        // 11.6.5.2: a soft mask is `/None` or a dictionary naming a group.
        if let Some(value) = dict.get(names.smask) {
            let resolved = self.doc.resolve(value);
            match resolved.as_ref() {
                Object::Name(name) if *name == names.none => {}
                Object::Dict(mask) => {
                    let kind = self.doc.resolve_key(mask, names.s).as_name();
                    if kind != Some(names.alpha) && kind != Some(names.luminosity) {
                        self.report(
                            at,
                            None,
                            DefectKind::ExtGStateMalformed { entry: "/SMask /S" },
                        );
                    }
                    let group = self.doc.resolve_key(mask, names.g);
                    match group.as_dict() {
                        Some(form) => {
                            let form = form.clone();
                            self.group(names, at, &form);
                        }
                        None => self.report(
                            at,
                            None,
                            DefectKind::ExtGStateMalformed { entry: "/SMask /G" },
                        ),
                    }
                }
                _ => self.report(at, None, DefectKind::ExtGStateMalformed { entry: "/SMask" }),
            }
        }

        let _ = depth;
    }

    /// 11.6.6: a transparency group's own dictionary.
    fn group(&mut self, names: &SemNames, at: Option<ObjRef>, holder: &Dict) {
        let value = self.doc.resolve_key(holder, names.group);
        let Some(group) = value.as_dict() else {
            return;
        };
        if self.doc.resolve_key(group, names.s).as_name() != Some(names.transparency) {
            self.report(at, None, DefectKind::GroupMalformed { entry: "/S" });
        }
        // 11.6.6: the group's colour space is a name or an array, and a group
        // declared in one this engine composites in another is the whole of
        // the roadmap's transparency item — so an unreadable /CS is a defect
        // rather than something to default away.
        if let Some(cs) = group.get(names.cs) {
            let resolved = self.doc.resolve(cs);
            if !matches!(resolved.as_ref(), Object::Name(_) | Object::Array(_)) {
                self.report(at, None, DefectKind::GroupMalformed { entry: "/CS" });
            }
        }
    }

    /// 8.7.4.5: a shading dictionary, by its own type.
    fn shading(&mut self, names: &SemNames, at: Option<ObjRef>, dict: &Dict) {
        let Some(kind) = integer_at(self.doc, dict, names.shading_type) else {
            self.report(
                at,
                None,
                DefectKind::ShadingMalformed {
                    entry: "/ShadingType",
                },
            );
            return;
        };
        if !(1..=7).contains(&kind) {
            self.report(
                at,
                None,
                DefectKind::ShadingMalformed {
                    entry: "/ShadingType",
                },
            );
            return;
        }

        // 8.7.4.5.3 and 8.7.4.5.4: four numbers for an axis, six for two
        // circles, and the arity is the whole difference between them.
        let wanted = match kind {
            2 => Some(4),
            3 => Some(6),
            _ => None,
        };
        if let Some(wanted) = wanted {
            let coords = self.doc.resolve_key(dict, names.coords);
            if numbers_in(self.doc, &coords) != Some(wanted) {
                self.report(at, None, DefectKind::ShadingMalformed { entry: "/Coords" });
            }
        }

        if matches!(kind, 1..=3) {
            let stated = dict.get(names.function).unwrap_or(&Object::Null);
            let function = self.doc.resolve(stated);
            match function.as_ref() {
                Object::Dict(_) | Object::Stream(_) => self.functions(names, at, stated),
                Object::Array(entries) => {
                    for entry in entries {
                        if self.doc.resolve(entry).as_dict().is_some() {
                            self.functions(names, at, entry);
                        } else {
                            let entry = "/Function";
                            self.report(at, None, DefectKind::ShadingMalformed { entry });
                        }
                    }
                }
                _ => self.report(
                    at,
                    None,
                    DefectKind::ShadingMalformed { entry: "/Function" },
                ),
            }
        }
    }

    /// The function `stated` and all that it is made of (7.10.4), however deep
    /// within each other. One that is an object is held to the rules once, for
    /// whatever names it first: a few of them that are each made of the next
    /// twice are more than there is time for, and one may be made of itself.
    fn functions(&mut self, names: &SemNames, at: Option<ObjRef>, stated: &Object) {
        let mut waiting = vec![(stated.clone(), false)];
        while let Some((stated, is_told_once)) = waiting.pop() {
            let own = self.doc.object_named(&stated);
            if own.is_some_and(|own| !self.visited.insert(own)) {
                continue;
            }
            let function = self.doc.resolve(&stated);
            let Some(function) = function.as_dict() else {
                continue;
            };
            // Whoever has it next is told nothing of one that is an object, and
            // nothing of what stands in that.
            let is_told_once = is_told_once || own.is_some();
            let telling = self.telling.take_if(|_| is_told_once);
            let made_of = self.function(names, at, function);
            self.telling = telling.or(self.telling.take());
            waiting.extend(made_of.into_iter().rev().map(|one| (one, is_told_once)));
        }
    }

    /// 7.10: a function, by its own type, and the functions that it is made of.
    fn function(&mut self, names: &SemNames, at: Option<ObjRef>, dict: &Dict) -> Vec<Object> {
        let doc = self.doc;
        let numbers = |value: &Object| numbers_in(doc, value);

        // 7.10.2: every function states its domain. The reader defaults a
        // missing one to [0 1], which is why nothing else notices.
        let domain = self.doc.resolve_key(dict, names.domain);
        match numbers(&domain) {
            Some(len) if len >= 2 && len % 2 == 0 => {}
            _ => self.report(at, None, DefectKind::FunctionMalformed { entry: "/Domain" }),
        }

        let Some(kind) = integer_at(self.doc, dict, names.function_type) else {
            self.report(
                at,
                None,
                DefectKind::FunctionMalformed {
                    entry: "/FunctionType",
                },
            );
            return Vec::new();
        };

        match kind {
            // 7.10.2: sampled, and the sample table needs its shape stated.
            0 => {
                let size = self.doc.resolve_key(dict, names.size);
                if size.as_array().is_none_or(<[Object]>::is_empty) {
                    self.report(at, None, DefectKind::FunctionMalformed { entry: "/Size" });
                }
                if integer_at(self.doc, dict, names.bits_per_sample).is_none() {
                    self.report(
                        at,
                        None,
                        DefectKind::FunctionMalformed {
                            entry: "/BitsPerSample",
                        },
                    );
                }
                if numbers(&self.doc.resolve_key(dict, names.range)).is_none() {
                    self.report(at, None, DefectKind::FunctionMalformed { entry: "/Range" });
                }
            }
            // 7.10.3: exponential interpolation between two tuples.
            2 => {
                let c0 = numbers(&self.doc.resolve_key(dict, names.c0)).unwrap_or(1);
                let c1 = numbers(&self.doc.resolve_key(dict, names.c1)).unwrap_or(1);
                if c0 != c1 {
                    self.report(
                        at,
                        None,
                        DefectKind::FunctionMalformed {
                            entry: "/C0 and /C1",
                        },
                    );
                }
                if self
                    .doc
                    .resolve_key(dict, names.n_key)
                    .as_number()
                    .is_none()
                {
                    self.report(at, None, DefectKind::FunctionMalformed { entry: "/N" });
                }
            }
            // 7.10.4: k sub-functions, k-1 bounds, k encode pairs.
            3 => {
                let value = self.doc.resolve_key(dict, names.functions);
                let Some(sub) = value.as_array().map(<[Object]>::to_vec) else {
                    self.report(
                        at,
                        None,
                        DefectKind::FunctionMalformed {
                            entry: "/Functions",
                        },
                    );
                    return Vec::new();
                };
                let k = sub.len();
                if numbers(&self.doc.resolve_key(dict, names.bounds)) != Some(k.saturating_sub(1)) {
                    self.report(at, None, DefectKind::FunctionMalformed { entry: "/Bounds" });
                }
                if numbers(&self.doc.resolve_key(dict, names.encode)) != Some(k * 2) {
                    self.report(at, None, DefectKind::FunctionMalformed { entry: "/Encode" });
                }
                return sub;
            }
            // 7.10.5: a PostScript calculator, whose range is not optional.
            4 => {
                if numbers(&self.doc.resolve_key(dict, names.range)).is_none() {
                    self.report(at, None, DefectKind::FunctionMalformed { entry: "/Range" });
                }
            }
            _ => self.report(
                at,
                None,
                DefectKind::FunctionMalformed {
                    entry: "/FunctionType",
                },
            ),
        }
        Vec::new()
    }

    /// 8.7.3: a tiling pattern's cell and spacing, or a shading pattern.
    fn pattern(
        &mut self,
        names: &SemNames,
        at: Option<ObjRef>,
        object: &Object,
        dict: &Dict,
        depth: u32,
    ) {
        match integer_at(self.doc, dict, names.pattern_type) {
            Some(1) => {
                if object.as_stream().is_none() {
                    self.report(
                        at,
                        None,
                        DefectKind::PatternMalformed {
                            entry: "cell, which is a stream",
                        },
                    );
                }
                self.rectangle(at, dict, names.bbox, |entry| DefectKind::PatternMalformed {
                    entry,
                });
                // 8.7.3.1: the steps are what a cell repeats at, and a zero
                // one is a pattern that paints one cell forever. The reader
                // falls back to the cell's own size, so it draws either way.
                for (key, entry) in [(names.x_step, "/XStep"), (names.y_step, "/YStep")] {
                    let step = self.doc.resolve_key(dict, key);
                    if !step.as_number().is_some_and(|v| v != 0.0 && v.is_finite()) {
                        self.report(at, None, DefectKind::PatternMalformed { entry });
                    }
                }
                if !matches!(integer_at(self.doc, dict, names.paint_type), Some(1 | 2)) {
                    self.report(
                        at,
                        None,
                        DefectKind::PatternMalformed {
                            entry: "/PaintType",
                        },
                    );
                }
                if !matches!(integer_at(self.doc, dict, names.tiling_type), Some(1..=3)) {
                    self.report(
                        at,
                        None,
                        DefectKind::PatternMalformed {
                            entry: "/TilingType",
                        },
                    );
                }
                self.own_resources(names, at, dict, depth);
            }
            Some(2) => {
                let shading = self.doc.resolve_key(dict, names.shading);
                match shading.as_dict() {
                    Some(shading) => {
                        let shading = shading.clone();
                        self.shading(names, at, &shading);
                    }
                    None => {
                        self.report(at, None, DefectKind::PatternMalformed { entry: "/Shading" })
                    }
                }
            }
            _ => self.report(
                at,
                None,
                DefectKind::PatternMalformed {
                    entry: "/PatternType",
                },
            ),
        }
    }

    /// 8.8: an image or a form.
    fn xobject(
        &mut self,
        names: &SemNames,
        at: Option<ObjRef>,
        object: &Object,
        dict: &Dict,
        depth: u32,
    ) {
        let subtype = self.doc.resolve_key(dict, names.subtype).as_name();
        if object.as_stream().is_none() {
            self.report(
                at,
                None,
                DefectKind::XObjectMalformed {
                    entry: "body, which is a stream",
                },
            );
            return;
        }

        if subtype == Some(names.form) {
            self.rectangle(at, dict, names.bbox, |entry| DefectKind::XObjectMalformed {
                entry,
            });
            self.group(names, at, dict);
            return self.own_resources(names, at, dict, depth);
        }
        if subtype != Some(names.image) {
            self.report(at, None, DefectKind::XObjectMalformed { entry: "/Subtype" });
            return;
        }

        for (key, entry) in [(names.width, "/Width"), (names.height, "/Height")] {
            let value = self.doc.resolve_key(dict, key);
            if value.as_int().is_none_or(|v| v <= 0) {
                self.report(at, None, DefectKind::XObjectMalformed { entry });
            }
        }

        // 8.9.5: a stencil mask states neither, and a JPEG 2000 image may
        // carry its own colour space inside the codestream (8.9.5.4).
        let stencil = self.doc.resolve_key(dict, names.image_mask).as_bool() == Some(true);
        let jpx = self
            .doc
            .filter_chain(dict, &mut self.doc.sink())
            .iter()
            .any(|spec| spec.filter == tinker_pdf_filters::Filter::Jpx);
        if !stencil && !jpx {
            if !dict.contains_key(names.color_space) {
                self.report(
                    at,
                    None,
                    DefectKind::XObjectMalformed {
                        entry: "/ColorSpace",
                    },
                );
            }
            if integer_at(self.doc, dict, names.bits_per_component).is_none() {
                self.report(
                    at,
                    None,
                    DefectKind::XObjectMalformed {
                        entry: "/BitsPerComponent",
                    },
                );
            }
        }
    }

    /// 9.5–9.7: a font, by whether it is composite.
    fn font(&mut self, names: &SemNames, at: Option<ObjRef>, dict: &Dict, depth: u32) {
        let Some(subtype) = self.doc.resolve_key(dict, names.subtype).as_name() else {
            self.report(at, None, DefectKind::FontMalformed { entry: "/Subtype" });
            return;
        };
        if subtype != names.type0 {
            // 9.6.2: a simple font names the face it wants — all but Type 3,
            // whose glyphs are its own content streams and whose dictionary
            // has no /BaseFont to state (Table 110).
            let base_font = self.doc.resolve_key(dict, names.base_font);
            if subtype != names.type3 && base_font.as_name().is_none() {
                self.report(at, None, DefectKind::FontMalformed { entry: "/BaseFont" });
            }
            return;
        }

        // 9.7.4: the encoding is what turns a string's bytes into CIDs, and
        // without it nothing can say how wide a code even is.
        let encoding = self.doc.resolve_key(dict, names.encoding);
        if !matches!(encoding.as_ref(), Object::Name(_) | Object::Stream(_)) {
            self.report(at, None, DefectKind::FontMalformed { entry: "/Encoding" });
        }

        // 9.7.1: exactly one descendant, which is where the metrics live.
        let descendants = self.doc.resolve_key(dict, names.descendant_fonts);
        let descendant = descendants
            .as_array()
            .filter(|entries| entries.len() == 1)
            .and_then(<[Object]>::first)
            .map(|entry| self.doc.resolve(entry));
        let Some(descendant) = descendant.as_ref().and_then(|d| d.as_dict()).cloned() else {
            self.report(
                at,
                None,
                DefectKind::FontMalformed {
                    entry: "/DescendantFonts",
                },
            );
            return;
        };

        // 9.7.3: the registry, ordering and supplement a CID is meaningful in.
        let info = self.doc.resolve_key(&descendant, names.cid_system_info);
        let complete = info.as_dict().is_some_and(|info| {
            [names.registry, names.ordering]
                .iter()
                .all(|key| self.doc.resolve_key(info, *key).as_string().is_some())
                && integer_at(self.doc, info, names.supplement).is_some()
        });
        if !complete {
            self.report(
                at,
                None,
                DefectKind::FontMalformed {
                    entry: "/CIDSystemInfo",
                },
            );
        }

        // 9.7.4.2: a name or a stream. Absent means /Identity, which is legal.
        if let Some(map) = descendant.get(names.cid_to_gid_map) {
            let resolved = self.doc.resolve(map);
            if !matches!(resolved.as_ref(), Object::Name(_) | Object::Stream(_)) {
                self.report(
                    at,
                    None,
                    DefectKind::FontMalformed {
                        entry: "/CIDToGIDMap",
                    },
                );
            }
        }

        // 9.7.4.3: `c [w1 w2 ...]` or `first last w`, and nothing else.
        if let Some(widths) = self
            .doc
            .resolve_key(&descendant, names.widths_key)
            .as_array()
        {
            let mut index = 0usize;
            let mut ok = true;
            while index < widths.len() {
                let item = |index: usize| widths.get(index).map(|value| self.doc.resolve(value));
                let start = item(index).and_then(|value| value.as_int());
                let second = item(index + 1);
                match (start, second.as_deref()) {
                    (Some(_), Some(run @ Object::Array(_))) => {
                        ok &= numbers_in(self.doc, run).is_some();
                        index += 2;
                    }
                    (Some(first), Some(Object::Int(last))) => {
                        ok &= *last >= first
                            && item(index + 2).is_some_and(|value| value.as_number().is_some());
                        index += 3;
                    }
                    _ => {
                        ok = false;
                        break;
                    }
                }
            }
            if !ok {
                self.report(at, None, DefectKind::FontMalformed { entry: "/W" });
            }
        }

        // 9.8: the descriptor, and the one flag a symbolic font cannot omit.
        let descriptor = self.doc.resolve_key(&descendant, names.font_descriptor);
        let flagged = descriptor
            .as_dict()
            .is_some_and(|d| integer_at(self.doc, d, names.flags).is_some());
        if !flagged {
            self.report(
                at,
                None,
                DefectKind::FontMalformed {
                    entry: "/FontDescriptor",
                },
            );
        }

        // 9.10.3: a `/ToUnicode` that is not a CMap maps nothing, and text
        // extraction silently returns the codes instead of the characters.
        if let Some(map) = dict
            .get(names.to_unicode)
            .filter(|map| map.as_objref().is_some())
        {
            let readable = Resolve::stream_named(self.doc, map)
                .and_then(|map| self.doc.stream_decoded(map).ok())
                .is_some_and(|data| find(&data, b"begincmap").is_some());
            if !readable {
                self.report(
                    at,
                    None,
                    DefectKind::FontMalformed {
                        entry: "/ToUnicode",
                    },
                );
            }
        }

        let _ = depth;
    }

    /// Four numbers enclosing an area, under whichever rule wants them, each of which may
    /// be an object of its own (7.3.10).
    fn rectangle(
        &mut self,
        at: Option<ObjRef>,
        dict: &Dict,
        key: Name,
        kind: impl Fn(&'static str) -> DefectKind,
    ) {
        let value = self.doc.resolve_key(dict, key);
        let number = |corner| self.doc.resolve(corner).as_number();
        let numbers: Option<Vec<f64>> = value
            .as_array()
            .filter(|a| a.len() == 4)
            .and_then(|a| a.iter().map(number).collect());
        let Some(numbers) = numbers else {
            self.report(at, None, kind("/BBox"));
            return;
        };
        let width = (numbers[2] - numbers[0]).abs();
        let height = (numbers[3] - numbers[1]).abs();
        if !(width.is_finite() && height.is_finite()) || width <= 0.0 || height <= 0.0 {
            self.report(at, None, kind("/BBox"));
        }
    }
}

impl Validator<'_> {
    /// Annex F: what a linearized file promises, against what it holds.
    ///
    /// Every expectation here is recomputed from the *file* — the object
    /// extents recovered from the cross-reference sections, the page order
    /// this module's own walk found — and never from the writer's plan. The
    /// two routes meet at the same numbers or the file is wrong. That is the
    /// whole design: the writer's own round-trip reader already agrees with
    /// the writer, which is the agreement that proves nothing.
    fn linearization(&mut self, sections: &[Section]) {
        // F.3.3: the parameter dictionary is the first object in the body, and
        // a file whose first object is anything else is simply not linearized.
        let Some(first) = self.first_object() else {
            return;
        };
        let linearized = self.doc.intern(b"Linearized");
        let Some(dict) = first.1.as_dict().filter(|d| d.contains_key(linearized)) else {
            return;
        };
        let dict = dict.clone();

        let parameter = |key: &[u8]| -> Option<u64> {
            let name = self.doc.intern(key);
            nonnegative(dict.get_int(name))
        };

        // Table F.1's `/L`: the length of the whole file.
        if parameter(b"L") != Some(self.buf.len() as u64) {
            self.report(
                Some(first.0),
                None,
                DefectKind::LinearizedParameterWrong { entry: "/L" },
            );
        }

        // Item 4: how many pages, which this module counted itself.
        let page_count = self.pages.len();
        if parameter(b"N") != Some(page_count as u64) {
            self.report(
                Some(first.0),
                None,
                DefectKind::LinearizedParameterWrong { entry: "/N" },
            );
        }

        // Item 3: the first page's own page object.
        let first_page = self.pages.first().copied();
        if parameter(b"O") != first_page.map(|page| u64::from(page.num)) {
            self.report(
                Some(first.0),
                None,
                DefectKind::LinearizedParameterWrong { entry: "/O" },
            );
        }

        // Item 6: the offset of the first entry of the main cross-reference
        // section — the *second* section in the chain, since the front one is
        // what `startxref` names.
        if let Some(main) = sections.get(1) {
            let wanted = first_entry_of(self.buf, main.at);
            if parameter(b"T") != Some(wanted) {
                self.report(
                    Some(first.0),
                    None,
                    DefectKind::LinearizedParameterWrong { entry: "/T" },
                );
            }
        }

        let extents = self.extents(sections);

        // Item 5: the end of the first page's section, recomputed as the
        // furthest byte any object page one *reaches* occupies.
        //
        // Reachability rather than a run of consecutive object numbers, for
        // two reasons. It is what `/E` promises a streaming reader —
        // everything needed to draw page one is inside the first `/E` bytes —
        // and it does not depend on the numbering, so it holds on a file this
        // writer did not lay out. The numeric form was silently inert: F.3.1
        // numbers page one's run above every other page's, so `page_run(0)`
        // had no next page to measure against, came back `None`, and the
        // `(_, None)` arm below swallowed this whole rule — on every
        // conforming file in the fetched corpus as well as on this writer's
        // own output once its numbering was corrected.
        let reaches = first_page
            .map(|page| self.page_reach(page))
            .unwrap_or_default()
            .iter()
            .filter_map(|num| extents.get(num))
            .map(|(at, len)| at + len)
            .max();
        match (parameter(b"E"), reaches) {
            (Some(declared), Some(reaches)) if declared >= reaches => {}
            (_, None) => {}
            _ => self.report(
                Some(first.0),
                None,
                DefectKind::LinearizedParameterWrong { entry: "/E" },
            ),
        }

        // Item 7: where the primary hint stream is, and how long.
        let hint = dict
            .get_array(self.doc.intern(b"H"))
            .map(<[Object]>::to_vec)
            .unwrap_or_default();
        let hint_offset = hint
            .first()
            .and_then(Object::as_int)
            .and_then(|v| u64::try_from(v).ok());
        let hint_length = hint
            .get(1)
            .and_then(Object::as_int)
            .and_then(|v| u64::try_from(v).ok());
        let (Some(hint_offset), Some(hint_length)) = (hint_offset, hint_length) else {
            self.report(
                Some(first.0),
                None,
                DefectKind::LinearizedParameterWrong { entry: "/H" },
            );
            return;
        };
        let Some((stream_num, stream)) = self.object_at(hint_offset) else {
            self.report(
                Some(first.0),
                None,
                DefectKind::LinearizedParameterWrong { entry: "/H" },
            );
            return;
        };
        if extents.get(&stream_num.num).map(|(_, len)| *len) != Some(hint_length) {
            self.report(
                Some(stream_num),
                None,
                DefectKind::LinearizedParameterWrong { entry: "/H" },
            );
        }

        self.hint_tables(stream_num, &stream, page_count, &extents, hint_length);
    }

    /// The two tables inside the primary hint stream, against the file.
    fn hint_tables(
        &mut self,
        stream_num: ObjRef,
        stream: &Object,
        page_count: usize,
        extents: &BTreeMap<u32, (u64, u64)>,
        hint_length: u64,
    ) {
        let shared_at = stream
            .as_dict()
            .and_then(|d| d.get_int(self.doc.intern(b"S")))
            .and_then(|v| usize::try_from(v).ok());
        let data = self.doc.stream_decoded(stream_num).ok();
        let (Some(shared_at), Some(data)) = (shared_at, data) else {
            self.report(Some(stream_num), None, DefectKind::HintStreamUnreadable);
            return;
        };
        let Some(tables) = hints::decode(&data, shared_at, page_count) else {
            self.report(Some(stream_num), None, DefectKind::HintStreamUnreadable);
            return;
        };

        // Table F.3 item 2: a byte offset, and the one field that held an
        // object *number* until an outside reader said otherwise. The two are
        // not confusable in either direction — the first page's object number
        // is a small integer and its object sits hundreds of bytes in.
        // F.4: an offset inside a hint table is measured **as though the
        // primary hint stream were not in the file**, because the tables are
        // built before their own length is known. Everything after the stream
        // is therefore short by exactly that length, and a reader that forgets
        // to add it back lands inside the stream it just read.
        let first_page = self.pages.first().copied();
        let declared_offset = first_page
            .and_then(|page| extents.get(&page.num))
            .map(|(at, _)| *at);
        if declared_offset != Some(u64::from(tables.first_page_offset) + hint_length) {
            self.report(
                Some(stream_num),
                None,
                DefectKind::HintValueWrong {
                    entry: "first page offset",
                },
            );
        }

        for index in 0..page_count {
            let Some(page) = tables.pages.get(index) else {
                break;
            };
            // Table F.4 item 1: a page is a run of consecutive object numbers
            // from its page object, so its count is the gap to the next page's
            // number. The *last* page has no next page to measure against, so
            // its run is the one the table declares — and then every number in
            // it has to be an object the file really carries, which is the
            // half a declared count cannot fake.
            let run = match self.page_run(index) {
                Some(run) => {
                    if u64::from(page.objects) != run.len() as u64 {
                        self.report(
                            Some(stream_num),
                            None,
                            DefectKind::HintValueWrong {
                                entry: "page object count",
                            },
                        );
                    }
                    run
                }
                None => {
                    let start = self.pages.get(index).map_or(0, |page| page.num);
                    if page.objects == 0 {
                        self.report(
                            Some(stream_num),
                            None,
                            DefectKind::HintValueWrong {
                                entry: "last page's object count",
                            },
                        );
                    }
                    (start..start.saturating_add(page.objects)).collect()
                }
            };
            for num in &run {
                if !extents.contains_key(num) {
                    self.report(
                        Some(stream_num),
                        None,
                        DefectKind::HintValueWrong {
                            entry: "page's own objects, which no table carries",
                        },
                    );
                }
            }

            // Item 2: and its length is the bytes those objects occupy.
            let measured: u64 = run
                .iter()
                .filter_map(|num| extents.get(num))
                .map(|(_, len)| *len)
                .sum();
            if u64::from(page.length) != measured {
                self.report(
                    Some(stream_num),
                    None,
                    DefectKind::HintValueWrong {
                        entry: "page length",
                    },
                );
            }

            // Items 3 and 4: every identifier names an entry that exists, and
            // never one of the page's own objects.
            for id in &page.shared {
                if *id as usize >= tables.shared_lengths.len() {
                    self.report(
                        Some(stream_num),
                        None,
                        DefectKind::HintValueWrong {
                            entry: "shared identifier",
                        },
                    );
                }
            }
            if index == 0 && !page.shared.is_empty() {
                // F.4.2: page one's own objects *are* the first shared
                // entries, so it names none of them.
                self.report(
                    Some(stream_num),
                    None,
                    DefectKind::HintValueWrong {
                        entry: "first page's shared references",
                    },
                );
            }
        }

        // Table F.5 item 3: part 6's objects are the first shared entries, so
        // this is page one's own object count — which the page table states
        // and the loop above has already held to the file's numbering wherever
        // there is a second page to measure against. Comparing it against the
        // run directly would fail every one-page document, where there is no
        // next page and the run is the table's own claim.
        let first_page_objects = tables.pages.first().map_or(0, |page| page.objects);
        if tables.shared_first_page != first_page_objects {
            self.report(
                Some(stream_num),
                None,
                DefectKind::HintValueWrong {
                    entry: "first page's shared entry count",
                },
            );
        }

        // Items 1 and 2: part 8's first object, and where it is.
        if tables.shared_lengths.len() > tables.shared_first_page as usize {
            let at = extents.get(&tables.first_shared_object).map(|(at, _)| *at);
            if at != Some(u64::from(tables.first_shared_offset) + hint_length) {
                self.report(
                    Some(stream_num),
                    None,
                    DefectKind::HintValueWrong {
                        entry: "first shared object offset",
                    },
                );
            }
        } else if tables.first_shared_object != 0 || tables.first_shared_offset != 0 {
            self.report(
                Some(stream_num),
                None,
                DefectKind::HintValueWrong {
                    entry: "part 8, which is not there",
                },
            );
        }

        // Table F.6 item 1: each entry's group length is the span of the
        // object it describes.
        for (index, length) in tables.shared_lengths.iter().enumerate() {
            let number = self.shared_entry_object(&tables, index);
            let Some(number) = number else {
                continue;
            };
            if extents.get(&number).map(|(_, len)| *len) != Some(u64::from(*length)) {
                self.report(
                    Some(stream_num),
                    None,
                    DefectKind::HintValueWrong {
                        entry: "shared group length",
                    },
                );
            }
        }
    }

    /// Which object a shared-table entry describes (F.4.2).
    ///
    /// The first `shared_first_page` entries are part 6's objects, numbered
    /// consecutively from the first page's; the rest are part 8's, from
    /// `first_shared_object`.
    fn shared_entry_object(&self, tables: &hints::Hints, index: usize) -> Option<u32> {
        let first_page = self.pages.first()?.num;
        let boundary = tables.shared_first_page as usize;
        let index = u32::try_from(index).ok()?;
        if (index as usize) < boundary {
            first_page.checked_add(index)
        } else {
            tables
                .first_shared_object
                .checked_add(index - boundary as u32)
        }
    }

    /// The consecutive run of object numbers page `index` owns (Table F.4
    /// item 1).
    ///
    /// `None` where the page order cannot bound the run, and the caller falls
    /// back to the count the table declares. That is the last page — nothing
    /// above it to measure against — and, under F.3.1's numbering, **page one
    /// as well**: its run is the top of the file's numbering and every other
    /// page is below it, so `pages[1].num > pages[0].num` is false. Both cases
    /// take the declared-count branch, where the numbers the count produces
    /// are then checked against the objects the file really carries.
    fn page_run(&self, index: usize) -> Option<Vec<u32>> {
        let page = self.pages.get(index)?;
        match self.pages.get(index + 1) {
            Some(next) if next.num > page.num => Some((page.num..next.num).collect()),
            _ => None,
        }
    }

    /// What F.3.7 puts in the first-page section, in that clause's own words:
    /// *all objects that the page object refers to, to an arbitrary depth,
    /// except page tree nodes or other page objects … including objects
    /// referred to by its Contents, Resources, Annots, and B entries, but not
    /// the Thumb entry*.
    ///
    /// Each exclusion is load-bearing and each was measured against the
    /// fetched qpdf corpus rather than assumed.
    ///
    /// - **Page tree nodes and other page objects.** `/Parent` alone would
    ///   reach the tree node, whose `/Kids` reach every page, and the claim
    ///   below would be about the whole document. A destination or a
    ///   structure tree reaches another page the same way.
    /// - **`/Thumb`.** A thumbnail is a preview (12.3.4) and has a hint table
    ///   of its own (Table F.2, `T`). Following it reported `lin5.pdf` and
    ///   `lin7.pdf`, whose first pages each carry one: the images sit at
    ///   bytes 14,473 and 14,159 of files whose `/E` is 4,213 and 1,865.
    /// - **`/EF`.** An embedded file stream is the attachment's data rather
    ///   than the page's, and like the thumbnail it has a hint table of its
    ///   own (Table F.2, `B`). This is the one exclusion F.3.7 does not name;
    ///   following it reported `nontrivial-crypt-filter.pdf`, whose one page
    ///   carries a file attachment the linearizer placed at exactly `/E`.
    fn page_reach(&self, start: ObjRef) -> BTreeSet<u32> {
        let skipped = [
            Name::PARENT,
            self.doc.intern(b"Thumb"),
            self.doc.intern(b"EF"),
        ];
        let page = self.doc.intern(b"Page");
        let tree = self.doc.intern(b"Pages");

        let mut live: BTreeSet<u32> = BTreeSet::new();
        let mut queue = vec![start];
        while let Some(reference) = queue.pop() {
            if !live.insert(reference.num) {
                continue;
            }
            let Ok(object) = self.doc.get(reference) else {
                continue;
            };
            if reference != start {
                let kind = object.as_dict().and_then(|d| d.get_name(Name::TYPE));
                if kind == Some(page) || kind == Some(tree) {
                    live.remove(&reference.num);
                    continue;
                }
            }
            let mut found = Vec::new();
            refs_below(object.as_ref(), &mut found, 0, &skipped);
            for r in found {
                if !live.contains(&r.num) {
                    queue.push(r);
                }
            }
        }
        live
    }

    /// Where every object begins and how many bytes it occupies.
    ///
    /// An object's span is the gap to whatever the file holds next — the next
    /// object, or the cross-reference section that follows it. Objects are
    /// written back to back, so this is the same number a writer computes and
    /// arrived at from the other side.
    fn extents(&self, sections: &[Section]) -> BTreeMap<u32, (u64, u64)> {
        let mut offsets: BTreeMap<u32, u64> = BTreeMap::new();
        for section in sections {
            for (num, entry) in &section.entries {
                if let RawEntry::Offset { offset, .. } = entry {
                    offsets.entry(*num).or_insert(*offset);
                }
            }
        }

        let mut boundaries: Vec<u64> = offsets.values().copied().collect();
        boundaries.extend(sections.iter().map(|section| section.at));
        crate::sort::ascending(&mut boundaries);
        gaps(&offsets, &boundaries, self.buf.len() as u64)
    }

    /// The first indirect object in the file, by position rather than by
    /// number (F.3.3 asks for the first one *written*, and Annex F reserves
    /// no object numbers for it to carry).
    fn first_object(&self) -> Option<(ObjRef, Object)> {
        let mut at = 0usize;
        while at < self.buf.len() {
            if let Some(reference) = header_at(self.buf, at as u64) {
                let mut sink = self.doc.sink();
                let parsed =
                    parse_indirect_at(self.buf, at as u64, self.doc.names_table(), &mut sink)?;
                return Some((reference, parsed.object));
            }
            at += 1;
            // The parameter dictionary is at the top of the file or nowhere:
            // F.3.3 puts it before everything else, so a scan that has walked
            // past the header and a comment line has already failed.
            if at > 64 {
                return None;
            }
        }
        None
    }

    /// The object whose header begins exactly at `offset`.
    fn object_at(&self, offset: u64) -> Option<(ObjRef, Object)> {
        let reference = header_at(self.buf, offset)?;
        let mut sink = self.doc.sink();
        let parsed = parse_indirect_at(self.buf, offset, self.doc.names_table(), &mut sink)?;
        Some((reference, parsed.object))
    }
}

/// Each of `offsets` with how far it is to the next of `boundaries`, which are in their order, or
/// to `end`. The next is looked for by halves: a table may have a million entries, and so many
/// looks through all of them have no end.
fn gaps(offsets: &BTreeMap<u32, u64>, boundaries: &[u64], end: u64) -> BTreeMap<u32, (u64, u64)> {
    crate::sort::map(offsets.iter().map(|(num, at)| {
        let next = boundaries.partition_point(|other| other <= at);
        let next = boundaries.get(next).copied().unwrap_or(end);
        (*num, (*at, next.saturating_sub(*at)))
    }))
}

/// The first reference in `object` to one that is at another generation, `held` having
/// the generation of each, and that generation.
fn astray(object: &Object, held: &BTreeMap<u32, u16>, depth: u32) -> Option<(ObjRef, u16)> {
    if depth > limits::MAX_NEST_DEPTH {
        return None;
    }
    let below = |value: &Object| astray(value, held, depth + 1);
    let dict = match object {
        Object::Ref(r) => {
            let at = *held.get(&r.num)?;
            return (at != r.gen).then_some((*r, at));
        }
        Object::Array(items) => return items.iter().find_map(below),
        Object::Dict(dict) => dict,
        Object::Stream(stream) => &stream.dict,
        _ => return None,
    };
    dict.iter().find_map(|(_, value)| below(value))
}

/// An object's references, less the entries `skip` names.
fn refs_below(object: &Object, out: &mut Vec<ObjRef>, depth: u32, skip: &[Name]) {
    if depth > limits::MAX_NEST_DEPTH {
        return;
    }
    let dict = match object {
        Object::Ref(r) => {
            out.push(*r);
            return;
        }
        Object::Array(items) => {
            for item in items {
                refs_below(item, out, depth + 1, skip);
            }
            return;
        }
        Object::Dict(dict) => dict,
        Object::Stream(stream) => &stream.dict,
        _ => return,
    };
    for (key, value) in dict.iter() {
        if skip.contains(key) {
            continue;
        }
        refs_below(value, out, depth + 1, skip);
    }
}

/// Where a classic table's first entry sits: past `xref` and past the
/// subsection header line (7.5.4). Annex F's `/T` names that byte.
fn first_entry_of(buf: &[u8], section: u64) -> u64 {
    let Ok(at) = usize::try_from(section) else {
        return section;
    };
    if !buf.get(at..).is_some_and(|r| r.starts_with(b"xref")) {
        // A cross-reference stream has no entry line to point at, so `/T`
        // names the section itself.
        return section;
    }
    let mut cursor = skip_space(buf, at + 4);
    // Past `first count` and its end-of-line.
    if let Some((_, used)) = ascii_int(buf, cursor) {
        cursor = skip_space(buf, cursor + used);
        if let Some((_, used)) = ascii_int(buf, cursor) {
            cursor = skip_eol(buf, cursor + used);
        }
    }
    cursor as u64
}

/// How many digits a number of a header may have: a megabyte of zeroes is no
/// object number.
const MAX_HEADER_DIGITS: usize = 20;

/// What [`header_at`] says of `offset`, by the header that was found behind it,
/// which the reader may take to be one where this module does not: it goes over
/// white space and comments first, and its numbers may have a sign, or any number
/// of digits, or letters behind them.
pub(crate) fn exact_header(buf: &[u8], offset: u64, placed: Option<Placed>) -> Option<ObjRef> {
    let is_plain = |at: u64| {
        let rest = usize::try_from(at).ok().and_then(|at| buf.get(at..));
        let rest = rest.unwrap_or_default();
        let digits = rest.iter().take(MAX_HEADER_DIGITS + 1);
        let digits = digits.take_while(|byte| byte.is_ascii_digit()).count();
        let behind = rest.get(digits);
        (1..=MAX_HEADER_DIGITS).contains(&digits)
            && behind.is_some_and(|byte| is_whitespace(*byte) || *byte == b'%')
    };
    let placed = placed.filter(|placed| {
        placed.num_at == offset && is_plain(placed.num_at) && is_plain(placed.gen_at)
    });
    placed.map(|placed| placed.header)
}

/// The `N G obj` header beginning **exactly** at `offset` (7.5.4).
///
/// The reader's own header lookup lexes from that offset, so it finds a header
/// that starts a little later. That is the right leniency for reading the
/// world and the wrong one for judging an offset. Digit runs are
/// length-limited ([`MAX_HEADER_DIGITS`]).
pub(crate) fn header_at(buf: &[u8], offset: u64) -> Option<ObjRef> {
    let at = usize::try_from(offset).ok()?;
    let rest = buf.get(at..)?;

    let digits = |from: usize| -> Option<(u64, usize)> {
        let mut value = 0u64;
        let mut len = 0usize;
        while let Some(byte) = rest.get(from + len).filter(|b| b.is_ascii_digit()) {
            if len == MAX_HEADER_DIGITS {
                return None;
            }
            value = value
                .saturating_mul(10)
                .saturating_add(u64::from(byte - b'0'));
            len += 1;
        }
        (len > 0).then_some((value, len))
    };
    // White space, and comments, which 7.2.4 makes single white-space
    // characters wherever they stand between two tokens.
    let space = |from: usize| -> Option<usize> {
        let mut len = 0usize;
        loop {
            match rest.get(from + len) {
                Some(b' ' | 13 | 10 | 9 | 0 | 12) => len += 1,
                Some(b'%') => {
                    len += 1;
                    while rest
                        .get(from + len)
                        .is_some_and(|b| *b != b'\r' && *b != b'\n')
                    {
                        len += 1;
                    }
                }
                _ => break,
            }
        }
        (len > 0).then_some(len)
    };

    let (num, used) = digits(0)?;
    let mut cursor = used + space(used)?;
    let (gen, used) = digits(cursor)?;
    cursor += used;
    cursor += space(cursor)?;
    if !rest.get(cursor..)?.starts_with(b"obj") {
        return None;
    }
    Some(ObjRef::new(
        u32::try_from(num).ok()?,
        u16::try_from(gen).ok()?,
    ))
}

/// One twenty-byte classic entry (7.5.4 Table 18), or nothing.
///
/// The clause is exact about this — ten digits, a space, five digits, a space,
/// the keyword, and a two-byte end-of-line — and the reader deliberately
/// resynchronises on the grammar instead, so nineteen- and twenty-one-byte
/// entries open fine and are never reported. Here the length is the rule.
fn twenty_byte_entry(row: &[u8]) -> Option<RawEntry> {
    if row.len() != 20 {
        return None;
    }
    let offset = row.get(..10)?;
    let gen = row.get(11..16)?;
    if !offset.iter().all(u8::is_ascii_digit) || !gen.iter().all(u8::is_ascii_digit) {
        return None;
    }
    if row.get(10) != Some(&b' ') || row.get(16) != Some(&b' ') {
        return None;
    }
    if !matches!(row.get(18..20)?, b" \r" | b" \n" | b"\r\n") {
        return None;
    }
    let offset: u64 = core::str::from_utf8(offset).ok()?.parse().ok()?;
    let gen: u32 = core::str::from_utf8(gen).ok()?.parse().ok()?;
    let gen = u16::try_from(gen).ok()?;
    match row.get(17) {
        Some(b'n') => Some(RawEntry::Offset { offset, gen }),
        Some(b'f') => Some(RawEntry::Free {
            next: u32::try_from(offset).ok()?,
            gen,
        }),
        _ => None,
    }
}

/// A big-endian field of `width` bytes at `offset`, as 7.5.8.2 packs them.
fn be(row: &[u8], offset: usize, width: usize) -> u64 {
    let mut value = 0u64;
    for index in 0..width {
        let byte = row.get(offset + index).copied().unwrap_or(0);
        value = (value << 8) | u64::from(byte);
    }
    value
}

/// A non-negative integer, or nothing.
fn nonnegative(value: Option<i64>) -> Option<u64> {
    value.and_then(|v| u64::try_from(v).ok())
}

/// One ASCII integer at `at`, and how many bytes it took.
fn ascii_int(buf: &[u8], at: usize) -> Option<(u64, usize)> {
    let mut value = 0u64;
    let mut len = 0usize;
    while let Some(byte) = buf.get(at + len).filter(|b| b.is_ascii_digit()) {
        value = value
            .saturating_mul(10)
            .saturating_add(u64::from(byte - b'0'));
        len += 1;
        if len > 20 {
            return None;
        }
    }
    (len > 0).then_some((value, len))
}

/// Past any run of whitespace.
fn skip_space(buf: &[u8], at: usize) -> usize {
    let mut at = at;
    while buf
        .get(at)
        .is_some_and(|b| matches!(*b, b' ' | 13 | 10 | 9 | 0 | 12))
    {
        at += 1;
    }
    at
}

/// Past one end-of-line, and any spaces before it.
fn skip_eol(buf: &[u8], at: usize) -> usize {
    let mut at = at;
    while buf.get(at) == Some(&b' ') {
        at += 1;
    }
    if buf.get(at) == Some(&b'\r') {
        at += 1;
    }
    if buf.get(at) == Some(&b'\n') {
        at += 1;
    }
    at
}

/// Every whitespace-separated non-negative integer in a prologue.
///
/// Deliberately not the lexer: 7.5.7's prologue is pairs of plain integers,
/// and a container whose prologue holds anything else is one this rule should
/// notice rather than one a general parser should rescue.
fn integers(bytes: &[u8]) -> Vec<i64> {
    let mut out = Vec::new();
    let mut current: Option<i64> = None;
    for byte in bytes {
        if byte.is_ascii_digit() {
            let digit = i64::from(byte - b'0');
            current = Some(
                current
                    .unwrap_or(0)
                    .saturating_mul(10)
                    .saturating_add(digit),
            );
            continue;
        }
        if let Some(value) = current.take() {
            out.push(value);
        }
        // Anything that is neither a digit nor whitespace ends the prologue's
        // grammar; the caller sees a short list and says so.
        if !matches!(*byte, b' ' | 13 | 10 | 9 | 0 | 12) {
            return out;
        }
    }
    out.extend(current);
    out
}

/// The first occurrence of `needle`.
fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > hay.len() {
        return None;
    }
    (0..=hay.len() - needle.len()).find(|&at| hay.get(at..at + needle.len()) == Some(needle))
}

/// The last occurrence of `needle`.
fn rfind(hay: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > hay.len() {
        return None;
    }
    (0..=hay.len() - needle.len())
        .rev()
        .find(|&at| hay.get(at..at + needle.len()) == Some(needle))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The module may not reach for the readers whose defaults it exists to
    /// catch.
    ///
    /// `bounds_ledger.rs` bans `Instant::now` from itself for the same reason:
    /// a rule that quietly grows a dependency on the lenient path stops being
    /// a rule, and the failure is silent — every fixture still passes. So the
    /// source is read and the imports are the assertion.
    ///
    /// `parse` and `warn` are deliberately allowed. `parse_object_at` performs
    /// no repair on its own: it *reports* one, and every report it makes is a
    /// defect here.
    #[test]
    fn nothing_here_reads_through_a_tolerant_reader() {
        let source = include_str!("validate.rs");
        for banned in [
            "use crate::pages",
            "use crate::dest",
            "use crate::font",
            "use crate::form",
            "use crate::outline",
            "use crate::linearize",
            "use crate::objstm",
            "use crate::repair",
            "use crate::trees",
            "use crate::xref",
        ] {
            // Anchored to the start of a line, or this very list would be
            // the match that failed the test.
            let imported = source
                .lines()
                .any(|line| line.trim_start().starts_with(banned));
            assert!(
                !imported,
                "`{banned}` would put a reader that supplies defaults inside the \
                 validator that exists to catch them"
            );
        }
    }

    /// Every rule and every repair is of one part of the file, which the two matches that say so
    /// name by itself: neither has an arm for the rest, so that one that comes is not built until
    /// it is given its part; and each part has a rule of its own and a repair.
    #[test]
    fn every_rule_and_every_repair_is_of_one_part() {
        let source = include_str!("validate.rs");
        for (begins, ends) in [
            ("    pub fn category(self) -> DefectCategory {", "\n    }\n"),
            (
                "\nfn repair_category(kind: WarningKind) -> DefectCategory {",
                "\n}\n",
            ),
        ] {
            let (_, body) = source.split_once(begins).expect("it is there");
            let (body, _) = body.split_once(ends).expect("it ends");
            assert!(!body.contains("_ =>"), "{begins} has an arm for the rest");
            for part in DefectCategory::ALL {
                let named = format!("DefectCategory::{part:?}");
                assert_eq!(body.matches(&named).count(), 1, "{begins} names {named}");
            }
        }
        let mut ordered = DefectCategory::ALL;
        ordered.sort();
        assert_eq!(ordered, DefectCategory::ALL);
        let names: BTreeSet<&str> = ordered.iter().map(|part| part.as_str()).collect();
        assert_eq!(names.len(), DefectCategory::ALL.len());
        // What nothing was found in is counted too.
        let defect = |kind| Defect {
            object: None,
            offset: None,
            kind,
        };
        let repaired = DefectKind::RepairedWhileReading(WarningKind::FilterUnknown);
        let defects = [
            defect(DefectKind::EofMissing),
            defect(repaired),
            defect(DefectKind::StreamDoesNotDecode),
        ];
        let counts = category_counts(&defects);
        assert_eq!(counts.len(), DefectCategory::ALL.len());
        assert_eq!(counts[&DefectCategory::StreamData], 2);
        assert_eq!(counts[&DefectCategory::FileFrame], 1);
        assert_eq!(counts[&DefectCategory::CrossReference], 0);
    }

    /// An object reaches to what the file holds next, in whatever order the objects are numbered
    /// and wherever two of them are said to be: of as many as a table may have, too.
    #[test]
    fn an_object_reaches_to_what_the_file_holds_next() {
        let offsets = BTreeMap::from([(1, 90), (2, 10), (3, 40), (4, 40), (5, 200)]);
        let boundaries = [10, 40, 40, 70, 90, 200];
        let of = gaps(&offsets, &boundaries, 150);
        let wanted = [(90, 110), (10, 30), (40, 30), (40, 30), (200, 0)];
        assert_eq!(of.into_values().collect::<Vec<_>>(), wanted);

        let count = 1u32 << 20;
        let offsets: BTreeMap<u32, u64> = (0..count).map(|num| (num, u64::from(num) * 9)).collect();
        let boundaries: Vec<u64> = offsets.values().copied().collect();
        let of = gaps(&offsets, &boundaries, u64::from(count) * 9);
        assert!(of.values().all(|(_, long)| *long == 9));
    }

    /// A document of `objects`, by their numbers from 1 on, the first of them its
    /// catalog.
    fn of_objects(objects: &[String]) -> CosDocument {
        let mut out = b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n".to_vec();
        let mut offsets = Vec::new();
        for (index, object) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{object}\nendobj\n", index + 1).as_bytes());
        }
        let (table, size) = (out.len(), offsets.len() + 1);
        let entries = offsets.iter().map(|at| format!("{at:010} 00000 n \n"));
        let end = format!(
            "xref\n0 {size}\n0000000000 65535 f \n{}trailer\n<< /Size {size} /Root 1 0 R >>\n\
             startxref\n{table}\n%%EOF\n",
            entries.collect::<String>()
        );
        out.extend_from_slice(end.as_bytes());
        let doc = CosDocument::open(out).expect("it opens");
        assert_eq!(doc.ladder_level(), LadderLevel::Trust);
        doc
    }

    /// What is found in `doc`, however much it is, and what was gone through for
    /// it: with what is shared gone through again for each that has it, where
    /// `is_plain`.
    fn found(doc: &CosDocument, is_plain: bool) -> (Vec<Defect>, u64) {
        let mut validator = Validator::of(doc, usize::MAX);
        validator.is_plain = is_plain;
        validator.most_listed = usize::MAX;
        validator.go_through();
        (validator.out, validator.steps.scanned)
    }

    /// **A list of defects has a bound, says so, and has one of every kind in it**,
    /// however late that was found: over documents of which any number of defects
    /// are found, held to every number up to that.
    #[test]
    fn a_list_of_defects_that_is_cut_says_so_and_has_every_kind() {
        let mut cut = 0;
        for seed in 1..=60 {
            let doc = of_objects(&Sharing::of(seed).objects());
            let (all, _) = found(&doc, false);
            for most in 0..=all.len() + 1 {
                let mut validator = Validator::of(&doc, usize::MAX);
                validator.most_listed = most;
                validator.go_through();
                let of = |defect: &Defect| {
                    let kind = defect.kind;
                    (kind.category(), kind.tier(), kind.as_str())
                };
                let mut listed = validator.out;
                if most >= all.len() {
                    assert_eq!(listed, all, "{most} of {seed}");
                    continue;
                }
                // The first of them all, and behind those one of each further kind.
                let first = listed.split_off(most);
                assert_eq!(listed, all[..most], "{most} of {seed}");
                let mut kinds: BTreeSet<_> = listed.iter().map(of).collect();
                let mut is_cut = false;
                for defect in first {
                    assert!(!is_cut, "{most} of {seed}: it is the last");
                    if defect.kind == DefectKind::DefectCapReached {
                        is_cut = true;
                        continue;
                    }
                    assert!(kinds.insert(of(&defect)), "{most} of {seed}: {defect}");
                    assert!(all.contains(&defect), "{most} of {seed}: {defect}");
                }
                let every: BTreeSet<_> = all.iter().map(of).collect();
                assert_eq!(kinds, every, "{most} of {seed}");
                let told =
                    most + every.len() - all[..most].iter().map(of).collect::<BTreeSet<_>>().len();
                assert_eq!(is_cut, told < all.len(), "{most} of {seed}");
                cut += u32::from(is_cut);
            }
        }
        assert!(cut > 500, "{cut}");
    }

    /// The next of a row of numbers that is the same in every run (xorshift64*).
    fn next(state: &mut u64) -> usize {
        *state ^= *state >> 12;
        *state ^= *state << 25;
        *state ^= *state >> 27;
        (state.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 32) as usize
    }

    /// The objects of a document whose pages, forms and patterns have what others
    /// have, sound and not.
    struct Sharing {
        state: u64,
        /// The first number of each kind of its objects, and how many there are.
        pages: (usize, usize),
        /// The dictionaries of resources, and those of one kind.
        resources: (usize, usize),
        kinds: (usize, usize),
        forms: (usize, usize),
        patterns: (usize, usize),
        others: (usize, usize),
        functions: (usize, usize),
        lists: (usize, usize),
        annotations: (usize, usize),
    }

    impl Sharing {
        fn of(seed: u64) -> Sharing {
            let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
            let mut first = 3;
            let mut some = |most: usize| {
                let count = 1 + next(&mut state) % most;
                first += count;
                (first - count, count)
            };
            let (pages, resources, kinds) = (some(6), some(4), some(5));
            let (forms, patterns, others) = (some(9), some(4), some(8));
            let (functions, lists, annotations) = (some(4), some(2), some(4));
            Sharing {
                state,
                pages,
                resources,
                kinds,
                forms,
                patterns,
                others,
                functions,
                lists,
                annotations,
            }
        }

        fn below(&mut self, most: usize) -> usize {
            next(&mut self.state) % most
        }

        /// A reference to one of them.
        fn to(&mut self, (first, count): (usize, usize)) -> String {
            format!("{} 0 R", first + self.below(count))
        }

        /// A resource of `kind` that stands where it is, `deep` within others, and which may
        /// have the resources that are the `from`th on.
        fn direct(&mut self, kind: &str, from: usize, deep: usize) -> String {
            match kind {
                "/Font" => ["<< /Subtype /Type1 /BaseFont /A >>", "<< /BaseFont /A >>"]
                    [self.below(2)]
                .to_string(),
                "/ExtGState" => {
                    ["<< /ca 1 >>", "<< /ca 2 /CA 7 >>", "7"][self.below(3)].to_string()
                }
                "/Shading" => {
                    let function = match self.below(3) {
                        0 => self.to(self.functions),
                        1 => "<< /FunctionType 2 /N 1 >>".to_string(),
                        _ => {
                            let of = (self.to(self.functions), self.to(self.functions));
                            format!(
                                "<< /FunctionType 3 /Domain [0 1] /Bounds [1] /Encode [0 1 0 1] \
                                 /Functions [{} << /FunctionType 9 /Domain [0 1] >> {}] >>",
                                of.0, of.1
                            )
                        }
                    };
                    format!(
                        "<< /ShadingType 2 /ColorSpace /DeviceGray /Coords [0 0 1] \
                         /Function {function} >>"
                    )
                }
                "/Pattern" => {
                    let own = match self.below(3) {
                        0 => String::new(),
                        1 if from < self.resources.1 => {
                            let which = from + self.below(self.resources.1 - from);
                            format!("/Resources {} 0 R", self.resources.0 + which)
                        }
                        _ if deep < 3 => {
                            format!("/Resources {}", self.dictionary(from, deep + 1))
                        }
                        _ => String::new(),
                    };
                    format!("<< /PatternType 1 /PaintType 1 /TilingType 1 {own} >>")
                }
                _ => "<< /Subtype /Form >>".to_string(),
            }
        }

        /// Resources of `kind` by name, some of them objects.
        fn by_name(&mut self, kind: &str, from: usize, deep: usize) -> String {
            let mut out = "<<".to_string();
            for at in 0..self.below(5) {
                let one = match (self.below(3), kind) {
                    (0, _) => self.direct(kind, from, deep),
                    (_, "/XObject") => self.to(self.forms),
                    (_, "/Pattern") => self.to(self.patterns),
                    _ => self.to(self.others),
                };
                out.push_str(&format!(" /N{at} {one}"));
            }
            out + " >>"
        }

        /// A dictionary of resources, some of whose kinds are objects, but where it stands in
        /// one of those: gone through for each that has it, that would have no end.
        fn dictionary(&mut self, from: usize, deep: usize) -> String {
            let mut out = "<<".to_string();
            for kind in ["/Font", "/XObject", "/ExtGState", "/Shading", "/Pattern"] {
                let own = match self.below(5) {
                    0 | 1 => continue,
                    // What is a dictionary of one kind here is one of another there.
                    2 if from <= self.resources.1 => self.to(self.kinds),
                    _ => self.by_name(kind, from, deep),
                };
                out.push_str(&format!(" {kind} {own}"));
            }
            out + " >>"
        }

        /// What a page, a node or a form says of its resources.
        fn stated(&mut self) -> String {
            match self.below(5) {
                0 => String::new(),
                1 => format!("/Resources {}", self.dictionary(0, 0)),
                _ => format!("/Resources {}", self.to(self.resources)),
            }
        }

        fn objects(mut self) -> Vec<String> {
            let count = self.pages.1;
            let kids: String = (0..count)
                .map(|at| format!("{} 0 R ", self.pages.0 + at))
                .collect();
            let mut out = vec![
                "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
                format!(
                    "<< /Type /Pages /Kids [{kids}] /Count {count} /MediaBox [0 0 9 9] {} >>",
                    self.stated()
                ),
            ];
            for _ in 0..count {
                let annots = match self.below(4) {
                    0 => String::new(),
                    1 => format!(
                        "/Annots [<< /Rect [2 2 1 1] >> {}]",
                        self.to(self.annotations)
                    ),
                    _ => format!("/Annots {}", self.to(self.lists)),
                };
                let stated = self.stated();
                out.push(format!("<< /Type /Page /Parent 2 0 R {stated} {annots} >>"));
            }
            for at in 0..self.resources.1 {
                out.push(self.dictionary(at + 1, 0));
            }
            for _ in 0..self.kinds.1 {
                let kind = ["/Font", "/XObject", "/ExtGState", "/Shading", "/Pattern"];
                let kind = kind[self.below(5)];
                let after = self.resources.1 + 1;
                out.push(self.by_name(kind, after, 0));
            }
            for _ in 0..self.forms.1 {
                let (stated, bbox) = (self.stated(), ["/BBox [0 0 1 1]", ""][self.below(2)]);
                out.push(format!(
                    "<< /Subtype /Form {bbox} {stated} /Length 0 >>\nstream\n\nendstream"
                ));
            }
            for _ in 0..self.patterns.1 {
                let stated = self.stated();
                out.push(format!(
                    "<< /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 1 1] /XStep 1 \
                     {stated} /Length 0 >>\nstream\n\nendstream"
                ));
            }
            for _ in 0..self.others.1 {
                let kind = ["/Font", "/ExtGState", "/Shading", "/Pattern"][self.below(4)];
                let after = self.resources.1;
                out.push(self.direct(kind, after, 0));
            }
            for _ in 0..self.functions.1 {
                let functions = self.functions;
                let of = (self.to(functions), self.below(3));
                out.push(format!(
                    "<< /FunctionType {} /Domain [0 1] /C0 [0] /C1 [1 1] /N 1 /Functions [{} \
                     << /FunctionType 2 >>] /Bounds [1] >>",
                    2 + of.1,
                    of.0
                ));
            }
            for _ in 0..self.lists.1 {
                // A page may be named for an annotation, which it is not a sound one of.
                let mut one = || match self.below(6) {
                    0 => self.to(self.pages),
                    _ => self.to(self.annotations),
                };
                let (one, other) = (one(), one());
                out.push(format!(
                    "[<< /Subtype /Link >> {one} << /Rect [2 2 1 1] >> {other}]"
                ));
            }
            for _ in 0..self.annotations.1 {
                let subtype = ["/Subtype /Link", "/Subtype /Text", ""][self.below(3)];
                out.push(format!("<< {subtype} /Rect [0 0 1 1] >>"));
            }
            out
        }
    }

    /// **What is found is what is found of each by itself**, in the order that it
    /// is found in: over documents whose pages, forms and patterns have one
    /// another's resources and annotations, by reference, by inheriting them, and
    /// from within them, with what is wrong of them in place and in objects of
    /// their own.
    #[test]
    fn what_is_shared_is_told_as_it_is_found_for_each() {
        let (mut defects, mut saved) = (0, 0);
        for seed in 1..=2_000 {
            let objects = Sharing::of(seed).objects();
            let doc = of_objects(&objects);
            let ((plain, by_each), (shared, once)) = (found(&doc, true), found(&doc, false));
            let apart = (0..plain.len().max(shared.len()))
                .find(|at| shared.get(*at) != plain.get(*at))
                .map(|at| (at, shared.get(at), plain.get(at)));
            assert_eq!(apart, None, "{seed}: {objects:#?}");
            defects += shared.len();
            saved += by_each.saturating_sub(once);
        }
        assert!(defects > 60_000 && saved > 15_000, "{defects}, {saved}");
    }

    /// Forms that each have the resources that name them all are gone through
    /// from within one another, a hundred of them deeper than a walk goes at
    /// once, and what stands in those resources is told of each.
    #[test]
    fn forms_that_have_the_resources_they_are_in_are_told_as_they_are_found() {
        let names: String = (0..150)
            .map(|at| format!("/X{at} {} 0 R ", 5 + at))
            .collect();
        let mut objects = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 9 9] >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /Resources 4 0 R >>".to_string(),
            format!("<< /Font << /F << >> >> /XObject << {names} >> /ExtGState << /G 7 >> >>"),
        ];
        objects.extend((0..150).map(|_| {
            "<< /Subtype /Form /BBox [0 0 1 1] /Resources 4 0 R /Length 0 >>\nstream\n\nendstream"
                .to_string()
        }));
        let doc = of_objects(&objects);
        let ((plain, by_each), (shared, once)) = (found(&doc, true), found(&doc, false));
        assert_eq!(shared, plain);
        // The page and each of the forms has a font of no kind and a state that is none.
        assert_eq!(shared.len(), 2 * 151);
        // Each of the 152 is held to the rules once, and both defects are told to the 150 others.
        assert_eq!((once, by_each), (152 + 2 * 150, 151 * 152));
    }

    /// **A pattern that stands in the resources that it has itself is gone
    /// through once**, and what is wrong of it is told once of whoever has it.
    #[test]
    fn resources_that_have_themselves_come_to_an_end() {
        let pattern = "<< /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 1 1] /XStep 1 \
                       /YStep 1 /Resources 5 0 R >>";
        let doc = of_objects(&[
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 /MediaBox [0 0 9 9] >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /Resources 5 0 R >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /Resources 5 0 R >>".to_string(),
            format!("<< /Pattern << /P {pattern} /Q 7 >> >>"),
        ]);
        let (defects, _) = found(&doc, false);
        let is_none = DefectKind::PatternMalformed {
            entry: "cell, which is a stream",
        };
        for page in [3, 4] {
            let own = defects.iter().filter(|defect| {
                let of = defect.object.map(|object| object.num);
                of == Some(page)
            });
            let kinds: BTreeSet<&str> = own.clone().map(|defect| defect.kind.as_str()).collect();
            let expected = [is_none, DefectKind::ResourceUnresolved];
            assert_eq!(
                kinds,
                expected.map(DefectKind::as_str).into_iter().collect()
            );
            assert!(own.count() <= 4, "{defects:?}");
        }
    }

    /// So do resources that lead to one another by way of patterns that stand in
    /// them, where there are more of them than a walk goes into at once: in a ring,
    /// and where each leads to the next by two, which leads to the last of them
    /// 2^99 times. The page is told of each of them.
    #[test]
    fn resources_that_lead_to_one_another_come_to_an_end() {
        const MANY: usize = MAX_WALK_DEPTH as usize + 36;
        for (by, is_ring) in [(1, true), (2, false), (2, true)] {
            let mut objects = vec![
                "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
                "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 9 9] >>".to_string(),
                "<< /Type /Page /Parent 2 0 R /Resources 4 0 R >>".to_string(),
            ];
            objects.extend((0..MANY).map(|nth| {
                let patterns = match (nth + 1 < MANY, is_ring) {
                    (false, false) => String::new(),
                    (is_before, _) => (0..by)
                        .map(|at| {
                            let next = if is_before { 5 + nth } else { 4 };
                            format!(
                                "/P{at} << /PatternType 1 /PaintType 1 /TilingType 1 \
                                 /BBox [0 0 1 1] /XStep 1 /YStep 1 /Resources {next} 0 R >> "
                            )
                        })
                        .collect(),
                };
                format!(
                    "<< /ExtGState << /G << /ca {} >> >> /Pattern << {patterns} >> >>",
                    2 + nth
                )
            }));
            let doc = of_objects(&objects);
            let ((plain, _), (shared, steps)) = (found(&doc, true), found(&doc, false));
            assert!(shared == plain, "{by}, {is_ring}");
            let states = shared
                .iter()
                .filter(|defect| defect.kind == DefectKind::ExtGStateMalformed { entry: "/ca" });
            assert!(states.count() >= MANY, "{by}, {is_ring}");
            assert!(
                steps < 8 * u64::from(TOLD_AGAIN),
                "{by}, {is_ring}: {steps}"
            );
        }
    }

    /// A document of a catalog, a page tree and `object`, the third, into which
    /// `lying` more entries lead, each `step` bytes from the one before it and the
    /// first to `at` in it.
    fn led_astray(object: &str, (at, step): (usize, usize), lying: usize) -> CosDocument {
        let mut out = b"%PDF-1.7\n".to_vec();
        let mut offsets = Vec::new();
        for object in [
            "1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj\n",
            "2 0 obj << /Type /Pages /Kids [] /Count 0 >> endobj\n",
        ] {
            offsets.push(out.len());
            out.extend_from_slice(object.as_bytes());
        }
        let begins = out.len();
        out.extend_from_slice(object.as_bytes());
        offsets.extend((0..lying).map(|nth| begins + at + nth * step));
        // As many that are right, so that the table is believed.
        for num in 3 + lying..3 + 2 * lying {
            offsets.push(out.len());
            out.extend_from_slice(format!("{num} 0 obj null endobj\n").as_bytes());
        }
        let table = out.len();
        let size = offsets.len() + 1;
        let entries = offsets.iter().map(|at| format!("{at:010} 00000 n \n"));
        let entries = entries.collect::<String>();
        let end = format!(
            "xref\n0 {size}\n0000000000 65535 f \n{entries}trailer\n\
             << /Size {size} /Root 1 0 R >>\nstartxref\n{table}\n%%EOF\n"
        );
        out.extend_from_slice(end.as_bytes());
        CosDocument::open(out).expect("it opens")
    }

    /// **What entries lead to is read once for all that do**, and each is told what
    /// is wrong of it: five hundred lead into the white space before one stream,
    /// each to a byte of its own, or all to its first byte, or each to a number in
    /// the comment that stands between its own, behind which its generation comes
    /// next. By itself each would go over what is left of that, read the stream and
    /// look for the end of it.
    #[test]
    fn what_entries_lead_to_is_read_once_for_all_of_them() {
        const LYING: usize = 500;
        let blanks = " ".repeat(50_000);
        let comment = "%9998 ".repeat(10_000);
        let stream = "obj << /Length 5 /Next 1 7 R >> stream\nabcdefgh\nendstream endobj\n";
        let absent = DefectKind::ObjectHeaderAbsent;
        let of = |num| DefectKind::ObjectHeaderMismatch {
            found: ObjRef::new(num, 0),
        };
        for (object, leads, header) in [
            (format!("{blanks}9999 0 {stream}"), (0, 100), absent),
            (format!("9999 {blanks} 0 {stream}"), (0, 0), of(9999)),
            (format!("9999 {comment}\n0 {stream}"), (6, 6), of(9998)),
        ] {
            let doc = led_astray(&object, leads, LYING);
            assert_eq!(doc.ladder_level(), LadderLevel::Patch);
            let mut validator = Validator::of(&doc, usize::MAX);
            let sections = validator.sections();
            let _ = count::take_bodies();
            validator.entries(&sections);
            // The catalog, the page tree, those that are right, and the one.
            assert_eq!(count::take_bodies(), 3 + LYING as u64);
            let gone = validator.headers.gone();
            assert!(gone < 32 * doc.bytes().len() as u64, "{gone}");
            let each = [
                header,
                DefectKind::ReferenceGenerationWrong {
                    to: ObjRef::new(1, 7),
                    held: 0,
                },
                DefectKind::StreamLengthNotExact {
                    declared: 5,
                    actual: Some(9),
                },
                DefectKind::StreamDoesNotDecode,
            ];
            let mut told: BTreeMap<u32, Vec<DefectKind>> = BTreeMap::new();
            for defect in validator.out {
                if !matches!(defect.kind, DefectKind::ObjectRepaired(_)) {
                    let num = defect.object.map_or(0, |object| object.num);
                    told.entry(num).or_default().push(defect.kind);
                }
            }
            assert_eq!(told.len(), LYING, "{:?}", told.keys());
            for (num, kinds) in told {
                assert_eq!(kinds, each, "{num}");
            }
        }
    }

    /// A container's numbers are read once, however many objects it holds,
    /// and each object is held to its own place all the same.
    #[test]
    fn a_container_is_read_once_for_all_that_is_in_it() {
        let names = crate::name::NameTable::new();
        let mut objects = crate::write::ObjectSet::new();
        for num in 1..=300 {
            objects.insert(num, Object::Int(i64::from(num)));
        }
        let options = crate::write::WriteOptions {
            object_streams: true,
            compress: false,
            ..crate::write::WriteOptions::default()
        };
        let bytes = crate::write::rewrite(&objects, &Dict::new(), &options, &names);
        let misplaced = |bytes: Vec<u8>| {
            let doc = CosDocument::open(bytes).expect("it opens");
            count::take();
            let defects = validate(&doc);
            assert_eq!(count::take(), 1, "one container, read once");
            let of_entries = defects.into_iter().filter(|defect| {
                matches!(
                    defect.kind,
                    DefectKind::ObjStmNumberMismatch { .. }
                        | DefectKind::ObjStmOffsetOutOfRange { .. }
                )
            });
            let numbers = of_entries.map(|defect| defect.object.map(|r| r.num));
            numbers.collect::<Vec<_>>()
        };
        assert_eq!(misplaced(bytes.clone()), []);

        // Objects 7 and 200 under other numbers than the table's, in place.
        let mut bytes = bytes;
        for (own, other) in [(&b" 7 "[..], &b" 8 "[..]), (b" 200 ", b" 201 ")] {
            let at = bytes.windows(own.len()).position(|at| at == own);
            let at = at.expect("the number before its offset");
            bytes[at..at + own.len()].copy_from_slice(other);
        }
        assert_eq!(misplaced(bytes), [Some(7), Some(200)]);
    }

    #[test]
    fn a_header_must_begin_at_the_offset_itself() {
        let buf = b"%PDF-1.7\n12 0 obj\n";
        assert_eq!(header_at(buf, 9), Some(ObjRef::new(12, 0)));
        // One byte early is the whole point: the reader's own lookup lexes
        // forward from here and finds the header anyway.
        assert_eq!(header_at(buf, 8), None);
        assert_eq!(header_at(buf, 0), None);
        assert_eq!(header_at(buf, 9999), None);
    }

    #[test]
    fn a_comment_between_a_headers_tokens_is_white_space() {
        // 7.2.4: a comment separates the tokens either side of it as one
        // white-space character does, so it may stand between the number,
        // the generation and `obj` as white space may.
        assert_eq!(header_at(b"7 %c\n0 obj", 0), Some(ObjRef::new(7, 0)));
        assert_eq!(header_at(b"7 0%c\robj", 0), Some(ObjRef::new(7, 0)));
        assert_eq!(header_at(b"7%a\r\n%b\n0\tobj", 0), Some(ObjRef::new(7, 0)));
        // The header still begins at the offset itself, and a comment that
        // runs to the end of the buffer separates nothing from `obj`.
        assert_eq!(header_at(b"%c\n7 0 obj", 0), None);
        assert_eq!(header_at(b"7 0 %obj", 0), None);
    }

    #[test]
    fn a_header_carries_its_generation() {
        assert_eq!(header_at(b"7 65535 obj", 0), Some(ObjRef::new(7, 65535)));
        assert_eq!(header_at(b"7 65536 obj", 0), None, "a generation is u16");
        assert_eq!(header_at(b"7 0 objx", 0), Some(ObjRef::new(7, 0)));
        assert_eq!(header_at(b"7 0 ojb", 0), None);
        assert_eq!(header_at(b"7 0", 0), None);
    }

    #[test]
    fn an_entry_is_exactly_twenty_bytes() {
        assert_eq!(
            twenty_byte_entry(b"0000000015 00000 n \n"),
            Some(RawEntry::Offset { offset: 15, gen: 0 })
        );
        assert_eq!(
            twenty_byte_entry(b"0000000000 65535 f \n"),
            Some(RawEntry::Free {
                next: 0,
                gen: 65535
            })
        );
        assert_eq!(
            twenty_byte_entry(b"0000000015 00000 n\r\n"),
            Some(RawEntry::Offset { offset: 15, gen: 0 }),
            "7.5.4 allows CR LF as the two-byte end"
        );
        assert_eq!(twenty_byte_entry(b"0000000015 00000 n\n"), None, "nineteen");
        assert_eq!(twenty_byte_entry(b"000000001s 00000 n \n"), None);
        assert_eq!(twenty_byte_entry(b"0000000015 00000 x \n"), None);
        assert_eq!(twenty_byte_entry(b"0000000015_00000 n \n"), None);
    }

    #[test]
    fn a_prologue_reads_pairs_and_stops_at_anything_else() {
        assert_eq!(integers(b"1 0 2 37 3 74"), vec![1, 0, 2, 37, 3, 74]);
        assert_eq!(integers(b"1 0 2 /Name"), vec![1, 0, 2]);
        assert_eq!(integers(b""), Vec::<i64>::new());
    }

    #[test]
    fn a_field_is_big_endian() {
        assert_eq!(be(&[0x01, 0x02, 0x03], 0, 3), 0x01_02_03);
        assert_eq!(be(&[0x01, 0x02, 0x03], 1, 2), 0x02_03);
        assert_eq!(be(&[0x01], 0, 0), 0);
        assert_eq!(
            be(&[], 0, 4),
            0,
            "a short row reads as zeroes, never panics"
        );
    }
}
