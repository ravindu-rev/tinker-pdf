//! Every hardening cap the COS layer enforces, in one place.
//!
//! These are hardening limits, not conformance limits: ISO 32000-1 Annex C
//! "Implementation limits" is advisory and real files exceed it routinely, so
//! each constant here is set far above what honest documents use and exists
//! only so that a hostile file cannot turn bounded input into unbounded work.
//! The fuzzer's job is to prove these are the only limits that exist.
//!
//! There is deliberately no `MAX_STRING_LEN`. Both string forms shrink or hold
//! steady under decoding — a literal string's escapes never expand (7.3.4.2)
//! and a hex string yields one byte per two digits (7.3.4.3) — so string
//! memory is already bounded by the input length, and truncating would corrupt
//! content to buy nothing. But any number of objects may hold a string that has
//! no end, which is what is left of the input: what a document keeps of its
//! objects is bounded for that, in `crate::store`.
//!
//! What a document's own bytes are held to while it is read is a field of a value
//! that the document carries ([`crate::CosDocument::limits`]): [`ObjectLimits`],
//! [`ModelLimits`] and [`ScriptLimits`], whose defaults are the constants of this
//! module. What reads a document asks it. A constant that has no field there is
//! none of a document's bytes: a cap on what an edit writes, a rule by which a
//! damaged file is read, or how much is fetched at once.

use std::any::Any;
use std::sync::Arc;

/// Maximum array/dictionary nesting the object parser will build (7.3.6,
/// 7.3.7). Deeper containers are skipped iteratively and read as null, so the
/// parser's own recursion is bounded by this number regardless of input.
pub const MAX_NEST_DEPTH: u32 = 256;

/// Longest name kept, in decoded bytes (7.3.5). The spec recommends 127 bytes;
/// this is thirty times that, and a longer name is truncated rather than
/// dropped so the dictionary key it belongs to survives.
pub const MAX_NAME_LEN: usize = 4096;

/// Maximum elements retained in one array. Further elements are dropped with a
/// warning; the array itself still parses to its closing bracket.
pub const MAX_ARRAY_LEN: usize = 1 << 20;

/// Most elements a line dash pattern has (8.4.3.6) that a dictionary states: a graphics
/// state parameter dictionary's `/D` (8.4.5) and the border of an annotation (12.5.4). A
/// longer one is read as no pattern.
///
/// Any number of dictionaries may refer to one array, and each copy of the graphics state
/// holds a pattern of its own, as each look drawn for an annotation writes one, so a long
/// array would be held and written as often as that. A drawn line has a few elements.
pub const MAX_DASH_ELEMENTS: usize = 512;

/// Maximum entries retained in one dictionary, well above the largest
/// real-world dictionaries (merged-document resource dictionaries are the
/// biggest, in the hundreds). It also bounds insertion cost: keys are unique,
/// so adding an entry scans the ones already there, and only a cap keeps that
/// scan from turning a hostile dictionary into quadratic work.
pub const MAX_DICT_ENTRIES: usize = 4096;

/// Maximum warnings a [`crate::warn::WarningSink`] retains, and maximum defects
/// that [`crate::validate()`] lists. A pathological file cannot flood memory
/// with its own diagnostics; the cap itself is reported once, as
/// [`crate::warn::WarningKind::WarningCapReached`] or
/// [`crate::DefectKind::DefectCapReached`].
pub const MAX_WARNINGS: usize = 10_000;

/// Maximum blank bytes tolerated between the `stream` keyword and its
/// end-of-line marker (7.3.8.1). Only blanks are skipped, never arbitrary
/// bytes: stream data itself frequently contains `0x0A`, and scanning past
/// real data looking for an EOL would silently truncate it.
pub const MAX_STREAM_EOL_SKIP: usize = 32;

/// Dense cross-reference slots. `/Size` is a claim, not a fact (7.5.5): the
/// merged table is dense up to this many object numbers and spills to a map
/// above it, so a hostile `/Size` costs a map entry per real entry rather than
/// gigabytes of `Vec`.
pub const MAX_XREF_SLOTS: usize = 1 << 20;

/// Maximum cross-reference sections read by following `/Prev` (7.5.6), one for
/// each time a file was saved.
///
/// What the chain costs is bounded beside it: a cycle by the visited-offset
/// set, sections that lie across each other by reading no more of them than the
/// file is long, which sections that lie apart never come to, and what their
/// streams decode to by [`MAX_XREF_DECODED`].
pub const MAX_XREF_CHAIN: u32 = 4096;

