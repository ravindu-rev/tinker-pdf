//! The logical structure tree: what a tagged document says its content *is*
//! (14.7).
//!
//! A tagged PDF carries a second description of itself beside the marks on
//! the page: a tree of elements — a document, its parts, its paragraphs, its
//! figures — each tied to the content that draws it by 14.7.4's marked-content
//! identifiers. Reading order lives here rather than in the geometry, which is
//! why a two-column page whose columns interleave in the content stream still
//! reads down one column and then the other.
//!
//! This is a facade module in the shape of [`crate::optional`]: bound once
//! from the catalog, COS types kept inside it (ruling 11), nothing mutated.
//! [`crate::Document::structure`] returns `None` when the catalog has no
//! `/StructTreeRoot`, which is what most documents are — and 14.7 gives no way
//! to infer one, so nothing is guessed for them.
//!
//! # Everything here is attacker-controlled
//!
//! `/K` is a graph with no promise of acyclicity, `/RoleMap` is a rewriting
//! system a file writes for itself, and both are read before anything has
//! validated either. Ruling 1: every walk below is bounded by a named
//! constant, every truncation is a typed warning naming the object it stopped
//! at (ruling 10), and a refused subtree costs the subtree rather than the
//! document (ruling 2).
//!
//! Feature documentation: `docs/features/content-and-text.md`.
//!
//! # A tagged document, read
//!
//! What it says are its headings, each with its page's text:
//!
//! ```
//! # use tinker_pdf::Tag;
//! # let mut builder = tinker_pdf::DocumentBuilder::new();
//! # builder.add_base_font(b"F1", b"Helvetica");
//! # builder.add_page(300.0, 200.0, |page| {
//! #     page.tagged_with(&Tag::new(b"H1"), |page| {
//! #         page.text(b"F1", 12.0, 20.0, 170.0, "Rates")
//! #     });
//! #     page.tagged_with(&Tag::new(b"P"), |page| {
//! #         page.text(b"F1", 12.0, 20.0, 140.0, "Water is 31.20.")
//! #     });
//! #     page.tagged_with(&Tag::new(b"H2"), |page| {
//! #         page.text(b"F1", 12.0, 20.0, 110.0, "Appeals")
//! #     });
//! #     page.tagged_with(&Tag::new(b"P"), |page| {
//! #         page.text(b"F1", 12.0, 20.0, 80.0, "Write to the office.")
//! #     });
//! # });
//! # let document = tinker_pdf::Document::open(builder.finish())?;
//! use tinker_pdf::structure::{StructureTree, StructuredNode, StructuredText};
//!
//! let tree: StructureTree = document.structure().ok_or("it is tagged")?;
//! let page = document.page(0).ok_or("a page")?.text();
//! let read: StructuredText = tree.text_for_page(0, &page);
//! let is_heading = |node: &&StructuredNode| node.standard_type.starts_with('H');
//! let headings = read.nodes.iter().filter(is_heading);
//! let headings: Vec<String> =
//!     headings.map(|node| format!("{} {}", node.standard_type, node.text)).collect();
//! assert_eq!(headings, ["H1 Rates", "H2 Appeals"]);
//! // Nothing on the page is outside the tree.
//! assert_eq!((read.orphans, read.unmarked), (0, 0));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! What is to be mended before a reader can speak of its pictures:
//!
//! ```
//! # use tinker_pdf::Tag;
//! # let mut builder = tinker_pdf::DocumentBuilder::new();
//! # builder.add_base_font(b"F1", b"Helvetica");
//! # builder.add_page(300.0, 200.0, |page| {
//! #     page.tagged_with(&Tag::new(b"H1").id(b"rates"), |page| {
//! #         page.text(b"F1", 12.0, 20.0, 170.0, "Rates");
//! #     });
//! #     page.tagged_with(&Tag::new(b"Figure").alt("The seal of the board"), |page| {
//! #         page.fill_rect(20.0, 60.0, 80.0, 80.0, 0.6);
//! #     });
//! #     page.tagged_with(&Tag::new(b"Figure"), |page| {
//! #         page.fill_rect(120.0, 60.0, 80.0, 80.0, 0.6)
//! #     });
//! # });
//! # let document = tinker_pdf::Document::open(builder.finish())?;
//! use tinker_pdf::structure::StructElement;
//!
//! let tree = document.structure().ok_or("it is tagged")?;
//! let is_undescribed = |one: &&&StructElement| one.standard_type == "Figure" && one.alt.is_none();
//! let elements = tree.elements();
//! // The document itself, a heading and two pictures.
//! assert_eq!((elements.len(), tree.element_count()), (4, 4));
//! assert_eq!(elements.iter().filter(is_undescribed).count(), 1);
//! // One that a link leads to has a name of its own.
//! let title = tree.element_by_id(b"rates").ok_or("it is there")?;
//! assert_eq!(title.standard_type, "H1");
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! An element holds other elements, places in what a page draws, and objects
//! such as links:
//!
//! ```
//! # use tinker_pdf::Tag;
//! # let mut builder = tinker_pdf::DocumentBuilder::new();
//! # builder.add_base_font(b"F1", b"Helvetica");
//! # builder.add_page(300.0, 200.0, |page| {
//! #     page.tagged_with(&Tag::new(b"Table"), |page| {
//! #         page.tagged_with(&Tag::new(b"TR"), |page| {
//! #             for (x, words) in [(20.0, "Item"), (120.0, "Rate")] {
//! #                 page.tagged_with(&Tag::new(b"TH"), |page| {
//! #                     page.text(b"F1", 12.0, x, 170.0, words)
//! #                 });
//! #             }
//! #         });
//! #         page.tagged_with(&Tag::new(b"TR"), |page| {
//! #             page.tagged_with(&Tag::new(b"TD"), |page| {
//! #                 page.text(b"F1", 12.0, 20.0, 150.0, "Water")
//! #             });
//! #         });
//! #     });
//! # });
//! # let document = tinker_pdf::Document::open(builder.finish())?;
//! use tinker_pdf::structure::{StructElement, StructKid};
//!
//! /// How many cells there are in an element, and in those in it.
//! fn cells(element: &StructElement) -> usize {
//!     let inside = element.kids.iter().map(|kid| match kid {
//!         StructKid::Element(one) => cells(one),
//!         StructKid::Content { .. } | StructKid::Object(_) => 0,
//!     });
//!     usize::from(matches!(element.standard_type.as_str(), "TH" | "TD")) + inside.sum::<usize>()
//! }
//!
//! let tree = document.structure().ok_or("it is tagged")?;
//! let elements = tree.elements();
//! let table = elements.iter().find(|one| one.standard_type == "Table").ok_or("a table")?;
//! assert_eq!(cells(table), 3);
//! // Each of them has one place on the page, and none has an object.
//! assert_eq!((tree.content_count(), tree.object_count()), (3, 0));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # What stands for what is drawn
//!
//! A word may be drawn in one way and meant in another. The text is what is
//! meant, and says that it is so, unless a caller wants what is drawn:
//!
//! ```
//! # use tinker_pdf::Tag;
//! # let mut builder = tinker_pdf::DocumentBuilder::new();
//! # builder.add_base_font(b"F1", b"Helvetica");
//! # builder.add_page(300.0, 200.0, |page| {
//! #     page.tagged_with(&Tag::new(b"P"), |page| {
//! #         page.text(b"F1", 12.0, 20.0, 170.0, "Paid on the")
//! #     });
//! #     page.tagged_with(&Tag::new(b"Span").actual_text("ninth"), |page| {
//! #         page.text(b"F1", 12.0, 20.0, 150.0, "9th")
//! #     });
//! # });
//! # let document = tinker_pdf::Document::open(builder.finish())?;
//! use tinker_pdf::structure::TextSource;
//! use tinker_pdf::{PlainTextOptions, TextOptions};
//!
//! let tree = document.structure().ok_or("it is tagged")?;
//! let page = document.page(0).ok_or("a page")?;
//! let meant = tree.text_for_page(0, &page.text());
//! assert_eq!(meant.plain_text(), "Paid on the\nninth\n");
//! assert_eq!(meant.nodes[1].source, TextSource::ActualText);
//!
//! let options = TextOptions { ignore_actual_text: true, ..TextOptions::default() };
//! let drawn = tree.text_for_page_with(0, &page.text_with(&options), &options);
//! assert_eq!(drawn.plain_text_with(&PlainTextOptions::default()).text, "Paid on the\n9th\n");
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! What a program says of its elements besides, in names of its own:
//!
//! ```
//! # use tinker_pdf::Tag;
//! # let mut builder = tinker_pdf::DocumentBuilder::with_version(2, 0);
//! # builder.add_base_font(b"F1", b"Helvetica");
//! # let own = builder.add_namespace("https://a.example/rates").ok_or("a namespace")?;
//! # builder.add_page(300.0, 200.0, |page| {
//! #     let tag = Tag::new(b"P").namespace(own).namespace_attribute("Year", "2026");
//! #     page.tagged_with(&tag, |page| page.text(b"F1", 12.0, 20.0, 170.0, "Water is 31.20."));
//! # });
//! # let document = tinker_pdf::Document::open(builder.finish())?;
//! use tinker_pdf::structure::NamespaceAttributes;
//!
//! let tree = document.structure().ok_or("it is tagged")?;
//! let said = tree.elements().into_iter().flat_map(|one| &one.namespace_attributes);
//! let own = "https://a.example/rates";
//! let is_own = |one: &&NamespaceAttributes| one.namespace.as_deref() == Some(own);
//! let years: Vec<&str> = said.filter(is_own).filter_map(|one| one.get("Year")).collect();
//! assert_eq!(years, ["2026"]);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # A tree that is not as it should be
//!
//! It is read as far as it can be, and says what was wrong with it. A copy of
//! the document may have it mended:
//!
//! ```
//! # use tinker_pdf::Tag;
//! # let mut builder = tinker_pdf::DocumentBuilder::new();
//! # builder.add_base_font(b"F1", b"Helvetica");
//! # builder.add_page(300.0, 200.0, |page| {
//! #     page.tagged_with(&Tag::new(b"Table"), |page| {
//! #         page.tagged_with(&Tag::new(b"TR"), |page| {
//! #             for (x, words) in [(20.0, "Item"), (120.0, "Rate")] {
//! #                 page.tagged_with(&Tag::new(b"TH"), |page| {
//! #                     page.text(b"F1", 12.0, x, 170.0, words)
//! #                 });
//! #             }
//! #         });
//! #         page.tagged_with(&Tag::new(b"TR"), |page| {
//! #             page.tagged_with(&Tag::new(b"TD"), |page| {
//! #                 page.text(b"F1", 12.0, 20.0, 150.0, "Water")
//! #             });
//! #         });
//! #     });
//! # });
//! # let document = tinker_pdf::Document::open(builder.finish())?;
//! use tinker_pdf::structure::{self, StructureCheck, StructureFault, StructureFaultKind};
//!
//! // The second row of its table has a cell fewer than the first.
//! let found: StructureCheck = structure::check(&document);
//! let fault: &StructureFault = &found.faults[0];
//! assert_eq!(fault.kind, StructureFaultKind::ShortRow { filled: 1, columns: 2 });
//!
//! let mut editor = document.editor();
//! assert_eq!(structure::repair(&mut editor), found);
//! let mended = editor.save(&tinker_pdf::WriteOptions::default());
//! let mended = tinker_pdf::Document::open(mended)?;
//! assert!(structure::check(&mended).faults.is_empty());
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

pub(crate) mod repair;
pub use repair::{check, repair, StructureCheck, StructureFault, StructureFaultKind};

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use tinker_pdf_content::{PlainText, PlainTextOptions, TextChar, TextPage, TextPosition};
use tinker_pdf_cos::trees::{number_tree_lookup_of, number_tree_of};
use tinker_pdf_cos::{
    limits, pages as cos_pages, settings, CosDocument, Dict, Name, ObjRef, Object, Resolve,
    PDF_1_7_NAMESPACE,
};

use crate::copies::{decodes_to_nothing, followed, value, Copies};
use crate::math;
use crate::resources::read_key;
use tinker_pdf_shape::bidi::BaseDirection;

/// How deep the `/K` tree may nest before a subtree is refused (14.7.2).
///
/// [`limits::MAX_NEST_DEPTH`], the same number the COS object parser and the
/// name/number-tree walker use, because a structure tree is nesting like any
/// other and a second number would be a second thing to get wrong. Real
/// logical structure is shallow: a book's deepest path runs document → part →
/// chapter → section → list → item → paragraph → span, which is eight.
pub(crate) const MAX_STRUCTURE_DEPTH: u32 = limits::MAX_NEST_DEPTH;

/// How many structure elements one document may yield.
///
/// **The depth cap alone does not bound the walk.** 14.7.2 says an element has
/// one parent, but nothing in a *file* enforces that, so a document may name
/// the same subtree from two places at every level and describe 2^256 elements
/// in a few hundred objects. This is what actually stops that, and it is
/// checked before descending rather than after, so the bomb costs this many
/// visits and not one more.
///
/// The largest honest trees are long documents tagged paragraph by paragraph
/// and run to the low hundreds of thousands.
pub(crate) const MAX_STRUCTURE_ELEMENTS: usize = 1 << 18;

/// How many array entries the whole walk reads from elements' `/A`,
/// `/Headers` and `/AF` arrays together.
///
/// **A per-array cap does not bound them**, for the reason the depth cap
/// does not bound the walk: one array of [`limits::MAX_ARRAY_LEN`] entries,
/// shared by reference among [`MAX_STRUCTURE_ELEMENTS`] elements, would be
/// read once per element — 2^38 entries from a file of a few megabytes. For
/// `/Headers` and `/AF` that is what is kept; for `/A` it is what is visited,
/// each entry an attribute object resolved and asked for its owner, which is
/// time rather than memory and the same arithmetic. Past this every array is
/// read as empty and [`StructureWarning::ValuesCapped`] says so, once.
///
/// | | Entries |
/// | --- | --- |
/// | The most any fixture in this repository spends: the one built to spend it | 1 048 576 |
/// | Any other fixture here: tables whose cells name a few headers each | under 100 (estimate, not summed) |
/// | A 200-page comic archive | 0 |
/// | A 200-page fixed document | 0 |
/// | A 300-page reflowable book | 36 000 |
/// | **This cap** | **1 048 576** |
///
/// The comic and fixed-document paths write no structure tree. The book's
/// figure is arithmetic about what the EPUB path writes: `/A` as one
/// dictionary rather than an array, so it costs nothing here; no `/AF`; and
/// `/Headers` only where a cell's `headers` attribute names cells — taken as
/// a forty-cell table on every one of three hundred pages, every cell naming
/// three headers. A real table's cell names a handful of header cells and a
/// real element a handful of files, so a million across a tree is far past
/// any honest one.
///
/// ```
/// # let tree = |elements: usize| {
/// #     let mut file =
/// #         "%PDF-1.7\n1 0 obj <</Type/Catalog/Pages 2 0 R/StructTreeRoot 4 0 R>> endobj\n\
/// #     2 0 obj <</Type/Pages/Kids[3 0 R]/Count 1>> endobj\n\
/// #     3 0 obj <</Type/Page/Parent 2 0 R/MediaBox[0 0 200 100]>> endobj\n"
/// #             .to_owned();
/// #     let kids = "<</S/P/A 5 0 R>>".repeat(elements);
/// #     file += &format!("4 0 obj <</Type/StructTreeRoot/K[{kids}]>> endobj\n");
/// #     file += &format!("5 0 obj [{}] endobj\n", "null ".repeat(4_096));
/// #     file += "trailer <</Root 1 0 R>>";
/// #     let document = tinker_pdf::Document::open(file.into_bytes()).expect("it opens");
/// #     document.structure().expect("it is tagged")
/// # };
/// use tinker_pdf::structure::{StructureWarning, MAX_STRUCTURE_VALUES};
///
/// // `tree` is of so many elements, all of which have one list of 4,096 entries for their own.
/// let most = MAX_STRUCTURE_VALUES / 4_096;
/// assert!(tree(most).warnings.is_empty());
/// assert_eq!(tree(most + 1).warnings, [StructureWarning::ValuesCapped]);
/// ```
pub const MAX_STRUCTURE_VALUES: usize = 1 << 20;

/// How many bytes the whole walk copies out of the document: every string
/// and name an element, its attributes, its associated files and the tree's
/// namespaces hand back.
///
/// `MAX_ANNOTATION_BYTES`'s reason, for a tree: an indirect string is parsed
/// once and may be named from every element, every `/Headers` entry, every
/// associated file and every namespace dictionary, so a reader that copies
/// it once per mention turns a file of kilobytes into gigabytes — one shared
/// `/NS` URI of a megabyte named by [`MAX_STRUCTURE_ELEMENTS`] elements is a
/// quarter of a terabyte. The walk spends one budget, charged before each
/// copy; a string it cannot pay for reads as absent, and
/// [`StructureWarning::BytesCapped`] says so once, naming the element it
/// stopped at. Type names are not charged: `/S` is a name, which the parser
/// caps at [`limits::MAX_NAME_LEN`].
///
/// A string costs its bytes before decoding and a name its bytes.
///
/// | | Bytes |
/// | --- | --- |
/// | The most any fixture in this repository spends: the one built to spend it | 64 MiB |
/// | Any other fixture here: a few dozen elements' short strings | under 4 KiB (estimate, not summed) |
/// | A 200-page comic archive | 0 |
/// | A 200-page fixed document | 0 |
/// | A 300-page reflowable book | 2 MiB |
/// | **This cap** | **64 MiB** |
///
/// The comic and fixed-document paths write no structure tree. The book's
/// figure is arithmetic about what the EPUB path writes, rounded up: per page
/// two pictures with a 200-byte `/Alt`, a forty-cell table whose cells carry
/// a 30-byte `/ID` and three 30-byte `/Headers`, and fifty elements stating a
/// language — about 5 500 bytes a page, 1.6 MB a book.
///
/// ```
/// # let tree = |elements: usize| {
/// #     let mut file =
/// #         "%PDF-1.7\n1 0 obj <</Type/Catalog/Pages 2 0 R/StructTreeRoot 4 0 R>> endobj\n\
/// #     2 0 obj <</Type/Pages/Kids[3 0 R]/Count 1>> endobj\n\
/// #     3 0 obj <</Type/Page/Parent 2 0 R/MediaBox[0 0 200 100]>> endobj\n"
/// #             .to_owned();
/// #     let kids = "<</S/P/ID 5 0 R>>".repeat(elements);
/// #     file += &format!("4 0 obj <</Type/StructTreeRoot/K[{kids}]>> endobj\n");
/// #     file += &format!("5 0 obj ({}) endobj\n", "x".repeat(1 << 20));
/// #     file += "trailer <</Root 1 0 R>>";
/// #     let document = tinker_pdf::Document::open(file.into_bytes()).expect("it opens");
/// #     document.structure().expect("it is tagged")
/// # };
/// use tinker_pdf::structure::{StructureWarning, MAX_STRUCTURE_BYTES};
///
/// // `tree` is of so many elements, all of which have one identifier of a megabyte.
/// let most = MAX_STRUCTURE_BYTES >> 20;
/// assert!(tree(most).warnings.is_empty());
/// let warnings = tree(most + 1).warnings;
/// assert!(matches!(warnings[..], [StructureWarning::BytesCapped { .. }]));
/// ```
pub const MAX_STRUCTURE_BYTES: usize = 64 << 20;

/// How many entries of one element's `/K` array are examined.
///
/// A page tagged span by span reaches the low thousands; this is well above
/// any of them, and it bounds the per-element cost the element cap alone would
/// not — refusing the 262 145th element still costs a look at every kid that
/// named it.
pub(crate) const MAX_KIDS: usize = 1 << 16;

/// How many entries of `/K` the whole walk reads, elements and content items
/// alike.
///
/// [`MAX_KIDS`] bounds one element's and not the walk's, for the reason
/// [`MAX_STRUCTURE_VALUES`] is there: one array of that many marked-content
/// identifiers, shared by reference among [`MAX_STRUCTURE_ELEMENTS`]
/// elements, is 2^34 content items from a file of a megabyte. Past this the
/// rest of the tree is not read and [`StructureWarning::EntriesCapped`] says
/// so.
///
/// Eight for each element there may be. A paragraph has one for each stretch
/// of it that is marked apart, a line or a change of type, and most elements
/// have one or two.
const MAX_STRUCTURE_ENTRIES: usize = 1 << 21;

/// How many `/RoleMap` hops one type name may take (14.7.3).
///
/// `/RoleMap` maps a name to another name, and nothing stops a file mapping
/// `/Foo` to `/Bar` to `/Foo`. The loop is caught by name below and this
/// bounds the acyclic-but-absurd chain as well; a real role map is one hop.
const MAX_ROLE_MAP_HOPS: u32 = 16;

/// How many warnings one structure walk retains.
///
/// A hostile tree can produce one per element, and a report nobody can read is
/// not provenance. Past this the walk still completes and its counts are still
/// right; only the enumeration stops.
const MAX_STRUCTURE_WARNINGS: usize = 1024;

