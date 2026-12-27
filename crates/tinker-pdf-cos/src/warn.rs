//! Typed, object-addressed warnings (ruling 10).
//!
//! Every leniency this crate performs emits one of these instead of a log
//! line, so "it opened" and "it opened cleanly" stay distinguishable and the
//! test suite can assert on the exact repair that happened. A file that lexes
//! and parses with an empty sink is a file that obeyed 7.2 and 7.3.

use core::fmt;
use core::ops::Range;

use crate::appearance::RichTextFault;
use crate::font::ProgramKey;
use crate::limits::ObjectLimits;
use crate::name::Name;
use crate::object::ObjRef;
use crate::work::{Counter, Work};

/// One leniency action, addressed to the byte that caused it.
///
/// ```
/// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, Warning};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.raw(b"0 0 100 50 re f"));
/// # let file = builder.finish();
/// # let at = file.windows(10).position(|bytes| bytes == b"/Length 16").ok_or("no length")?;
/// # let mut file = file.clone();
/// # file[at..at + 10].copy_from_slice(b"/Length 99");
/// # let document = CosDocument::open(file)?;
/// // A content stream is shorter than it says, and is read as far as it goes.
/// let page = tinker_pdf_cos::pages::at(&document, 0).ok_or("no page")?;
/// let content = tinker_pdf_cos::pages::contents(&document, &page)[0];
/// assert!(document.stream_decoded(content)?.starts_with(b"0 0 100 50 re f"));
/// let warnings: Vec<Warning> = document.warnings();
/// let told = warnings.iter().find(|warning| warning.object == Some(content));
/// assert!(told.is_some_and(|warning| warning.to_string().contains("length")));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Warning {
    /// Offset into the document buffer of the byte that triggered the repair.
    pub offset: u64,
    /// The indirect object being parsed when this happened, when known.
    pub object: Option<ObjRef>,
    /// What was repaired.
    pub kind: WarningKind,
}

impl fmt::Display for Warning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.object {
            Some(r) => write!(f, "{}: {} {} R: {}", self.offset, r.num, r.gen, self.kind),
            None => write!(f, "{}: {}", self.offset, self.kind),
        }
    }
}