/// Maximum bytes the cross-reference streams of one chain decode to together.
pub const MAX_XREF_DECODED: u64 = 64 * MAX_DECODED_STREAM as u64;

/// Maximum places one object's value is reported to part at, between two
/// revisions of a file.
pub const MAX_OBJECT_DIFFERENCES: usize = 64;

/// What following the references that moved from one object to another between
/// two revisions of a file, and telling of every difference, may cost together,
/// in bytes compared, beside four for each byte of the file.
///
/// An object of the one revision may be held against every object of the
/// other's, so a file can ask for as many comparisons as the one has objects
/// times the other's, and the way to a difference may lead through all of them.
/// Past this a reference that moved is taken to name something else, and an
/// object is told to have changed and not where.
pub const MAX_MOVED_COMPARED: u64 = 256 << 20;

/// What comparing the things two documents have under one name may cost, as
/// documents are merged, in bytes compared, beside sixteen for each byte of the
/// documents.
///
/// Every document put in may have something under a name an earlier one has, so
/// a small one can ask for a large thing to be read again. Past this two things
/// of one name are taken for two, and the later one is renamed.
pub const MAX_MERGED_COMPARED: u64 = 256 << 20;

/// How many bytes of one document's values a merge writes otherwise than the
/// document has them, and reads for each of the objects that share one, and
/// sixteen more for each byte of the document: a renamed destination, a page by
/// its new number, the fields an action resets.
///
/// Such a value is written in each object that says it, and in place, since what
/// one object names as a destination another may name as a title. So a value of a
/// megabyte that a million objects name would be a terabyte, and one that says
/// what it says once for each time it is stated is far inside this.
pub const MAX_MERGED_REWRITTEN: u64 = 16 << 20;

/// Maximum `Ref → Ref → Ref` hops a resolve helper follows before giving up.
/// Indirect references to indirect references are legal but never deep.
pub const MAX_RESOLVE_DEPTH: u32 = 32;

/// Maximum indirect objects on the loader's in-progress stack. Nested loads
/// happen for an indirect `/Length`, an object stream's container, and the
/// `/Encrypt` dictionary; nothing legitimate stacks deeper than a handful.
pub const MAX_LOAD_DEPTH: usize = 64;

/// Ceiling on the bytes one `stream_decoded` call produces. A flate stream
/// expands by as much as 1 032 to 1, so what a decode costs is a property of
/// the file's arithmetic rather than of its length, and this cap is what keeps
/// a decompression bomb costing bounded memory.
///
/// | | Bytes |
/// | --- | --- |
/// | The most any fixture in this repository spends | 134 217 728 |
/// | A 200-page comic, whose largest page is a 2000 x 3000 16-bit RGBA scan | 48 000 000 |
/// | A dense 200-page fixed document, whose largest stream is a full-page 300 dpi RGBA image | 33 660 000 |
/// | A 300-page reflowable book, whose largest stream is the same plate | 33 660 000 |
/// | **This cap** | **128 MiB** |
///
/// The fixture figure is the cap itself and is allowed:
/// `an_inline_image_decodes_under_the_shared_ceiling` builds a zlib bomb of
/// `cap + 1024` and the decode stops at `cap` with
/// `filters::Warning::OutputCapHit`, so the most any fixture *produces* is
/// this number. The three yardsticks are one stream each rather than a
/// document's worth, because that is what this cap bounds — every one of the
/// three formats is synthesised into a PDF and read back through this crate,
/// and the largest single stream each of them holds is an image.
///
/// Reachable, and this is the row that needed the number written down. The
/// sentence above used to read *"a 1 KB flate stream can legally expand
/// without bound"*, which is a cap with no ceiling in front of it to be
/// compared against — gap 18a milestone 8's failure, and the thing
/// `bounds_ledger.rs`'s `every_bound_can_fire` exists to catch. DEFLATE's
/// expansion **is** bounded, at **1 032:1**: RFC 1951's longest match is 258
/// bytes, and under a degenerate dynamic Huffman tree — one literal/length
/// code and one distance code, one bit each — that match costs two bits, so
/// `258 * 8 / 2` is 1 032 bytes out per byte in. The input is a subslice of
/// the document buffer, which on the 32-bit targets this engine builds for
/// (`wasm32-unknown-unknown` and `wasm32-wasip1`) is at most `u32::MAX` bytes.
/// The narrowest target is taken deliberately: a cap that fires under the
/// tightest ceiling fires under every looser one. `4 294 967 295 * 1 032` is
/// 4 432 406 248 440 bytes, thirty-three thousand times this cap.
pub const MAX_DECODED_STREAM: usize = 128 << 20;