/// Something the structure walk had to tolerate (ruling 10).
///
/// Every variant names the object it happened to, because "the tree was
/// truncated" with no object is a sentence a reader cannot act on — and a
/// truncated structure tree is exactly the leniency that is invisible from
/// outside, since what it costs is content quietly ceasing to be reachable in
/// reading order.
///
/// Whether a program that gave its elements no types is to be asked for the
/// document again:
///
/// ```
/// # let file = br#"%PDF-1.7
/// # 1 0 obj <</Type/Catalog/Pages 2 0 R/StructTreeRoot 4 0 R>> endobj
/// # 2 0 obj <</Type/Pages/Kids[3 0 R]/Count 1>> endobj
/// # 3 0 obj <</Type/Page/Parent 2 0 R/MediaBox[0 0 200 100]>> endobj
/// # 4 0 obj <</Type/StructTreeRoot/K[5 0 R 6 0 R]>> endobj
/// # 5 0 obj <</S/P/P 4 0 R>> endobj
/// # 6 0 obj <</P 4 0 R>> endobj
/// # trailer <</Root 1 0 R>>"#;
/// # let document = tinker_pdf::Document::open(&file[..])?;
/// use tinker_pdf::structure::StructureWarning;
///
/// let tree = document.structure().ok_or("it is tagged")?;
/// let is_untyped =
///     |one: &&StructureWarning| matches!(one, StructureWarning::UntypedElement { .. });
/// assert_eq!(tree.warnings.iter().filter(is_untyped).count(), 1);
/// assert_eq!(tree.element_count(), 2);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StructureWarning {
    /// 14.7.2: an element's `/K` reached an element already on the path from
    /// the root. The branch was cut there.
    ///
    /// Remedy: mend the tree with `structure::repair`.
    KidCycle {
        /// The element the cycle closed on.
        element: ObjRef,
    },
    /// 14.7.2: [`MAX_STRUCTURE_DEPTH`] was reached; this element's kids were
    /// not read.
    ///
    /// Remedy: have the program that made the document tag it with fewer
    /// elements inside each other.
    DepthCapped {
        /// The element whose kids were refused.
        element: ObjRef,
    },
    /// [`MAX_STRUCTURE_ELEMENTS`] was reached; the rest of the tree was not
    /// read.
    ///
    /// Remedy: none in the engine, which reads no more elements. Split the
    /// document.
    ElementCapped,
    /// 2^21 entries of elements' `/K` were read; the rest of the tree was
    /// not.
    ///
    /// Remedy: none in the engine, which reads no more entries. Split the
    /// document.
    EntriesCapped,
    /// [`MAX_STRUCTURE_VALUES`] entries of elements' `/A`, `/Headers` and
    /// `/AF` arrays were read, and every entry after them was dropped.
    /// Reported once.
    ///
    /// Remedy: raise `reading.max_structure_values`, of `OpenOptions::limits`,
    /// or split the document.
    ValuesCapped,
    /// [`MAX_STRUCTURE_BYTES`] were copied out of the document, and a string
    /// or name after them was read as absent. Reported once.
    ///
    /// Remedy: raise `reading.max_structure_bytes`, of `OpenOptions::limits`,
    /// or split the document.
    BytesCapped {
        /// The element being read when the budget ran out, when it could be
        /// named: `None` for an element written inline, or for the root's
        /// `/Namespaces`.
        element: Option<ObjRef>,
    },
    /// [`MAX_KIDS`] entries of one `/K` array were read and the rest dropped.
    ///
    /// Remedy: have the program that made the document put sections between the
    /// element and what it holds.
    KidsCapped {
        /// The element whose kid list was truncated.
        element: ObjRef,
        /// How many entries the array actually held.
        kids: usize,
    },
    /// 14.7.2: an element dictionary carries no `/S`, so it names no
    /// structure type. It is kept, with an empty type, because its kids are
    /// still content.
    ///
    /// Remedy: give the element its `/S` with `DocumentEditor::set_entry`.
    UntypedElement {
        /// The element.
        element: ObjRef,
    },
    /// 14.7.2: a `/K` entry was none of the shapes 14.7.4 defines — not an
    /// integer, not a structure element, not an `/MCR` or `/OBJR`. It was
    /// dropped.
    ///
    /// Remedy: have the program that made the document tag it again. What the
    /// entry was to hold is in no element.
    UnreadableKid {
        /// The element whose `/K` held it, when its parent could be named.
        element: Option<ObjRef>,
    },
    /// 14.7.3: `/RoleMap` maps this type into a cycle. Resolution stopped at
    /// the name that closed it, and the element keeps that name as its
    /// standard type.
    ///
    /// Remedy: map the type to a standard one in `/RoleMap` with
    /// `DocumentEditor::set_entry`.
    RoleMapLoop {
        /// The raw type the loop was entered by.
        role: String,
    },
    /// 14.7.4.4: the `/ParentTree` and the `/K` walk disagree about how many
    /// marked-content sequences a page has.
    ///
    /// **The `/K` walk wins**, and this says by how much. The two are written
    /// by one producer from one set of facts, so a disagreement means one of
    /// them was regenerated and the other was not — a fact about the file
    /// worth reporting rather than a reason to prefer either.
    ///
    /// Remedy: have the program that made the document tag it again: which of
    /// the two is right is told by the page.
    ParentTreeDisagreement {
        /// Zero-based page index.
        page: u32,
        /// How many distinct `/MCID`s the `/K` walk placed on this page.
        walk: usize,
        /// How many the page's `/ParentTree` entry accounts for.
        parent_tree: usize,
    },
    /// 14.7.4.2: an `/MCR`'s `/Stm` does not name a content stream, so the
    /// reference says nothing about which stream its `/MCID` was numbered in.
    ///
    /// Read as though `/Stm` were absent — the page's own content stream,
    /// which is what the entry means when it is missing. Silently taking the
    /// value as an identity anyway would key the reference on an object that
    /// holds no content, and the sequence would then be findable nowhere.
    ///
    /// Remedy: have the program that made the document tag it again. What the
    /// reference was to hold is in no element.
    ContentStreamNotAStream {
        /// The element whose `/K` held the `/MCR`, when it could be named.
        element: Option<ObjRef>,
        /// What `/Stm` named, when it named an object at all. `None` when the
        /// value was not even a reference — a stream is always indirect
        /// (7.3.8), so a direct one names nothing.
        stream: Option<ObjRef>,
    },
    /// 14.7.4.2: an `/MCR` carries `/StmOwn` without the `/Stm` it qualifies,
    /// which Table 324 says it shall be used only with.
    ///
    /// The owner is dropped and the reference read as naming the page's own
    /// content stream. An owner with no stream identifies nothing on its own:
    /// it says which object owns a stream that was never named.
    ///
    /// Remedy: none is needed: the entry says nothing without the other.
    StreamOwnerWithoutStream {
        /// The element whose `/K` held the `/MCR`, when it could be named.
        element: Option<ObjRef>,
        /// What `/StmOwn` named.
        owner: ObjRef,
    },
    /// 14.7.4.2: an `/MCR` named no `/Stm`, so it names the page's own
    /// content stream — and the page's own stream carries no such `/MCID`.
    /// Exactly one other stream drawn on the page does, and the reference was
    /// resolved against that one.
    ///
    /// A producer that puts tagged content in a form XObject and omits `/Stm`
    /// is writing something 14.7.4.2 does not define, and the alternative to
    /// this leniency is that its content becomes orphaned. It is only taken
    /// where the answer is unambiguous: two streams numbering a sequence the
    /// same way is exactly the collision `/Stm` exists to resolve, and
    /// guessing between them would put a paragraph under the wrong element.
    ///
    /// Remedy: none is needed where the text is in the right element. A program
    /// should name the stream.
    ContentStreamAssumed {
        /// Zero-based page index.
        page: u32,
        /// The `/MCID` the reference named.
        mcid: u32,
    },
    /// 14.8.5: an attribute of a standard owner carried a value its table
    /// does not define — a `/Scope` that is not `/Row`, `/Column` or `/Both`,
    /// a span below one, a `/Headers` entry that is not a string — or one a
    /// namespace owns was an array, a dictionary or null, which no attribute
    /// of a markup language is; it was read as absent.
    ///
    /// Not a fault in the tree's shape: the element and everything under it
    /// are read as usual, and only the one attribute is dropped. Named so
    /// that a table whose header cells head nothing is distinguishable from
    /// a table that said they head something this reader could not read.
    ///
    /// Remedy: mend the attribute with `structure::repair`, which has the value
    /// it can only mean.
    AttributeIgnored {
        /// The element whose `/A` held it, when it could be named.
        element: Option<ObjRef>,
        /// The attribute's owner, as `/O` names it.
        owner: String,
        /// The attribute's key.
        key: String,
    },
    /// ISO 32000-2 Table 355: an element's `/NS` did not name a namespace —
    /// it was not an indirect reference, or what it referred to was not a
    /// dictionary with Table 356's required `/NS` URI.
    ///
    /// Read as naming none, which puts the element in the default standard
    /// structure namespace after the role map, as for an element written
    /// before namespaces existed. Like [`StructureWarning::AttributeIgnored`],
    /// not a fault in the tree's shape.
    ///
    /// Remedy: give the namespace its `/NS` as an object of its own, with
    /// `DocumentEditor::set_entry`.
    NamespaceIgnored {
        /// The element whose `/NS` it was, when it could be named.
        element: Option<ObjRef>,
    },
}

/// One kid of a structure element — the three shapes 14.7.4 gives, never
/// collapsed.
///
/// In the spirit of ruling 6. A marked-content reference and an object
/// reference are not two spellings of one thing: the first names glyphs inside
/// a content stream, the second names an annotation or an XObject that has no
/// glyphs at all, and flattening them makes a `Figure` whose content is an
/// image indistinguishable from one whose content is text this engine failed
/// to find.
#[derive(Clone, Debug)]
pub enum StructKid {
    /// A nested structure element (14.7.2).
    ///
    /// Boxed, and the box is not a style choice. A `Content` kid is two words
    /// and an `Element` is a couple of hundred bytes, and a page tagged
    /// character by character — which is what an OCR producer writes — is a
    /// `/K` array of thousands of `Content` kids. Inline, every one of them
    /// would cost an element's worth of memory, so
    /// [`MAX_STRUCTURE_ELEMENTS`]-worth of kids is tens of megabytes rather
    /// than a few.
    Element(Box<StructElement>),
    /// Content in a page's stream, by its marked-content identifier
    /// (14.7.4.2) — an integer kid resolved against the element's `/Pg`, or an
    /// `/MCR` dictionary with a `/Pg` of its own.
    Content {
        /// The page it is drawn on, when one could be resolved. `None` when
        /// neither the reference nor any ancestor named a `/Pg`, which leaves
        /// the identifier where the file left it rather than guessing.
        page: Option<u32>,
        /// The `/MCID`.
        mcid: u32,
        /// `/Stm`: the content stream the sequence resides in, when it is not
        /// the page's own (14.7.4.2 Table 324).
        ///
        /// `None` is the ordinary case and means the page's own content
        /// stream, which is what the entry's absence says. It is kept as an
        /// absence rather than as a resolved page-stream reference because a
        /// page's `/Contents` may be an array of streams whose `/MCID`s are
        /// numbered across the concatenation — there is no single object to
        /// point at.
        stream: Option<ObjRef>,
        /// `/StmOwn`: the object that owns the stream `/Stm` names — an
        /// annotation whose appearance it is, typically (14.7.4.2 Table 324).
        ///
        /// It is part of the identity and not a note: one appearance stream
        /// may be shared by several annotations, and then `/Stm` alone does
        /// not say which of them drew the sequence.
        stream_owner: Option<ObjRef>,
    },
    /// A whole object as a content item: an annotation, an XObject
    /// (14.7.4.3's `/OBJR`).
    Object(ObjRef),
}

/// One attribute object owned by a namespace (ISO 32000-2 14.7.6): the
/// attributes a namespace defines for its own elements, as an element states
/// them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct NamespaceAttributes {
    /// The namespace that owns them, by its URI: the namespace dictionary the
    /// attribute object's `/NS` refers to. `None` where that is missing or
    /// names no namespace.
    pub namespace: Option<String>,
    /// Each attribute's name and value, in the file's order, the value as the
    /// text an XML attribute would hold: a string or a name as its
    /// characters, a number and a boolean as they are written.
    pub entries: Vec<(String, String)>,
}

impl NamespaceAttributes {
    /// The value of the attribute `name`, where this states it.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&str> {
        self.entries
            .iter()
            .find(|(known, _)| known == name)
            .map(|(_, value)| value.as_str())
    }
}

/// One structure element (14.7.2).
#[derive(Clone, Debug)]
pub struct StructElement {
    /// The element's own indirect reference, when it had one. `None` for an
    /// element written inline in its parent's `/K`.
    pub reference: Option<ObjRef>,
    /// `/S` exactly as the file wrote it.
    ///
    /// Kept **beside** [`StructElement::standard_type`] rather than replaced
    /// by it. 14.7.3 lets a producer name its own types and map them to the
    /// standard set, and a consumer that wants to know a paragraph is a
    /// paragraph and a consumer that wants the file's own vocabulary back are
    /// both real; keeping one name loses one of them.
    pub raw_type: String,
    /// `/S` after `/RoleMap` (14.7.3), or `raw_type` itself when the role map
    /// does not mention it.
    ///
    /// An unmapped custom type resolving to itself is ruling 2: a `/Foo` no
    /// role map explains is a `/Foo`, not an error and not a `/Span`.
    ///
    /// For an element in a PDF 2.0 namespace whose `/RoleMapNS` maps its type,
    /// that map is followed instead, into the namespace each entry names
    /// ([`StructElement::standard_namespace`]).
    pub standard_type: String,
    /// `/NS` (ISO 32000-2 Table 355): the URI of the namespace the element
    /// names, or `None` when it names none — which 2.0 reads as the default
    /// standard structure namespace ([`PDF_1_7_NAMESPACE`]) once its type is
    /// role-mapped.
    pub namespace: Option<String>,
    /// The namespace [`StructElement::standard_type`] is in: where the last
    /// `/RoleMapNS` entry followed led, the element's own when none applied,
    /// and [`PDF_1_7_NAMESPACE`] for an element naming no namespace (14.8.6.1).
    ///
    /// `None` where no text this build could read says which namespace the
    /// type ended in, rather than a guess: a `/RoleMapNS` entry that is a
    /// bare name rather than a `[type namespace]` pair (the errata quote only
    /// the pair's form), or an element naming a namespace whose type the
    /// global `/RoleMap` moved.
    pub standard_namespace: Option<String>,
    /// `/T`, the human-readable title.
    pub title: Option<String>,
    /// `/AF` (ISO 32000-2 14.13): files associated with the element, in the
    /// array's order. Empty when it names none.
    pub associated_files: Vec<crate::AssociatedFile>,
    /// `/Lang`, the natural language of this element's content (14.9.2).
    pub lang: Option<String>,
    /// `/Alt`, a description for content that is not text (14.9.3).
    pub alt: Option<String>,
    /// `/ActualText`, what the content *is* rather than what it draws
    /// (14.9.4).
    pub actual_text: Option<String>,
    /// `/E`, what an abbreviation stands for (14.9.5).
    pub expansion: Option<String>,
    /// `/ID`, the element's identifier (14.7.2 Table 323): a byte string,
    /// which is what a table cell's `/Headers` names and what
    /// [`StructureTree::element_by_id`] looks up.
    pub id: Option<Vec<u8>>,
    /// The attributes of the `/Table` owner in `/A` (14.8.5.7, Table 349):
    /// `/Headers`, `/Scope`, `/Summary`, `/RowSpan`, `/ColSpan` — the type the
    /// writer takes, so a write followed by a read is an equality. `None`
    /// when `/A` holds no attribute object owned by `/Table`.
    ///
    /// Attributes reached through `/C` and the root's `/ClassMap` (14.7.6.2)
    /// are not read; see the refusal table in `content-and-text.md`.
    pub table: Option<tinker_pdf_cos::TableAttributes>,
    /// What a list or an item of one says of its numbering in `/A`: the
    /// `/ListNumbering` of the `/List` owner (14.8.5.5, Table 347, and the
    /// names ISO 32000-2 adds in Table 382), and HTML's `start` and `value` of
    /// an `/HTML-3.20`, `/HTML-4.01` or `/HTML-5.00` owner — the type the
    /// writer takes, as for [`StructElement::table`]. `None` when `/A` states
    /// none of them, and not read from the `/ClassMap` either.
    pub list: Option<tinker_pdf_cos::ListAttributes>,
    /// The attributes in `/A` whose owner is a namespace (`/O /NSO`, ISO
    /// 32000-2 14.7.6), one entry for each attribute object, in the file's
    /// order: MathML's `stretchy` on an `mo`, its `display` on a `math`.
    pub namespace_attributes: Vec<NamespaceAttributes>,
    /// `/Pg`, resolved to a zero-based page index.
    pub page: Option<u32>,
    /// `/K`, in the order the file wrote it — which 14.8 makes reading order.
    pub kids: Vec<StructKid>,
}

/// A document's logical structure (14.7).
#[derive(Clone, Debug)]
pub struct StructureTree {
    /// The structure tree root's own `/K`.
    pub kids: Vec<StructKid>,
    /// `/MarkInfo /Marked`: the document claims to be a tagged PDF (14.7.1).
    ///
    /// A tree with `marked` false is a document carrying structure without
    /// claiming to satisfy 14.8's tagged-PDF rules. Both exist in the wild and
    /// they are different claims, so this is reported rather than folded into
    /// whether the tree is `Some`.
    pub marked: bool,
    /// `/MarkInfo /Suspects`: the producer says the tagging may be wrong.
    pub suspects: bool,
    /// `/MarkInfo /UserProperties`: the tree carries user properties.
    pub user_properties: bool,
    /// The structure tree root's `/Namespaces` (ISO 32000-2 Table 354), as
    /// each namespace dictionary's `/NS` URI, in the array's order. Empty for
    /// a document before 2.0, or one whose elements name no namespace.
    pub namespaces: Vec<String>,
    /// What the walk had to tolerate (ruling 10).
    pub warnings: Vec<StructureWarning>,
    /// How many pages the document has, for the one-page leniency in
    /// [`Join::content`].
    page_count: u32,
    /// The `/StructParents` key of each page that declared one (14.7.4.4).
    struct_parents: BTreeMap<u32, i64>,
    /// How many content items each `/ParentTree` key accounts for.
    parent_tree: BTreeMap<i64, usize>,
    /// The streams that content references name and that have a
    /// `/StructParents` of their own, each packed as [`stream_id`] packs one:
    /// their sequences are in the entry of that key and not in their page's
    /// (14.7.4.4).
    listed: BTreeSet<u64>,
    /// Whether some of the tree was left out for one of this reader's own caps.
    is_cut: bool,
}

impl StructureWarning {
    /// Whether it is that one of this reader's own caps was met, which says nothing against the
    /// file.
    pub(crate) fn is_a_cap(&self) -> bool {
        matches!(
            self,
            StructureWarning::DepthCapped { .. }
                | StructureWarning::ElementCapped
                | StructureWarning::EntriesCapped
                | StructureWarning::ValuesCapped
                | StructureWarning::BytesCapped { .. }
                | StructureWarning::KidsCapped { .. }
        )
    }
}

impl StructureTree {
    /// Whether some of the tree was left out for one of this reader's own caps, so that what is
    /// not here may be in the file.
    pub(crate) fn is_cut(&self) -> bool {
        self.is_cut
    }

    /// How many structure elements the tree holds.
    #[must_use]
    pub fn element_count(&self) -> usize {
        count(&self.kids, &|kid| matches!(kid, StructKid::Element(_)))
    }

    /// How many marked-content references the tree holds (14.7.4.2).
    #[must_use]
    pub fn content_count(&self) -> usize {
        count(&self.kids, &|kid| matches!(kid, StructKid::Content { .. }))
    }

    /// How many `/OBJR` object references the tree holds (14.7.4.3).
    #[must_use]
    pub fn object_count(&self) -> usize {
        count(&self.kids, &|kid| matches!(kid, StructKid::Object(_)))
    }

    /// The page a content reference that names none is on, itself or through
    /// an ancestor's `/Pg`: the only page of a one-page document, and none of
    /// a longer one's.
    pub(crate) fn unpaged(&self) -> Option<u32> {
        (self.page_count <= 1).then_some(0)
    }

    /// Whether the document says which elements its content is of (14.7.4.4), which is
    /// what a reader of one page finds them by.
    pub(crate) fn has_parents(&self) -> bool {
        !self.parent_tree.is_empty()
    }

    /// Every element in the tree, depth-first — which 14.8 makes reading
    /// order.
    #[must_use]
    pub fn elements(&self) -> Vec<&StructElement> {
        let mut out = Vec::new();
        collect_elements(&self.kids, &mut out);
        out
    }

    /// The element carrying the identifier `id` (14.7.2), the first in
    /// reading order where a file gives two elements one identifier.
    ///
    /// Found by walking the elements rather than through the root's
    /// `/IDTree`: the walk is what this tree already is, and a file whose
    /// `/IDTree` and elements disagree is answered by the elements, the way
    /// the `/K` walk wins over the `/ParentTree`.
    #[must_use]
    pub fn element_by_id(&self, id: &[u8]) -> Option<&StructElement> {
        self.elements()
            .into_iter()
            .find(|element| element.id.as_deref() == Some(id))
    }

    /// One page's text in structure order, joined with this tree (14.8).
    ///
    /// `page` is the **same** [`TextPage`] [`crate::Page::text`] produces, not
    /// a second extraction. That is the whole discipline of this join: two
    /// extractors would drift, and the drift would surface as a structured
    /// view quietly disagreeing with search and selection about what the page
    /// says.
    #[must_use]
    pub fn text_for_page(&self, index: u32, page: &TextPage) -> StructuredText {
        self.text_for_page_with(index, page, &crate::TextOptions::default())
    }

    /// [`StructureTree::text_for_page`], read as `options` asks: with
    /// [`crate::TextOptions::ignore_actual_text`], an `/ActualText` on an
    /// element or on a marked-content property list replaces nothing, and
    /// every run is the glyphs its element claims, [`TextSource::Glyphs`].
    ///
    /// `page` is the page [`crate::Page::text_with`] read with the same
    /// options. The counts are of its characters, by their `/MCID`, as
    /// [`StructureTree::text_for_page`]'s are: reading the glyphs claims the
    /// same sequences, and [`StructuredText::matched`] counts the characters
    /// this reading emits.
    #[must_use]
    pub fn text_for_page_with(
        &self,
        index: u32,
        page: &TextPage,
        options: &crate::TextOptions,
    ) -> StructuredText {
        self.text_for_page_joined(index, page, options, &[])
    }

    /// [`StructureTree::text_for_page_with`], joined with the text of the
    /// annotations' appearances in `owned` as well as the page's: each the
    /// text [`crate::Page::annotation_text`] reads of an annotation the page
    /// draws, beside the annotation's own reference, packed as
    /// [`stream_id`] packs one. A content reference whose `/StmOwn` names
    /// that annotation, and whose `/Stm` names the appearance stream (or a
    /// form it runs) that drew a sequence, claims the sequence in structure
    /// order (14.7.4.2); one that names another owner, or a stream nothing
    /// drew, matches nothing. What the appearances' references claim counts
    /// in [`StructuredText::matched`]; [`StructuredText::orphans`] and
    /// [`StructuredText::unmarked`] count the page's own characters, since an
    /// appearance's text is the annotation's and not the page's.
    pub(crate) fn text_for_page_joined(
        &self,
        index: u32,
        page: &TextPage,
        options: &crate::TextOptions,
        owned: &[(u64, TextPage)],
    ) -> StructuredText {
        let mut join = Join {
            index,
            unpaged_is_here: self.page_count <= 1,
            by_mcid: Sequences::of(chars_by_mcid(page, owned)),
            page,
            owned,
            claimed: BTreeSet::new(),
            nodes: Vec::new(),
            warnings: Vec::new(),
            collect: false,
            replacing: None,
            replaced: BTreeMap::new(),
            as_drawn: options.ignore_actual_text,
        };
        join.kids(&self.kids, None, 0, false);

        let claimed = join.claimed;
        let (mut matched, mut orphans, mut unmarked) = (0usize, 0usize, 0usize);
        for line in page.lines() {
            for character in &line.chars {
                match character.mcid {
                    None => unmarked += 1,
                    // 14.7.4.2: the identifier is the pair. A character
                    // matched on its number alone would be claimed by an
                    // element that named a different stream's sequence — two
                    // forms each writing `/MCID 0` is the whole of the
                    // difference.
                    Some(mcid) if claimed.contains(&(0, character.stream, mcid)) => matched += 1,
                    Some(_) => orphans += 1,
                }
            }
        }
        // An appearance's characters a reference claimed are matched; the
        // rest of its text is the annotation's, neither an orphan of the page
        // nor unmarked on it.
        for (owner, text) in owned {
            for line in text.lines() {
                for character in &line.chars {
                    if character
                        .mcid
                        .is_some_and(|mcid| claimed.contains(&(*owner, character.stream, mcid)))
                    {
                        matched += 1;
                    }
                }
            }
        }

        // 14.7.4.4: the parent tree is the same association written the other
        // way round, so it is a second opinion about how many marked sequences
        // this page has. The `/K` walk has already produced the answer; this
        // only reports when the file disagrees with itself.
        //
        // Counted as **distinct `/MCID`s**, which is what a `/ParentTree`
        // entry is an array of: 14.7.4.4 indexes it by identifier, so where
        // two streams' sequences are in the page's entry one slot is for both
        // and the key's stream half is not part of the comparison.
        // The sequences of a form that has a `/StructParents` of its own are
        // in the entry of that, and so are an appearance's: neither are the
        // page's.
        let mut warnings = join.warnings;
        let distinct: BTreeSet<u32> = crate::sort::set(
            claimed
                .iter()
                .filter(|(owner, stream, _)| *owner == 0 && !self.listed.contains(stream))
                .map(|(_, _, mcid)| *mcid),
        );
        if let Some(key) = self.struct_parents.get(&index) {
            if let Some(declared) = self.parent_tree.get(key) {
                if *declared != distinct.len() {
                    warnings.push(StructureWarning::ParentTreeDisagreement {
                        page: index,
                        walk: distinct.len(),
                        parent_tree: *declared,
                    });
                }
            }
        }

        StructuredText {
            nodes: join.nodes,
            matched,
            orphans,
            unmarked,
            warnings,
        }
    }
}