/// What was wrong with a document that was read all the same, and how it was
/// read.
///
/// Closed on purpose: a new leniency rule is a deliberate change to documented
/// behaviour, and callers that match exhaustively should be forced to notice.
///
/// ```
/// # use tinker_pdf_cos::{pages, CosDocument, DocumentBuilder, WarningKind};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut file = builder.finish();
/// # let at = file.windows(13).position(|bytes| bytes == b"[0 0 200 100]").ok_or("no box")?;
/// # file[at..at + 13].copy_from_slice(b"[0 0 000 000]");
/// # let document = CosDocument::open(file)?;
/// // A page of no size is taken to be a letter's, which is no repair of how it is written.
/// assert_eq!(pages::at(&document, 0).map(|page| page.size()), Some((612.0, 792.0)));
/// let kinds: Vec<WarningKind> = document.warnings().iter().map(|warning| warning.kind).collect();
/// assert!(kinds.contains(&WarningKind::MediaBoxMissing));
/// assert_eq!(WarningKind::MediaBoxMissing.as_str(), "media-box-missing");
/// assert!(!WarningKind::MediaBoxMissing.is_a_repair());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WarningKind {
    /// 7.6: something the security handler tolerated reaching its answer.
    SecurityHandler(tinker_pdf_crypto::HandlerNote),
    /// 7.7.3.2: a page-tree node was reached twice; the branch was cut.
    ///
    /// Remedy: look whether every page is there. The program that made the
    /// document has to write its page tree again; what is read is each page
    /// once.
    PageTreeCycle,
    /// 7.7.3.2: the page tree exceeded its depth or page cap, or has nodes
    /// that list each other in more ways than a walk follows
    /// ([`crate::limits::MAX_KIDS_FOLLOWED_AGAIN`]).
    ///
    /// Remedy: raise `model.max_pages` or `model.max_kids_followed_again`, of
    /// `OpenOptions::limits`, or split the document with the program that made
    /// it.
    PageTreeTruncated,
    /// 7.7.3.3: `/MediaBox` was absent or degenerate; US Letter was assumed.
    ///
    /// Remedy: where the page is not to be of that size, give it its own with
    /// `DocumentEditor::set_page_boundary`.
    MediaBoxMissing,
    /// 7.7.3.2: `/Count` disagreed with the pages actually found.
    ///
    /// Remedy: none is needed: the pages are those that are there, and the
    /// count is not used. The program that made the document wrote it wrong.
    PageCountMismatch,
    /// 7.7.3.3: the streams a page's `/Contents` names hold more than
    /// [`crate::limits::MAX_PAGE_CONTENT`], and those from there on were not read.
    ///
    /// Remedy: raise `model.max_page_content`, of `OpenOptions::limits`, or lay
    /// the page's content out over more pages with the program that made it.
    ContentTruncated,
    /// 7.9.6: a name or number tree node was reached twice.
    ///
    /// Remedy: look for a name or a number that is not found where the document
    /// should have it. The program that made the document has to write the tree
    /// again.
    TreeCycle,
    /// 7.9.6: a tree exceeded its depth or entry cap, or the attachments that are listed
    /// in one say more than [`crate::limits::MAX_ATTACHMENT_TEXT`].
    ///
    /// Remedy: raise `model.max_tree_entries` or `model.max_attachment_text`,
    /// of `OpenOptions::limits`, for a document that is known. Another with so
    /// many entries is damaged, or made to exhaust its reader.
    TreeTruncated,
    /// 7.9.6: a leaf's key/value array had an odd length.
    ///
    /// Remedy: none is needed for the pairs that are whole. The program that
    /// made the document has to write the tree again.
    TreeOddEntries,
    /// 12.3.3: an outline `/Next` or `/First` chain looped.
    ///
    /// Remedy: write the outline again: `DocumentEditor::set_outline`, or
    /// `tpdf bookmarks set` with what `tpdf bookmarks get` gives, mended.
    OutlineCycle,
    /// 12.3.3: the outline exceeded its depth or entry cap, or its titles
    /// [`crate::limits::MAX_OUTLINE_BYTES`].
    ///
    /// Remedy: raise `model.max_tree_entries` or `model.max_outline_bytes`, of
    /// `OpenOptions::limits`, or write a smaller outline with
    /// `DocumentEditor::set_outline`.
    OutlineTruncated,
    /// 12.4.2: the labels of the pages came to more than
    /// [`crate::limits::MAX_LABEL_BYTES`]; the pages after have none.
    ///
    /// Remedy: raise `model.max_label_bytes`, of `OpenOptions::limits`, or
    /// write shorter labels with `DocumentEditor::set_page_labels`.
    PageLabelsTruncated,
    /// 12.4.3: the beads of an article do not lead round to its first, and are read
    /// as far as they go; an article is listed again or is none, and is left out; or
    /// what the articles say of themselves is more than is read of it.
    ///
    /// Remedy: write the articles again with
    /// `DocumentEditor::set_article_threads`, from what
    /// `Document::article_threads` reads.
    ArticleBroken,
    /// 12.4.3: a bead is on no page of the document or gives no rectangle; its
    /// article is read without it.
    ///
    /// Remedy: write the articles again with
    /// `DocumentEditor::set_article_threads`, each bead with a page and a
    /// rectangle on it.
    BeadUnplaced,
    /// 12.3.5: the document's portfolio has a field of a kind that is not known, or
    /// folders that have no number of their own, are more than are read or come round
    /// on themselves; it is read without what is wrong.
    ///
    /// Remedy: write the portfolio again with `DocumentEditor::set_portfolio`,
    /// from what `Document::portfolio` reads.
    PortfolioBroken,
    /// 12.7.3.1: the field tree exceeded its depth or field cap, its fields say
    /// more than [`crate::limits::MAX_FIELD_BYTES`], or they list each other in more
    /// ways than a walk follows ([`crate::limits::MAX_KIDS_FOLLOWED_AGAIN`]).
    ///
    /// Remedy: raise `model.max_pages`, which counts the fields too,
    /// `model.max_field_bytes` or `model.max_kids_followed_again`, of
    /// `OpenOptions::limits`, for a form that is known. Another with so many
    /// fields is damaged, or made to exhaust its reader.
    FieldTreeTruncated,
    /// 12.6.2: an action comes round to itself by the `/Next` of what follows it, and is not
    /// performed again; or the targets of an embedded go-to action, which are the steps of
    /// its way (12.6.4.4), come round, and it goes nowhere.
    ///
    /// Remedy: none is needed: what comes before the round is performed. To be
    /// rid of it, give the annotation or the document another action.
    ActionCycle,
    /// 12.6.2: what the actions say is more than [`crate::limits::MAX_ACTION_BYTES`], and those past
    /// it are read as far as their type; or they follow one another in more ways than
    /// [`crate::limits::MAX_KIDS_FOLLOWED_AGAIN`] has room for, and are read as far as that.
    ///
    /// Remedy: raise `model.max_action_bytes` or
    /// `model.max_kids_followed_again`, of `OpenOptions::limits`, for a
    /// document that is known. Another with so many actions is damaged, or made
    /// to exhaust its reader.
    ActionsTruncated,
    /// 7.3.4.2: a literal string ran to end of input; it was closed there.
    ///
    /// Remedy: get a whole copy of the file, which ends inside the string.
    /// `tpdf repair` writes what is there.
    UnterminatedString,
    /// 7.3.4.3: a hex string ran to end of input; it was closed there.
    ///
    /// Remedy: get a whole copy of the file, which ends inside the string.
    /// `tpdf repair` writes what is there.
    UnterminatedHexString,
    /// 7.3.4.3: a byte that is neither a hex digit nor whitespace was skipped.
    ///
    /// Remedy: write the file anew: `tpdf repair`, or a save of
    /// `Document::repaired`.
    NonHexInHexString,
    /// 7.3.5: a `#` not followed by two hex digits was taken literally.
    ///
    /// Remedy: write the file anew: `tpdf repair`, or a save of
    /// `Document::repaired`.
    BadNameEscape,
    /// 7.3.5: a name longer than [`crate::limits::MAX_NAME_LEN`] was truncated.
    ///
    /// Remedy: raise `objects.max_name_len`, of `OpenOptions::limits`, or have
    /// the program that made the document write a shorter name. `tpdf repair`
    /// writes the name as it was cut.
    NameTruncated,
    /// 7.3.3: an integer outside `i64` was clamped to the nearest bound.
    ///
    /// Remedy: look at the object the warning names, whose number is no size or
    /// count that a document can have. `tpdf repair` writes it clamped.
    IntOverflowClamped,
    /// 7.3.3: a real outside `f64`'s finite range was clamped to it.
    ///
    /// Remedy: look at the object the warning names, whose number is no measure
    /// that a page can have. `tpdf repair` writes it clamped.
    RealOverflowClamped,
    /// 7.3.3: more than one sign character; any `-` present makes it negative.
    ///
    /// Remedy: write the file anew: `tpdf repair`, or a save of
    /// `Document::repaired`.
    DoubledSign,
    /// 7.3.3: exponent notation, which PDF does not permit, was evaluated.
    ///
    /// Remedy: write the file anew: `tpdf repair`, or a save of
    /// `Document::repaired`, which writes the number out.
    ExponentNumber,
    /// 7.3.3: a malformed numeric read as its longest valid prefix, or as 0.
    ///
    /// Remedy: look at the object the warning names, whose number may have been
    /// meant otherwise. `tpdf repair` writes it as it was read.
    MalformedNumberPrefix,
    /// 7.3.8.1: `stream` was not followed by CRLF or LF.
    ///
    /// Remedy: write the file anew: `tpdf repair`, or a save of
    /// `Document::repaired`.
    StreamKeywordBadEol,
    /// 7.3.8: a `stream` keyword followed something that was not a dictionary.
    ///
    /// Remedy: look at the object the warning names, whose stream is lost:
    /// nothing says what it was. The program that made the document has to
    /// write it again.
    StreamWithoutDict,
    /// 7.3.8.2: `/Length` was absent, negative, or of the wrong type. An
    /// indirect `/Length` is legal and common, and is not this.
    ///
    /// Remedy: write the file anew: `tpdf repair`, or a save of
    /// `Document::repaired`, which states the length.
    StreamLengthMissing,
    /// 7.3.6/7.3.7: nesting exceeded [`crate::limits::MAX_NEST_DEPTH`]; the container
    /// was skipped and read as null.
    ///
    /// Remedy: none in the engine, which reads nothing nested deeper:
    /// `objects.max_nest_depth`, of `OpenOptions::limits`, goes no higher than
    /// it is by itself. The object the warning names is damaged, or made to
    /// exhaust its reader.
    DepthCapHit,
    /// An array exceeded [`crate::limits::MAX_ARRAY_LEN`]; further elements dropped.
    ///
    /// Remedy: none in the engine, which reads no longer array:
    /// `objects.max_array_len`, of `OpenOptions::limits`, goes no higher than
    /// it is by itself. The object the warning names is damaged, or made to
    /// exhaust its reader.
    ArrayCapHit,
    /// A dictionary exceeded [`crate::limits::MAX_DICT_ENTRIES`]; further entries
    /// dropped.
    ///
    /// Remedy: raise `objects.max_dict_entries`, of `OpenOptions::limits`, for
    /// a document that is known. In another the object the warning names is
    /// damaged, or made to exhaust its reader.
    DictCapHit,
    /// 7.3.6: an array ended at something other than `]`.
    ///
    /// Remedy: write the file anew: `tpdf repair`, or a save of
    /// `Document::repaired`. What the array lost is not in it.
    UnterminatedArray,
    /// 7.3.7: a dictionary ended at something other than `>>`.
    ///
    /// Remedy: write the file anew: `tpdf repair`, or a save of
    /// `Document::repaired`. What the dictionary lost is not in it.
    UnterminatedDict,
    /// A closing delimiter did not match the container it appeared in.
    ///
    /// Remedy: write the file anew: `tpdf repair`, or a save of
    /// `Document::repaired`.
    MismatchedClose,
    /// 7.3.7: a dictionary key position held something other than a name.
    ///
    /// Remedy: look at the object the warning names, which may lack an entry
    /// that was meant. `tpdf repair` writes it as it was read.
    DictKeyNotName,
    /// 7.3.7: a dictionary key had no value; it was stored as null.
    ///
    /// Remedy: look at the object the warning names, which lacks the value of
    /// that entry. `tpdf repair` writes it as it was read.
    MissingDictValue,
    /// 7.3.7: a key appeared twice; the later value replaced the earlier one.
    ///
    /// Remedy: write the file anew: `tpdf repair`, or a save of
    /// `Document::repaired`, which writes the later value alone.
    DuplicateDictKey,
    /// A keyword appeared where an object was expected; read as null.
    ///
    /// Remedy: look at the object the warning names, which has a null where
    /// something was meant. `tpdf repair` writes it as it was read.
    UnexpectedKeyword,
    /// A delimiter or unrecognizable token appeared where an object was
    /// expected; read as null.
    ///
    /// Remedy: look at the object the warning names, which has a null where
    /// something was meant. `tpdf repair` writes it as it was read.
    UnexpectedToken,
    /// 7.3.10: an indirect object was not closed by `endobj`.
    ///
    /// Remedy: write the file anew: `tpdf repair`, or a save of
    /// `Document::repaired`.
    MissingEndobj,
    /// [`crate::limits::MAX_WARNINGS`] was reached; later warnings were counted but
    /// not retained. Emitted exactly once per sink.
    ///
    /// Remedy: mend what the first warnings name, or write the file anew with
    /// `tpdf repair`, and read it again. To be told of more at once, raise
    /// `objects.max_warnings`, of `OpenOptions::limits`.
    WarningCapReached,

    // ---- file structure (7.5) -------------------------------------------
    /// 7.5.2: `%PDF-` was not at byte 0. Every stored offset is short by the
    /// header's position, so that shift is tried first at every offset.
    ///
    /// Remedy: write the file anew: `tpdf repair`, or a save of
    /// `Document::repaired`, which begins with the header. What stood before it
    /// is left behind.
    HeaderNotAtStart,
    /// 7.5.2: no `%PDF-` header anywhere in the first
    /// [`crate::limits::MAX_HEADER_SCAN`] bytes.
    ///
    /// Remedy: write the file anew: `tpdf repair`, or a save of
    /// `Document::repaired`. Look whether the file is whole, since its
    /// beginning is not.
    HeaderMissing,
    /// 7.5.5: no `startxref` in the last [`crate::limits::STARTXREF_SCAN_MAX`] bytes.
    ///
    /// Remedy: get a whole copy of the file, which may lack its end.
    /// `tpdf repair` writes what is there, with a table of its own.
    StartxrefMissing,
    /// 7.5.5: `startxref` named an offset that is not a cross-reference
    /// section.
    ///
    /// Remedy: write the file anew: `tpdf repair`, or a save of
    /// `Document::repaired`.
    StartxrefUnusable,
    /// 7.5.4/7.5.8: the section at this offset is neither a table nor a
    /// cross-reference stream; the chain stopped here.
    ///
    /// Remedy: write the file anew: `tpdf repair`, or a save of
    /// `Document::repaired`, whose table has every object that is in the file.
    XrefUnreadable,
    /// 7.5.4: a subsection header was not `first count`.
    ///
    /// Remedy: write the file anew: `tpdf repair`, or a save of
    /// `Document::repaired`, whose table has every object that is in the file.
    XrefSubsectionMalformed,
    /// 7.5.4: an entry did not read as `offset generation n|f`. Entries are
    /// resynchronized on the grammar, so 19- and 21-byte entries are fine and
    /// this means something worse.
    ///
    /// Remedy: write the file anew: `tpdf repair`, or a save of
    /// `Document::repaired`, whose table has every object that is in the file.
    XrefEntryMalformed,
    /// 7.5.4: the table was not followed by `trailer`.
    ///
    /// Remedy: write the file anew: `tpdf repair`, or a save of
    /// `Document::repaired`, which writes a trailer.
    XrefTrailerMissing,
    /// 7.5.8.2: `/W` was absent, not an array of non-negative integers, or
    /// described a zero-width entry.
    ///
    /// Remedy: write the file anew: `tpdf repair`, or a save of
    /// `Document::repaired`, whose table has every object that is in the file.
    XrefStreamWidthsBad,
    /// 7.5.8.2: `/Index` was not an array of integer pairs; the default
    /// `[0 /Size]` was used.
    ///
    /// Remedy: write the file anew: `tpdf repair`, or a save of
    /// `Document::repaired`, whose table has every object that is in the file.
    XrefStreamIndexBad,
    /// 7.5.8: the decoded stream ended mid-entry; the entries read so far were
    /// kept.
    ///
    /// Remedy: write the file anew: `tpdf repair`, or a save of
    /// `Document::repaired`, whose table has every object that is in the file.
    XrefStreamTruncated,
    /// 7.5.8.3: an entry type other than 0, 1 or 2 was read as a reference to
    /// the null object.
    ///
    /// Remedy: write the file anew: `tpdf repair`, or a save of
    /// `Document::repaired`. The entry may be of a later version of PDF than
    /// this engine reads.
    XrefStreamUnknownType,
    /// 7.5.6: a `/Prev` link pointed at a section already visited.
    ///
    /// Remedy: write the file anew: `tpdf repair`, or a save of
    /// `Document::repaired`, whose table has every object that is in the file.
    XrefPrevCycle,
    /// 7.5.6: a `/Prev` value was not a usable offset.
    ///
    /// Remedy: write the file anew: `tpdf repair`, or a save of
    /// `Document::repaired`, whose table has the objects of the earlier
    /// revisions too.
    XrefPrevBad,
    /// The chain of `/Prev` links went past [`crate::limits::MAX_XREF_CHAIN`]
    /// sections, or its sections together past the file's own length or
    /// [`crate::limits::MAX_XREF_DECODED`]; the rest of it was ignored.
    ///
    /// Remedy: write the file anew: `tpdf repair`, or a save of
    /// `Document::repaired`, which has one table in place of the chain. Or
    /// raise `objects.max_xref_chain` or `objects.max_xref_decoded`, of
    /// `OpenOptions::limits`.
    XrefChainCapHit,
    /// 7.5.8.4: the `/XRefStm` of a hybrid file was unreadable; the classic
    /// entries of that revision still apply.
    ///
    /// Remedy: write the file anew: `tpdf repair`, or a save of
    /// `Document::repaired`, whose table has the objects that only the unread
    /// section placed.
    HybridXrefStmUnreadable,

    // ---- object loading --------------------------------------------------
    /// The bytes at a cross-reference offset are not this object's `N G obj`
    /// header.
    ///
    /// Remedy: write the file anew: `tpdf repair`, or a save of
    /// `Document::repaired`, whose table has each object where it is.
    ObjectHeaderMismatch,
    /// An object was located through the repair scanner rather than the
    /// cross-reference table (ladder level 2).
    ///
    /// Remedy: write the file anew: `tpdf repair`, or a save of
    /// `Document::repaired`, whose table has each object where it is.
    ObjectRepaired,
    /// An object could be found neither in the table nor by the scanner; it
    /// reads as null.
    ///
    /// Remedy: get a whole copy of the file, which refers to an object that is
    /// not in it. What names it goes without.
    ObjectMissing,
    /// An object was re-entered while it was still loading — a `/Length` into
    /// its own stream, a self-referential dictionary. It reads as null.
    ///
    /// Remedy: look at the object the warning names, which is made of itself.
    /// The program that made the document has to write it again.
    ObjectCycle,
    /// [`crate::limits::MAX_LOAD_DEPTH`] nested loads; this one reads as null.
    ///
    /// Remedy: look at the object the warning names, which takes too many
    /// others to read. The program that made the document has to write it
    /// again.
    LoadDepthCapHit,
    /// [`crate::limits::MAX_RESOLVE_DEPTH`] `Ref → Ref` hops; the chain reads as null.
    ///
    /// Remedy: look at the object the warning names, a reference to a
    /// reference. The program that made the document has to write it again.
    ResolveDepthCapHit,

    // ---- object streams (7.5.7) -----------------------------------------
    /// The container named by a type-2 entry is not a stream.
    ///
    /// Remedy: write the file anew: `tpdf repair`, or a save of
    /// `Document::repaired`. An object that is found nowhere else is lost.
    ObjStmNotAStream,
    /// 7.5.7: `/N` or `/First` was absent or unusable; the pairs were
    /// recovered by lexing until they stopped making sense.
    ///
    /// Remedy: write the file anew: `tpdf repair`, or a save of
    /// `Document::repaired`, with the objects that were recovered.
    ObjStmHeaderBad,
    /// 7.5.7: fewer pairs were readable than `/N` claimed; what parsed was
    /// kept.
    ///
    /// Remedy: write the file anew: `tpdf repair`, or a save of
    /// `Document::repaired`, with the objects that were recovered.
    ObjStmPairsTruncated,
    /// 7.5.7: a pair's offset falls outside the decompressed stream.
    ///
    /// Remedy: write the file anew: `tpdf repair`, or a save of
    /// `Document::repaired`. The object is lost.
    ObjStmEntryOutOfRange,
    /// 7.5.7: the pair at the index a type-2 entry named holds a different
    /// object number; the stream was searched by number instead.
    ///
    /// Remedy: write the file anew: `tpdf repair`, or a save of
    /// `Document::repaired`, whose table has each object where it is.
    ObjStmIndexMismatch,
    /// 7.5.7: a contained object is itself a stream, which 7.5.7 forbids; the
    /// entry was skipped.
    ///
    /// Remedy: write the file anew: `tpdf repair`, or a save of
    /// `Document::repaired`. The object is lost.
    ObjStmEntryIsStream,

    // ---- stream data (7.3.8.2) ------------------------------------------
    /// `/Length` did not end at `endstream`; the extent was recovered by
    /// scanning forward. Both lengths are carried so the damage is visible.
    ///
    /// Remedy: write the file anew: `tpdf repair`, or a save of
    /// `Document::repaired`, which states the length that was found.
    StreamLengthRecovered {
        /// What `/Length` claimed, once resolved. `None` when it resolved to
        /// nothing usable.
        declared: Option<u64>,
        /// What the `endstream` keyword said.
        actual: u64,
    },
    /// The stream has lost its `endstream`: none follows the data, or only one
    /// that is a later stream's. The data end where the object does: at its
    /// `endobj`, where the next object begins or with the file.
    ///
    /// Remedy: get a whole copy of the file, which may end inside the stream.
    /// `tpdf repair` writes what is there.
    StreamEndstreamMissing,
    /// An indirect `/Length` resolved to something that is not a non-negative
    /// integer.
    ///
    /// Remedy: write the file anew: `tpdf repair`, or a save of
    /// `Document::repaired`, which states the length that was found.
    StreamLengthNotAnInteger,

    // ---- filters (7.4) ---------------------------------------------------
    /// `/Filter` named something this crate has no decoder for; the chain
    /// stops there and the bytes decoded so far come back. Or it named more
    /// filters than are read, [`crate::limits::MAX_FILTERS`], and none is undone.
    ///
    /// Remedy: have the program that made the document write the stream with a
    /// filter of ISO 32000-2 Table 6. What the stream was to hold is not read.
    /// Where it names more filters than are read, raise `objects.max_filters`,
    /// of `OpenOptions::limits`.
    FilterUnknown,
    /// `/DecodeParms` could not describe any stream; the chain stops there.
    ///
    /// Remedy: have the program that made the document write the stream again.
    /// What it was to hold is not read.
    FilterParamsBad,
    /// An image codec terminated the chain: the bytes come back still encoded.
    ///
    /// Remedy: ask for the picture by `Page::images` or
    /// `Document::image_samples`, which decode it.
    ImageCodecNotDecoded,
    /// One leniency performed by [`tinker_pdf_filters`] while decoding.
    Filter(tinker_pdf_filters::Warning),

    // ---- fonts (9.7) -----------------------------------------------------
    /// 9.7.5.3: one leniency performed while reading a CMap — a section that
    /// did not close, or a `usecmap` parent that was refused. The object is
    /// the CMap stream it was read from.
    CMap(tinker_pdf_font::cmap::Warning),
    /// 9.7.5.2: a name was used where a predefined CMap was expected and the
    /// registry does not define it. Nothing was substituted, so the font maps
    /// no codes at all.
    ///
    /// To guess a codespace and hand back the code as its own CID would be text
    /// that lays out and reads as gibberish, indexed by a CMap nobody wrote.
    ///
    /// The [`Name`] is the CMap's, resolvable through
    /// [`crate::CosDocument::name_bytes`] — a warning that cannot say *which*
    /// CMap is missing is not actionable (ruling 10).
    ///
    /// Remedy: have the program that made the document embed the CMap, or name
    /// one of ISO 32000-2 Table 116. The font's text is neither drawn nor
    /// extracted until then.
    PredefinedCMapUnknown(Name),
    /// 9.7.5.2: the registry defines this CMap and **this build did not
    /// compile its table in** (`cmap-predefined` off). Its codespace ranges
    /// are known, so strings still split at the right widths and the advances
    /// are right; the code-to-CID mapping is not, and no CID is invented for
    /// it. Distinct from [`WarningKind::PredefinedCMapUnknown`] because "we
    /// left it out" and "no such CMap" are different problems with different
    /// fixes.
    ///
    /// Remedy: build the engine with the feature `cmap-predefined`, which has
    /// the tables of every predefined CMap.
    PredefinedCMapApproximate(Name),
    /// 9.6.2.3: a font embeds a whole multiple-master Type 1 program where
    /// the clause asks an `/MMType1` font for a snapshot of one instance, and
    /// the program was drawn at the instance this names
    /// (`docs/design/type42-and-multiple-master.md`). Reported once a font,
    /// the [`Warning`]'s object the font's dictionary where it has one.
    ///
    /// Remedy: none is needed where the page looks as it should. Otherwise have
    /// the program that made the document embed the one instance it means.
    MultipleMasterInstance(MultipleMasterInstance),
    /// 9.9: a font's embedded program is a Type 42 program — a TrueType face
    /// wrapped in a PostScript font dictionary, Adobe's TN #5012, which Table
    /// 124 gives no key — found under the key this names and drawn as the
    /// face it wraps (`docs/design/type42-and-multiple-master.md`). Reported
    /// once a font, the [`Warning`]'s object the font's dictionary where it
    /// has one.
    ///
    /// Remedy: none is needed: the font is drawn. A program that makes such a
    /// document should embed the TrueType face itself (Table 124).
    Type42Program(ProgramKey),

    // ---- functions (7.10) ------------------------------------------------
    /// 7.10.5.1: a type 4 function's program holds a token the calculator's
    /// subset of PostScript does not allow — an operator Table 42 does not
    /// list, a name, a string, an array or a dictionary, a brace that pairs
    /// with none — or passes its bounds, and the function was refused, read
    /// as a function that cannot be read is by whatever names it. The
    /// [`CalculatorToken`] says what kind of token it was, and the [`Name`]
    /// is the token as the program writes it, its first 64 bytes,
    /// resolvable through [`crate::CosDocument::name_bytes`]: a warning that
    /// cannot say *which* token is not actionable (ruling 10). Reported once a
    /// function, the [`Warning`]'s object the function's stream.
    ///
    /// Remedy: have the program that made the document write the function with
    /// the operators of Table 42 alone. What the function colours is drawn
    /// without it. Where the program is only too long, raise
    /// `colours.max_ps_tokens`, of `OpenOptions::limits`.
    CalculatorTokenRefused(CalculatorToken, Name),

    // ---- the leniency ladder ---------------------------------------------
    /// No trailer dictionary was found; one was assembled from what the
    /// scanner recovered.
    ///
    /// Remedy: write the file anew: `tpdf repair`, or a save of
    /// `Document::repaired`. Look whether the file is whole, since its end may
    /// be missing.
    TrailerSynthesized,
    /// No `/Root` anywhere; the `/Type /Catalog` object at the highest offset
    /// was taken as the catalog.
    ///
    /// Remedy: write the file anew: `tpdf repair`, or a save of
    /// `Document::repaired`, whose trailer names the catalog.
    RootSynthesized,
    /// Neither a `/Root` nor a catalog could be found. The document opens, but
    /// nothing above this layer can walk it.
    ///
    /// Remedy: get a whole copy of the file: this one lacks what its pages are
    /// found by.
    RootMissing,
    /// Ladder level 3: the cross-reference tables were discarded and the whole
    /// buffer was scanned for objects.
    ///
    /// Remedy: write the file anew: `tpdf repair`, or a save of
    /// `Document::repaired`, whose table has every object that is in the file.
    DocumentRescanned,
    /// Annex F: a file declares itself linearized and its `/L` is not the
    /// length of the file, so it was updated after it was linearized and must
    /// be read as an ordinary one. The head-only fast path stands down.
    ///
    /// Remedy: none is needed. To have the first page come first again, save it
    /// with `WriteOptions::linearize`, as `tpdf linearize` does.
    LinearizedLengthMismatch,
    /// Annex F: the linearization parameter dictionary is there and does not
    /// describe a file this reader can open from its head alone. The generic
    /// path reads it instead, which is what every other reader would have
    /// done anyway.
    ///
    /// Remedy: none is needed. To have the first page come first again, save it
    /// with `WriteOptions::linearize`, as `tpdf linearize` does.
    LinearizedParametersUnusable,
    /// Annex F: the primary hint stream `/H` names could not be read, so a
    /// page other than the first is reached through the main cross-reference
    /// table instead.
    ///
    /// Not a defect in the file by itself — `/H` may name a stream this
    /// reader will not decode, or the tables may run out mid-field, and both
    /// are cases [`crate::validate`] already reports on their own terms. What
    /// this records is the *consequence*: the accelerator stood down and the
    /// generic path paid for the tail (ruling 10).
    ///
    /// Remedy: none is needed. To have each page found from the head of the
    /// file again, save it with `WriteOptions::linearize`, as `tpdf linearize`
    /// does.
    LinearizedHintsUnusable,
    /// Annex F: the page offset hint table pointed at bytes that are not the
    /// page it claimed, so the page tree was walked instead.
    ///
    /// The [`Warning`]'s `object` names what was found there, when anything
    /// was. Hints accelerate and never decide: a table naming a byte range
    /// whose leading object is not a page leaf with its own `/MediaBox` and
    /// `/Resources` buys nothing, and a page built from it would be the wrong
    /// page rather than a cheaper one.
    ///
    /// Remedy: none is needed. To have each page found from the head of the
    /// file again, save it with `WriteOptions::linearize`, as `tpdf linearize`
    /// does.
    LinearizedPageHintRejected,
    /// A streamed document needed every byte and fetched them.
    ///
    /// The repair rescan is one forward pass over everything, a container is
    /// synthesised whole, and an incremental save must reproduce the original
    /// bytes exactly as its prefix. Each of those is whole-file by contract
    /// rather than by accident, and this is how it says so before it happens
    /// (ruling 10): "it opened by streaming" and "it opened by streaming and
    /// then pulled the file anyway" are different facts, and a byte budget
    /// that could not tell them apart would measure nothing.
    ///
    /// Never emitted for a document opened from a buffer, which had them all
    /// from the start.
    ///
    /// Remedy: none is needed for this read. To read such a document a part at
    /// a time, have it saved once with sound tables (`tpdf repair`).
    WholeFileFetched,

    // ---- variable text (12.7.4.3) ----------------------------------------
    /// A character of a field's value did not reach a glyph in the `/DA`
    /// font, and the appearance was written with a substitute in its place.
    ///
    /// The character is carried because it is the whole of what is
    /// actionable: "this form will not display Arabic" is a guess, and "the
    /// font Helv has no glyph for U+0645" is a fix. The [`Warning`]'s
    /// `object` names the field it happened to, which is the other half
    /// ruling 10 asks for.
    ///
    /// This exists because the alternative was a silent `?`. Until milestone
    /// 8 of `docs/design/shaping.md`, `crate::fill::text_appearance` mapped
    /// every character above the single-byte range onto `b'?'` and said
    /// nothing, so a document whose Arabic field had been replaced by
    /// question marks was indistinguishable, to every caller, from one that
    /// had been filled correctly.
    ///
    /// Remedy: name a font in the field's `/DA` that has the character, and
    /// fill the field again.
    FieldCharacterUnrepresentable {
        /// The character the font could not draw.
        character: char,
    },
    /// 12.7.3.4: what a look that was drawn shows of a rich text is not as that says, or
    /// is the plain text beside it.
    RichText(RichTextFault),

    // ---- embedded files (7.11.4) -------------------------------------------
    /// An embedded file's bytes are not the ones its stream states the checksum
    /// of (`/Params /CheckSum`, the MD5 Table 45 asks for): the file was damaged
    /// or changed since, or what is stated is no checksum of it. The bytes are
    /// handed over all the same.
    ///
    /// Remedy: hold the file to a copy of where it came from. To state what it
    /// is now, embed it again with `DocumentEditor::replace_attached_file`.
    EmbeddedFileChecksum,
    /// An embedded file is longer or shorter than its stream says
    /// (`/Params /Size`, Table 45). The bytes there are are the file.
    ///
    /// Remedy: hold the file to a copy of where it came from. To state what it
    /// is now, embed it again with `DocumentEditor::replace_attached_file`.
    EmbeddedFileSize,

    // ---- the widths of a composite font (9.7.4.3) ----------------------------
    /// The `/W` or the `/W2` of a font has more numbers, with those of the lists that
    /// it names as often as it does, than an array has ([`crate::limits::MAX_ARRAY_LEN`]),
    /// and those from there on were not read.
    ///
    /// Remedy: have the program that made the document write the widths again.
    /// The glyphs past those that were read stand at the font's default width.
    FontWidthsTruncated,
}