/// The most filters of one stream, counted as `/Filter` lists them: far past what any has
/// (7.3.8.2). The list may be an object of its own that every stream names, and each of them
/// pays for what is read of it, so a longer one is not read: its stream comes back as it is
/// stored, with [`WarningKind::FilterUnknown`](crate::WarningKind::FilterUnknown).
pub const MAX_FILTERS: usize = 32;

/// The most bytes of one page's content that are read: what the streams its `/Contents`
/// names hold, one after another, each as often as it is named (7.7.3.3).
///
/// [`MAX_DECODED_STREAM`] bounds one stream, and an array has room for [`MAX_ARRAY_LEN`]
/// references, any number of them to the same one. The streams from the one on that would
/// pass this are not read, and the document says so
/// ([`crate::WarningKind::ContentTruncated`]).
pub const MAX_PAGE_CONTENT: usize = 4 * MAX_DECODED_STREAM;

/// Cap on the bytes the journal of an editor holds
/// ([`crate::DocumentEditor::keep_journal`]) beside the document and its edits: what
/// its operations replaced of the editor's own. The oldest entries are let go for the
/// newest, so that a session of any length can undo its last operations. It is what
/// twice the largest stream a filter chain decodes to
/// ([`MAX_DECODED_STREAM`]) takes, so that an operation that replaces one can be undone.
pub const MAX_JOURNAL_BYTES: usize = 2 * MAX_DECODED_STREAM;

/// Cap on what the objects of a journal's file ([`crate::DocumentEditor::resume`]) take in
/// memory beside the bytes in it, which they take once: a dictionary, an array and a place
/// in a map are many times as large as what says there is one. An editor writes no journal
/// that would come to more, and reads none.
pub const MAX_JOURNAL_STRUCTURE: usize = 4 * MAX_DECODED_STREAM;

/// Cap on the bytes of the name a caller gives an operation in a journal
/// ([`crate::DocumentEditor::operation`]); a longer one is cut.
pub const MAX_OPERATION_NAME: usize = 255;

/// The most that undoing the filters of its streams may add to a file a save
/// writes ([`crate::write::WriteOptions::undo_filters`]), over what they take
/// up as they are.
///
/// [`MAX_DECODED_STREAM`] bounds one stream, and a file has as many as it
/// likes that decode to a thousand times their size. A stream past this is
/// written as it came. With as much again of the file it is written from, what
/// is written stays below the 2 GiB that a buffer holds on a 32-bit target.
pub const MAX_UNDONE_BYTES: usize = 4 * MAX_DECODED_STREAM;

/// How many reopens deep a document may be read through its bases
/// (`CosDocument::reopen`, P-17).
///
/// Every read of a number a chain of updates leaves alone goes through each
/// base to the one that holds it, so a chain past this is opened whole and
/// starts a chain of its own (`FullOpen::Deep`). An edit, a save and a reopen
/// in a loop over one document reaches it after this many rounds and costs one
/// full open then.
pub const MAX_REOPEN_DEPTH: u32 = 32;

/// Bytes at the end of the buffer searched for `startxref` first (7.5.5).
pub const STARTXREF_SCAN: usize = 1024;

/// Bytes at the end of the buffer searched for `startxref` before giving up
/// and dropping to a full rescan. Trailing junk after `%%EOF` is routine.
pub const STARTXREF_SCAN_MAX: usize = 64 * 1024;

/// Bytes fetched for one indirect object before the window doubles.
///
/// Only a streamed document pays this. The window grows until the object
/// demonstrably ends inside it, because a window that cut an object short
/// would parse to a different value than the same bytes in one buffer, and
/// ruling 4 does not allow the two to differ.
///
/// A quarter of a chunk rather than a whole one, so that reading an object
/// near the end of the head of a small linearized file does not pull the
/// chunk after it. Doubling costs no transport -- the chunk cache holds what
/// the shorter attempt read -- so the small first window is close to free,
/// and a stream's data is fetched by its declared length rather than by
/// doubling anyway.
pub const OBJECT_WINDOW: u64 = 1024;