impl StructureTree {
    /// The objects the content references on page `index` name as the owners
    /// of the streams their sequences reside in (`/StmOwn`, 14.7.4.2), each
    /// packed as [`stream_id`] packs a reference: the annotations whose
    /// appearance text [`crate::Page::structured_text`] joins. A reference
    /// with no `/Pg` is this page's in a one-page document, as the join reads
    /// it.
    pub(crate) fn stream_owners(&self, index: u32) -> BTreeSet<u64> {
        fn walk(kids: &[StructKid], index: u32, unpaged: bool, out: &mut BTreeSet<u64>) {
            for kid in kids {
                match kid {
                    StructKid::Content {
                        page,
                        stream: Some(_),
                        stream_owner: Some(owner),
                        ..
                    } if *page == Some(index) || (page.is_none() && unpaged) => {
                        out.insert(stream_id(*owner));
                    }
                    StructKid::Element(element) => walk(&element.kids, index, unpaged, out),
                    _ => {}
                }
            }
        }
        let mut out = BTreeSet::new();
        walk(&self.kids, index, self.page_count <= 1, &mut out);
        out
    }

    /// The characters of `page`, the text of page `index`, for the content
    /// references that claim them.
    pub(crate) fn claims<'p>(&self, index: u32, page: &'p TextPage) -> Claims<'p> {
        let mut drawn: BTreeMap<SequenceKey, Vec<TextPosition>> = BTreeMap::new();
        for (block, lines) in page.blocks().iter().enumerate() {
            for (line, chars) in lines.lines.iter().enumerate() {
                for (char, c) in chars.chars.iter().enumerate() {
                    if let Some(mcid) = c.mcid {
                        drawn
                            .entry((0, c.stream, mcid))
                            .or_default()
                            .push(TextPosition { block, line, char });
                    }
                }
            }
        }
        Claims {
            index,
            unpaged_is_here: self.page_count <= 1,
            page,
            drawn: Sequences::of(drawn),
        }
    }

    /// The runs each of `elements` claims on page `index`, one list per
    /// element and each in structure order — [`StructureTree::text_for_page`]'s
    /// join, over one element's subtree at a time and the **same**
    /// [`TextPage`].
    ///
    /// For a reader that wants the content of particular elements — a table's
    /// cells — rather than the page's. The page's characters are grouped by
    /// sequence once **per call**, so the cost of a call is the page plus the
    /// subtrees walked, and a caller asks for every element it wants in one
    /// call: a call per table was the page's characters times its tables.
    ///
    /// Each run comes with what an element's `/ActualText` replaces on the
    /// page — the characters its subtree draws, which the structured view
    /// leaves out — so a reader can stand the text on them.
    pub(crate) fn element_runs(
        &self,
        elements: &[&StructElement],
        index: u32,
        page: &TextPage,
    ) -> Vec<Vec<ElementRun>> {
        let mut join = Join {
            index,
            unpaged_is_here: self.page_count <= 1,
            by_mcid: Sequences::of(chars_by_mcid(page, &[])),
            page,
            owned: &[],
            claimed: BTreeSet::new(),
            nodes: Vec::new(),
            warnings: Vec::new(),
            collect: true,
            replacing: None,
            replaced: BTreeMap::new(),
            as_drawn: false,
        };
        elements
            .iter()
            .map(|element| {
                join.nodes.clear();
                join.replaced.clear();
                join.element(element, 0, false);
                let mut replaced = std::mem::take(&mut join.replaced);
                std::mem::take(&mut join.nodes)
                    .into_iter()
                    .enumerate()
                    .map(|(at, node)| ElementRun {
                        node,
                        replaced: replaced.remove(&at).unwrap_or_default(),
                    })
                    .collect()
            })
            .collect()
    }
}

/// A run [`StructureTree::element_runs`] hands a reader of particular
/// elements, with what an element's `/ActualText` replaces.
#[derive(Clone, Debug)]
pub(crate) struct ElementRun {
    /// The run as the structured view has it.
    pub(crate) node: StructuredNode,
    /// For a run an element's `/ActualText` states, the characters its
    /// subtree claims on the page, in the order the walk claims them; empty
    /// for every other run. The structured view keeps a run like this one
    /// without characters (ruling 14 stands a property list's text on its
    /// glyphs and no element's); a table cell stands the text on these, as
    /// the owner chose under H-166.
    pub(crate) replaced: Vec<TextChar>,
}

/// A page's text in structure order (14.8).
#[derive(Clone, Debug)]
pub struct StructuredText {
    /// The runs of content, in the order the structure tree gives them.
    pub nodes: Vec<StructuredNode>,
    /// Characters a structure element claimed and this view emitted: the
    /// page's, and those of an annotation's appearance a reference naming
    /// the annotation as `/StmOwn` claimed ([`crate::Page::structured_text`]).
    pub matched: usize,
    /// Characters of the page's own content carrying an `/MCID` **no**
    /// structure element on this page claimed.
    ///
    /// Counted, never appended. Appending them would make the structured view
    /// a superset of the tagged content that reads like reading order and is
    /// not, and the number is the measurement that says how far a file's
    /// tagging actually goes.
    pub orphans: usize,
    /// Characters of the page's own content carrying no `/MCID` at all —
    /// drawn outside every marked sequence.
    ///
    /// Distinct from [`StructuredText::orphans`]: untagged text is a producer
    /// that never marked it, and a marked run nothing claims is a structure
    /// tree that lost track of it. Different causes, and collapsing them hides
    /// which one a file has.
    pub unmarked: usize,
    /// What the join had to tolerate (ruling 10).
    pub warnings: Vec<StructureWarning>,
}

impl StructuredText {
    /// The page's text in structure order, one line per run.
    #[must_use]
    pub fn plain_text(&self) -> String {
        let mut out = String::new();
        for node in &self.nodes {
            if node.text.is_empty() {
                continue;
            }
            out.push_str(&node.text);
            out.push('\n');
        }
        out
    }

    /// The page's text in structure order, assembled as `options` asks, with
    /// a count of what assembling it changed.
    ///
    /// With [`PlainTextOptions::default`] this is
    /// [`StructuredText::plain_text`] to the byte. With
    /// [`PlainTextOptions::rejoin_hyphens`] the rule is the one
    /// [`TextPage::plain_text_with`] applies — the same function applies it —
    /// with one difference that comes from what a run is rather than from a
    /// second rule: **a run holds no line ends.** Its characters are
    /// concatenated across the visual lines they were drawn on, so a word
    /// hyphenated inside one paragraph already reads `hyphen-ation` here, and
    /// its hyphen cannot be told from a compound's without the geometry. Soft
    /// hyphens are removed wherever they stand, which is exactly right inside
    /// a run; a hard hyphen is joined only where a run ends in one and the
    /// next begins lower-case.
    #[must_use]
    pub fn plain_text_with(&self, options: &PlainTextOptions) -> PlainText {
        tinker_pdf_content::plain::assemble(
            self.nodes
                .iter()
                .filter(|node| !node.text.is_empty())
                .map(|node| node.text.as_str()),
            options,
        )
    }
}

/// Where a run's text came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextSource {
    /// The glyphs the page drew.
    Glyphs,
    /// An `/ActualText` that replaced them (14.9.4).
    ActualText,
}

/// One run of content under one structure element.
///
/// A *run* and not an element, because an element's content and its child
/// elements interleave: `/P [ 3 /Span[4] 5 ]` reads 3, then 4, then 5, and one
/// node per element would have to report 3 and 5 together and put 4 after
/// them. That is a reordering in the middle of a sentence, and it reads as a
/// layout opinion rather than as a bug.
#[derive(Clone, Debug)]
pub struct StructuredNode {
    /// `/S` as the file wrote it.
    pub raw_type: String,
    /// `/S` after the `/RoleMap` (14.7.3).
    pub standard_type: String,
    /// How deep in the tree the element sits; the root's own kids are 0.
    pub depth: u32,
    /// The run's text.
    pub text: String,
    /// Whether [`StructuredNode::text`] is glyphs or an `/ActualText`.
    pub source: TextSource,
    /// `/Alt` (14.9.3), from the element or from its property list.
    pub alt: Option<String>,
    /// `/Lang` (14.9.2).
    pub lang: Option<String>,
    /// `/E` (14.9.5).
    pub expansion: Option<String>,
    /// The characters this run covers, for selection and highlighting.
    ///
    /// A property list's `/ActualText` keeps the characters [`crate::Page::text`]
    /// stands it on, each on the glyph it replaces (ruling 14). Empty when the
    /// text came from an element's `/ActualText`, or from a property list's
    /// whose glyphs read nothing: there are no glyphs behind one, and inventing
    /// quads would put a selection rectangle over content that says something
    /// else.
    pub chars: Vec<TextChar>,
}

// ---------------------------------------------------------------------------
// Binding
// ---------------------------------------------------------------------------

/// Reads the catalog's `/StructTreeRoot` (14.7.2).
///
/// `None` when there is none, which is most documents.
pub(crate) fn bind(doc: &Arc<CosDocument>) -> Option<StructureTree> {
    bind_counted(doc, None)
}

/// [`bind`], counting its walk of the page tree into `work` when the
/// operation is counting.
pub(crate) fn bind_counted(
    doc: &Arc<CosDocument>,
    work: Option<&Arc<crate::stats::Work>>,
) -> Option<StructureTree> {
    bind_reading(doc, work, &mut |_, _| {})
}

/// [`bind_counted`], handing `each` the dictionary of every element of the tree, with
/// how many come before it in the tree's order, for a reader of what the tree keeps
/// nothing of.
pub(crate) fn bind_reading(
    doc: &Arc<CosDocument>,
    work: Option<&Arc<crate::stats::Work>>,
    each: &mut dyn FnMut(usize, &Dict),
) -> Option<StructureTree> {
    let catalog = doc.catalog()?;
    let root = doc.resolve_key(&catalog, doc.intern(b"StructTreeRoot"));
    let root = root.as_dict()?;

    // 14.7.1 Table 321. Absent means false for all three: a document saying
    // nothing about its marking is claiming nothing.
    let marks = settings::mark_info(&**doc);

    let all = crate::stats::pages(doc, work);
    let page_count = u32::try_from(all.len()).unwrap_or(u32::MAX);
    let pages: BTreeMap<ObjRef, u32> =
        crate::sort::map(all.iter().map(|page| (page.reference, page.index)));
    let role_map = read_role_map(&**doc, root);

    let held = &crate::limits::of(doc).reading;
    let mut walk = Walk {
        doc,
        all: &all,
        pages: &pages,
        role_map: &role_map,
        path: HashSet::new(),
        budget: MAX_STRUCTURE_ELEMENTS,
        elements: 0,
        entries: MAX_STRUCTURE_ENTRIES,
        values: held.max_structure_values,
        values_capped: false,
        copies: Copies::new(held.max_structure_bytes),
        bytes_capped: false,
        stopped: false,
        warnings: Vec::new(),
        namespaces: BTreeMap::new(),
        listed: BTreeSet::new(),
        is_cut: false,
        contents: HashMap::new(),
        each,
    };
    // `get`, not `resolve_key`: an indirect `/K` must arrive at the walk
    // **still a reference**, or the element it names has no object number and
    // so cannot be checked for cycles or reported by one. Resolving here cost
    // the root element exactly that, and a cycle back to it was then caught
    // one level too late.
    let kids = match root.get(doc.intern(b"K")) {
        Some(k) => walk.kids(k, None, None, 0),
        None => Vec::new(),
    };

    // ISO 32000-2 Table 354: every namespace the elements use, within the
    // walk's copy budget — the array may name one dictionary with a long
    // `/NS` as often as the elements may.
    let listed = doc.resolve_key(root, doc.intern(b"Namespaces"));
    let mut namespaces: Vec<String> = Vec::new();
    for entry in listed
        .as_array()
        .unwrap_or_default()
        .iter()
        .take(limits::MAX_ARRAY_LEN)
    {
        let resolved = doc.resolve(entry);
        let Some(dict) = resolved.as_dict() else {
            continue;
        };
        if let Some(uri) = walk.text(dict, b"NS", None) {
            namespaces.push(uri);
        }
    }
    let (warnings, listed, is_cut) = (walk.warnings, walk.listed, walk.is_cut);

    let (struct_parents, parent_tree) = read_parent_tree(doc, root, &pages);

    Some(StructureTree {
        kids,
        marked: marks.marked.unwrap_or_default(),
        suspects: marks.suspects.unwrap_or_default(),
        user_properties: marks.user_properties.unwrap_or_default(),
        namespaces,
        warnings,
        page_count,
        struct_parents,
        parent_tree,
        listed,
        is_cut,
    })
}

/// One `/RoleMapNS` value, looked up in the document for the one type being
/// resolved rather than copied out of it with the rest of the map.
enum RoleTarget {
    /// `[/Type ns]`: a type in the namespace the dictionary names — the form
    /// the errata's EXAMPLE 1 shows (`/section [/H1 11 0 R]`).
    In(Vec<u8>, ObjRef),
    /// A bare name. The model allows it (the Arlington TSV's `array;name`);
    /// which namespace it means is not in any text this build could read.
    Bare(Vec<u8>),
}

/// `/RoleMap`, as raw name to mapped name (14.7.3).
pub(crate) fn read_role_map<R: Resolve + ?Sized>(
    doc: &R,
    root: &Dict,
) -> BTreeMap<Vec<u8>, Vec<u8>> {
    let mut out = BTreeMap::new();
    let value = doc.resolve_key(root, doc.intern(b"RoleMap"));
    let Some(dict) = value.as_dict() else {
        return out;
    };
    for (key, entry) in dict.iter() {
        let (Some(from), Some(to)) = (
            doc.name_bytes(*key),
            doc.resolve(entry).as_name().and_then(|n| doc.name_bytes(n)),
        ) else {
            continue;
        };
        out.insert(from.to_vec(), to.to_vec());
    }
    out
}

/// 14.7.3: `/RoleMap` rewrites a type name until it reaches one it does not
/// mention. Returns that name, and whether the map went round instead, which
/// stops at the name that closed the loop.
///
/// Iterative rather than recursive, bounded by [`MAX_ROLE_MAP_HOPS`], and with
/// the names passed kept so `/Foo → /Bar → /Foo` reports itself rather than
/// running the budget out silently. An unmapped name resolves to itself, which
/// is what makes a custom type a type rather than an error.
///
/// **`/P /P` is not a cycle.** An entry mapping a name to itself is what a
/// producer writes when it emits a role map covering every type it uses and
/// some of those types are already standard, and it is the single most common
/// entry in the wild. A warning that fires on the ordinary case is noise, and
/// ruling 10's warnings are only actionable while they stay rare.
pub(crate) fn role_of<'r>(
    role_map: &'r BTreeMap<Vec<u8>, Vec<u8>>,
    raw: &'r [u8],
) -> (&'r [u8], bool) {
    let mut passed: Vec<&[u8]> = vec![raw];
    let mut current = raw;
    for _ in 0..MAX_ROLE_MAP_HOPS {
        let Some(next) = role_map.get(current).map(Vec::as_slice) else {
            break;
        };
        if next == current {
            break;
        }
        if passed.contains(&next) {
            return (current, true);
        }
        passed.push(next);
        current = next;
    }
    (current, false)
}

/// Where a namespace's `/RoleMapNS` takes a type.
pub(crate) struct RoleInNamespace {
    /// The type it ended at.
    pub(crate) kind: Vec<u8>,
    /// The namespace dictionary that type is in; `None` for a bare name.
    pub(crate) namespace: Option<ObjRef>,
    /// Whether the maps went round.
    pub(crate) is_loop: bool,
}

/// ISO 32000-2 14.8.6.2: a type in a namespace whose `/RoleMapNS` maps it is
/// followed through that map, entry by entry, into the namespace each `[type
/// namespace]` pair names — the shape of the errata's EXAMPLE 1.
///
/// `None` when the namespace does not map the type, which leaves the 1.7
/// resolution to answer. Bounded as `/RoleMap` is, by [`MAX_ROLE_MAP_HOPS`] and
/// a visited set.
pub(crate) fn role_in_namespace<R: Resolve + ?Sized>(
    doc: &R,
    raw: &[u8],
    namespace: ObjRef,
) -> Option<RoleInNamespace> {
    let mut current = (raw.to_vec(), namespace);
    let mut seen: BTreeSet<(Vec<u8>, ObjRef)> = BTreeSet::new();
    seen.insert(current.clone());
    let mut moved = false;
    let mut is_loop = false;
    for _ in 0..MAX_ROLE_MAP_HOPS {
        match role_ns_target(doc, current.1, &current.0) {
            None => break,
            Some(RoleTarget::Bare(kind)) => {
                return Some(RoleInNamespace {
                    kind,
                    namespace: None,
                    is_loop: false,
                });
            }
            Some(RoleTarget::In(kind, ns)) => {
                let next = (kind, ns);
                // A type mapped to itself is a statement that it is what it
                // is, as `role_of` reads one, not a loop.
                if next == current {
                    break;
                }
                moved = true;
                if !seen.insert(next.clone()) {
                    is_loop = true;
                    break;
                }
                current = next;
            }
        }
    }
    moved.then_some(RoleInNamespace {
        kind: current.0,
        namespace: Some(current.1),
        is_loop,
    })
}

/// The type `raw` stands for, of an element in `namespace` or in none, after
/// the namespace's `/RoleMapNS` or, where that does not map it, `roles`, the
/// tree's `/RoleMap`: what
/// [`StructElement::standard_type`](crate::StructElement::standard_type) has.
pub(crate) fn standard_type<R: Resolve + ?Sized>(
    doc: &R,
    raw: &[u8],
    namespace: Option<ObjRef>,
    roles: &BTreeMap<Vec<u8>, Vec<u8>>,
) -> Vec<u8> {
    match namespace.and_then(|namespace| role_in_namespace(doc, raw, namespace)) {
        Some(role) => role.kind,
        None => role_of(roles, raw).0.to_vec(),
    }
}

/// The `/RoleMapNS` entry of the namespace dictionary `namespace` for the type
/// `kind`, looked up where the document holds it.
///
/// Nothing is copied but the entry's own names, and a direct map or a direct
/// entry is borrowed rather than resolved — which would copy it — because any
/// number of namespace dictionaries may share one map, and one map may hold
/// [`limits::MAX_DICT_ENTRIES`] entries of any length.
fn role_ns_target<R: Resolve + ?Sized>(
    doc: &R,
    namespace: ObjRef,
    kind: &[u8],
) -> Option<RoleTarget> {
    let object = doc.get(namespace).ok()?;
    let dict = object.as_dict()?;
    let mut held_map = None;
    let map = value(doc, dict, b"RoleMapNS", &mut held_map)?.as_dict()?;
    let mut held_entry = None;
    let entry = value(doc, map, kind, &mut held_entry)?;
    let name_of = |object: &Object| {
        object
            .as_name()
            .and_then(|n| doc.name_bytes(n))
            .map(|n| n.to_vec())
    };
    match entry.as_array() {
        Some([kind, ns, ..]) => match (name_of(kind), ns.as_objref()) {
            (Some(kind), Some(ns)) => Some(RoleTarget::In(kind, ns)),
            _ => None,
        },
        Some(_) => None,
        None => name_of(entry).map(RoleTarget::Bare),
    }
}

/// Whether `reference` names a namespace dictionary (ISO 32000-2 Table 356): a
/// dictionary whose `/NS` is a text string that says something — Table 356
/// makes it required, and a namespace with no name identifies nothing. Answered
/// without copying the URI.
pub(crate) fn is_namespace<R: Resolve + ?Sized>(doc: &R, reference: ObjRef) -> bool {
    doc.get(reference).ok().is_some_and(|object| {
        object.as_dict().is_some_and(|dict| {
            let mut held = None;
            value(doc, dict, b"NS", &mut held)
                .and_then(Object::as_string)
                .is_some_and(|uri| !decodes_to_nothing(&uri.bytes))
        })
    })
}

/// The level of a heading, `kind` being a standard type: `H1`…`H6` (ISO 32000-1
/// Table 335), and PDF 2.0's unbounded `Hn`.
///
/// Two digits at most: `H99` is already past anything a document means, and an
/// unbounded parse would let `H4294967296` decide the answer.
pub(crate) fn heading_level(kind: &[u8]) -> Option<u8> {
    let rest = kind.strip_prefix(b"H")?;
    if rest.is_empty() || rest.len() > 2 || !rest.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let level = rest
        .iter()
        .fold(0, |level, digit| level * 10 + (digit - b'0'));
    (level > 0).then_some(level)
}

/// What a page's structure elements declare for its marked-content
/// sequences ([`declarations`]), each a `(stream, /MCID)` pair on the page,
/// the stream `0` for the page's own and a form's packed reference otherwise.
#[derive(Debug, Default)]
pub(crate) struct Declarations {
    /// The direction each sequence asked for has its lines read in, where its
    /// structure element declares one: a horizontal `/WritingMode`
    /// (ISO 32000-2 §14.8.5.4.2) in the element's `/A` attribute objects or
    /// in the `/ClassMap` classes its `/C` names, `/A` first, the element's
    /// own or inherited along `/P`. `/LrTb` and `/LrBt` are left to right,
    /// `/RlTb` and `/RlBt` right to left; a vertical mode, or none anywhere
    /// above, declares nothing, and the sequence is not in the map.
    pub(crate) directions: BTreeMap<(u64, u32), BaseDirection>,
    /// Each sequence asked for whose element, or an ancestor of it, states a
    /// `/Lang` (14.9.2): the tag as the file writes it, an empty one kept as
    /// the statement that the language is unknown.
    pub(crate) languages: BTreeMap<(u64, u32), Arc<str>>,
    /// The table cell each sequence asked for stands in, where its element can
    /// be read: the number of the nearest `TH` or `TD`, the element itself or
    /// an ancestor of it (14.8.4.3.4), and `None` where it is in no cell. A
    /// line of text never goes on from one cell into another, nor out of one
    /// (`docs/design/structured-text.md`, "A line ends with its table cell").
    pub(crate) cells: BTreeMap<(u64, u32), Option<u64>>,
}