/// What kind of token made a type 4 function's program unreadable
/// ([`WarningKind::CalculatorTokenRefused`]), by 7.10.5.1's subset.
///
/// What the maker of a document is told, one of whose colours a program works out that does not
/// read:
///
/// ```
/// # use tinker_pdf_cos::{CalculatorToken, CosDocument, DocumentBuilder, WarningKind};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let document = CosDocument::open(builder.finish())?;
/// # let word = document.intern(b"min");
/// # document.warn(WarningKind::CalculatorTokenRefused(CalculatorToken::Operator, word));
/// let mut told = Vec::new();
/// for warning in document.warnings() {
///     if let WarningKind::CalculatorTokenRefused(token, word) = warning.kind {
///         let word = document.name_bytes(word).ok_or("a name of another document")?;
///         told.push(format!("{} {}", token.as_str(), String::from_utf8_lossy(&word)));
///     }
/// }
/// assert_eq!(told, ["operator min"]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CalculatorToken {
    /// An executable name Table 42 does not list — `min`, `def`, a
    /// misspelled operator, or a word such as `inf` that PostScript reads as
    /// a name rather than a number.
    Operator,
    /// A literal name, `/x`, or an immediately evaluated one, `//x`.
    Name,
    /// A string: `( … )`, a hexadecimal `< … >` or a base-85 `<~ … ~>`.
    String,
    /// An array or a dictionary: `[ … ]` or `<< … >>`.
    Composite,
    /// A brace that pairs with no other.
    Procedure,
    /// A program past the calculator's bounds: more procedures nested, or
    /// more tokens, than it reads.
    Bound,
}