/// How far past a cross-reference section a streamed reader looks for the
/// `%%EOF` that ends its revision (7.5.5).
///
/// A generic file puts them within a few hundred bytes of each other. A
/// linearized one does not: its first-page section is at the front and the
/// only `%%EOF` is at the very end (Annex F part 11), so an unbounded forward
/// search would read the whole document to answer a question the head-only
/// open exists to avoid asking. Past this the section is taken for such a one,
/// and its revision ends where the section it leads to does.
pub const REVISION_END_SCAN: u64 = 8192;

/// Bytes fetched for the first-page cross-reference section of a linearized
/// file before the window doubles (Annex F part 3).
///
/// Smaller than a generic section's window on purpose. That table describes
/// one page, so it is short; and a linearized file can be small enough that
/// `/E` is under a single chunk, where an over-eager first window would read
/// the tail of the file to parse the front of it.
pub const HEAD_SECTION_WINDOW: u64 = 1024;

/// Bytes fetched for one cross-reference section before the window doubles.
///
/// Only a streamed document pays this: a document opened from a buffer hands
/// the walker the whole buffer for every window, so the constant is what a
/// *fetch* costs rather than what a section may be. It doubles until the
/// section parses, and doubling is free in fetched bytes because the chunk
/// cache already holds what the shorter attempt read.
pub const XREF_SECTION_WINDOW: u64 = 8192;

/// Bytes read after one object header's offset when a streamed document
/// decides its ladder.
///
/// `4294967295 65535 obj` and the byte that ends it are twenty-one, so an
/// honest header is decided inside this. A header behind white space or a
/// comment, or a number that runs on, makes the window double until it is
/// decided inside it, so the window is what a probe *costs* and never what a
/// header may be.
pub const HEADER_PROBE_WINDOW: u64 = 32;

/// The longest read that headers near one another share when a streamed
/// document decides its ladder.
///
/// The windowed verdict sorts every offset it probes and reads each run of
/// them that fits in this many bytes as one range, so a file of many small
/// objects costs a read per run rather than per object, and one whose objects
/// sit between megabytes of image data costs a read per header and none of the
/// data. Nothing it reads is kept. A run's read is bounded by this; only a
/// header that runs past the bytes read grows them, by doubling, until it is
/// decided inside.
pub const VALIDATION_WINDOW: u64 = 64 * 1024;

/// Bytes at the start of the buffer searched for the `%PDF-` header (7.5.2).
/// A header found past byte 0 means every stored offset is short by exactly
/// that much, which is the most common corruption in the wild.
pub const MAX_HEADER_SCAN: usize = 4096;

/// Maximum object-number/offset pairs read from one object stream's prologue
/// (7.5.7). The pairs are also bounded by the decompressed stream itself.
pub const MAX_OBJSTM_ENTRIES: usize = 1 << 20;

/// Fewest per-object validation failures that can send the whole document to
/// ladder level 3. Below this, a majority of bad offsets is still cheaper to
/// patch entry by entry than to rescan.
pub const LADDER_RESCAN_MIN_FAILURES: usize = 4;

/// The most pages one document may report.
///
/// A hostile `/Kids` graph can describe far more pages than a file could hold;
/// this bounds what a walk finds without bounding any real document, the
/// largest of which run to a few hundred thousand pages.
pub const MAX_PAGES: usize = 1 << 21;

/// The most kids that one walk of the page tree or of the field tree follows
/// of lists it has already followed.
///
/// A node that two nodes list is under each of them, so its pages are in the
/// document twice and its fields in the form. The ways down to a node are as
/// many as the file likes to state, though, and need lead to no page and no
/// field for [`MAX_PAGES`] to count: ten nodes that list each other have close
/// to a million. A tree has one way to each node, and is not bounded by this
/// at any size.
pub const MAX_KIDS_FOLLOWED_AGAIN: usize = 1 << 18;