/// The directions [`Declarations::directions`] holds for `directions_for`,
/// the languages each of `languages_for` is in where its structure element
/// states one (`docs/design/structured-text.md`, "Language"): the element's
/// own `/Lang` or the nearest ancestor's along `/P`, since a language stated
/// for an element applies to all it holds; and the table cells
/// [`Declarations::cells`] holds for `cells_for`.
///
/// One lookup serves them all: each sequence's element is found once through
/// the `/StructParents` of its stream and the `/ParentTree` (14.7.4.4), one
/// entry looked up a stream. Each element's answer is kept for the sequences
/// that share it or an ancestor, so each is read once a walk, and no more of
/// them than one document may yield ([`MAX_STRUCTURE_ELEMENTS`]) a walk. A
/// `/Lang` an element names indirectly is decoded once however many elements
/// name it, so a long string shared by every element is copied once. Past a
/// walk's budget, a sequence whose element is not yet read declares nothing.
pub(crate) fn declarations(
    doc: &CosDocument,
    page: ObjRef,
    directions_for: &BTreeSet<(u64, u32)>,
    languages_for: &BTreeSet<(u64, u32)>,
    cells_for: &BTreeSet<(u64, u32)>,
) -> Declarations {
    let mut out = Declarations::default();
    let asked = [directions_for, languages_for, cells_for].into_iter();
    let sequences = crate::sort::set(asked.flatten().copied());
    if sequences.is_empty() {
        return out;
    }
    let Some(root) = tree_root(doc) else {
        return out;
    };
    let mut parents = Parents::of(Arc::clone(&root), page);
    let Some(root) = root.as_dict() else {
        return out;
    };
    let class_map = doc.resolve_key(root, doc.intern(b"ClassMap"));
    let class_map = class_map.as_dict();
    let mut known: BTreeMap<ObjRef, Option<BaseDirection>> = BTreeMap::new();
    let mut budget = MAX_STRUCTURE_ELEMENTS;
    let mut languages = Languages::new();
    let mut cells = (!cells_for.is_empty()).then(|| Cells::new(doc, root));
    for &(at, mcid) in &sequences {
        let Some(element) = parents.holder(doc, (at, mcid)) else {
            continue;
        };
        if directions_for.contains(&(at, mcid)) {
            if let Some(direction) = declared_by(doc, element, class_map, &mut known, &mut budget) {
                out.directions.insert((at, mcid), direction);
            }
        }
        if languages_for.contains(&(at, mcid)) {
            if let Some(lang) = languages.of(doc, element) {
                out.languages.insert((at, mcid), lang);
            }
        }
        if let Some(cells) = cells.as_mut().filter(|_| cells_for.contains(&(at, mcid))) {
            if let Some(cell) = cells.of(doc, element) {
                out.cells.insert((at, mcid), cell);
            }
        }
    }
    out
}

/// The document's structure tree root (14.7.2), where the catalog names one.
fn tree_root(doc: &CosDocument) -> Option<Arc<Object>> {
    let root = doc.resolve_key(&*doc.catalog()?, doc.intern(b"StructTreeRoot"));
    root.as_dict().is_some().then_some(root)
}

/// The structure element that holds each marked-content sequence of a page, by the
/// `/StructParents` of the stream it is numbered in and the `/ParentTree` (14.7.4.4).
struct Parents {
    /// The structure tree's root.
    root: Arc<Object>,
    page: ObjRef,
    /// The key each stream asked about says is its own in the tree, by the stream, as
    /// the interpreter names one.
    keys: BTreeMap<u64, Option<i64>>,
    /// The entries of the tree read, by their keys: each is looked up once, however
    /// many streams say it is theirs and however their sequences alternate.
    entries: BTreeMap<i64, Option<Arc<Object>>>,
}

impl Parents {
    /// Those of `page` under `root`, the root of its document's structure tree.
    fn of(root: Arc<Object>, page: ObjRef) -> Parents {
        Parents {
            root,
            page,
            keys: BTreeMap::new(),
            entries: BTreeMap::new(),
        }
    }

    /// The element that holds what `mcid` marks in the stream `at` of `doc`.
    fn holder(&mut self, doc: &CosDocument, (at, mcid): (u64, u32)) -> Option<ObjRef> {
        let page = self.page;
        let key = *self
            .keys
            .entry(at)
            .or_insert_with(|| struct_parents(doc, page, at));
        let (key, root) = (key?, &self.root);
        let entry = self.entries.entry(key).or_insert_with(|| {
            let tree = root.as_dict()?.get(doc.intern(b"ParentTree"))?;
            number_tree_lookup_of(doc, tree, key)
        });
        let items = entry.as_ref()?.as_array()?;
        items.get(usize::try_from(mcid).ok()?)?.as_objref()
    }
}

/// The `/StructParents` of `page`, or of the form the stream `at` is.
fn struct_parents(doc: &CosDocument, page: ObjRef, at: u64) -> Option<i64> {
    let holder = match at {
        0 => page,
        form => ObjRef {
            num: u32::try_from(form >> 16).ok()?,
            gen: u16::try_from(form & 0xffff).unwrap_or(0),
        },
    };
    let object = doc.get(holder).ok()?;
    let key = doc.intern(b"StructParents");
    doc.resolve_key(object.as_dict()?, key).as_int()
}

/// Whether the structure elements that hold `sequences`, each a `(stream, /MCID)` pair on
/// `page` as [`declarations`]'s are, or one that those are inside, may say something of
/// the text in them: what stands for it, what it is short for or what it is in other words
/// (14.9.3 to 14.9.5).
///
/// It is answered by the `/ParentTree`, each element read once, and so without the tree,
/// which is read for as many pages as it has. What the parent tree does not have may.
pub(crate) fn may_say(doc: &CosDocument, page: ObjRef, sequences: &BTreeSet<(u64, u32)>) -> bool {
    let Some(root) = tree_root(doc) else {
        return false;
    };
    let mut parents = Parents::of(root, page);
    let around = doc.intern(b"P");
    let says = [&b"ActualText"[..], b"Alt", b"E"].map(|key| doc.intern(key));
    let mut passed: BTreeSet<ObjRef> = BTreeSet::new();
    sequences.iter().any(|sequence| {
        let own = parents.holder(doc, *sequence);
        let mut at = own;
        while let Some(element) = at.filter(|at| passed.insert(*at)) {
            let object = doc.get(element).ok();
            let Some(dict) = object.as_deref().and_then(Object::as_dict) else {
                return true;
            };
            if says.iter().any(|key| dict.contains_key(*key)) {
                return true;
            }
            at = dict.get_ref(around);
        }
        own.is_none()
    })
}

/// The languages a walk of structure elements has read ([`declarations`]).
struct Languages {
    /// Each element's answer, and each ancestor's the walk passed.
    known: BTreeMap<ObjRef, Option<Arc<str>>>,
    /// Each indirectly named `/Lang` string, decoded once.
    strings: BTreeMap<ObjRef, Option<Arc<str>>>,
    /// The elements this walk may still read.
    budget: usize,
}

impl Languages {
    /// A walk that has read nothing, with a whole budget.
    fn new() -> Languages {
        Languages {
            known: BTreeMap::new(),
            strings: BTreeMap::new(),
            budget: MAX_STRUCTURE_ELEMENTS,
        }
    }

    /// The language `element` states or inherits along `/P` (14.9.2), kept
    /// for it and for each element the walk passed on the way, whose answer
    /// it is too; `None` where the parents end, or run in a cycle, stating
    /// none. Each element read costs one of [`MAX_STRUCTURE_ELEMENTS`]; a walk
    /// the budget ends keeps nothing and states nothing.
    fn of(&mut self, doc: &CosDocument, element: ObjRef) -> Option<Arc<str>> {
        let parent = doc.intern(b"P");
        let lang = doc.intern(b"Lang");
        let mut passed: Vec<ObjRef> = Vec::new();
        let mut on_path: BTreeSet<ObjRef> = BTreeSet::new();
        let mut at = Some(element);
        let mut found = None;
        while let Some(reference) = at {
            if let Some(answer) = self.known.get(&reference) {
                found = answer.clone();
                break;
            }
            if !on_path.insert(reference) {
                break;
            }
            self.budget = self.budget.checked_sub(1)?;
            passed.push(reference);
            let Ok(object) = doc.get(reference) else {
                break;
            };
            let Some(dict) = object.as_dict() else {
                break;
            };
            let stated = match dict.get(lang) {
                Some(Object::Ref(named)) => {
                    let named = *named;
                    self.strings
                        .entry(named)
                        .or_insert_with(|| text_string(&doc.resolve(&Object::Ref(named))))
                        .clone()
                }
                Some(value) => text_string(value),
                None => None,
            };
            match stated {
                Some(stated) => {
                    found = Some(stated);
                    break;
                }
                None => at = dict.get_ref(parent),
            }
        }
        for reference in passed {
            self.known.insert(reference, found.clone());
        }
        found
    }
}

/// The table cells a walk of structure elements has found ([`declarations`]).
struct Cells {
    /// `/RoleMap` (14.7.3).
    roles: BTreeMap<Vec<u8>, Vec<u8>>,
    /// Whether each type met, in the namespace it was met in, is a cell's.
    kinds: BTreeMap<(Name, Option<ObjRef>), bool>,
    /// Each element's answer, and each ancestor's the walk passed.
    known: BTreeMap<ObjRef, Option<Option<u64>>>,
    /// The elements this walk may still read.
    budget: usize,
}

impl Cells {
    /// A walk of the tree under `root`, the structure tree root of `doc`, that
    /// has read no element, with a whole budget.
    fn new(doc: &CosDocument, root: &Dict) -> Cells {
        Cells {
            roles: read_role_map(doc, root),
            kinds: BTreeMap::new(),
            known: BTreeMap::new(),
            budget: MAX_STRUCTURE_ELEMENTS,
        }
    }

    /// The cell `element` of `doc` is or is in ([`Declarations::cells`]), kept for
    /// it and for each element the walk passed on the way, whose answer it is
    /// too. `None` where that cannot be told: where the parents end before the
    /// tree's root, at an object that is no element or in a cycle. Each element
    /// read costs one of [`MAX_STRUCTURE_ELEMENTS`]; a walk the budget ends
    /// keeps nothing and tells nothing.
    fn of(&mut self, doc: &CosDocument, element: ObjRef) -> Option<Option<u64>> {
        let parent = doc.intern(b"P");
        let mut passed: BTreeSet<ObjRef> = BTreeSet::new();
        let mut at = element;
        let found = loop {
            if let Some(answer) = self.known.get(&at) {
                break *answer;
            }
            if !passed.insert(at) {
                break None;
            }
            self.budget = self.budget.checked_sub(1)?;
            let object = doc.get(at).ok();
            let Some(dict) = object.as_deref().and_then(Object::as_dict) else {
                break None;
            };
            let is_cell = self.is_cell(doc, dict);
            if is_cell == Some(true) {
                break Some(Some(u64::from(at.num)));
            }
            match dict.get_ref(parent) {
                Some(above) => at = above,
                // The root, which has no type, is where the parents end.
                None => break is_cell.is_none().then_some(None),
            }
        };
        for reference in passed {
            self.known.insert(reference, found);
        }
        found
    }

    /// Whether the element `dict` is a `TH` or a `TD`, once the role maps have
    /// said what its type is; `None` for a dictionary that states no type.
    fn is_cell(&mut self, doc: &CosDocument, dict: &Dict) -> Option<bool> {
        let mut held = None;
        let raw = value(doc, dict, b"S", &mut held)?.as_name()?;
        let namespace = dict.get(doc.intern(b"NS"));
        let namespace = namespace.and_then(|namespace| doc.object_named(namespace));
        let roles = &self.roles;
        let is_cell = self.kinds.entry((raw, namespace)).or_insert_with(|| {
            let raw = doc.name_bytes(raw);
            let kind = standard_type(doc, raw.as_deref().unwrap_or_default(), namespace, roles);
            matches!(&*kind, b"TH" | b"TD")
        });
        Some(*is_cell)
    }
}

/// What stands for `cell` ([`Declarations::cells`]) where a page is read in parts
/// ([`tinker_pdf_content::TextDevice::ending_lines_with`]), each a number: its own, and
/// nought, which is no object's (7.3.10), for what is in no cell.
pub(crate) fn part_of(cell: Option<u64>) -> u64 {
    cell.unwrap_or(0)
}

/// The table cells of one page, asked about while its text is read
/// ([`crate::Page::ending_lines_with_cells`]): nothing of the structure tree is
/// read before the first sequence is asked about.
pub(crate) struct PageCells {
    doc: Arc<CosDocument>,
    page: ObjRef,
    /// The tree's, once one was asked about; none where the document has no tree.
    tree: Option<Option<(Parents, Cells)>>,
}

impl PageCells {
    /// Those of `page` in `doc`.
    pub(crate) fn new(doc: Arc<CosDocument>, page: ObjRef) -> PageCells {
        PageCells {
            doc,
            page,
            tree: None,
        }
    }

    /// The cell that `sequence` is in ([`Declarations::cells`]), and `None` where
    /// that cannot be told.
    pub(crate) fn of(&mut self, sequence: (u64, u32)) -> Option<Option<u64>> {
        let doc: &CosDocument = &self.doc;
        let page = self.page;
        let tree = self.tree.get_or_insert_with(|| {
            let root = tree_root(doc)?;
            let cells = Cells::new(doc, root.as_dict()?);
            Some((Parents::of(root, page), cells))
        });
        let (parents, cells) = tree.as_mut()?;
        cells.of(doc, parents.holder(doc, sequence)?)
    }
}

/// A text string's text (7.9.2.2), or `None` for a value that is not one.
fn text_string(value: &Object) -> Option<Arc<str>> {
    value
        .as_string()
        .map(|s| Arc::from(tinker_pdf_cos::decode_text_string(&s.bytes)))
}

/// The direction `element` declares or inherits ([`Declarations::directions`]),
/// kept in `known` for it and for each element the walk passed on the way,
/// whose answer it is too: the mode an element above them states, or none
/// where the parents end or run in a cycle that states none. Each element
/// read costs one of `budget`; a walk the budget ends keeps nothing and
/// declares nothing.
fn declared_by(
    doc: &CosDocument,
    element: ObjRef,
    class_map: Option<&Dict>,
    known: &mut BTreeMap<ObjRef, Option<BaseDirection>>,
    budget: &mut usize,
) -> Option<BaseDirection> {
    let parent = doc.intern(b"P");
    let mut passed: Vec<ObjRef> = Vec::new();
    let mut on_path: BTreeSet<ObjRef> = BTreeSet::new();
    let mut at = Some(element);
    let mut found = None;
    while let Some(reference) = at {
        if let Some(answer) = known.get(&reference) {
            found = *answer;
            break;
        }
        if !on_path.insert(reference) {
            break;
        }
        *budget = budget.checked_sub(1)?;
        passed.push(reference);
        let Ok(object) = doc.get(reference) else {
            break;
        };
        let Some(dict) = object.as_dict() else {
            break;
        };
        match writing_mode(doc, dict, class_map) {
            Some(mode) => {
                found = mode;
                break;
            }
            None => at = dict.get_ref(parent),
        }
    }
    for reference in passed {
        known.insert(reference, found);
    }
    found
}

/// The `/WritingMode` an element states itself: `Some(Some(direction))` for
/// a horizontal one, `Some(None)` for a vertical one, which declares no
/// direction a line is read in, and `None` where it states none, in its `/A`
/// attribute objects (Layout's, `/O /Layout`) or then in the classes its `/C`
/// names.
pub(crate) fn writing_mode<R: Resolve + ?Sized>(
    doc: &R,
    element: &Dict,
    class_map: Option<&Dict>,
) -> Option<Option<BaseDirection>> {
    let mut held = None;
    let attributes = value(doc, element, b"A", &mut held);
    if let Some(mode) = attributes.and_then(|stated| layout_writing_mode(doc, stated)) {
        return Some(mode);
    }
    let class_map = class_map?;
    let mut held = None;
    let classes = value(doc, element, b"C", &mut held)?;
    listed_in(classes).iter().find_map(|name| {
        let mut held = None;
        let name = followed(doc, name, &mut held).as_name()?;
        let mut held = None;
        layout_writing_mode(doc, followed(doc, class_map.get(name)?, &mut held))
    })
}

/// The items of a value that is one, or an array of them.
fn listed_in(value: &Object) -> &[Object] {
    match value.as_array() {
        Some(items) => items.get(..limits::MAX_ARRAY_LEN).unwrap_or(items),
        None => std::slice::from_ref(value),
    }
}

/// The `/WritingMode` of the first Layout attribute object that states one
/// in `value`: an attribute object, a dictionary or a stream, or an array of
/// them each optionally followed by a revision number (14.7.6).
fn layout_writing_mode<R: Resolve + ?Sized>(
    doc: &R,
    value: &Object,
) -> Option<Option<BaseDirection>> {
    let owner = doc.intern(b"O");
    let writing_mode = doc.intern(b"WritingMode");
    for item in listed_in(value) {
        let mut held = None;
        let object = followed(doc, item, &mut held);
        let attributes = match (object.as_dict(), object.as_stream()) {
            (Some(attributes), _) => attributes,
            (None, Some(stream)) => &stream.dict,
            (None, None) => continue,
        };
        let layout = doc
            .resolve_key(attributes, owner)
            .as_name()
            .and_then(|n| doc.name_bytes(n))
            .is_some_and(|n| &*n == b"Layout");
        if !layout {
            continue;
        }
        let mode = doc.resolve_key(attributes, writing_mode);
        let Some(mode) = mode.as_name().and_then(|n| doc.name_bytes(n)) else {
            continue;
        };
        return Some(match &*mode {
            b"LrTb" | b"LrBt" => Some(BaseDirection::LeftToRight),
            b"RlTb" | b"RlBt" => Some(BaseDirection::RightToLeft),
            _ => None,
        });
    }
    None
}

/// The `/StructParents` key of each page, and how many content items each
/// `/ParentTree` entry accounts for (14.7.4.4).
fn read_parent_tree(
    doc: &CosDocument,
    root: &Dict,
    pages: &BTreeMap<ObjRef, u32>,
) -> (BTreeMap<u32, i64>, BTreeMap<i64, usize>) {
    let mut keys = BTreeMap::new();
    for (reference, index) in pages {
        let Ok(object) = doc.get(*reference) else {
            continue;
        };
        let Some(dict) = object.as_dict() else {
            continue;
        };
        if let Some(key) = doc.resolve_key(dict, doc.intern(b"StructParents")).as_int() {
            keys.insert(*index, key);
        }
    }

    let mut counts = BTreeMap::new();
    let Some(parent_tree) = root.get(doc.intern(b"ParentTree")) else {
        return (keys, counts);
    };
    for (key, value) in number_tree_of(doc, parent_tree) {
        // 14.7.4.4: a page's entry is an array indexed by `/MCID` whose holes
        // are null; an object's entry is a single element. Only the first
        // shape says anything about a count.
        let resolved = doc.resolve(&value);
        let Some(items) = resolved.as_array() else {
            continue;
        };
        let filled = items
            .iter()
            .take(limits::MAX_ARRAY_LEN)
            .filter(|item| !doc.resolve(item).is_null())
            .count();
        counts.insert(key, filled);
    }
    (keys, counts)
}

/// An object of an array, where it lies: apart, as an object of its own, or within the array.
enum Lying<'v> {
    Apart(Arc<Object>),
    Within(&'v Object),
}

impl std::ops::Deref for Lying<'_> {
    type Target = Object;

    fn deref(&self) -> &Object {
        match self {
            Lying::Apart(object) => object,
            Lying::Within(object) => object,
        }
    }
}

/// The `/K` walk's state, so the caps are one budget rather than one per
/// recursion.
struct Walk<'a> {
    doc: &'a CosDocument,
    /// The pages, in their order, and the place of each by its reference.
    all: &'a [cos_pages::Page],
    pages: &'a BTreeMap<ObjRef, u32>,
    role_map: &'a BTreeMap<Vec<u8>, Vec<u8>>,
    /// Object numbers on the path from the root: inserted on entry and removed
    /// on exit, so a subtree named twice from different places is read twice
    /// and a subtree containing itself is cut.
    path: HashSet<u32>,
    /// Elements left before the walk stops, and how many there are so far.
    budget: usize,
    elements: usize,
    /// Entries of `/K` left before it does; see [`MAX_STRUCTURE_ENTRIES`].
    entries: usize,
    /// Array entries left to read from `/A`, `/Headers` and `/AF`; see
    /// [`MAX_STRUCTURE_VALUES`].
    values: usize,
    /// Whether [`StructureWarning::ValuesCapped`] has been reported.
    values_capped: bool,
    /// What the walk may still copy out of the document; see
    /// [`MAX_STRUCTURE_BYTES`].
    copies: Copies,
    /// Whether [`StructureWarning::BytesCapped`] has been reported.
    bytes_capped: bool,
    /// Set when a cap ends the walk, so every loop above unwinds without
    /// visiting more of a bomb than the budget allowed.
    stopped: bool,
    warnings: Vec<StructureWarning>,
    /// Whether each namespace dictionary asked about so far names a
    /// namespace, by reference.
    ///
    /// **Only that bit is kept.** The dictionary's `/NS` is copied where an
    /// element hands it back, under the copy budget, and its `/RoleMapNS` is
    /// looked up one type at a time and never copied: a map kept per
    /// dictionary was copied once per dictionary, and any number of them may
    /// share one map of [`limits::MAX_DICT_ENTRIES`] entries by reference — a
    /// file of 269 KB asked for 650 MB that way.
    namespaces: BTreeMap<ObjRef, bool>,
    /// [`StructureTree::listed`].
    listed: BTreeSet<u64>,
    /// [`StructureTree::is_cut`].
    is_cut: bool,
    /// The streams that the content of each page asked about so far is in, by the object
    /// that lists them: any number of pages may share one.
    contents: HashMap<ObjRef, HashSet<ObjRef>>,
    /// Who else reads the elements ([`bind_reading`]).
    each: &'a mut dyn FnMut(usize, &Dict),
}