impl CalculatorToken {
    /// A short stable identifier.
    pub fn as_str(self) -> &'static str {
        match self {
            CalculatorToken::Operator => "operator",
            CalculatorToken::Name => "name",
            CalculatorToken::String => "string",
            CalculatorToken::Composite => "composite",
            CalculatorToken::Procedure => "procedure",
            CalculatorToken::Bound => "bound",
        }
    }
}

/// Which instance of an embedded multiple-master program a font was drawn
/// at ([`WarningKind::MultipleMasterInstance`]).
///
/// ```
/// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, MultipleMasterInstance, WarningKind};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let document = CosDocument::open(builder.finish())?;
/// # let drawn = MultipleMasterInstance::DefaultNoCoordinates;
/// # document.warn(WarningKind::MultipleMasterInstance(drawn));
/// // Whether a font was drawn as heavy and as wide as its document asks for.
/// let drawn = document.warnings().into_iter().find_map(|warning| match warning.kind {
///     WarningKind::MultipleMasterInstance(instance) => Some(instance),
///     _ => None,
/// });
/// let drawn: MultipleMasterInstance = drawn.ok_or("no such font")?;
/// assert_ne!(drawn, MultipleMasterInstance::Design);
/// assert_eq!(drawn.as_str(), "default-no-coordinates");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MultipleMasterInstance {
    /// The design coordinates the font's `/BaseFont` carries, by the
    /// convention 9.6.2.3 cites.
    Design,
    /// Those coordinates, one or more past its axis's `/BlendDesignMap` and
    /// taken at the map's end.
    Clamped,
    /// The program's default instance, its `/WeightVector`: the font's
    /// dictionary is `/Type1`, which names no instance.
    DefaultType1Font,
    /// The default: the font's `/BaseFont` carries no design coordinates.
    DefaultNoCoordinates,
    /// The default: the font's `/BaseFont` carries another number of design
    /// coordinates than the program has axes.
    DefaultAxisCount,
    /// The default: the program's blend design is not one this engine
    /// instances.
    DefaultBlendDesign,
}