/// The most objects one hint-named page run may contribute (Annex F).
///
/// A page's byte run is a range the file's own hint table chose, so the
/// `N G obj` headers inside it are a count an attacker picks. Every one of
/// them is a map entry, so the walk that finds them is bounded here rather
/// than by the range's length: a megabyte of `1 0 obj` would otherwise buy a
/// map of a hundred thousand entries for nothing. A run this long is not a
/// page — the largest in the fetched corpora is sixteen objects — so a range
/// that reaches the cap is refused whole and the page falls back to the main
/// cross-reference table.
pub const MAX_HINTED_PAGE_OBJECTS: usize = 4096;

/// The most entries one name or number tree may yield.
///
/// Bounds a hostile or cyclic tree without bounding any real one: documents
/// carry destinations and labels in the hundreds, not the millions.
pub const MAX_TREE_ENTRIES: usize = 1 << 18;

/// Bytes the labels of all a document's pages may come to (12.4.2).
///
/// One range of the label tree has a prefix of any length for any number of
/// pages, each of which is given a copy of it. [`MAX_PAGES`] labels of some
/// thirty bytes come to this.
pub const MAX_LABEL_BYTES: usize = 64 << 20;

/// Bytes that the titles of a document's outline may come to (12.3.3): any number of its
/// entries may have one string for a title, which is copied for each.
pub const MAX_OUTLINE_BYTES: usize = 256 << 20;

/// Bytes that the names, the file names and the descriptions of a document's attachments may
/// come to (7.11.4). As the titles of an outline ([`MAX_OUTLINE_BYTES`]) many may be one.
pub const MAX_ATTACHMENT_TEXT: usize = 256 << 20;

/// Quadrilaterals that are read for the links of one page (12.5.6.5), those that no reader
/// can use among them: any number of links may name one list of them.
pub const MAX_LINK_AREAS: usize = 1 << 20;

/// Bytes that the names, the values, the options and the default appearances of all the
/// fields of a form may come to (12.7.3.1).
///
/// A field has its ancestors' names in its own, takes a value from them where it states
/// none, and may name a list of options that other fields name too: what the file states
/// once is copied for each of [`MAX_PAGES`] fields. An option counts for the text it is and
/// the entry it has in its list.
pub const MAX_FIELD_BYTES: usize = 256 << 20;

/// Bytes that what one [`crate::Resolver`] reads of a document's actions and of the names of
/// its destinations may come to (12.6.4).
///
/// Any number of annotations may name one action, whose URI, whose list of fields and all
/// else it says are copied for each of them.
pub const MAX_ACTION_BYTES: usize = 256 << 20;

/// Longest `/AA` or `/Names /JavaScript` source surfaced, in decoded bytes
/// (12.6.4.16).
///
/// A script past this is reported as present and oversized rather than
/// truncated: a truncated script is source text that means something different
/// from what the file says, which is worse than saying there is one and it is
/// too big.
pub const MAX_SCRIPT_LEN: usize = 64 << 10;

/// Total script source one document may surface, in decoded bytes.
///
/// [`MAX_SCRIPT_LEN`] bounds one script and [`MAX_PAGES`] bounds the field
/// count, and their product is not a bound anybody would want to allocate. A
/// per-item cap is not a total cap when the item count is document-controlled,
/// which is the same lesson `MAX_TILE_WORK` exists for.
pub const MAX_SCRIPT_TOTAL: usize = 4 << 20;

/// Deepest expression or statement nesting the script parser will build.
///
/// The evaluator recurses over the tree the parser produced, so this is what
/// bounds its stack — there is no second cap in the evaluator, because a
/// second cap is a second thing to get wrong.
pub const MAX_SCRIPT_DEPTH: u32 = 32;

/// Tokens one script may hold. Bounds the parser's own allocation before any
/// evaluation begins.
pub const MAX_SCRIPT_TOKENS: usize = 16_384;

/// Evaluation steps one script may take.
///
/// A depth cap is not a work cap. `if` nests to 32 and costs nothing; a
/// `while` loop is depth 1 and costs everything, and so does a chain of
/// concatenations. Every statement executed and every expression node
/// evaluated charges one step, so a script that does not terminate cheaply
/// stops here rather than running.
pub const MAX_SCRIPT_STEPS: u32 = 20_000;

/// Evaluation steps a whole recalculation pass may take, across every field's
/// script.
///
/// [`MAX_SCRIPT_STEPS`] bounds one script; a document chooses how many
/// scripts there are, so the pass needs its own total.
pub const MAX_CALC_STEPS: u32 = 200_000;