impl Walk<'_> {
    fn warn(&mut self, warning: StructureWarning) {
        self.is_cut |= warning.is_a_cap();
        if self.warnings.len() < MAX_STRUCTURE_WARNINGS && !self.warnings.contains(&warning) {
            self.warnings.push(warning);
        }
    }

    /// Reads a `/K` value: one kid, or an array of them (14.7.2).
    ///
    /// The walk reads each value where it lies ([`followed`]): a list, an element or an
    /// attribute may be named by every element, and what is written in another object is a
    /// copy of all it holds wherever it is resolved instead.
    fn kids(
        &mut self,
        value: &Object,
        parent: Option<ObjRef>,
        page: Option<u32>,
        depth: u32,
    ) -> Vec<StructKid> {
        let mut out = Vec::new();
        let mut held = None;
        let resolved = followed(self.doc, value, &mut held);
        if let Some(items) = resolved.as_array() {
            if items.len() > MAX_KIDS {
                self.is_cut = true;
                if let Some(element) = parent {
                    let kids = items.len();
                    self.warn(StructureWarning::KidsCapped { element, kids });
                }
            }
            for item in items.iter().take(MAX_KIDS) {
                if self.stopped {
                    break;
                }
                if let Some(kid) = self.kid(item, parent, page, depth) {
                    out.push(kid);
                }
            }
            return out;
        }
        if resolved.is_null() {
            return out;
        }
        if let Some(kid) = self.kid(value, parent, page, depth) {
            out.push(kid);
        }
        out
    }

    /// One `/K` entry, in whichever of 14.7.4's shapes it is.
    fn kid(
        &mut self,
        value: &Object,
        parent: Option<ObjRef>,
        page: Option<u32>,
        depth: u32,
    ) -> Option<StructKid> {
        let Some(left) = self.entries.checked_sub(1) else {
            self.stopped = true;
            self.warn(StructureWarning::EntriesCapped);
            return None;
        };
        self.entries = left;
        let reference = value.as_objref();
        let mut held = None;
        let resolved = followed(self.doc, value, &mut held);

        // 14.7.4.2: a bare integer is an `/MCID` in the content stream of the
        // page the enclosing element's `/Pg` names. Read after resolution as
        // well as before it, so an indirect integer — legal by 7.3.10, and
        // what an incremental update leaves behind — is not lost.
        if let Some(mcid) = resolved.as_int().and_then(|n| u32::try_from(n).ok()) {
            return Some(StructKid::Content {
                page,
                mcid,
                stream: None,
                stream_owner: None,
            });
        }

        let Some(dict) = resolved.as_dict() else {
            self.warn(StructureWarning::UnreadableKid { element: parent });
            return None;
        };

        let kind = self.name_at(dict, b"Type");
        match kind.as_deref() {
            // 14.7.4.2: an `/MCR` names a sequence, with a `/Pg` of its own —
            // and a `/Stm` and `/StmOwn` naming which *stream* it was
            // numbered in, without which two forms on one page that both
            // write `/MCID 0` are indistinguishable.
            Some(b"MCR") => {
                let mcid = read_key(self.doc, dict, b"MCID", Object::as_int)
                    .and_then(|n| u32::try_from(n).ok())?;
                let page = self.page_of(dict).or(page);
                let (stream, stream_owner) = self.stream_of(dict, page, parent);
                Some(StructKid::Content {
                    page,
                    mcid,
                    stream,
                    stream_owner,
                })
            }
            // 14.7.4.3: an `/OBJR` names a whole object as a content item, which
            // is the one its reference leads to, as an annotation is.
            Some(b"OBJR") => {
                let object = dict.get(self.doc.intern(b"Obj"))?;
                self.doc.object_named(object).map(StructKid::Object)
            }
            // Everything else is a structure element. `/Type` is *optional* on
            // one (14.7.2 Table 323), so it is not required to say
            // `/StructElem`: requiring it drops the elements of every producer
            // that leaves it out, which is most of them.
            _ => self
                .element(reference, dict, page, depth)
                .map(|element| StructKid::Element(Box::new(element))),
        }
    }

    fn element(
        &mut self,
        reference: Option<ObjRef>,
        dict: &Dict,
        inherited_page: Option<u32>,
        depth: u32,
    ) -> Option<StructElement> {
        if self.budget == 0 {
            self.stopped = true;
            self.warn(StructureWarning::ElementCapped);
            return None;
        }
        self.budget -= 1;

        // The cycle check is on the object number, which is what a `/K` can
        // name twice. An element written inline in its parent's `/K` has no
        // number and cannot be re-entered, so it needs none.
        if let Some(reference) = reference {
            if !self.path.insert(reference.num) {
                self.warn(StructureWarning::KidCycle { element: reference });
                return None;
            }
        }

        // Every element from here on is one of the tree.
        (self.each)(self.elements, dict);
        self.elements += 1;

        let raw = self.name_at(dict, b"S").map(|name| name.to_vec());
        if raw.is_none() {
            if let Some(reference) = reference {
                self.warn(StructureWarning::UntypedElement { element: reference });
            }
        }
        let raw = raw.unwrap_or_default();
        // ISO 32000-2 Table 355: `/NS` is an indirect reference to a namespace
        // dictionary. An element in a namespace whose `/RoleMapNS` maps its
        // type follows that map; otherwise the 1.7 resolution stands — the
        // errata quote the global `/RoleMap` applying to elements in an
        // undefined namespace, and do not quote whether it is withheld from
        // the rest, so this reader keeps its 1.7 behaviour there.
        let ns_key = self.doc.intern(b"NS");
        let namespace_ref = dict
            .get_ref(ns_key)
            .filter(|namespace| self.is_namespace(*namespace));
        if namespace_ref.is_none() && dict.get(ns_key).is_some() {
            self.warn(StructureWarning::NamespaceIgnored { element: reference });
        }
        let namespace = namespace_ref.and_then(|r| self.namespace_uri(r, reference));
        let (standard_type, standard_namespace) =
            match namespace_ref.and_then(|r| self.resolve_role_ns(&raw, r)) {
                Some((resolved, landed)) => {
                    let landed = landed.and_then(|r| self.namespace_uri(r, reference));
                    (resolved, landed)
                }
                None => {
                    let resolved = self.resolve_role(&raw);
                    let landed = match namespace_ref {
                        // 14.8.6.1: no namespace, so the default one, after
                        // the role map.
                        None => Some(PDF_1_7_NAMESPACE.to_string()),
                        // Its own namespace, where nothing moved it.
                        Some(own) if resolved.as_bytes() == raw.as_slice() => {
                            self.namespace_uri(own, reference)
                        }
                        // The global map moved a type that named a namespace:
                        // which namespace the result is in is not stated in
                        // anything this build could read, so it is not said.
                        Some(_) => None,
                    };
                    (resolved, landed)
                }
            };

        // 14.7.2 does not say `/Pg` is inherited. It is treated as inherited
        // here because a producer that writes it on the element holding the
        // content items and nowhere else is the common shape, and the
        // alternative is a `Content` kid with no page at all — an identifier
        // naming a marked sequence in no particular stream, which can be
        // joined to nothing. An element's own `/Pg` always wins.
        let page = self.page_of(dict).or(inherited_page);

        let kids = if depth >= self.doc.limits().objects.max_nest_depth {
            self.is_cut = true;
            if let Some(reference) = reference {
                self.warn(StructureWarning::DepthCapped { element: reference });
            }
            Vec::new()
        } else {
            match dict.get(self.doc.intern(b"K")) {
                Some(k) => self.kids(k, reference, page, depth + 1),
                None => Vec::new(),
            }
        };

        if let Some(reference) = reference {
            self.path.remove(&reference.num);
        }

        let mut held = None;
        let stated = value(self.doc, dict, b"A", &mut held);
        let attributes = self.attribute_objects(stated);
        let table = self.table_attributes(&attributes, reference);
        let list = self.list_attributes(&attributes, reference);
        let namespace_attributes = self.namespace_attributes(&attributes, reference);
        let associated_files = self.associated_files(dict, reference);
        let refused = self.copies.refused();
        let id = self.copies.bytes(self.doc, dict, b"ID");
        self.note_copies(refused, reference);
        Some(StructElement {
            reference,
            raw_type: String::from_utf8_lossy(&raw).into_owned(),
            standard_type,
            namespace,
            standard_namespace,
            associated_files,
            title: self.text(dict, b"T", reference),
            lang: self.text(dict, b"Lang", reference),
            alt: self.text(dict, b"Alt", reference),
            actual_text: self.text(dict, b"ActualText", reference),
            expansion: self.text(dict, b"E", reference),
            id,
            table,
            list,
            namespace_attributes,
            page,
            kids,
        })
    }

    /// The attribute objects an element's `/A` states (14.7.6.1): one, or an
    /// array of them, each a dictionary or a stream and each optionally
    /// followed by a revision number, which is not one. An array is visited
    /// within the walk's values budget.
    fn attribute_objects<'v>(&mut self, stated: Option<&'v Object>) -> Vec<Lying<'v>> {
        let Some(stated) = stated else {
            return Vec::new();
        };
        let items = match stated.as_array() {
            Some(items) => {
                let allowed = self.values(items.len().min(limits::MAX_ARRAY_LEN));
                items.get(..allowed).unwrap_or_default()
            }
            None => std::slice::from_ref(stated),
        };
        items
            .iter()
            .map(|item| match item.as_objref() {
                Some(_) => Lying::Apart(self.doc.resolve(item)),
                None => Lying::Within(item),
            })
            .collect()
    }

    /// The bytes of the name `dict` has at `key`.
    fn name_at(&self, dict: &Dict, key: &[u8]) -> Option<Arc<[u8]>> {
        self.doc
            .name_bytes(read_key(self.doc, dict, key, Object::as_name)?)
    }

    /// Whether an attribute object's `/O` is `owner`.
    fn is_owned_by(&self, attributes: &Dict, owner: &[u8]) -> bool {
        self.name_at(attributes, b"O")
            .is_some_and(|name| *name == *owner)
    }

    /// The attributes owned by a namespace among an element's `/A`: every
    /// attribute object whose `/O` is `/NSO` (ISO 32000-2 14.7.6), each with
    /// the namespace its `/NS` refers to.
    ///
    /// An entry costs one of the walk's values and its bytes of the copy
    /// budget, name and value. One whose value is not a string, a name, a
    /// number or a boolean is dropped with
    /// [`StructureWarning::AttributeIgnored`].
    fn namespace_attributes(
        &mut self,
        objects: &[Lying<'_>],
        element: Option<ObjRef>,
    ) -> Vec<NamespaceAttributes> {
        let mut out = Vec::new();
        for object in objects {
            let Some(attributes) = object.as_dict() else {
                continue;
            };
            if !self.is_owned_by(attributes, b"NSO") {
                continue;
            }
            let ns_key = self.doc.intern(b"NS");
            let namespace = attributes
                .get_ref(ns_key)
                .and_then(|reference| self.namespace_uri(reference, element));
            let owner_key = self.doc.intern(b"O");
            let allowed = self.values(attributes.len());
            let refused = self.copies.refused();
            let mut entries = Vec::new();
            for (key, held) in attributes.iter().take(allowed) {
                if *key == owner_key || *key == ns_key {
                    continue;
                }
                let Some(name) = self.doc.name_bytes(*key) else {
                    continue;
                };
                let mut resolved = None;
                let stated = match followed(self.doc, held, &mut resolved) {
                    Object::String(string) => self
                        .copies
                        .string(&string.bytes)
                        .map(|bytes| tinker_pdf_cos::decode_text_string(&bytes)),
                    Object::Name(name) => self
                        .doc
                        .name_bytes(*name)
                        .and_then(|bytes| self.copies.string(&bytes))
                        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned()),
                    Object::Bool(value) => Some(value.to_string()),
                    Object::Int(value) => Some(value.to_string()),
                    Object::Real(value) => Some(value.to_string()),
                    _ => {
                        self.warn(StructureWarning::AttributeIgnored {
                            element,
                            owner: "NSO".to_string(),
                            key: String::from_utf8_lossy(&name).into_owned(),
                        });
                        continue;
                    }
                };
                if let (Some(value), true) = (stated, self.copies.charge(name.len())) {
                    entries.push((String::from_utf8_lossy(&name).into_owned(), value));
                }
            }
            self.note_copies(refused, element);
            out.push(NamespaceAttributes { namespace, entries });
        }
        out
    }

    /// The `/Table` owner's attributes among an element's (14.8.5.7).
    ///
    /// Only the objects whose `/O` is `/Table` are read. Where two such
    /// objects state one attribute, the first stands. A value Table 349 does
    /// not define is dropped with [`StructureWarning::AttributeIgnored`].
    fn table_attributes(
        &mut self,
        objects: &[Lying<'_>],
        element: Option<ObjRef>,
    ) -> Option<tinker_pdf_cos::TableAttributes> {
        let mut found: Option<tinker_pdf_cos::TableAttributes> = None;
        for object in objects {
            let Some(attributes) = object.as_dict() else {
                continue;
            };
            if !self.is_owned_by(attributes, b"Table") {
                continue;
            }
            let table = found.get_or_insert_with(tinker_pdf_cos::TableAttributes::default);
            let ignored = |key: &str| StructureWarning::AttributeIgnored {
                element,
                owner: "Table".to_string(),
                key: key.to_string(),
            };

            let mut held = None;
            let headers = value(self.doc, attributes, b"Headers", &mut held);
            let headers = headers.unwrap_or(&Object::Null);
            if let Some(items) = headers.as_array() {
                if table.headers.is_empty() {
                    let allowed = self.values(items.len().min(limits::MAX_ARRAY_LEN));
                    let refused = self.copies.refused();
                    for item in items.iter().take(allowed) {
                        let mut held = None;
                        match followed(self.doc, item, &mut held).as_string() {
                            Some(id) => {
                                if let Some(id) = self.copies.string(&id.bytes) {
                                    table.headers.push(id);
                                }
                            }
                            None => self.warn(ignored("Headers")),
                        }
                    }
                    self.note_copies(refused, element);
                }
            } else if !headers.is_null() {
                self.warn(ignored("Headers"));
            }

            let mut held = None;
            let scope = value(self.doc, attributes, b"Scope", &mut held);
            if let Some(scope) = scope.filter(|scope| !scope.is_null()) {
                let named = scope
                    .as_name()
                    .and_then(|n| self.doc.name_bytes(n))
                    .and_then(|n| tinker_pdf_cos::TableScope::from_name(&n));
                match named {
                    Some(scope) => {
                        table.scope.get_or_insert(scope);
                    }
                    None => self.warn(ignored("Scope")),
                }
            }

            if table.summary.is_none() {
                table.summary = self.text(attributes, b"Summary", element);
            }

            for (key, slot) in [
                ("RowSpan", &mut table.row_span),
                ("ColSpan", &mut table.col_span),
            ] {
                let mut held = None;
                let span = value(self.doc, attributes, key.as_bytes(), &mut held);
                let Some(span) = span.filter(|span| !span.is_null()) else {
                    continue;
                };
                match span
                    .as_int()
                    .and_then(|n| u32::try_from(n).ok())
                    .filter(|n| *n > 0)
                {
                    Some(span) => {
                        slot.get_or_insert(span);
                    }
                    None => self.warn(ignored(key)),
                }
            }
        }
        found
    }

    /// What an element's attributes say of a list's numbering
    /// ([`StructElement::list`]). Where two objects state one attribute, the
    /// first stands; a value that is not one of the attribute's is dropped
    /// with [`StructureWarning::AttributeIgnored`].
    fn list_attributes(
        &mut self,
        objects: &[Lying<'_>],
        element: Option<ObjRef>,
    ) -> Option<tinker_pdf_cos::ListAttributes> {
        let mut found = tinker_pdf_cos::ListAttributes::default();
        for attributes in objects.iter().filter_map(|object| object.as_dict()) {
            let owner = self.name_at(attributes, b"O");
            let owner = match owner.as_deref() {
                Some(owner @ b"List") => {
                    let mut held = None;
                    let stated = value(self.doc, attributes, b"ListNumbering", &mut held);
                    let Some(stated) = stated.filter(|stated| !stated.is_null()) else {
                        continue;
                    };
                    let numbering = stated
                        .as_name()
                        .and_then(|n| self.doc.name_bytes(n))
                        .and_then(|n| tinker_pdf_cos::ListNumbering::from_name(&n));
                    match numbering {
                        Some(numbering) => {
                            found.numbering.get_or_insert(numbering);
                        }
                        None => self.warn(StructureWarning::AttributeIgnored {
                            element,
                            owner: String::from_utf8_lossy(owner).into_owned(),
                            key: "ListNumbering".to_string(),
                        }),
                    }
                    continue;
                }
                Some(owner @ (b"HTML-3.20" | b"HTML-4.01" | b"HTML-5.00")) => {
                    String::from_utf8_lossy(owner).into_owned()
                }
                _ => continue,
            };
            for (key, slot) in [("start", &mut found.start), ("value", &mut found.value)] {
                let mut held = None;
                let stated = value(self.doc, attributes, key.as_bytes(), &mut held);
                let Some(stated) = stated.filter(|stated| !stated.is_null()) else {
                    continue;
                };
                // A number, or HTML's spelling of one.
                let number = match (stated.as_int(), stated.as_string()) {
                    (Some(number), _) => i32::try_from(number).ok(),
                    (None, Some(text)) => std::str::from_utf8(&text.bytes)
                        .ok()
                        .and_then(|text| text.trim().parse().ok()),
                    (None, None) => None,
                };
                match number {
                    Some(number) => {
                        slot.get_or_insert(number);
                    }
                    // `value` is an attribute of other elements than a list's
                    // item, whose values are no numbers.
                    None if key == "value" => {}
                    None => self.warn(StructureWarning::AttributeIgnored {
                        element,
                        owner: owner.clone(),
                        key: key.to_string(),
                    }),
                }
            }
        }
        (!found.is_empty()).then_some(found)
    }

    /// How many of `wanted` array entries may still be read, taking them
    /// from [`MAX_STRUCTURE_VALUES`]; reports [`StructureWarning::ValuesCapped`]
    /// the first time fewer than wanted are.
    fn values(&mut self, wanted: usize) -> usize {
        let allowed = wanted.min(self.values);
        if allowed < wanted && !self.values_capped {
            self.values_capped = true;
            self.warn(StructureWarning::ValuesCapped);
        }
        self.values -= allowed;
        allowed
    }

    /// Reports [`StructureWarning::BytesCapped`] the first time the copy
    /// budget has refused anything since `refused`, naming `element`.
    fn note_copies(&mut self, refused: usize, element: Option<ObjRef>) {
        if self.copies.refused() > refused && !self.bytes_capped {
            self.bytes_capped = true;
            self.warn(StructureWarning::BytesCapped { element });
        }
    }

    /// A text string entry of `dict`, decoded (7.9.2.2) and charged to
    /// [`MAX_STRUCTURE_BYTES`].
    fn text(&mut self, dict: &Dict, key: &[u8], element: Option<ObjRef>) -> Option<String> {
        let refused = self.copies.refused();
        let text = self.copies.text(self.doc, dict, key);
        self.note_copies(refused, element);
        text
    }

    /// `/AF` (ISO 32000-2 14.13), within the walk's values and copy budgets.
    fn associated_files(
        &mut self,
        dict: &Dict,
        element: Option<ObjRef>,
    ) -> Vec<crate::AssociatedFile> {
        let mut held = None;
        let listed = value(self.doc, dict, b"AF", &mut held);
        let Some(entries) = listed.and_then(Object::as_array) else {
            return Vec::new();
        };
        let allowed = self.values(entries.len().min(limits::MAX_ARRAY_LEN));
        let refused = self.copies.refused();
        let files = crate::associated_files::files_in(
            self.doc,
            entries.get(..allowed).unwrap_or_default(),
            &mut self.copies,
        );
        self.note_copies(refused, element);
        files
    }

    /// [`is_namespace`], answered once per reference.
    fn is_namespace(&mut self, reference: ObjRef) -> bool {
        if let Some(known) = self.namespaces.get(&reference) {
            return *known;
        }
        let known = is_namespace(self.doc, reference);
        self.namespaces.insert(reference, known);
        known
    }

    /// The URI of the namespace dictionary `reference` names, copied under
    /// [`MAX_STRUCTURE_BYTES`] for `element`. `None` for a reference that is
    /// not one, or when the budget is spent.
    fn namespace_uri(&mut self, reference: ObjRef, element: Option<ObjRef>) -> Option<String> {
        if !self.is_namespace(reference) {
            return None;
        }
        let object = self.doc.get(reference).ok()?;
        let dict = object.as_dict()?;
        self.text(dict, b"NS", element)
    }

    /// [`role_in_namespace`], reporting a loop: the type and the namespace
    /// dictionary it is in, which is `None` for a bare name.
    fn resolve_role_ns(
        &mut self,
        raw: &[u8],
        namespace: ObjRef,
    ) -> Option<(String, Option<ObjRef>)> {
        let role = role_in_namespace(self.doc, raw, namespace)?;
        if role.is_loop {
            let role = String::from_utf8_lossy(raw).into_owned();
            self.warn(StructureWarning::RoleMapLoop { role });
        }
        let kind = String::from_utf8_lossy(&role.kind).into_owned();
        Some((kind, role.namespace))
    }

    /// `/Pg`, resolved to a page index.
    fn page_of(&self, dict: &Dict) -> Option<u32> {
        let reference = dict.get_ref(self.doc.intern(b"Pg"))?;
        self.pages.get(&reference).copied()
    }

    /// Whether the content of page `page`, or of the only one there is, is in `stream`
    /// (7.7.3.3).
    fn is_page_content(&mut self, page: Option<u32>, stream: ObjRef) -> bool {
        let page = match (page, self.all) {
            (Some(index), all) => usize::try_from(index).ok().and_then(|at| all.get(at)),
            (None, [only]) => Some(only),
            (None, _) => None,
        };
        let Some(page) = page else {
            return false;
        };
        let doc = self.doc;
        let own = doc.get(page.reference).ok();
        let own = own.as_deref().and_then(Object::as_dict);
        let Some(entry) = own.and_then(|own| own.get(Name::CONTENTS)) else {
            return false;
        };
        let listed_by = doc.object_named(entry).unwrap_or(page.reference);
        let read = || cos_pages::contents(doc, page).into_iter().collect();
        let streams = self.contents.entry(listed_by).or_insert_with(read);
        streams.contains(&stream)
    }

    /// An `/MCR`'s `/Stm` and `/StmOwn` (14.7.4.2 Table 324), of a sequence on page
    /// `page`.
    ///
    /// `/Stm` names the content stream the sequence resides in, and should be
    /// present only when that is not the page's own — so `None` is both the
    /// ordinary case and the meaning of the entry's absence, and of one that
    /// names the page's own all the same. `/StmOwn` names
    /// the object owning that stream, and Table 324 permits it only beside a
    /// `/Stm`.
    ///
    /// A stream is always an indirect object (7.3.8), so a direct value in
    /// either slot names nothing that could be a stream. Both refusals are
    /// leniencies and both are reported (ruling 10): a reference silently
    /// keyed on an object that holds no content is a sequence that is
    /// findable nowhere, which reads as tagging that stops working rather
    /// than as a file that says something impossible.
    fn stream_of(
        &mut self,
        dict: &Dict,
        page: Option<u32>,
        parent: Option<ObjRef>,
    ) -> (Option<ObjRef>, Option<ObjRef>) {
        let stream = match dict.get(self.doc.intern(b"Stm")) {
            None | Some(Object::Null) => None,
            Some(value) => match self.doc.stream_named(value) {
                Some(named) if self.is_page_content(page, named) => return (None, None),
                Some(named) => {
                    let held = self.doc.resolve(value);
                    let listed = held.as_dict().and_then(|held| {
                        read_key(self.doc, held, b"StructParents", Object::as_int)
                    });
                    if listed.is_some() {
                        self.listed.insert(stream_id(named));
                    }
                    Some(named)
                }
                None => {
                    self.warn(StructureWarning::ContentStreamNotAStream {
                        element: parent,
                        stream: value.as_objref(),
                    });
                    None
                }
            },
        };

        let owner = dict.get(self.doc.intern(b"StmOwn"));
        let owner = owner.and_then(|owner| self.doc.object_named(owner));
        match (stream, owner) {
            (None, Some(owner)) => {
                self.warn(StructureWarning::StreamOwnerWithoutStream {
                    element: parent,
                    owner,
                });
                (None, None)
            }
            (stream, owner) => (stream, owner),
        }
    }

    /// [`role_of`], reporting a loop.
    fn resolve_role(&mut self, raw: &[u8]) -> String {
        let (kind, is_loop) = role_of(self.role_map, raw);
        let kind = String::from_utf8_lossy(kind).into_owned();
        if is_loop {
            let role = String::from_utf8_lossy(raw).into_owned();
            self.warn(StructureWarning::RoleMapLoop { role });
        }
        kind
    }
}

fn count(kids: &[StructKid], predicate: &dyn Fn(&StructKid) -> bool) -> usize {
    let mut total = 0;
    for kid in kids {
        if predicate(kid) {
            total += 1;
        }
        if let StructKid::Element(element) = kid {
            total += count(&element.kids, predicate);
        }
    }
    total
}

/// Where one walk of the whole tree reaches the marked-content sequences of
/// the document's pages: the order 14.8 makes reading order, a page's content
/// among the other pages' where the tree puts it there.
#[derive(Debug, Default)]
pub(crate) struct Places {
    /// Each sequence some element claims — its page, the annotation whose
    /// appearance it is in, 0 for the page's own content, its stream as
    /// [`TextChar::stream`] says it, its `/MCID` — at the first reference to
    /// it. A reference that names no `/Stm` is to stream 0, the page's own.
    claims: BTreeMap<(u32, u64, u64, u32), Place>,
    /// Each element whose `/ActualText` replaces what it encloses (14.9.4),
    /// the outermost where one is inside another, by the number a [`Place`]
    /// has it under.
    pub(crate) stated: Vec<StatedElement>,
    /// The objects some element holds whole (14.7.4.3).
    pub(crate) objects: BTreeSet<ObjRef>,
    /// The page a reference that names none is on ([`StructureTree::unpaged`]).
    unpaged: Option<u32>,
    /// How many formulas have a number ([`Place::formula`]).
    formulas: u32,
}

/// One element's `/ActualText`, and where the walk reaches the element.
#[derive(Clone, Debug)]
pub(crate) struct StatedElement {
    /// The text.
    pub(crate) text: String,
    /// Its place, which every sequence it replaces has.
    pub(crate) at: u32,
    /// The first page whose own content holds what it replaces: the element's
    /// `/Pg`, or a content reference's inside it. `None` where no page does.
    pub(crate) page: Option<u32>,
    /// The formula it is stated for or for a part of, as [`Place::formula`]
    /// says it.
    pub(crate) formula: Option<u32>,
}

/// Where the walk reaches one sequence.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Place {
    /// How many places the walk had made before it. The sequences one
    /// element's `/ActualText` replaces are at one place.
    pub(crate) at: u32,
    /// The text that replaces what the sequence draws, in
    /// [`Places::stated`].
    pub(crate) stated: Option<u32>,
    /// The formula the sequence draws a part of ([`Within::in_formula`]), by a
    /// number no other has.
    pub(crate) formula: Option<u32>,
}