impl MultipleMasterInstance {
    /// A short stable identifier.
    pub fn as_str(self) -> &'static str {
        match self {
            MultipleMasterInstance::Design => "design",
            MultipleMasterInstance::Clamped => "clamped",
            MultipleMasterInstance::DefaultType1Font => "default-type1-font",
            MultipleMasterInstance::DefaultNoCoordinates => "default-no-coordinates",
            MultipleMasterInstance::DefaultAxisCount => "default-axis-count",
            MultipleMasterInstance::DefaultBlendDesign => "default-blend-design",
        }
    }
}

/// A descriptor key as the descriptor spells it, without its slash.
fn key_name(key: ProgramKey) -> &'static str {
    match key {
        ProgramKey::FontFile => "FontFile",
        ProgramKey::FontFile2 => "FontFile2",
        ProgramKey::FontFile3 => "FontFile3",
    }
}

impl WarningKind {
    /// Whether it says that a file was read otherwise than as it is written: its
    /// syntax, its cross-reference and its trailer, where an object is or how far a
    /// stream's data goes ([`crate::CosDocument::first_repair`]).
    ///
    /// What the data of a stream decodes to, what the objects mean, a limit of this
    /// build and how much of a file was fetched to read it are none of that.
    #[must_use]
    pub fn is_a_repair(self) -> bool {
        match self {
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
            | WarningKind::StreamKeywordBadEol
            | WarningKind::StreamWithoutDict
            | WarningKind::StreamLengthMissing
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
            | WarningKind::HeaderNotAtStart
            | WarningKind::HeaderMissing
            | WarningKind::StartxrefMissing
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
            | WarningKind::ObjectCycle
            | WarningKind::LoadDepthCapHit
            | WarningKind::ResolveDepthCapHit
            | WarningKind::ObjStmNotAStream
            | WarningKind::ObjStmHeaderBad
            | WarningKind::ObjStmPairsTruncated
            | WarningKind::ObjStmEntryOutOfRange
            | WarningKind::ObjStmIndexMismatch
            | WarningKind::ObjStmEntryIsStream
            | WarningKind::StreamLengthRecovered { .. }
            | WarningKind::StreamEndstreamMissing
            | WarningKind::StreamLengthNotAnInteger
            | WarningKind::TrailerSynthesized
            | WarningKind::RootSynthesized
            | WarningKind::RootMissing
            | WarningKind::DocumentRescanned => true,

            WarningKind::SecurityHandler(_)
            | WarningKind::PageTreeCycle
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
            | WarningKind::LinearizedLengthMismatch
            | WarningKind::LinearizedParametersUnusable
            | WarningKind::LinearizedHintsUnusable
            | WarningKind::LinearizedPageHintRejected
            | WarningKind::WholeFileFetched
            | WarningKind::FieldCharacterUnrepresentable { .. }
            | WarningKind::RichText(_)
            | WarningKind::EmbeddedFileChecksum
            | WarningKind::EmbeddedFileSize
            | WarningKind::FontWidthsTruncated => false,
        }
    }