/// Longest string one script may build. Repeated concatenation doubles, and
/// twenty thousand steps of doubling is not a length anything can hold.
pub const MAX_SCRIPT_STRING: usize = 8192;

/// Longest array literal one script may build.
pub const MAX_SCRIPT_ARRAY: usize = 1024;

/// Variables one script may declare.
pub const MAX_SCRIPT_VARS: usize = 256;

/// Fields whose calculation action one recalculation pass will run.
pub const MAX_CALC_FIELDS: usize = 4096;

/// Distinct functions one document's `/Names /JavaScript` scripts may define
/// for its field scripts to call (7.7.4).
///
/// The same number as [`MAX_SCRIPT_VARS`] and for the same reason: a name
/// table is a lookup the interpreter scans per unknown name, so a
/// document-controlled count of them is document-controlled work. Real forms
/// define a handful; the largest generated ones a corpus shows define tens.
pub const MAX_SCRIPT_FUNCTIONS: usize = 256;

/// What the syntax of one file is held to: a field for each constant of this module
/// that bounds how its objects, its cross-reference data and its streams are read.
///
/// `0` is a value as any other: nothing of what the field counts is let through.
///
/// ```
/// use tinker_pdf_cos::limits::ObjectLimits;
///
/// let limits = ObjectLimits { max_decoded_stream: 16 << 20, ..ObjectLimits::DEFAULT };
/// assert!(limits.max_decoded_stream < ObjectLimits::default().max_decoded_stream);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ObjectLimits {
    /// How deep arrays and dictionaries nest in one object, and how far down a tree
    /// of objects a reading goes. See [`MAX_NEST_DEPTH`].
    pub max_nest_depth: u32,
    /// Bytes kept of one name. See [`MAX_NAME_LEN`].
    pub max_name_len: usize,
    /// Elements kept of one array. See [`MAX_ARRAY_LEN`].
    pub max_array_len: usize,
    /// Entries kept of one dictionary. See [`MAX_DICT_ENTRIES`].
    pub max_dict_entries: usize,
    /// Warnings a document keeps, and defects that are listed where it is validated; the
    /// one that says that there were more is kept at any value. See [`MAX_WARNINGS`].
    pub max_warnings: usize,
    /// Cross-reference sections read along `/Prev`. See [`MAX_XREF_CHAIN`].
    pub max_xref_chain: u32,
    /// Bytes that the cross-reference streams of a file decode to together. See
    /// [`MAX_XREF_DECODED`].
    pub max_xref_decoded: u64,
    /// References followed from one to the next. See [`MAX_RESOLVE_DEPTH`].
    pub max_resolve_depth: u32,
    /// Objects being loaded at once, each for the one before it. See
    /// [`MAX_LOAD_DEPTH`].
    pub max_load_depth: usize,
    /// Bytes that one stream decodes to. See [`MAX_DECODED_STREAM`].
    pub max_decoded_stream: usize,
    /// Filters of one stream. See [`MAX_FILTERS`].
    pub max_filters: usize,
    /// Objects of one object stream. See [`MAX_OBJSTM_ENTRIES`].
    pub max_objstm_entries: usize,
    /// Objects in the part of a file that its hint tables have a page in. See
    /// [`MAX_HINTED_PAGE_OBJECTS`].
    pub max_hinted_page_objects: usize,
}

impl ObjectLimits {
    /// The constants of this module.
    pub const DEFAULT: ObjectLimits = ObjectLimits {
        max_nest_depth: MAX_NEST_DEPTH,
        max_name_len: MAX_NAME_LEN,
        max_array_len: MAX_ARRAY_LEN,
        max_dict_entries: MAX_DICT_ENTRIES,
        max_warnings: MAX_WARNINGS,
        max_xref_chain: MAX_XREF_CHAIN,
        max_xref_decoded: MAX_XREF_DECODED,
        max_resolve_depth: MAX_RESOLVE_DEPTH,
        max_load_depth: MAX_LOAD_DEPTH,
        max_decoded_stream: MAX_DECODED_STREAM,
        max_filters: MAX_FILTERS,
        max_objstm_entries: MAX_OBJSTM_ENTRIES,
        max_hinted_page_objects: MAX_HINTED_PAGE_OBJECTS,
    };
}

impl Default for ObjectLimits {
    fn default() -> ObjectLimits {
        ObjectLimits::DEFAULT
    }
}