/// What a walk of the tree is in, of what is read in the place of the elements it
/// meets: a text stated for one round them, or a formula. Every walk that numbers
/// the texts elements state goes by it, so that those of one reader number them
/// alike. The default is where the walk of a reader of texts alone starts, to whom
/// a formula is the text its element encloses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Within {
    /// Whether an element's `/ActualText` replaces what is here (14.9.4).
    pub(crate) stated: bool,
    formula: InFormula,
}

/// Where something is in a `Formula` that states its MathML.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum InFormula {
    /// To a reader who tells no formula from the text it stands in.
    #[default]
    Untold,
    /// In none, or in one that a text stated round it replaces.
    No,
    /// Beside its `math` element.
    Beside,
    /// In its `math` element.
    Math,
}

impl Within {
    /// Where the walk of a reader starts who reads a formula as the mathematics
    /// its element states.
    pub(crate) const FORMULAS: Within = Within {
        stated: false,
        formula: InFormula::No,
    };

    /// What `element`, met in this, is in itself. A text of its own that stands
    /// beside the `math` element of a formula is no part of that, and what is
    /// stated for the formula is not said for it.
    pub(crate) fn of(self, element: &StructElement) -> Within {
        match self.formula {
            InFormula::Beside if math::is_beside(element) => Within::FORMULAS,
            _ => self,
        }
    }

    /// What the kids of `element` are in, `element` being in this.
    pub(crate) fn inside(self, element: &StructElement) -> Within {
        let formula = match self.formula {
            InFormula::No if !self.stated && math::math_of(element).is_some() => InFormula::Beside,
            InFormula::Beside if math::is_math(element) => InFormula::Math,
            other => other,
        };
        Within {
            stated: self.stated || element.actual_text.is_some(),
            formula,
        }
    }

    /// Whether what is here is a part of a formula the tree states in MathML
    /// and is read as that, any text stated for the formula or in it too.
    pub(crate) fn in_formula(self) -> bool {
        matches!(self.formula, InFormula::Beside | InFormula::Math)
    }
}

impl Places {
    /// Whether no element claims a sequence.
    pub(crate) fn is_empty(&self) -> bool {
        self.claims.is_empty()
    }

    /// The place of the sequence numbered `mcid` in `stream`, as
    /// [`TextChar::stream`] and [`TextChar::mcid`] say what a character was
    /// shown in, on page `page`, or `None` where no element claims it. `alone`
    /// is what [`streams_alone`] gives for the page: a reference that names no
    /// stream is to the one stream that numbers the sequence where the page's
    /// own has no such, the leniency [`Join::resolve`] takes.
    pub(crate) fn of(
        &self,
        page: u32,
        stream: u64,
        mcid: u32,
        alone: &BTreeMap<u32, Option<u64>>,
    ) -> Option<Place> {
        let stated = self.claims.get(&(page, 0, stream, mcid));
        let assumed = || {
            (alone.get(&mcid) == Some(&Some(stream)))
                .then(|| self.claims.get(&(page, 0, 0, mcid)))
                .flatten()
        };
        stated.or_else(assumed).copied()
    }

    /// The place of the sequence `mcid` of `stream` in the appearance of the
    /// annotation `owner`, on page `page`.
    pub(crate) fn of_owned(&self, page: u32, owner: u64, stream: u64, mcid: u32) -> Option<Place> {
        let key = (page, owner, stream, mcid);
        self.claims.get(&key).filter(|_| owner != 0).copied()
    }

    /// The annotations on page `page` some element claims a part of the
    /// appearance of (`/StmOwn`), each packed as [`stream_id`] packs a
    /// reference.
    pub(crate) fn owners(&self, page: u32) -> BTreeSet<u64> {
        let on = self
            .claims
            .range((page, 1, 0, 0)..=(page, u64::MAX, u64::MAX, u32::MAX));
        crate::sort::set(on.map(|((_, owner, ..), _)| *owner))
    }

    /// The place of the sequence the content reference `kid` names.
    pub(crate) fn at(&self, kid: &StructKid) -> Option<Place> {
        self.claims.get(&sequence(kid, self.unpaged)?).copied()
    }

    /// The page a content reference that names none is on
    /// ([`StructureTree::unpaged`]).
    pub(crate) fn unpaged(&self) -> Option<u32> {
        self.unpaged
    }
}

/// The key of the sequence `kid` names among [`Places::claims`], for a content
/// reference on some page.
fn sequence(kid: &StructKid, unpaged: Option<u32>) -> Option<(u32, u64, u64, u32)> {
    let StructKid::Content {
        page,
        mcid,
        stream,
        stream_owner,
    } = kid
    else {
        return None;
    };
    let id = |reference: Option<ObjRef>| reference.map_or(0, stream_id);
    Some((page.or(unpaged)?, id(*stream_owner), id(*stream), *mcid))
}

/// For each `/MCID` that what a page draws carries, each with the stream that
/// numbers it, the one stream that does, or `None` where several do
/// ([`Places::of`]).
pub(crate) fn streams_alone(drawn: impl Iterator<Item = (u32, u64)>) -> BTreeMap<u32, Option<u64>> {
    let mut out: BTreeMap<u32, Option<u64>> = BTreeMap::new();
    for (mcid, stream) in drawn {
        let only = out.entry(mcid).or_insert(Some(stream));
        if *only != Some(stream) {
            *only = None;
        }
    }
    out
}

impl StructureTree {
    /// Every place of one walk of the tree, for a reader of the whole
    /// document in the tree's order whose walk starts in `start`.
    pub(crate) fn places(&self, start: Within) -> Places {
        /// Where the walk is.
        #[derive(Clone, Copy, Default)]
        struct Here {
            within: Within,
            /// The place of the text that replaces what is here.
            stated: Option<Place>,
            formula: Option<u32>,
        }
        fn walk(kids: &[StructKid], here: Here, next: &mut u32, out: &mut Places) {
            for kid in kids {
                match kid {
                    StructKid::Content { stream_owner, .. } => {
                        let Some(key) = sequence(kid, out.unpaged) else {
                            continue;
                        };
                        let element = here.stated.and_then(|place| place.stated);
                        if let Some(element) = element
                            .and_then(|at| usize::try_from(at).ok())
                            .and_then(|at| out.stated.get_mut(at))
                            .filter(|_| stream_owner.is_none())
                        {
                            element.page.get_or_insert(key.0);
                        }
                        if out.claims.contains_key(&key) {
                            continue;
                        }
                        let place = here.stated.unwrap_or(Place {
                            at: *next,
                            stated: None,
                            formula: here.formula,
                        });
                        if here.stated.is_none() {
                            *next = next.saturating_add(1);
                        }
                        out.claims.insert(key, place);
                    }
                    StructKid::Element(element) => {
                        let own = here.within.of(element);
                        let within = own.inside(element);
                        let formula = match (own.in_formula(), within.in_formula()) {
                            (true, _) => here.formula,
                            (false, true) => {
                                let number = out.formulas;
                                out.formulas = number.saturating_add(1);
                                Some(number)
                            }
                            (false, false) => None,
                        };
                        let stated = match &element.actual_text {
                            _ if own.stated => here.stated,
                            Some(text) => {
                                let place = Place {
                                    at: *next,
                                    stated: u32::try_from(out.stated.len()).ok(),
                                    formula,
                                };
                                *next = next.saturating_add(1);
                                out.stated.push(StatedElement {
                                    text: text.clone(),
                                    at: place.at,
                                    page: element.page,
                                    formula,
                                });
                                Some(place)
                            }
                            None => None,
                        };
                        let inside = Here {
                            within,
                            stated,
                            formula,
                        };
                        walk(&element.kids, inside, next, out);
                    }
                    StructKid::Object(reference) => {
                        out.objects.insert(*reference);
                    }
                }
            }
        }
        let mut out = Places {
            unpaged: self.unpaged(),
            ..Places::default()
        };
        let here = Here {
            within: start,
            ..Here::default()
        };
        walk(&self.kids, here, &mut 0, &mut out);
        out
    }
}

fn collect_elements<'a>(kids: &'a [StructKid], out: &mut Vec<&'a StructElement>) {
    for kid in kids {
        if let StructKid::Element(element) = kid {
            out.push(element);
            collect_elements(&element.kids, out);
        }
    }
}

// ---------------------------------------------------------------------------
// The join
// ---------------------------------------------------------------------------

/// An object reference as the integer both halves of the join key on.
///
/// `tinker-pdf-content` may not hold a COS type (ruling 8), so the identity a
/// [`TextChar`] carries is a plain integer; this is the single place that
/// says what the integer means, so the interpreter's stamp and the structure
/// tree's `/Stm` cannot come to pack it differently. Both numbers, because
/// 7.3.10 makes `num gen` the reference and a regenerated object reuses the
/// number.
///
/// **Zero is never a real reference**, which is what lets it stand for the
/// page's own content stream: 7.5.4 reserves object 0 for the head of the
/// cross-reference table's free list, so no object is numbered 0.
pub(crate) fn stream_id(reference: ObjRef) -> u64 {
    (u64::from(reference.num) << 16) | u64::from(reference.gen)
}

/// The identity of one marked-content sequence (14.7.4.2).
///
/// `(owner, stream, mcid)` — the object owning the stream, the stream, and
/// the number within it. The page's own text, its content and the forms it
/// invokes, has an owner of `0`; an annotation's appearance text, joined
/// where a reference names the annotation as `/StmOwn`, has the
/// annotation's reference, packed as [`stream_id`] packs one. A reference
/// naming an owner whose appearance the page does not draw names content no
/// text here holds, and says so by failing to match rather than by matching
/// whatever else shares its number.
type SequenceKey = (u64, u64, u32);

/// Every character of a page, and of the annotations' appearances in
/// `owned`, grouped by the sequence it was shown in.
fn chars_by_mcid(
    page: &TextPage,
    owned: &[(u64, TextPage)],
) -> BTreeMap<SequenceKey, Vec<TextChar>> {
    let mut out: BTreeMap<SequenceKey, Vec<TextChar>> = BTreeMap::new();
    for (owner, text) in std::iter::once((0, page)).chain(owned.iter().map(|(o, t)| (*o, t))) {
        for line in text.lines() {
            for character in &line.chars {
                if let Some(mcid) = character.mcid {
                    out.entry((owner, character.stream, mcid))
                        .or_default()
                        .push(character.clone());
                }
            }
        }
    }
    out
}

/// What each marked-content sequence of a page holds.
struct Sequences<T> {
    held: BTreeMap<SequenceKey, T>,
    /// What a reference that names no stream may mean.
    numbered: Numbered,
}

impl<T> Sequences<T> {
    fn of(held: BTreeMap<SequenceKey, T>) -> Sequences<T> {
        // Of the page's own streams: a reference with no `/Stm` names the
        // page's content, and an annotation's appearance is the annotation's.
        let own = held.keys().filter(|(owner, _, _)| *owner == 0);
        let numbered = Numbered::of(own.map(|(_, stream, mcid)| (*stream, *mcid)));
        Sequences { held, numbered }
    }

    fn get(&self, key: &SequenceKey) -> Option<&T> {
        self.held.get(key)
    }

    /// The sequence a content reference names by its `/MCID`, its `/Stm` and
    /// its `/StmOwn`, and whether its stream had to be assumed
    /// ([`Join::resolve`]).
    fn named(
        &self,
        mcid: u32,
        stream: Option<ObjRef>,
        owner: Option<ObjRef>,
    ) -> (SequenceKey, bool) {
        let stated = (
            owner.map_or(0, stream_id),
            stream.map_or(0, stream_id),
            mcid,
        );
        if stream.is_some() || self.held.contains_key(&stated) {
            return (stated, false);
        }
        let only = self.numbered.only(mcid);
        only.map_or((stated, false), |stream| ((0, stream, mcid), true))
    }
}

/// The characters of a page for the content references that claim them: which
/// glyphs an element is drawn with, whatever it states they say.
pub(crate) struct Claims<'p> {
    index: u32,
    unpaged_is_here: bool,
    page: &'p TextPage,
    /// What each sequence draws: nothing where a reference has claimed it.
    drawn: Sequences<Vec<TextPosition>>,
}

/// What a content reference claims of a page.
#[derive(Default)]
pub(crate) struct Claimed<'p> {
    /// The characters its sequence draws, in the page's order.
    pub(crate) drawn: Vec<TextPosition>,
    /// What the sequence's property list states that it says (14.9.4), where no
    /// character it draws has that: one drawn by lines, or by an image.
    pub(crate) stated: Option<&'p str>,
}

impl<'p> Claims<'p> {
    /// What the content reference `kid` claims: nothing where another claimed it
    /// before, since a sequence is one element's (14.7.4.2), and `None` where it
    /// names another page.
    pub(crate) fn take(&mut self, kid: &StructKid) -> Option<Claimed<'p>> {
        let StructKid::Content {
            page,
            mcid,
            stream,
            stream_owner,
        } = kid
        else {
            return Some(Claimed::default());
        };
        if *page != Some(self.index) && !(page.is_none() && self.unpaged_is_here) {
            return None;
        }
        let (key, _) = self.drawn.named(*mcid, *stream, *stream_owner);
        let held = self.drawn.held.entry(key);
        let is_claimed = matches!(&held, Entry::Occupied(held) if held.get().is_empty());
        let drawn = std::mem::take(held.or_default());
        let (owner, stream, mcid) = key;
        let list = self.page.mcid_props.get(&(stream, mcid));
        let list = list.filter(|_| owner == 0 && !is_claimed);
        let has_it =
            |at: &TextPosition| math::char_at(self.page, *at).is_some_and(|c| c.stated.is_some());
        let stated = list.and_then(|list| list.actual_text.as_deref());
        Some(Claimed {
            stated: stated.filter(|_| !drawn.iter().any(has_it)),
            drawn,
        })
    }
}

/// Which stream of a page numbers a marked-content sequence, for a content
/// reference that does not say (14.7.4.2).
///
/// One with no `/Stm` means the page's own content, and a page whose tagged
/// content sits in a form XObject is the shape that omits the entry: so where the
/// page's own content has no sequence of the number and exactly one other stream
/// does, that is not a guess between candidates but the only reading there is.
/// Where two do, the file did not say which, and it is left where the file left
/// it.
#[derive(Debug, Default)]
pub(crate) struct Numbered {
    /// The stream that has a sequence of each number; `None` where several do.
    only: BTreeMap<u32, Option<u64>>,
}

impl Numbered {
    /// Of the sequences `shown`, each a stream and its number there, no two alike.
    pub(crate) fn of(shown: impl IntoIterator<Item = (u64, u32)>) -> Numbered {
        let mut only: BTreeMap<u32, Option<u64>> = BTreeMap::new();
        for (stream, mcid) in shown {
            let several = |only: &mut Option<u64>| *only = None;
            only.entry(mcid).and_modify(several).or_insert(Some(stream));
        }
        Numbered { only }
    }

    /// The one stream that has a sequence of the number `mcid`.
    pub(crate) fn only(&self, mcid: u32) -> Option<u64> {
        self.only.get(&mcid).copied().flatten()
    }
}

/// The run of content under one element, between two of its child elements.
#[derive(Default)]
struct Run {
    chars: Vec<TextChar>,
    /// The sequence the first of [`Run::chars`] was claimed in, whose
    /// property list the run's 14.9 values fall back on.
    head: Option<SequenceKey>,
    text: String,
    /// Whether any part of it came from an `/ActualText` (14.9.4).
    replaced: bool,
    /// Whether the element has yet to emit its first node, which is where its
    /// 14.9 values go.
    first: bool,
}

struct Join<'a> {
    index: u32,
    /// Whether a content item with no resolvable `/Pg` belongs to this page.
    ///
    /// True only for a one-page document. A `/K` integer whose element chain
    /// names no `/Pg` refers to *the* content stream when there is only one,
    /// and to an unknown one otherwise; claiming it on every page of a long
    /// document would report the same paragraph on all of them.
    unpaged_is_here: bool,
    by_mcid: Sequences<Vec<TextChar>>,
    page: &'a TextPage,
    /// The annotations' appearance texts joined beside the page's, each by
    /// its owner's key.
    owned: &'a [(u64, TextPage)],
    /// Every sequence on this page some element claimed, whether or not the
    /// claim produced a node.
    claimed: BTreeSet<SequenceKey>,
    nodes: Vec<StructuredNode>,
    /// What the join had to tolerate, deduplicated and capped the way
    /// [`Walk::warn`] does it — an `/MCR` per paragraph is an honest page, so
    /// a per-reference leniency has to be bounded like every other.
    warnings: Vec<StructureWarning>,
    /// Whether an element's `/ActualText` keeps the characters its subtree
    /// claims, for [`StructureTree::element_runs`]; the structured view
    /// keeps none.
    collect: bool,
    /// The characters the `/ActualText` subtree being walked claims, while
    /// [`Join::collect`] keeps them.
    replacing: Option<Vec<TextChar>>,
    /// What each element's `/ActualText` replaced, by the index of its node
    /// in [`Join::nodes`].
    replaced: BTreeMap<usize, Vec<TextChar>>,
    /// Whether every `/ActualText` is passed over and the glyphs read
    /// ([`crate::TextOptions::ignore_actual_text`]).
    as_drawn: bool,
}