    /// A short stable identifier, suitable for a debug dump or a test name.
    pub fn as_str(self) -> &'static str {
        match self {
            WarningKind::SecurityHandler(_) => "security-handler",
            WarningKind::PageTreeCycle => "page-tree-cycle",
            WarningKind::PageTreeTruncated => "page-tree-truncated",
            WarningKind::MediaBoxMissing => "media-box-missing",
            WarningKind::PageCountMismatch => "page-count-mismatch",
            WarningKind::ContentTruncated => "content-truncated",
            WarningKind::TreeCycle => "tree-cycle",
            WarningKind::TreeTruncated => "tree-truncated",
            WarningKind::TreeOddEntries => "tree-odd-entries",
            WarningKind::OutlineCycle => "outline-cycle",
            WarningKind::OutlineTruncated => "outline-truncated",
            WarningKind::PageLabelsTruncated => "page-labels-truncated",
            WarningKind::ArticleBroken => "article-broken",
            WarningKind::BeadUnplaced => "bead-unplaced",
            WarningKind::PortfolioBroken => "portfolio-broken",
            WarningKind::FieldTreeTruncated => "field-tree-truncated",
            WarningKind::ActionCycle => "action-cycle",
            WarningKind::ActionsTruncated => "actions-truncated",
            WarningKind::UnterminatedString => "unterminated-string",
            WarningKind::UnterminatedHexString => "unterminated-hex-string",
            WarningKind::NonHexInHexString => "non-hex-in-hex-string",
            WarningKind::BadNameEscape => "bad-name-escape",
            WarningKind::NameTruncated => "name-truncated",
            WarningKind::IntOverflowClamped => "int-overflow-clamped",
            WarningKind::RealOverflowClamped => "real-overflow-clamped",
            WarningKind::DoubledSign => "doubled-sign",
            WarningKind::ExponentNumber => "exponent-number",
            WarningKind::MalformedNumberPrefix => "malformed-number-prefix",
            WarningKind::StreamKeywordBadEol => "stream-keyword-bad-eol",
            WarningKind::StreamWithoutDict => "stream-without-dict",
            WarningKind::StreamLengthMissing => "stream-length-missing",
            WarningKind::DepthCapHit => "depth-cap-hit",
            WarningKind::ArrayCapHit => "array-cap-hit",
            WarningKind::DictCapHit => "dict-cap-hit",
            WarningKind::UnterminatedArray => "unterminated-array",
            WarningKind::UnterminatedDict => "unterminated-dict",
            WarningKind::MismatchedClose => "mismatched-close",
            WarningKind::DictKeyNotName => "dict-key-not-name",
            WarningKind::MissingDictValue => "missing-dict-value",
            WarningKind::DuplicateDictKey => "duplicate-dict-key",
            WarningKind::UnexpectedKeyword => "unexpected-keyword",
            WarningKind::UnexpectedToken => "unexpected-token",
            WarningKind::MissingEndobj => "missing-endobj",
            WarningKind::WarningCapReached => "warning-cap-reached",
            WarningKind::HeaderNotAtStart => "header-not-at-start",
            WarningKind::HeaderMissing => "header-missing",
            WarningKind::StartxrefMissing => "startxref-missing",
            WarningKind::StartxrefUnusable => "startxref-unusable",
            WarningKind::XrefUnreadable => "xref-unreadable",
            WarningKind::XrefSubsectionMalformed => "xref-subsection-malformed",
            WarningKind::XrefEntryMalformed => "xref-entry-malformed",
            WarningKind::XrefTrailerMissing => "xref-trailer-missing",
            WarningKind::XrefStreamWidthsBad => "xref-stream-widths-bad",
            WarningKind::XrefStreamIndexBad => "xref-stream-index-bad",
            WarningKind::XrefStreamTruncated => "xref-stream-truncated",
            WarningKind::XrefStreamUnknownType => "xref-stream-unknown-type",
            WarningKind::XrefPrevCycle => "xref-prev-cycle",
            WarningKind::XrefPrevBad => "xref-prev-bad",
            WarningKind::XrefChainCapHit => "xref-chain-cap-hit",
            WarningKind::HybridXrefStmUnreadable => "hybrid-xrefstm-unreadable",
            WarningKind::ObjectHeaderMismatch => "object-header-mismatch",
            WarningKind::ObjectRepaired => "object-repaired",
            WarningKind::ObjectMissing => "object-missing",
            WarningKind::ObjectCycle => "object-cycle",
            WarningKind::LoadDepthCapHit => "load-depth-cap-hit",
            WarningKind::ResolveDepthCapHit => "resolve-depth-cap-hit",
            WarningKind::ObjStmNotAStream => "objstm-not-a-stream",
            WarningKind::ObjStmHeaderBad => "objstm-header-bad",
            WarningKind::ObjStmPairsTruncated => "objstm-pairs-truncated",
            WarningKind::ObjStmEntryOutOfRange => "objstm-entry-out-of-range",
            WarningKind::ObjStmIndexMismatch => "objstm-index-mismatch",
            WarningKind::ObjStmEntryIsStream => "objstm-entry-is-stream",
            WarningKind::StreamLengthRecovered { .. } => "stream-length-recovered",
            WarningKind::StreamEndstreamMissing => "stream-endstream-missing",
            WarningKind::StreamLengthNotAnInteger => "stream-length-not-an-integer",
            WarningKind::FilterUnknown => "filter-unknown",
            WarningKind::FilterParamsBad => "filter-params-bad",
            WarningKind::ImageCodecNotDecoded => "image-codec-not-decoded",
            WarningKind::Filter(_) => "filter",
            WarningKind::CMap(w) => w.as_str(),
            WarningKind::PredefinedCMapUnknown(_) => "predefined-cmap-unknown",
            WarningKind::PredefinedCMapApproximate(_) => "predefined-cmap-approximate",
            WarningKind::MultipleMasterInstance(_) => "multiple-master-instance",
            WarningKind::Type42Program(_) => "type42-program",
            WarningKind::CalculatorTokenRefused(..) => "calculator-token-refused",
            WarningKind::TrailerSynthesized => "trailer-synthesized",
            WarningKind::RootSynthesized => "root-synthesized",
            WarningKind::RootMissing => "root-missing",
            WarningKind::DocumentRescanned => "document-rescanned",
            WarningKind::LinearizedLengthMismatch => "linearized-length-mismatch",
            WarningKind::LinearizedParametersUnusable => "linearized-parameters-unusable",
            WarningKind::LinearizedHintsUnusable => "linearized-hints-unusable",
            WarningKind::LinearizedPageHintRejected => "linearized-page-hint-rejected",
            WarningKind::WholeFileFetched => "whole-file-fetched",
            WarningKind::FieldCharacterUnrepresentable { .. } => "field-character-unrepresentable",
            WarningKind::RichText(_) => "rich-text",
            WarningKind::EmbeddedFileChecksum => "embedded-file-checksum",
            WarningKind::EmbeddedFileSize => "embedded-file-size",
            WarningKind::FontWidthsTruncated => "font-widths-truncated",
        }
    }
}