/// What the parts of one document are held to: a field for each constant of this
/// module that bounds its pages, its trees, its form and what it says of itself.
///
/// `0` is a value as any other: nothing of what the field counts is let through.
///
/// ```
/// use tinker_pdf_cos::limits::ModelLimits;
///
/// let limits = ModelLimits { max_pages: 10_000, ..ModelLimits::DEFAULT };
/// assert!(limits.max_pages < ModelLimits::default().max_pages);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModelLimits {
    /// Pages, and fields of a form. See [`MAX_PAGES`].
    pub max_pages: usize,
    /// Kids followed of lists that a walk has followed already. See
    /// [`MAX_KIDS_FOLLOWED_AGAIN`].
    pub max_kids_followed_again: usize,
    /// Bytes of one page's content. See [`MAX_PAGE_CONTENT`].
    pub max_page_content: usize,
    /// Entries of one tree of names or of numbers, and of an outline. See
    /// [`MAX_TREE_ENTRIES`].
    pub max_tree_entries: usize,
    /// Bytes of the labels of all the pages. See [`MAX_LABEL_BYTES`].
    pub max_label_bytes: usize,
    /// Bytes of the titles of an outline. See [`MAX_OUTLINE_BYTES`].
    pub max_outline_bytes: usize,
    /// Bytes of what is said of the attached files. See [`MAX_ATTACHMENT_TEXT`].
    pub max_attachment_text: usize,
    /// Quadrilaterals of the links of one page. See [`MAX_LINK_AREAS`].
    pub max_link_areas: usize,
    /// Bytes of what the fields of a form say. See [`MAX_FIELD_BYTES`].
    pub max_field_bytes: usize,
    /// Bytes of what the actions and the destinations say. See [`MAX_ACTION_BYTES`].
    pub max_action_bytes: usize,
    /// Elements of one line dash pattern. See [`MAX_DASH_ELEMENTS`].
    pub max_dash_elements: usize,
    /// Places told of where one object differs between two revisions. See
    /// [`MAX_OBJECT_DIFFERENCES`].
    pub max_object_differences: usize,
    /// Bytes compared to follow the references that moved between two revisions. See
    /// [`MAX_MOVED_COMPARED`].
    pub max_moved_compared: u64,
}

impl ModelLimits {
    /// The constants of this module.
    pub const DEFAULT: ModelLimits = ModelLimits {
        max_pages: MAX_PAGES,
        max_kids_followed_again: MAX_KIDS_FOLLOWED_AGAIN,
        max_page_content: MAX_PAGE_CONTENT,
        max_tree_entries: MAX_TREE_ENTRIES,
        max_label_bytes: MAX_LABEL_BYTES,
        max_outline_bytes: MAX_OUTLINE_BYTES,
        max_attachment_text: MAX_ATTACHMENT_TEXT,
        max_link_areas: MAX_LINK_AREAS,
        max_field_bytes: MAX_FIELD_BYTES,
        max_action_bytes: MAX_ACTION_BYTES,
        max_dash_elements: MAX_DASH_ELEMENTS,
        max_object_differences: MAX_OBJECT_DIFFERENCES,
        max_moved_compared: MAX_MOVED_COMPARED,
    };
}

impl Default for ModelLimits {
    fn default() -> ModelLimits {
        ModelLimits::DEFAULT
    }
}

/// What the scripts of one document are held to: a field for each constant of this
/// module that bounds how they are read and run.
///
/// `0` is a value as any other: nothing of what the field counts is let through.
///
/// ```
/// use tinker_pdf_cos::limits::ScriptLimits;
///
/// let limits = ScriptLimits { max_script_steps: 10_000, ..ScriptLimits::DEFAULT };
/// assert!(limits.max_script_steps < ScriptLimits::default().max_script_steps);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScriptLimits {
    /// Bytes of one script. See [`MAX_SCRIPT_LEN`].
    pub max_script_len: usize,
    /// Bytes of all the scripts of a document. See [`MAX_SCRIPT_TOTAL`].
    pub max_script_total: usize,
    /// How deep the expressions and the statements of one nest. See
    /// [`MAX_SCRIPT_DEPTH`].
    pub max_script_depth: u32,
    /// Tokens of one script. See [`MAX_SCRIPT_TOKENS`].
    pub max_script_tokens: usize,
    /// Steps that one script takes. See [`MAX_SCRIPT_STEPS`].
    pub max_script_steps: u32,
    /// Steps that all the scripts of one recalculation take. See [`MAX_CALC_STEPS`].
    pub max_calc_steps: u32,
    /// Bytes of one text that a script makes. See [`MAX_SCRIPT_STRING`].
    pub max_script_string: usize,
    /// Items of one array that a script makes. See [`MAX_SCRIPT_ARRAY`].
    pub max_script_array: usize,
    /// Variables of one script. See [`MAX_SCRIPT_VARS`].
    pub max_script_vars: usize,
    /// Fields that one recalculation calculates. See [`MAX_CALC_FIELDS`].
    pub max_calc_fields: usize,
    /// Functions that a document's own scripts define. See [`MAX_SCRIPT_FUNCTIONS`].
    pub max_script_functions: usize,
}