impl Join<'_> {
    /// Walks one level of `/K`, which 14.8 makes reading order.
    ///
    /// `depth` is the depth of these kids; `under` is the element that owns
    /// them, and sits one level above. `suppressed` is set inside an
    /// `/ActualText` subtree, where identifiers are still claimed and nothing
    /// is emitted.
    fn kids(
        &mut self,
        kids: &[StructKid],
        under: Option<&StructElement>,
        depth: u32,
        suppressed: bool,
    ) {
        let mut run = Run {
            first: true,
            ..Run::default()
        };

        for kid in kids {
            match kid {
                StructKid::Content {
                    page,
                    mcid,
                    stream,
                    stream_owner,
                } => {
                    self.content(*page, *mcid, *stream, *stream_owner, suppressed, &mut run);
                }
                // 14.7.4.3: an object has no glyphs in this page's stream.
                StructKid::Object(_) => {}
                StructKid::Element(element) => {
                    self.flush(under, depth, &mut run);
                    self.element(element, depth, suppressed);
                }
            }
        }

        self.flush(under, depth, &mut run);
        // An element with an `/Alt` and nothing drawn — a `Figure` whose
        // content is an image — still has something to say, and saying it is
        // the whole point of 14.9.3.
        if run.first && !suppressed {
            self.alt_only(under, depth);
        }
    }

    fn warn(&mut self, warning: StructureWarning) {
        if self.warnings.len() < MAX_STRUCTURE_WARNINGS && !self.warnings.contains(&warning) {
            self.warnings.push(warning);
        }
    }

    /// Which sequence on this page a content reference names (14.7.4.2).
    ///
    /// The stated key first, and only then a leniency — and the leniency is
    /// gated on `/Stm` being **absent**. A producer that named a stream made
    /// a statement about which one, and a stated stream this page's text does
    /// not hold is a reference to content that is not here; overriding it
    /// would hand the sequence to whatever else happened to share its number,
    /// which is the collision the entry exists to prevent. A producer that
    /// named none said only "the page's own", and [`Numbered`] says what that
    /// may mean.
    fn resolve(&mut self, mcid: u32, stream: Option<ObjRef>, owner: Option<ObjRef>) -> SequenceKey {
        let (key, assumed) = self.by_mcid.named(mcid, stream, owner);
        if assumed {
            self.warn(StructureWarning::ContentStreamAssumed {
                page: self.index,
                mcid,
            });
        }
        key
    }

    fn content(
        &mut self,
        page: Option<u32>,
        mcid: u32,
        stream: Option<ObjRef>,
        owner: Option<ObjRef>,
        suppressed: bool,
        run: &mut Run,
    ) {
        let here = page == Some(self.index) || (page.is_none() && self.unpaged_is_here);
        if !here {
            return;
        }
        let key = self.resolve(mcid, stream, owner);
        self.claimed.insert(key);
        if suppressed {
            if let Some(collected) = self.replacing.as_mut() {
                if let Some(chars) = self.by_mcid.get(&key) {
                    collected.extend(chars.iter().cloned());
                }
            }
            return;
        }
        // 14.9.4: an `/ActualText` on the *property list* replaces exactly the
        // sequence it encloses, which is this one. `Page::text` has already
        // stood its text on the glyphs it replaces (ruling 14) — the outer
        // span's, where one encloses it — so the run takes those characters,
        // each with its glyph's quad and `/MCID`. Only where none of them
        // carries a stated text (the glyphs read nothing, or the page is past
        // the spans extraction states) does the list's text go in with no
        // characters.
        let chars = self.by_mcid.get(&key);
        if let Some(actual) = self
            .props(&key)
            .and_then(|p| p.actual_text.as_ref())
            .filter(|_| !self.as_drawn)
        {
            run.replaced = true;
            if !chars.is_some_and(|chars| chars.iter().any(|c| c.stated.is_some())) {
                run.text.push_str(actual);
                return;
            }
        }
        for character in chars.into_iter().flatten() {
            if run.chars.is_empty() {
                run.head = Some(key);
            }
            run.text.push_str(&character.text);
            run.chars.push(character.clone());
        }
    }

    /// The property list of the sequence `key` names, read from the text it
    /// was shown in: the page's, or the appearance of the annotation that
    /// owns it.
    fn props(&self, key: &SequenceKey) -> Option<&tinker_pdf_content::MarkedProps> {
        let text = if key.0 == 0 {
            self.page
        } else {
            self.owned
                .iter()
                .find(|(owner, _)| *owner == key.0)
                .map(|(_, text)| text)?
        };
        text.mcid_props.get(&(key.1, key.2))
    }

    fn element(&mut self, element: &StructElement, depth: u32, suppressed: bool) {
        // 14.9.4: an `/ActualText` on the element replaces everything it
        // encloses. The subtree is still walked, so its identifiers count as
        // claimed rather than becoming orphans — the content was accounted
        // for, it was simply spelled differently. It reads only on a page that
        // holds what it replaces, the test `alt_only` makes for an `/Alt`:
        // without it, an element on page 40 is read on every page.
        if !suppressed && !self.as_drawn {
            if let Some(actual) = &element.actual_text {
                let at = self.nodes.len();
                let held = self.holds(element);
                if held {
                    self.nodes.push(StructuredNode {
                        raw_type: element.raw_type.clone(),
                        standard_type: element.standard_type.clone(),
                        depth,
                        text: actual.clone(),
                        source: TextSource::ActualText,
                        alt: element.alt.clone(),
                        lang: element.lang.clone(),
                        expansion: element.expansion.clone(),
                        chars: Vec::new(),
                    });
                }
                // An `/ActualText` subtree is walked suppressed, so nothing
                // inside it opens a second collection.
                let keep = self.collect && held;
                if keep {
                    self.replacing = Some(Vec::new());
                }
                self.kids(&element.kids, Some(element), depth + 1, true);
                if keep {
                    if let Some(chars) = self.replacing.take() {
                        self.replaced.insert(at, chars);
                    }
                }
                return;
            }
        }
        self.kids(&element.kids, Some(element), depth + 1, suppressed);
    }

    /// Whether `element` holds content on this page: its `/Pg` is the page,
    /// or its subtree's is, or a sequence its subtree claims is here.
    fn holds(&self, element: &StructElement) -> bool {
        element.page == Some(self.index) || self.holds_any(&element.kids)
    }

    fn holds_any(&self, kids: &[StructKid]) -> bool {
        kids.iter().any(|kid| match kid {
            StructKid::Content { page, .. } => {
                *page == Some(self.index) || (page.is_none() && self.unpaged_is_here)
            }
            StructKid::Element(element) => self.holds(element),
            StructKid::Object(_) => false,
        })
    }

    fn flush(&mut self, under: Option<&StructElement>, depth: u32, run: &mut Run) {
        let Some(element) = under else {
            run.chars.clear();
            run.head = None;
            run.text.clear();
            run.replaced = false;
            return;
        };
        if run.text.is_empty() {
            run.chars.clear();
            run.head = None;
            run.replaced = false;
            return;
        }

        // The 14.9 values sit on the first node an element produces. Repeating
        // them on every run of a paragraph holding three spans would make one
        // `/Alt` read as three.
        let (alt, lang, expansion) = if run.first {
            let from_list = run.head.and_then(|key| self.props(&key));
            (
                element
                    .alt
                    .clone()
                    .or_else(|| from_list.and_then(|p| p.alt.clone())),
                element
                    .lang
                    .clone()
                    .or_else(|| from_list.and_then(|p| p.lang.clone())),
                element
                    .expansion
                    .clone()
                    .or_else(|| from_list.and_then(|p| p.expansion.clone())),
            )
        } else {
            (None, None, None)
        };

        self.nodes.push(StructuredNode {
            raw_type: element.raw_type.clone(),
            standard_type: element.standard_type.clone(),
            depth: depth.saturating_sub(1),
            text: std::mem::take(&mut run.text),
            source: if run.replaced {
                TextSource::ActualText
            } else {
                TextSource::Glyphs
            },
            alt,
            lang,
            expansion,
            chars: std::mem::take(&mut run.chars),
        });
        run.head = None;
        run.replaced = false;
        run.first = false;
    }

    /// An element that drew nothing on this page but describes something on
    /// it.
    fn alt_only(&mut self, under: Option<&StructElement>, depth: u32) {
        let Some(element) = under else {
            return;
        };
        if element.alt.is_none() && element.expansion.is_none() {
            return;
        }
        // Only for an element this page actually holds. Without the test, a
        // `Figure` on page 40 has its description reported on page 1.
        let here = element.page == Some(self.index)
            || element.kids.iter().any(
                |kid| matches!(kid, StructKid::Content { page, .. } if *page == Some(self.index)),
            );
        if !here {
            return;
        }
        self.nodes.push(StructuredNode {
            raw_type: element.raw_type.clone(),
            standard_type: element.standard_type.clone(),
            depth: depth.saturating_sub(1),
            text: String::new(),
            source: TextSource::Glyphs,
            alt: element.alt.clone(),
            lang: element.lang.clone(),
            expansion: element.expansion.clone(),
            chars: Vec::new(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A document whose catalog carries `/StructTreeRoot 5 0 R` and one page
    /// at 3 0 R.
    ///
    /// `root` is the structure tree root's body, `objects` everything the
    /// tree points at, numbered from 10 by convention below. The page carries
    /// `/StructParents 0` so the parent-tree cross-check has a key to look
    /// up; a fixture about the `/K` walk alone simply leaves `/ParentTree`
    /// out and the check finds nothing to compare.
    fn document(root: &str, objects: &str) -> Arc<CosDocument> {
        let bytes = format!(
            "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 5 0 R \
 /MarkInfo << /Marked true >> >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 10 10] /StructParents 0 >>\nendobj\n\
5 0 obj\n<< /Type /StructTreeRoot {root} >>\nendobj\n\
{objects}\
trailer\n<< /Size 400 /Root 1 0 R >>\n%%EOF\n"
        );
        let doc = crate::Document::open(bytes.into_bytes()).expect("it opens");
        doc.page(0).expect("a page").doc.clone()
    }

    fn tree(root: &str, objects: &str) -> StructureTree {
        bind(&document(root, objects)).expect("a structure tree")
    }

    /// **Whether an element may say something of a sequence is told without the tree**: by
    /// the one the parent tree has for it and those around that. Where that has none for it
    /// one may.
    #[test]
    fn the_parent_tree_tells_whether_a_text_may_be_said() {
        let objects = |around: &str, own: &str| {
            format!(
                "6 0 obj\n<< /Nums [0 [10 0 R 11 0 R null 12 0 R]] >>\nendobj\n\
9 0 obj\n<< /S /Sect /P 5 0 R {around} /K [10 0 R 11 0 R] >>\nendobj\n\
10 0 obj\n<< /S /P /P 9 0 R {own} /Pg 3 0 R /K 0 >>\nendobj\n\
11 0 obj\n<< /S /P /P 9 0 R /Pg 3 0 R /K 1 >>\nendobj\n\
12 0 obj\n<< /S /P /P 12 0 R /Pg 3 0 R /K 3 >>\nendobj\n"
            )
        };
        let page = ObjRef { num: 3, gen: 0 };
        let may = |root: &str, (around, own): (&str, &str), of: &[u32]| {
            let document = document(root, &objects(around, own));
            let sequences = of.iter().map(|mcid| (0, *mcid));
            may_say(&document, page, &sequences.collect())
        };
        let tree = "/K 9 0 R /ParentTree 6 0 R";
        assert!(!may(tree, ("", ""), &[0, 1]));
        assert!(!may(tree, ("/Alt (all)", "/E (one)"), &[]));
        for says in ["/ActualText (one)", "/Alt (one)", "/E (one)"] {
            assert!(may(tree, ("", says), &[0]), "{says}");
            assert!(!may(tree, ("", says), &[1]), "{says}");
            assert!(may(tree, (says, ""), &[1]), "{says}");
        }
        // An element the parent tree lacks, and one inside itself.
        assert!(may(tree, ("", ""), &[1, 2]));
        assert!(may(tree, ("", ""), &[9]));
        assert!(!may(tree, ("", ""), &[3]));
        assert!(may("/K 9 0 R", ("", ""), &[0]));
        // No element around it that could be read.
        let document = document(tree, "6 0 obj\n<< /Nums [0 [10 0 R]] >>\nendobj\n");
        assert!(may_say(&document, page, &BTreeSet::from([(0, 0)])));
    }

    /// A structured view of paragraphs, one run each, for the assembly tests.
    fn runs(texts: &[&str]) -> StructuredText {
        StructuredText {
            nodes: texts
                .iter()
                .map(|text| StructuredNode {
                    raw_type: "P".to_string(),
                    standard_type: "P".to_string(),
                    depth: 0,
                    text: (*text).to_string(),
                    source: TextSource::Glyphs,
                    alt: None,
                    lang: None,
                    expansion: None,
                    chars: Vec::new(),
                })
                .collect(),
            matched: 0,
            orphans: 0,
            unmarked: 0,
            warnings: Vec::new(),
        }
    }

    /// The structured view's hyphen rejoining is the page's rule over runs:
    /// soft hyphens go wherever they stand, a run ending in a hard hyphen
    /// joins a run starting lower-case, and the default is `plain_text` to
    /// the byte — empty runs skipped the same way.
    #[test]
    fn the_structured_view_rejoins_hyphens_between_runs() {
        let text = runs(&[
            "a soft\u{AD}ware hyphen-ation",
            "",
            "cross-",
            "run",
            "Kept-",
            "Apart",
        ]);
        let default = text.plain_text_with(&PlainTextOptions::default());
        assert_eq!(default.text, text.plain_text());
        assert_eq!(default.hyphens.joins(), 0);

        let joined = text.plain_text_with(&PlainTextOptions {
            rejoin_hyphens: true,
        });
        assert_eq!(
            joined.text, "a software hyphen-ation\ncrossrun\nKept-\nApart\n",
            "a hyphen inside a run is a line end nobody can see, and stays"
        );
        assert_eq!(joined.hyphens.soft_removed, 1);
        assert_eq!(joined.hyphens.soft_joins, 0);
        assert_eq!(joined.hyphens.hard_joins, 1);
    }

    /// The simplest tagged shape there is, and the baseline every hostile
    /// fixture below is a deformation of.
    #[test]
    fn a_document_element_holding_a_paragraph_reads_back() {
        let tree = tree(
            "/K 10 0 R",
            "10 0 obj\n<< /Type /StructElem /S /Document /K [11 0 R] >>\nendobj\n\
             11 0 obj\n<< /Type /StructElem /S /P /Pg 3 0 R /K [0 1] >>\nendobj\n",
        );

        assert!(tree.marked, "/MarkInfo /Marked true");
        assert!(!tree.suspects);
        assert_eq!(tree.element_count(), 2);
        assert_eq!(tree.content_count(), 2);
        assert_eq!(tree.object_count(), 0);
        assert!(tree.warnings.is_empty(), "{:?}", tree.warnings);

        let elements = tree.elements();
        assert_eq!(elements[0].standard_type, "Document");
        assert_eq!(elements[1].standard_type, "P");
        assert_eq!(elements[1].page, Some(0), "/Pg resolved to a page index");
        assert!(matches!(
            elements[1].kids.as_slice(),
            [
                StructKid::Content {
                    page: Some(0),
                    mcid: 0,
                    // 14.7.4.2: a bare integer kid names the page's own
                    // content stream, which is what both absences say.
                    stream: None,
                    stream_owner: None,
                },
                StructKid::Content {
                    page: Some(0),
                    mcid: 1,
                    stream: None,
                    stream_owner: None,
                }
            ]
        ));
    }

    /// A `/K` that reaches back up its own path. It must terminate, it must
    /// say which element closed the loop, and it must keep what it read
    /// before the loop rather than discarding the branch.
    #[test]
    fn a_kid_cycle_is_cut_and_named() {
        let tree = tree(
            "/K 10 0 R",
            "10 0 obj\n<< /S /Document /K [11 0 R] >>\nendobj\n\
             11 0 obj\n<< /S /Sect /K [12 0 R] >>\nendobj\n\
             12 0 obj\n<< /S /P /K [10 0 R] >>\nendobj\n",
        );

        assert_eq!(tree.element_count(), 3, "the three real elements are kept");
        assert!(
            tree.warnings.contains(&StructureWarning::KidCycle {
                element: ObjRef::new(10, 0),
            }),
            "the cycle names the element it closed on: {:?}",
            tree.warnings
        );
    }

    /// The same element named twice from *different* branches is not a cycle,
    /// and both branches keep it.
    ///
    /// The path set is inserted on entry and removed on exit precisely so
    /// this stays true — a global visited set would silently drop the second
    /// mention, which in a real file is a shared subtree and not damage.
    #[test]
    fn a_subtree_named_from_two_places_is_read_twice() {
        let tree = tree(
            "/K 10 0 R",
            "10 0 obj\n<< /S /Document /K [11 0 R 12 0 R] >>\nendobj\n\
             11 0 obj\n<< /S /Sect /K [13 0 R] >>\nendobj\n\
             12 0 obj\n<< /S /Sect /K [13 0 R] >>\nendobj\n\
             13 0 obj\n<< /S /P /Pg 3 0 R /K 7 >>\nendobj\n",
        );

        assert_eq!(tree.element_count(), 5, "10, 11, 12 and 13 twice");
        assert_eq!(tree.content_count(), 2);
        assert!(tree.warnings.is_empty(), "{:?}", tree.warnings);
    }

    /// Nesting past [`MAX_STRUCTURE_DEPTH`]. The walk stops, says where, and
    /// the elements above the cap are all still there.
    #[test]
    fn nesting_past_the_depth_cap_is_refused_at_the_cap() {
        let deep = MAX_STRUCTURE_DEPTH as usize + 20;
        let mut objects = String::new();
        for step in 0..deep {
            let number = 10 + step;
            objects.push_str(&format!(
                "{number} 0 obj\n<< /S /Sect /K [{} 0 R] >>\nendobj\n",
                number + 1
            ));
        }
        objects.push_str(&format!(
            "{} 0 obj\n<< /S /P /Pg 3 0 R /K 0 >>\nendobj\n",
            10 + deep
        ));

        let tree = tree("/K 10 0 R", &objects);
        assert_eq!(
            tree.element_count(),
            MAX_STRUCTURE_DEPTH as usize + 1,
            "everything down to the cap, and nothing under it"
        );
        assert!(
            tree.warnings
                .iter()
                .any(|w| matches!(w, StructureWarning::DepthCapped { .. })),
            "{:?}",
            tree.warnings
        );
    }

    /// A tree that names the same subtree twice at every level describes more
    /// elements than there are atoms in it. It must terminate on the element
    /// budget rather than on the depth cap, because the depth cap alone
    /// bounds 2^256 of them.
    #[test]
    fn a_doubling_tree_stops_on_the_element_budget() {
        let levels = 40usize;
        let mut objects = String::new();
        for step in 0..levels {
            let number = 10 + step;
            objects.push_str(&format!(
                "{number} 0 obj\n<< /S /Sect /K [{next} 0 R {next} 0 R] >>\nendobj\n",
                next = number + 1
            ));
        }
        objects.push_str(&format!(
            "{} 0 obj\n<< /S /P /Pg 3 0 R /K 0 >>\nendobj\n",
            10 + levels
        ));

        let tree = tree("/K 10 0 R", &objects);
        assert!(
            tree.element_count() <= MAX_STRUCTURE_ELEMENTS,
            "the budget bounds the tree, got {}",
            tree.element_count()
        );
        assert!(
            tree.warnings.contains(&StructureWarning::ElementCapped),
            "and it says so: {:?}",
            tree.warnings
        );
    }

    /// 14.7.4.3: what an `/OBJR` names is the object that its reference leads
    /// to, by which the annotations of a page are told too.
    #[test]
    fn an_object_reference_names_the_object_it_leads_to() {
        let tree = tree(
            "/K 10 0 R",
            "10 0 obj\n<< /S /Link /Pg 3 0 R /K << /Type /OBJR /Obj 11 0 R >> >>\nendobj\n\
             11 0 obj\n12 0 R\nendobj\n\
             12 0 obj\n<< /Type /Annot /Subtype /Link /Rect [0 0 9 9] >>\nendobj\n",
        );
        let kids = &tree.elements()[0].kids;
        let [StructKid::Object(named)] = kids.as_slice() else {
            panic!("one object, and not {kids:?}");
        };
        assert_eq!(*named, ObjRef::new(12, 0));
    }

    /// Elements that share one array of content items read it once each, so
    /// the array's own cap bounds none of what they hold together.
    #[test]
    fn a_shared_array_of_content_stops_on_the_entry_budget() {
        let elements = MAX_STRUCTURE_ENTRIES / MAX_KIDS + 2;
        let mut objects = format!("9 0 obj\n[{}]\nendobj\n", "0 ".repeat(MAX_KIDS));
        let numbers = 10..10 + elements;
        for number in numbers.clone() {
            objects.push_str(&format!(
                "{number} 0 obj\n<< /S /P /Pg 3 0 R /K 9 0 R >>\nendobj\n"
            ));
        }
        let kids: Vec<String> = numbers.map(|number| format!("{number} 0 R")).collect();

        let tree = tree(&format!("/K [{}]", kids.join(" ")), &objects);
        let held: Vec<usize> = tree
            .kids
            .iter()
            .map(|kid| match kid {
                StructKid::Element(element) => element.kids.len(),
                other => panic!("an element, got {other:?}"),
            })
            .collect();
        assert_eq!(held.first(), Some(&MAX_KIDS), "one is read whole");
        let read = held.len() + held.iter().sum::<usize>();
        assert_eq!(read, MAX_STRUCTURE_ENTRIES, "{held:?}");
        assert_eq!(tree.warnings, [StructureWarning::EntriesCapped]);
    }

    /// 14.7.3: the role map rewrites a type, and a type it does not mention
    /// rewrites to itself.
    ///
    /// Both halves in one fixture, because a build that returned the *mapped*
    /// name for everything and a build that returned the *raw* name for
    /// everything each pass a test with only one of them.
    #[test]
    fn the_role_map_maps_what_it_names_and_nothing_else() {
        let tree = tree(
            "/K 10 0 R /RoleMap << /Chapitre /Sect >>",
            "10 0 obj\n<< /S /Document /K [11 0 R 12 0 R] >>\nendobj\n\
             11 0 obj\n<< /S /Chapitre >>\nendobj\n\
             12 0 obj\n<< /S /Encadre >>\nendobj\n",
        );

        let elements = tree.elements();
        assert_eq!(elements[1].raw_type, "Chapitre", "the file's own name");
        assert_eq!(elements[1].standard_type, "Sect", "and what it maps to");
        assert_eq!(elements[2].raw_type, "Encadre");
        assert_eq!(
            elements[2].standard_type, "Encadre",
            "an unmapped custom type is itself, not an error and not a /Span"
        );
    }

    /// A role map that loops. Resolution stops, names the type it entered by,
    /// and the element keeps a type rather than losing one.
    #[test]
    fn a_role_map_loop_terminates_and_is_named() {
        let tree = tree(
            "/K 10 0 R /RoleMap << /Foo /Bar /Bar /Baz /Baz /Foo >>",
            "10 0 obj\n<< /S /Foo >>\nendobj\n",
        );

        assert!(
            tree.warnings.contains(&StructureWarning::RoleMapLoop {
                role: "Foo".to_string(),
            }),
            "{:?}",
            tree.warnings
        );
        let elements = tree.elements();
        assert_eq!(elements[0].raw_type, "Foo");
        assert!(
            !elements[0].standard_type.is_empty(),
            "a loop must not cost the element its type"
        );
    }

    /// `/P /P` is the commonest entry a real role map holds, and it is not a
    /// cycle.
    ///
    /// A producer emitting a role map that covers every type it uses writes
    /// one of these for every type that is already standard. Reporting them
    /// as loops made the first corpus census say 63 when the real number is a
    /// handful, and a warning that fires on the ordinary case is noise rather
    /// than provenance.
    #[test]
    fn an_identity_role_map_entry_is_not_a_loop() {
        let tree = tree(
            "/K 10 0 R /RoleMap << /P /P /Span /Span /Chapitre /Sect >>",
            "10 0 obj\n<< /S /P /K [11 0 R] >>\nendobj\n\
             11 0 obj\n<< /S /Chapitre >>\nendobj\n",
        );

        assert!(tree.warnings.is_empty(), "{:?}", tree.warnings);
        let elements = tree.elements();
        assert_eq!(elements[0].standard_type, "P");
        assert_eq!(
            elements[1].standard_type, "Sect",
            "and a real mapping in the same map still applies"
        );
    }

    /// Every shape a `/K` array can hold that is not an ordinary element:
    /// 14.7.4's `/MCR` and `/OBJR`, a bare integer, and four kinds of
    /// nonsense.
    ///
    /// Written as one array because the failure that matters is
    /// **desynchronization** — a walk that mis-reads the string and then
    /// mis-reads everything after it. Testing each shape alone cannot catch
    /// that.
    #[test]
    fn odd_kids_are_read_or_dropped_without_losing_their_neighbours() {
        let tree = tree(
            "/K 10 0 R",
            "10 0 obj\n<< /S /Document /Pg 3 0 R /K [\n\
                3\n\
                (a string)\n\
                null\n\
                << /Type /MCR /MCID 4 /Pg 3 0 R >>\n\
                true\n\
                << /Type /OBJR /Obj 99 0 R >>\n\
                [1 2]\n\
                << /K 5 >>\n\
                7\n\
             ] >>\nendobj\n",
        );

        let root = tree.elements()[0];
        let mcids: Vec<u32> = root
            .kids
            .iter()
            .filter_map(|kid| match kid {
                StructKid::Content { mcid, .. } => Some(*mcid),
                _ => None,
            })
            .collect();
        assert_eq!(
            mcids,
            vec![3, 4, 7],
            "the integer, the /MCR and the integer after the nonsense"
        );
        assert_eq!(tree.object_count(), 1, "the /OBJR");
        assert!(
            matches!(
                root.kids.iter().find_map(|kid| match kid {
                    StructKid::Object(reference) => Some(*reference),
                    _ => None,
                }),
                Some(reference) if reference == ObjRef::new(99, 0)
            ),
            "and it names the object it referred to"
        );
        // `<< /K 5 >>` is a dictionary with no `/S`: an element, untyped.
        assert_eq!(tree.element_count(), 2);
        assert!(
            tree.warnings
                .iter()
                .any(|w| matches!(w, StructureWarning::UnreadableKid { .. })),
            "the string, the boolean and the nested array were dropped and \
             said so: {:?}",
            tree.warnings
        );
    }

    /// An element with no `/S`. It is kept — its kids are still content — and
    /// the missing type is a warning naming it rather than a guess.
    #[test]
    fn an_element_without_a_type_is_kept_and_named() {
        let tree = tree(
            "/K 10 0 R",
            "10 0 obj\n<< /Type /StructElem /Pg 3 0 R /K 2 >>\nendobj\n",
        );

        assert_eq!(tree.element_count(), 1);
        assert_eq!(tree.content_count(), 1, "its content survived");
        assert_eq!(tree.elements()[0].raw_type, "");
        assert!(tree.warnings.contains(&StructureWarning::UntypedElement {
            element: ObjRef::new(10, 0),
        }));
    }

    /// A list's numbering is the first its attribute objects state, HTML's
    /// numbers read as numbers or as HTML spells them; and what is none of
    /// the attribute's values is ignored by name, but a `value` that is no
    /// number, which another element's may be.
    #[test]
    fn a_list_attribute_is_the_first_stated_and_a_value_of_its_own() {
        let list = |attributes: &str| {
            let read = tree(
                "/K 10 0 R",
                &format!("10 0 obj\n<< /S /L /A {attributes} >>\nendobj\n"),
            );
            let list = read.elements().first().and_then(|element| element.list);
            let ignored = read.warnings.iter().map(|warning| match warning {
                StructureWarning::AttributeIgnored {
                    element: Some(_),
                    owner,
                    key,
                } => format!("{owner}/{key}"),
                other => format!("{other:?}"),
            });
            let ignored: Vec<String> = ignored.collect();
            (list.map(|l| (l.numbering, l.start, l.value)), ignored)
        };
        use tinker_pdf_cos::ListNumbering;
        assert_eq!(
            list(
                "[<< /O /List /ListNumbering /LowerRoman >> << /O /List /ListNumbering /Disc >> \
                 << /O /HTML-5.00 /start (7) >> << /O /HTML-4.01 /start 9 /value (red) >> \
                 << /O /HTML-3.20 /value -2 >>]"
            ),
            (
                Some((Some(ListNumbering::LowerRoman), Some(7), Some(-2))),
                Vec::new()
            )
        );
        assert_eq!(
            list("[<< /O /List /ListNumbering /Runes >> << /O /HTML-4.01 /start 1.5 >>]"),
            (
                None,
                vec![
                    "List/ListNumbering".to_owned(),
                    "HTML-4.01/start".to_owned()
                ]
            )
        );
        assert_eq!(
            list("<< /O /Layout /ListNumbering /Disc /start 3 >>"),
            (None, Vec::new())
        );
    }

    /// `/Pg` is written once, on the element that owns the content items, and
    /// its descendants inherit it — which is the shape nearly every producer
    /// writes. An element's own `/Pg` still wins over the inherited one.
    #[test]
    fn a_page_is_inherited_down_the_tree_and_overridden_by_its_own() {
        let tree = tree(
            "/K 10 0 R",
            "10 0 obj\n<< /S /Document /Pg 3 0 R /K [11 0 R] >>\nendobj\n\
             11 0 obj\n<< /S /P /K [0 << /Type /MCR /MCID 9 >>] >>\nendobj\n",
        );

        let paragraph = tree.elements()[1];
        assert_eq!(paragraph.page, Some(0), "inherited from the document");
        for kid in &paragraph.kids {
            assert!(
                matches!(kid, StructKid::Content { page: Some(0), .. }),
                "an /MCR with no /Pg of its own inherits too: {kid:?}"
            );
        }
    }

    /// A reference claims the characters of its sequence, a sequence of a form's
    /// by the stream it names, and one whose stream it does not name where no
    /// other carries the number; what is claimed is not claimed again, and one
    /// to another page claims nothing here.
    #[test]
    fn a_reference_claims_the_characters_of_its_sequence() {
        let stream = |dict: &str, content: &str| {
            format!(
                "<< {dict} /Length {} >>\nstream\n{content}\nendstream",
                content.len()
            )
        };
        let shown = |mcid: u32, y: u32, text: &str| {
            format!("/P << /MCID {mcid} >> BDC BT /F 10 Tf 10 {y} Td ({text}) Tj ET EMC ")
        };
        let page =
            shown(0, 180, "ab") + &shown(1, 160, "cd") + "/X Do BT /F 10 Tf 10 20 Td (e) Tj ET";
        let form = shown(0, 140, "fg") + &shown(7, 120, "h");
        let resources = "/Resources << /Font << /F 7 0 R >> /XObject << /X 6 0 R >> >>";
        let bytes = format!(
            "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 5 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R {resources} >>\nendobj\n\
4 0 obj\n{}\nendobj\n\
5 0 obj\n<< /Type /StructTreeRoot /K [10 0 R 11 0 R 12 0 R] >>\nendobj\n\
6 0 obj\n{}\nendobj\n\
7 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n\
10 0 obj\n<< /S /P /Pg 3 0 R /K [13 0 R 0] >>\nendobj\n\
11 0 obj\n<< /S /P /K << /Type /MCR /Pg 3 0 R /Stm 6 0 R /MCID 0 >> >>\nendobj\n\
12 0 obj\n<< /S /P /Pg 3 0 R /K [7 1] >>\nendobj\n\
13 0 obj\n<< /S /Span /Pg 3 0 R /K 1 >>\nendobj\n\
trailer\n<< /Size 14 /Root 1 0 R >>\n%%EOF\n",
            stream("", &page),
            stream("/Type /XObject /Subtype /Form /BBox [0 0 200 200]", &form),
        );
        let doc = crate::Document::open(bytes.into_bytes()).expect("it opens");
        let page = doc.page(0).expect("a page");
        let (tree, text) = (bind(&page.doc).expect("a tree"), page.text());
        let elements = tree.elements();
        let references: Vec<&StructKid> = elements
            .iter()
            .flat_map(|element| &element.kids)
            .filter(|kid| !matches!(kid, StructKid::Element(_)))
            .collect();
        let mut claims = tree.claims(0, &text);
        let mut read = |kid: &&StructKid| -> Option<String> {
            let of = |at: &TextPosition| {
                text.blocks()[at.block].lines[at.line].chars[at.char]
                    .text
                    .clone()
            };
            Some(claims.take(kid)?.drawn.iter().map(of).collect())
        };
        let found: Vec<Option<String>> = references.iter().map(&mut read).collect();
        let expected = ["ab", "cd", "fg", "h", ""].map(|text| Some(text.to_owned()));
        assert_eq!(found, expected);
        assert_eq!(read(&references[0]), Some(String::new()));
        assert!(tree.claims(1, &text).take(references[0]).is_none());
    }

    /// One walk of the tree gives each sequence its place, in the order the
    /// walk reaches them: a sequence claimed twice the first claim's, those an
    /// `/ActualText` replaces one place, and that of the outermost, and one an
    /// annotation's appearance numbers its own, which is none of the page's.
    /// What the page draws is found by its page, its stream and its number, and
    /// by its page and number alone where the one stream that numbers it is not
    /// the page's; what an appearance draws, by the annotation too.
    #[test]
    fn a_walk_gives_each_sequence_its_place() {
        let tree = tree(
            "/K [10 0 R 11 0 R 12 0 R]",
            "10 0 obj\n<< /S /P /Pg 3 0 R /K [4 \
              << /Type /MCR /MCID 0 /Stm 31 0 R >> \
              << /Type /MCR /MCID 9 /Stm 31 0 R /StmOwn 32 0 R >>] >>\nendobj\n\
             11 0 obj\n<< /S /P /ActualText (as said) /K [1 13 0 R 4] >>\nendobj\n\
             12 0 obj\n<< /S /Figure /ActualText (a map) /K [<< /Type /OBJR /Obj 33 0 R >>] >>\n\
             endobj\n\
             13 0 obj\n<< /S /Span /ActualText (unsaid) /Pg 3 0 R /K 2 >>\nendobj\n\
             31 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 1 1] /Length 0 >>\n\
             stream\n\nendstream\nendobj\n\
             32 0 obj\n<< /Type /Annot /Subtype /Stamp /Rect [0 0 1 1] >>\nendobj\n",
        );
        let places = tree.places(Within::default());
        let [form, note, image] = [31, 32, 33].map(|num| ObjRef { num, gen: 0 });
        let (form, note) = (stream_id(form), stream_id(note));
        let none = BTreeMap::new();
        let at = |stream: u64, mcid: u32| {
            let place = places.of(0, stream, mcid, &none)?;
            Some((place.at, place.stated))
        };
        assert_eq!(at(0, 4), Some((0, None)));
        assert_eq!(at(form, 0), Some((1, None)));
        assert_eq!(
            (at(0, 1), at(0, 2)),
            (Some((3, Some(0))), Some((3, Some(0))))
        );
        assert_eq!((at(form, 9), at(0, 0), at(0, 7)), (None, None, None));
        assert_eq!(places.of(1, 0, 4, &none), None);
        // A stream that numbers `/MCID 4` alone on the page, and not alone.
        let place = |drawn: &[(u32, u64)]| {
            let alone = streams_alone(drawn.iter().copied());
            places.of(0, form, 4, &alone).map(|place| place.at)
        };
        assert_eq!(place(&[(4, form), (4, form), (5, 0)]), Some(0));
        assert_eq!(place(&[(4, form), (4, 0)]), None);

        assert_eq!(places.owners(0), BTreeSet::from([note]));
        assert_eq!(places.owners(1), BTreeSet::new());
        let owned = |owner: u64| places.of_owned(0, owner, form, 9);
        assert_eq!(owned(note).map(|place| place.at), Some(2));
        assert_eq!((owned(0), owned(form)), (None, None));
        assert_eq!(places.objects, BTreeSet::from([image]));
        let references = tree.elements()[0].kids.iter();
        let found: Vec<Option<u32>> = references
            .map(|kid| places.at(kid).map(|place| place.at))
            .collect();
        assert_eq!(found, [Some(0), Some(1), Some(2)]);

        let stated: Vec<(&str, u32, Option<u32>)> = places
            .stated
            .iter()
            .map(|element| (element.text.as_str(), element.at, element.page))
            .collect();
        assert_eq!(stated, [("as said", 3, Some(0)), ("a map", 4, None)]);
        assert!(!places.is_empty() && Places::default().is_empty());
    }

    /// What the element of a formula that states its MathML holds is a part of it,
    /// with the text stated for it or in it: but not a label, a caption or a note
    /// beside its `math` element, for which that text is not said, nor any of a
    /// formula that a text stated round it replaces. To a reader of texts alone, the
    /// text stated for the formula replaces all that it encloses.
    #[test]
    fn a_walk_says_what_is_read_in_a_formula() {
        let element = |kind: &str, kids: &str, entries: &str| {
            format!("<< /S /{kind} /Pg 3 0 R /K [{kids}] {entries} >>")
        };
        let math = |kids: &str| element("math", kids, "/NS 10 0 R");
        let formula = |kids: &str, entries: &str| element("Formula", kids, entries);
        let inner = formula(&math("5"), "");
        let whole = [
            math(&format!(
                "0 {}",
                element("mi", "1", "/NS 10 0 R /ActualText (x)")
            )),
            element("Lbl", "2", ""),
            element("Span", "3", ""),
            element("Caption", &format!("4 {inner}"), ""),
        ];
        let kids = [
            formula(&whole.concat(), "/ActualText (a formula)"),
            element("P", &formula(&math("6"), ""), "/ActualText (said)"),
            formula("7", ""),
            formula(&math(&element("Lbl", "8", "")), ""),
        ];
        let tree = tree(
            &format!("/K [{}]", kids.concat()),
            "10 0 obj\n<< /Type /Namespace /NS (http://www.w3.org/1998/Math/MathML) >>\nendobj\n",
        );
        let walked = |start: Within| {
            let places = tree.places(start);
            let none = BTreeMap::new();
            let at = [0, 1, 2, 3, 4, 5, 6, 7, 8].map(|mcid| {
                let place = places.of(0, 0, mcid, &none).expect("it is claimed");
                (place.at, place.stated, place.formula)
            });
            let stated = places.stated.into_iter();
            let stated: Vec<(String, Option<u32>)> = stated
                .map(|element| (element.text, element.formula))
                .collect();
            (at, stated)
        };
        let whole = (0, Some(0), Some(0));
        let (at, stated) = walked(Within::FORMULAS);
        assert_eq!(
            at,
            [
                whole,
                whole,
                (1, None, None),
                whole,
                (2, None, None),
                (3, None, Some(1)),
                (4, Some(1), None),
                (5, None, None),
                (6, None, Some(2)),
            ]
        );
        let texts = |formula| [("a formula".into(), formula), ("said".into(), None)];
        assert_eq!(stated, texts(Some(0)));
        let whole = (0, Some(0), None);
        let (at, stated) = walked(Within::default());
        assert_eq!(at[..6], [whole; 6]);
        assert_eq!(
            at[6..],
            [(1, Some(1), None), (2, None, None), (3, None, None)]
        );
        assert_eq!(stated, texts(None));
    }

    /// A document with no `/StructTreeRoot` — which is most of them — reports
    /// having none rather than an empty one.
    #[test]
    fn an_untagged_document_has_no_tree_at_all() {
        let bytes = b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 10 10] >>\nendobj\n\
trailer\n<< /Size 4 /Root 1 0 R >>\n%%EOF\n"
            .to_vec();
        let doc = crate::Document::open(bytes).expect("it opens");
        assert!(doc.structure().is_none());
        assert!(doc.page(0).expect("a page").structured_text().is_none());
    }

    /// A `/StructTreeRoot` that is not a dictionary, and one whose `/K` is
    /// nonsense. Neither is a tree, and neither panics.
    #[test]
    fn a_damaged_root_degrades_rather_than_failing() {
        let unreadable_kid = tree("/K (not a kid)", "");
        assert_eq!(unreadable_kid.element_count(), 0);
        assert_eq!(unreadable_kid.content_count(), 0);

        let no_kids = tree("", "");
        assert_eq!(no_kids.element_count(), 0);
        assert!(no_kids.marked, "the /MarkInfo is still read");
    }

    /// `/MCID 0`'s element and its parent name each other as `/P` and state
    /// nothing; `/MCID 1`'s is the foot of a chain of three hundred parents,
    /// more than [`MAX_STRUCTURE_DEPTH`], whose head states `/RlTb`. The
    /// cycle ends and declares nothing, and the chain's foot inherits its
    /// head's mode, however long the chain.
    #[test]
    fn a_cycle_of_parents_declares_nothing_and_a_long_chain_its_heads_mode() {
        let mut objects = String::from(
            "6 0 obj\n<< /Nums [0 [10 0 R 20 0 R]] >>\nendobj\n\
10 0 obj\n<< /Type /StructElem /S /P /P 11 0 R >>\nendobj\n\
11 0 obj\n<< /Type /StructElem /S /P /P 10 0 R >>\nendobj\n",
        );
        for at in 20..319 {
            let up = at + 1;
            objects.push_str(&format!(
                "{at} 0 obj\n<< /Type /StructElem /S /Span /P {up} 0 R >>\nendobj\n"
            ));
        }
        objects.push_str(
            "319 0 obj\n<< /Type /StructElem /S /P /P 5 0 R\n\
             /A << /O /Layout /WritingMode /RlTb >> >>\nendobj\n",
        );
        let doc = document("/ParentTree 6 0 R /K [319 0 R 10 0 R]", &objects);
        let (sequences, none) = (BTreeSet::from([(0, 0), (0, 1)]), BTreeSet::new());
        assert_eq!(
            declarations(&doc, ObjRef::new(3, 0), &sequences, &none, &none).directions,
            BTreeMap::from([((0, 1), BaseDirection::RightToLeft)])
        );
    }

    /// Each element read costs one of the budget: a walk the budget ends
    /// keeps nothing and declares nothing, and one it covers keeps every
    /// element it passed.
    #[test]
    fn a_walk_the_budget_ends_keeps_nothing() {
        let doc = document(
            "/K [32 0 R]",
            "30 0 obj\n<< /Type /StructElem /S /Span /P 31 0 R >>\nendobj\n\
31 0 obj\n<< /Type /StructElem /S /Span /P 32 0 R >>\nendobj\n\
32 0 obj\n<< /Type /StructElem /S /P /P 5 0 R\n\
   /A [<< /O /Table /Scope /Row >> 0 << /O /Layout /WritingMode /LrTb >> 0] >>\nendobj\n",
        );
        let mut known = BTreeMap::new();
        let mut budget = 2;
        let foot = ObjRef::new(30, 0);
        assert_eq!(declared_by(&doc, foot, None, &mut known, &mut budget), None);
        assert!(known.is_empty());
        let mut budget = 3;
        assert_eq!(
            declared_by(&doc, foot, None, &mut known, &mut budget),
            Some(BaseDirection::LeftToRight)
        );
        assert_eq!(known.len(), 3);
        assert_eq!(budget, 0);
    }

    /// **The cell a sequence is in is the nearest one its elements say**: the element
    /// itself, one round it, the inner of two tables' and one that a role map or a
    /// namespace's makes a cell. A caption and what stands beside the table are in none.
    /// Where the elements do not lead to the tree's root nothing is said: one under itself,
    /// one without a parent, one whose parent is no element or is not there, and a sequence
    /// that no element claims. Only the sequences asked for are answered.
    #[test]
    fn the_cell_of_a_sequence_is_the_nearest_its_elements_say() {
        let element = |at: u32, kind: &str, parent: &str, more: &str| {
            format!("{at} 0 obj\n<< /Type /StructElem /S /{kind} {parent} {more} >>\nendobj\n")
        };
        let objects = [
            "6 0 obj\n<< /Nums [0 [10 0 R 11 0 R 12 0 R 13 0 R 14 0 R 15 0 R 16 0 R\n\
             17 0 R 18 0 R 19 0 R 20 0 R null 10 0 R]] >>\nendobj\n"
                .to_owned(),
            element(30, "Table", "/P 5 0 R", ""),
            element(31, "TR", "/P 30 0 R", ""),
            element(10, "TD", "/P 31 0 R", ""),
            element(40, "TH", "/P 31 0 R", ""),
            element(41, "P", "/P 40 0 R", ""),
            element(11, "Span", "/P 41 0 R", ""),
            element(42, "Table", "/P 40 0 R", ""),
            element(43, "TR", "/P 42 0 R", ""),
            element(12, "TD", "/P 43 0 R", ""),
            element(13, "Zelle", "/P 31 0 R", ""),
            element(14, "cell", "/P 31 0 R", "/NS 50 0 R"),
            "50 0 obj\n<< /Type /Namespace /NS (urn:cells) /RoleMapNS << /cell /TH >> >>\nendobj\n"
                .to_owned(),
            element(15, "Caption", "/P 30 0 R", ""),
            element(16, "P", "/P 5 0 R", ""),
            element(17, "P", "/P 17 0 R", ""),
            element(18, "P", "", ""),
            element(19, "P", "/P 51 0 R", ""),
            "51 0 obj\n[30 0 R]\nendobj\n".to_owned(),
            element(20, "P", "/P 99 0 R", ""),
        ]
        .concat();
        let root = "/ParentTree 6 0 R /RoleMap << /Zelle /TD >> /K [30 0 R 16 0 R]";
        let doc = document(root, &objects);
        let asked: BTreeSet<(u64, u32)> = (0..12).map(|mcid| (0, mcid)).collect();
        let none = BTreeSet::new();
        let declared = declarations(&doc, ObjRef::new(3, 0), &none, &none, &asked);
        let said = [
            (0, Some(10)),
            (1, Some(40)),
            (2, Some(12)),
            (3, Some(13)),
            (4, Some(14)),
            (5, None),
            (6, None),
        ];
        assert_eq!(
            declared.cells,
            BTreeMap::from(said.map(|(mcid, cell)| ((0, mcid), cell)))
        );
        assert!(declared.directions.is_empty() && declared.languages.is_empty());
        let unasked = declarations(&doc, ObjRef::new(3, 0), &asked, &asked, &none);
        assert!(unasked.cells.is_empty());
        // Asked one at a time, in whatever order, the same is said of each.
        let mut cells = PageCells::new(doc, ObjRef::new(3, 0));
        let said = asked.iter().rev();
        let said = said.filter_map(|sequence| Some((*sequence, cells.of(*sequence)?)));
        assert_eq!(said.collect::<BTreeMap<_, _>>(), declared.cells);
    }

    /// Each element read on the way to a cell costs one of the budget, one read before
    /// costs nothing, and a walk the budget ends keeps nothing and tells nothing.
    #[test]
    fn a_walk_to_a_cell_the_budget_ends_keeps_nothing() {
        let doc = document(
            "/K [32 0 R]",
            "30 0 obj\n<< /Type /StructElem /S /Span /P 31 0 R >>\nendobj\n\
31 0 obj\n<< /Type /StructElem /S /P /P 32 0 R >>\nendobj\n\
32 0 obj\n<< /Type /StructElem /S /TD /P 5 0 R >>\nendobj\n",
        );
        let root = doc.get(ObjRef::new(5, 0)).expect("the root");
        let mut cells = Cells::new(&doc, root.as_dict().expect("a dictionary"));
        cells.budget = 2;
        assert_eq!(cells.of(&doc, ObjRef::new(30, 0)), None);
        assert!(cells.known.is_empty());
        cells.budget = 3;
        for element in [30, 31, 32] {
            assert_eq!(cells.of(&doc, ObjRef::new(element, 0)), Some(Some(32)));
        }
        assert_eq!((cells.known.len(), cells.budget), (3, 0));
    }
}