impl fmt::Display for WarningKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WarningKind::StreamLengthRecovered {
                declared: Some(declared),
                actual,
            } => write!(
                f,
                "stream-length-recovered (declared {declared}, actual {actual})"
            ),
            WarningKind::StreamLengthRecovered {
                declared: None,
                actual,
            } => write!(f, "stream-length-recovered (undeclared, actual {actual})"),
            WarningKind::Filter(w) => write!(f, "filter: {w}"),
            WarningKind::CMap(w) => write!(f, "cmap: {w}"),
            // The name is an id against the document's own table, so this
            // side can only print the id. `CosDocument::name_bytes` turns it
            // back into the CMap's name, which is what a caller reporting
            // this to a user has to do.
            WarningKind::PredefinedCMapUnknown(n) => {
                write!(f, "predefined-cmap-unknown (name #{})", n.id())
            }
            WarningKind::PredefinedCMapApproximate(n) => {
                write!(f, "predefined-cmap-approximate (name #{})", n.id())
            }
            WarningKind::MultipleMasterInstance(instance) => {
                write!(f, "multiple-master-instance ({})", instance.as_str())
            }
            WarningKind::Type42Program(key) => {
                write!(f, "type42-program ({})", key_name(*key))
            }
            // The token is an id against the document's own table, as a
            // CMap's name is above.
            WarningKind::CalculatorTokenRefused(token, n) => write!(
                f,
                "calculator-token-refused ({}, name #{})",
                token.as_str(),
                n.id()
            ),
            WarningKind::SecurityHandler(n) => write!(f, "security-handler: {n:?}"),
            WarningKind::FieldCharacterUnrepresentable { character } => write!(
                f,
                "field-character-unrepresentable (U+{:04X})",
                u32::from(*character)
            ),
            WarningKind::RichText(fault) => match fault {
                RichTextFault::NotXml => f.write_str("rich-text (read as HTML)"),
                RichTextFault::Styles(count) => {
                    write!(f, "rich-text ({count} declarations not honoured)")
                }
                RichTextFault::Pictures(count) => {
                    write!(f, "rich-text ({count} pictures not shown)")
                }
                RichTextFault::Empty => f.write_str("rich-text (no text in it, plain text drawn)"),
                RichTextFault::Unread => f.write_str("rich-text (not read, plain text drawn)"),
                RichTextFault::Unset => f.write_str("rich-text (not set, plain text drawn)"),
                RichTextFault::Undrawn(character) => write!(
                    f,
                    "rich-text (no font for U+{:04X}, plain text drawn)",
                    u32::from(*character)
                ),
            },
            other => f.write_str(other.as_str()),
        }
    }
}

/// What a parse read: the steps of this crate's parser that MS-01's tally
/// counts (`docs/design/resource-exhaustion.md`, "The counters").
///
/// Plain integers, added where the step is taken, because a parse is handed
/// its sink by `&mut` and a lock a token would be the cost of counting. A
/// counted door adds them to its operation's [`Work`] once, at its end.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ParseSteps {
    /// [`crate::work::Stats::tokens_lexed`].
    pub(crate) tokens: u64,
    /// [`crate::work::Stats::xref_entries_read`].
    pub(crate) entries: u64,
    /// [`crate::work::Stats::objects_parsed`].
    pub(crate) objects: u64,
    /// [`crate::work::Stats::bytes_scanned`].
    pub(crate) scanned: u64,
}

impl ParseSteps {
    /// Both, summed.
    pub(crate) fn add(&mut self, other: ParseSteps) {
        self.tokens = self.tokens.saturating_add(other.tokens);
        self.entries = self.entries.saturating_add(other.entries);
        self.objects = self.objects.saturating_add(other.objects);
        self.scanned = self.scanned.saturating_add(other.scanned);
    }

    /// Adds these steps to `work`.
    pub(crate) fn tally(&self, work: &Work) {
        work.add(Counter::TokensLexed, self.tokens);
        work.add(Counter::XrefEntriesRead, self.entries);
        work.add(Counter::ObjectsParsed, self.objects);
        work.add(Counter::BytesScanned, self.scanned);
    }
}

/// A bounded collector of [`Warning`]s with an optional current object.
///
/// The sink retains at most as many entries as its limits say,
/// [`crate::limits::MAX_WARNINGS`] where nobody set them. When it fills,
/// the final retained entry is [`WarningKind::WarningCapReached`] and every
/// later warning is counted in [`WarningSink::dropped`] and discarded.
///
/// It is the parse path's one context, so it also carries what the parse
/// read, [`ParseSteps`]: a counted door hands those steps to its operation's
/// tally, and every other caller drops them with the sink. And it carries what the
/// parse is held to, the limits of the document that is read.
#[derive(Clone, Debug, Default)]
pub struct WarningSink {
    limits: ObjectLimits,
    warnings: Vec<Warning>,
    context: Option<ObjRef>,
    dropped: u64,
    capped: bool,
    steps: ParseSteps,
    /// The runs of `warnings` that are of something kept, apart and in order:
    /// nobody reads it again, so nobody warns of it again, and they stand
    /// whatever comes of the read they were met in.
    settled: Vec<Range<usize>>,
}

/// Where a [`WarningSink`] stood, for what is said after it to be settled or
/// taken back: by default, before anything was.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Mark {
    at: usize,
    dropped: u64,
    capped: bool,
}

impl WarningSink {
    /// An empty sink with no current object, for a reading under the default limits.
    pub fn new() -> WarningSink {
        WarningSink::default()
    }

    /// An empty sink for a reading of what is held to `limits`.
    pub(crate) fn under(limits: &ObjectLimits) -> WarningSink {
        WarningSink {
            limits: *limits,
            ..WarningSink::default()
        }
    }

    /// An empty sink for a part of this one's reading, under the same limits.
    pub(crate) fn apart(&self) -> WarningSink {
        WarningSink::under(&self.limits)
    }

    /// What the reading is held to.
    pub(crate) fn limits(&self) -> &ObjectLimits {
        &self.limits
    }

    /// Records `kind` at `offset`, attributed to the current object.
    pub fn warn(&mut self, offset: u64, kind: WarningKind) {
        let object = self.context;
        self.push(Warning {
            offset,
            object,
            kind,
        });
    }

    /// Records `kind` at `offset`, attributed to `object` regardless of the
    /// current object.
    pub fn warn_at(&mut self, offset: u64, object: Option<ObjRef>, kind: WarningKind) {
        self.push(Warning {
            offset,
            object,
            kind,
        });
    }

    /// Records an already-built warning, applying the cap.
    pub fn push(&mut self, warning: Warning) {
        if self.warnings.len() + 1 < self.limits.max_warnings {
            self.warnings.push(warning);
        } else if !self.capped {
            self.capped = true;
            self.dropped += 1;
            self.warnings.push(Warning {
                kind: WarningKind::WarningCapReached,
                ..warning
            });
        } else {
            self.dropped += 1;
        }
    }

    /// Appends warnings produced elsewhere, applying the cap to each.
    pub fn extend<I: IntoIterator<Item = Warning>>(&mut self, warnings: I) {
        for w in warnings {
            self.push(w);
        }
    }

    /// The object later warnings are attributed to.
    pub fn context(&self) -> Option<ObjRef> {
        self.context
    }

    /// Sets the object later warnings are attributed to, returning the
    /// previous one so callers can restore it.
    pub fn set_context(&mut self, object: Option<ObjRef>) -> Option<ObjRef> {
        core::mem::replace(&mut self.context, object)
    }

    /// The retained warnings, oldest first.
    pub fn warnings(&self) -> &[Warning] {
        &self.warnings
    }

    /// Removes and returns the retained warnings. The cap state is unaffected:
    /// the cap bounds total production, not what any one caller drained.
    pub fn take(&mut self) -> Vec<Warning> {
        self.settled.clear();
        core::mem::take(&mut self.warnings)
    }

    /// Where the sink stands now.
    pub(crate) fn mark(&self) -> Mark {
        Mark {
            at: self.warnings.len(),
            dropped: self.dropped,
            capped: self.capped,
        }
    }

    /// Settles what was said since `mark`: what it was said of is kept.
    pub(crate) fn settle(&mut self, mark: Mark) {
        let before = self.settled.partition_point(|run| run.start < mark.at);
        self.settled.truncate(before);
        if mark.at < self.warnings.len() {
            self.settled.push(mark.at..self.warnings.len());
        }
    }

    /// Takes back what was said since `mark` but for what is settled: what it was
    /// said of is read again, and is warned of then.
    pub(crate) fn take_back(&mut self, mark: Mark) {
        let before = self.settled.partition_point(|run| run.start < mark.at);
        let runs = self.settled.split_off(before);
        let said = self.warnings.split_off(mark.at.min(self.warnings.len()));
        for run in runs {
            let from = self.warnings.len();
            let run = run.start.saturating_sub(mark.at)..run.end.saturating_sub(mark.at);
            self.warnings.extend(said.get(run).unwrap_or_default());
            self.settled.push(from..self.warnings.len());
        }
        let stays = self.warnings.get(mark.at..).unwrap_or_default();
        if !stays
            .iter()
            .any(|said| said.kind == WarningKind::WarningCapReached)
        {
            (self.capped, self.dropped) = (mark.capped, mark.dropped);
        }
    }