impl ScriptLimits {
    /// The constants of this module.
    pub const DEFAULT: ScriptLimits = ScriptLimits {
        max_script_len: MAX_SCRIPT_LEN,
        max_script_total: MAX_SCRIPT_TOTAL,
        max_script_depth: MAX_SCRIPT_DEPTH,
        max_script_tokens: MAX_SCRIPT_TOKENS,
        max_script_steps: MAX_SCRIPT_STEPS,
        max_calc_steps: MAX_CALC_STEPS,
        max_script_string: MAX_SCRIPT_STRING,
        max_script_array: MAX_SCRIPT_ARRAY,
        max_script_vars: MAX_SCRIPT_VARS,
        max_calc_fields: MAX_CALC_FIELDS,
        max_script_functions: MAX_SCRIPT_FUNCTIONS,
    };
}

impl Default for ScriptLimits {
    fn default() -> ScriptLimits {
        ScriptLimits::DEFAULT
    }
}

/// What one document is held to, as it carries it
/// ([`crate::CosDocument::limits`]): this layer's part, read as plain fields, and
/// beside it what the layers above it hold the document to, which this one keeps
/// for them and never looks into.
///
/// A document reopened over another and an earlier revision of one are held to
/// what that one is, and what an editor reads of one to [`Held::with_edited`].
#[doc(hidden)]
#[derive(Clone, Debug, Default)]
pub struct Held {
    /// The syntax of its file.
    pub objects: ObjectLimits,
    /// Its parts.
    pub model: ModelLimits,
    /// Its scripts.
    pub scripts: ScriptLimits,
    above: Option<Arc<dyn Any + Send + Sync>>,
    edited: Option<Arc<Held>>,
    is_for_an_editor: bool,
}

impl Held {
    /// What this layer holds a document to, and no layer above it anything.
    #[must_use]
    pub fn new(objects: ObjectLimits, model: ModelLimits, scripts: ScriptLimits) -> Held {
        Held {
            objects,
            model,
            scripts,
            above: None,
            edited: None,
            is_for_an_editor: false,
        }
    }

    /// The same with `above` kept beside it, for whoever asks for a `T`.
    #[must_use]
    pub fn with_above<T: Any + Send + Sync>(mut self, above: Arc<T>) -> Held {
        self.above = Some(above);
        self
    }

    /// The same, where an editor of the document reads it under `edited`: no less
    /// than the caps themselves, for a document that is held to less.
    #[must_use]
    pub fn with_edited(mut self, edited: Held) -> Held {
        self.edited = Some(Arc::new(edited));
        self
    }

    /// What an editor of the document reads it under, where that is not this.
    pub(crate) fn edited(&self) -> Option<&Held> {
        self.edited.as_deref()
    }

    /// The same for what an editor reads, and whatever is opened over that: a text that
    /// nobody has the key to is there as it stands in the file, since the editor writes back
    /// what it reads, where every other reader finds that it says nothing.
    #[must_use]
    pub(crate) fn for_an_editor(mut self) -> Held {
        self.is_for_an_editor = true;
        self
    }

    /// Whether it is what an editor reads ([`Held::for_an_editor`]).
    pub(crate) fn is_for_an_editor(&self) -> bool {
        self.is_for_an_editor
    }

    /// The `T` that a layer above has the document held to, where it said.
    #[must_use]
    pub fn above<T: Any + Send + Sync>(&self) -> Option<&T> {
        self.above.as_deref()?.downcast_ref()
    }
}