    /// Everything `other` holds, what it has read included, settled here where it is
    /// there.
    pub(crate) fn append(&mut self, mut other: WarningSink) {
        let at = self.warnings.len();
        let runs = core::mem::take(&mut other.settled);
        self.add_steps(other.steps);
        self.extend(other.take());
        let end = self.warnings.len();
        for run in runs {
            let run = at + run.start..end.min(at + run.end);
            if run.start < run.end {
                self.settled.push(run);
            }
        }
    }

    /// What is said of the read that this sink is of, and not of something that it
    /// met and that is kept: the same whether another read had met that before.
    pub(crate) fn unsettled(&self) -> impl Iterator<Item = &Warning> {
        let mut runs = self.settled.iter().peekable();
        self.warnings
            .iter()
            .enumerate()
            .filter_map(move |(at, said)| {
                while runs.next_if(|run| run.end <= at).is_some() {}
                let is_settled = runs.peek().is_some_and(|run| run.start <= at);
                (!is_settled).then_some(said)
            })
    }

    /// Number of retained warnings.
    pub fn len(&self) -> usize {
        self.warnings.len()
    }

    /// Whether nothing has been retained.
    pub fn is_empty(&self) -> bool {
        self.warnings.is_empty()
    }

    /// How many warnings were discarded because the cap had been reached.
    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    /// Whether the cap has been reached.
    pub fn is_capped(&self) -> bool {
        self.capped
    }

    /// One token lexed.
    pub(crate) fn lexed(&mut self) {
        self.steps.tokens = self.steps.tokens.saturating_add(1);
    }

    /// One cross-reference entry read.
    pub(crate) fn read_entry(&mut self) {
        self.steps.entries = self.steps.entries.saturating_add(1);
    }

    /// One indirect object parsed.
    pub(crate) fn parsed_object(&mut self) {
        self.steps.objects = self.steps.objects.saturating_add(1);
    }

    /// So many bytes gone over for a header that was not among the next few.
    pub(crate) fn scanned(&mut self, bytes: u64) {
        self.steps.scanned = self.steps.scanned.saturating_add(bytes);
    }

    /// The steps a parse took with a sink of its own — a probe's, a scratch
    /// one whose warnings are dropped — which are this one's work all the same.
    pub(crate) fn add_steps(&mut self, steps: ParseSteps) {
        self.steps.add(steps);
    }

    /// What the parses handed this sink have read.
    pub(crate) fn steps(&self) -> ParseSteps {
        self.steps
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limits;

    fn warning(kind: WarningKind) -> Warning {
        Warning {
            offset: 7,
            object: None,
            kind,
        }
    }

    #[test]
    fn sink_retains_in_order() {
        let mut sink = WarningSink::new();
        sink.warn(1, WarningKind::DoubledSign);
        sink.warn(2, WarningKind::ExponentNumber);
        let kinds: Vec<_> = sink.warnings().iter().map(|w| w.kind).collect();
        assert_eq!(
            kinds,
            [WarningKind::DoubledSign, WarningKind::ExponentNumber]
        );
        assert_eq!(sink.warnings()[0].offset, 1);
    }

    #[test]
    fn sink_attributes_to_context() {
        let mut sink = WarningSink::new();
        let r = ObjRef { num: 12, gen: 0 };
        assert_eq!(sink.set_context(Some(r)), None);
        sink.warn(0, WarningKind::MissingEndobj);
        sink.set_context(None);
        sink.warn(1, WarningKind::MissingEndobj);
        assert_eq!(sink.warnings()[0].object, Some(r));
        assert_eq!(sink.warnings()[1].object, None);
    }

    /// Where what `sink` holds was said, and where what is not settled of it was.
    fn said(sink: &WarningSink) -> (Vec<u64>, Vec<u64>) {
        let all = sink.warnings().iter().map(|said| said.offset);
        let unsettled = sink.unsettled().map(|said| said.offset);
        (all.collect(), unsettled.collect())
    }

    /// A read that is given up takes back what it said and nothing that it met and
    /// that is kept, however deep in it that was met.
    #[test]
    fn what_is_settled_stands_when_a_read_is_taken_back() {
        let mut sink = WarningSink::new();
        sink.warn(1, WarningKind::DoubledSign);
        let read = sink.mark();
        sink.warn(2, WarningKind::DoubledSign);
        let met = sink.mark();
        sink.warn(3, WarningKind::DoubledSign);
        let within = sink.mark();
        sink.warn(4, WarningKind::DoubledSign);
        sink.settle(within);
        assert_eq!(said(&sink), (vec![1, 2, 3, 4], vec![1, 2, 3]));
        sink.settle(met);
        sink.warn(5, WarningKind::DoubledSign);
        let last = sink.mark();
        sink.warn(6, WarningKind::DoubledSign);
        assert_eq!(said(&sink), (vec![1, 2, 3, 4, 5, 6], vec![1, 2, 5, 6]));
        sink.take_back(last);
        assert_eq!(said(&sink), (vec![1, 2, 3, 4, 5], vec![1, 2, 5]));
        sink.take_back(read);
        assert_eq!(said(&sink), (vec![1, 3, 4], vec![1]));
        sink.settle(Mark::default());
        assert_eq!(said(&sink), (vec![1, 3, 4], vec![]));
    }

    /// What is taken back counts for nothing against the cap, and a cap that was met
    /// in what stands is met.
    #[test]
    fn a_read_taken_back_gives_its_room_back() {
        let mut sink = WarningSink::new();
        let flood = |sink: &mut WarningSink| {
            for _ in 0..limits::MAX_WARNINGS + 5 {
                sink.warn(0, WarningKind::DoubledSign);
            }
        };
        flood(&mut sink);
        assert!(sink.is_capped() && sink.dropped() > 0);
        sink.take_back(Mark::default());
        assert_eq!((sink.len(), sink.dropped()), (0, 0));
        assert!(!sink.is_capped());
        sink.warn(1, WarningKind::DoubledSign);
        let met = sink.mark();
        flood(&mut sink);
        sink.settle(met);
        let dropped = sink.dropped();
        sink.take_back(Mark::default());
        assert_eq!(sink.len(), limits::MAX_WARNINGS - 1);
        assert_eq!((sink.is_capped(), sink.dropped()), (true, dropped));
    }

    /// A sink added to another is settled there where it was, and brings what it has
    /// read.
    #[test]
    fn a_sink_added_to_another_is_settled_as_it_was() {
        let mut other = WarningSink::new();
        other.lexed();
        other.warn(2, WarningKind::DoubledSign);
        let met = other.mark();
        other.warn(3, WarningKind::DoubledSign);
        other.settle(met);
        other.warn(4, WarningKind::DoubledSign);
        let mut sink = WarningSink::new();
        sink.lexed();
        sink.warn(1, WarningKind::DoubledSign);
        sink.append(other);
        assert_eq!(said(&sink), (vec![1, 2, 3, 4], vec![1, 2, 4]));
        assert_eq!(sink.steps.tokens, 2);
        sink.take_back(Mark::default());
        assert_eq!(said(&sink), (vec![3], vec![]));
    }

    #[test]
    fn sink_caps_and_warns_once() {
        let mut sink = WarningSink::new();
        for _ in 0..limits::MAX_WARNINGS + 500 {
            sink.push(warning(WarningKind::DoubledSign));
        }
        assert_eq!(sink.len(), limits::MAX_WARNINGS);
        assert_eq!(sink.dropped(), 501);
        assert!(sink.is_capped());
        let last = sink.warnings().last().copied().unwrap();
        assert_eq!(last.kind, WarningKind::WarningCapReached);
        let cap_markers = sink
            .warnings()
            .iter()
            .filter(|w| w.kind == WarningKind::WarningCapReached)
            .count();
        assert_eq!(cap_markers, 1);
    }

    #[test]
    fn display_names_the_object() {
        let w = Warning {
            offset: 42,
            object: Some(ObjRef { num: 3, gen: 1 }),
            kind: WarningKind::UnterminatedString,
        };
        assert_eq!(w.to_string(), "42: 3 1 R: unterminated-string");
    }
}
