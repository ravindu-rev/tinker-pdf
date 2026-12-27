//! A from-scratch, pure-Rust PDF engine.
//!
//! This facade is the only crate users depend on; everything below it is an
//! implementation detail that may be reshaped without notice until the API
//! freezes at 0.1.0.
//!
//! ```
//! # let mut builder = tinker_pdf::DocumentBuilder::new();
//! # builder.add_base_font(b"F", b"Helvetica");
//! # for line in ["Harbour rules", "No swimming."] {
//! #     builder.add_page(200.0, 100.0, |page| page.text(b"F", 12.0, 20.0, 40.0, line));
//! # }
//! # let bytes = builder.finish();
//! let document = tinker_pdf::Document::open(bytes)?;
//! let mut lines = vec![format!("{} pages", document.page_count())];
//! for page in document.pages() {
//!     lines.push(page.text().plain_text().trim().to_string());
//! }
//! assert_eq!(lines, ["2 pages", "Harbour rules", "No swimming."]);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! What a report of a fault has to say is which build it is of:
//!
//! ```
//! use tinker_pdf::{build_info, BuildInfo, VERSION};
//!
//! let build: BuildInfo = build_info();
//! let line = ["tinker-pdf", VERSION, "for", build.spec].join(" ");
//! assert_eq!(build.version, VERSION);
//! assert!(line.ends_with("for ISO 32000-1 (PDF 1.7)"));
//! ```
//!
//! Feature documentation: `docs/architecture.md`, and one doc per feature
//! under `docs/features/`.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

/// Runs `$body` with `$device` the device a render draws through: `$target`
/// itself, or the render controls' filter in front of it
/// ([`tinker_pdf_content::Culled`]) where `$cull` drops a class or `$black`
/// forces one black (`docs/design/render-controls.md`). At the controls'
/// defaults no filter is installed, so the render is the one it has always
/// been. Every render door draws its content through here: the page and its
/// annotations, a form, an annotation alone, a display list's replay and its
/// bands, a command stream's, and a tiling cell's.
macro_rules! through_controls {
    ($cull:expr, $black:expr, $target:expr, |$device:ident| $body:block) => {{
        let (cull, black): (tinker_pdf_content::Cull, tinker_pdf_content::Black) = ($cull, $black);
        if cull.is_none() && black.is_none() {
            let $device = $target;
            $body
        } else {
            let $device = &mut tinker_pdf_content::Culled::new($target, cull, black);
            $body
        }
    }};
}

mod accessible_html;
mod analysis;
pub mod annotate;
mod annotations;
mod annots;
mod archival;
#[cfg(any(feature = "comics", feature = "epub", feature = "xps"))]
mod arriving;
#[cfg(not(any(feature = "comics", feature = "epub", feature = "xps")))]
#[path = "arriving/none.rs"]
mod arriving;
mod artwork;
mod associated_files;
pub mod barcode;
pub mod bates;
mod bilevel;
mod book;
pub mod bookmarks;
mod cache;
pub mod cbz;
pub mod clean;
pub mod colour_glyphs;
mod command_stream;
mod compare;
pub mod content_filter;
mod copies;
mod display;
mod document_handlers;
mod document_search;
mod drawers;
mod elements;
mod embed;
#[cfg(feature = "html")]
pub mod epub;
pub mod export;
mod external;
mod fallback;
#[cfg(feature = "fb2")]
pub mod fb2;
pub mod feature_report;
mod font_metrics;
pub mod fontlist;
pub mod fonts;
pub mod form_actions;
pub mod form_batch;
pub mod form_data;
pub mod form_detect;
mod gates;
pub mod geo;
pub mod geometry;
mod glyph_match;
mod gunzip;
pub mod host_resources;
#[cfg(feature = "html")]
pub mod html;
#[cfg(feature = "html")]
mod html_box;
#[cfg(feature = "html")]
mod html_tree;
mod icc_destination;
mod images;
pub mod impose;
pub mod inspect;
mod json;
pub mod json_form;
mod judged;
mod kept;
pub mod layers;
#[cfg(feature = "html")]
pub mod layout_api;
mod layout_text;
mod limits;
mod links;
#[cfg(feature = "mail")]
mod mail;
#[cfg(feature = "markdown")]
pub mod markdown;
mod markdown_signs;
mod marks;
mod matching;
pub mod math;
pub mod mdp;
pub mod measure;
pub mod media;
mod merge;
mod minify;
#[cfg(feature = "mobi")]
pub mod mobi;
mod nested;
mod netpbm;
mod observe;
#[cfg(feature = "ocr")]
pub mod ocr;
#[cfg(feature = "ofd")]
pub mod ofd;
mod optional;
mod outline_matches;
pub mod outline_text;
mod output_intents;
pub mod overlay;
pub mod page_objects;
pub mod page_ranges;
pub mod pagination;
mod parallel;
mod patch;
mod paths;
pub mod patterns;
pub mod pdfa;
pub mod pdfua;
pub mod pdfx;
mod placing;
#[cfg(feature = "text")]
mod plain_text;
mod png_read;
pub mod portfolio;
pub mod print_marks;
mod pwg_out;
mod ramps;
pub mod reading_order;
mod recode;
pub mod recolour;
pub mod redact;
mod render_part;
mod resample;
mod resources;
pub mod review;
#[cfg(feature = "html")]
pub mod rich_text;
mod rich_words;
mod samples;
mod separations;
pub mod shaping;
mod sheets;
pub mod signature;
mod soft_proof;
mod sort;
pub mod space_audit;
pub mod spelling;
pub mod split;
mod stamps;
mod stand_ins;
pub mod standalone;
mod standard_faces;
mod stats;
pub mod structure;
pub mod structure_edit;
pub mod subset;
mod svg_out;
pub mod tables;
mod text_index;
mod text_model;
mod text_order;
pub mod three_d;
pub mod thumbnails;
pub mod toc;
mod trace_out;
pub mod transitions;
pub mod trim;
pub mod typeset;
mod typography;
mod vector;
pub mod verdict;
pub mod watermark;
mod word_boxes;
pub mod wrapper;
pub mod write;
mod writers;
pub mod xmp;
#[cfg(feature = "xps")]
pub mod xps;

use std::borrow::Cow;
use std::sync::{Arc, Mutex};

use tinker_pdf_content::{interpret, Matrix, TextDevice};
use tinker_pdf_cos::{outline as cos_outline, pages as cos_pages, settings, ReadSince, Resolve};
use tinker_pdf_filters::is_gzip;

use arriving::Inner;
use book::{BookLayout, BookOptionDefect};
use cbz::Refused;
#[cfg(any(feature = "epub", feature = "xps"))]
use cbz::Routed;
use gunzip::Unwrapping;

/// A tagged document as semantic HTML ([`Document::accessible_html`]).
pub use accessible_html::{
    AccessibleHtml, AccessibleHtmlError, AccessibleHtmlOptions, AccessibleHtmlWarning,
    MAX_ACCESSIBLE_PICTURE_BYTES,
};
/// The read surface's own projections (ruling 11), and the argument for them.
///
/// Three questions a *document* answers about itself — what fonts it carries,
/// what layers it declares, what is annotated on a page — in types this crate
/// owns rather than the internal ones. `fontlist`'s module comment argues the
/// boundary once for all three.
pub use annotations::{Annotation, AnnotationFlags, AnnotationKind};
/// Vector content placed on a page: an SVG, or a page of an opened document.
pub use artwork::Artwork;
/// Associated files (ISO 32000-2 14.13), as `Document::associated_files`,
/// `associated_files_of` and `structure_associated_files`,
/// `Page::associated_files`, `annotation_associated_files` and
/// `marked_content_associated_files`, and `StructElement::associated_files`
/// read them.
pub use associated_files::{
    AssociatedFile, MarkedContentFileList, MarkedContentFiles, MAX_ASSOCIATED_FILE_BYTES,
};
/// A document's cache budget: [`OpenOptions::cache_limits`] and
/// [`Document::with_cache_limits`].
pub use cache::CacheLimits;
/// Comic archives: what [`Document::open`] does with a `PK\x03\x04` at offset
/// zero, and what it refuses by name.
pub use cbz::{
    ArchiveRefusal, ArchiveReport, ArchiveTotal, ArchiveWarning, Container, PageDefect, PageOrigin,
};
#[cfg(feature = "comics")]
pub use cbz::{ComicInfo, ComicInfoDefect};
/// A format this engine has no reader for, made into documents by the host
/// ([`OpenOptions::handlers`]).
pub use document_handlers::DocumentHandler;
/// A document's text with its structure, headings, lists, tables and images in
/// reading order: [`Document::export`] (`docs/design/markdown-export.md`).
pub use export::{Export, ExportBlock, ExportOptions, ExportWarning};
/// Font measurement (`docs/design/font-metrics.md`): a program's advances,
/// boxes, characters, names and flags, from its bytes or, through
/// [`DocumentFont::metrics`], a document's embedded program.
pub use font_metrics::{FontFlags, FontFormat, FontMetrics, FontMetricsError};
pub use fontlist::{DocumentFont, FontProgram};
pub use fonts::{
    describe_faces, face_of_member, FaceDescription, FontProvider, FontRequest, SimpleFontProvider,
    MAX_DESCRIBED_FACES,
};
/// What a build may be made without, and what this one was: the Cargo features that are formats and
/// capabilities, behind [`OpenError::NotInThisBuild`].
pub use gates::BuildFeature;
/// A document that came in a gzip file (RFC 1952): why one did not open as what it
/// wraps, behind [`OpenError::Gzip`], and how much one open unwraps.
pub use gunzip::{GzipRefusal, MAX_GUNZIPPED_BYTES, MAX_GZIP_NESTING};
/// What a document names outside itself, asked of its host by name: the engine
/// performs no I/O ([`host_resources`]).
pub use host_resources::{HostRefusal, HostResources, HostTally, ResourceName, ResourceProvider};
/// HTML and CSS to PDF as a creation API (tier 5): with [`FromHtml`] in scope,
/// `DocumentBuilder::from_html(markup, stylesheet, page)` lays markup out
/// through the EPUB reader's cascade, layout and painter.
#[cfg(feature = "html")]
pub use html::{FromHtml, HtmlError, HtmlReport, PageBox};
#[cfg(feature = "html")]
pub use html_box::{HtmlBox, HtmlBoxError, LaidElement, LaidHtml, PlacedElement};
#[cfg(feature = "html")]
pub use html_tree::{HtmlNode, HtmlTree, HtmlTreeError};
/// What a validator did not get to, of a verdict that stopped before the end of a document, and how
/// far one goes.
pub use judged::{Unreached, UnreachedPart, MAX_JUDGED_MULTIPLE};
pub use layers::{LayerConfiguration, LayerNode, LayerTree, OptionalGroup};
/// The encodings layout text is written in ([`TextEncoding`]): the Encoding
/// Standard's single-byte and multi-byte encodings, by name, re-exported so a
/// caller can name what it asks for (ruling 11).
pub use layout_text::TextEncoding;
/// Layout-preserving plain text, behind [`Page::layout_text`]: the page as a
/// grid of fixed-width cells, or the content stream's order, its rows ended
/// and a document's pages broken by [`Document::layout_text`] as the options
/// ask (`docs/design/layout-text.md`).
pub use layout_text::{
    LayoutMode, LayoutOptions, LayoutText, LayoutWarning, LineEnding, PageBreak,
};
/// What a document is held to while it is open ([`OpenOptions::limits`]): every cap a host may
/// set for one document, in the groups it is set in, and why one was refused.
pub use limits::{
    ArchiveLimits, ArtworkLimits, ColourLimits, ContentLimits, DocumentLimits, DrawingLimits,
    FormatLimits, ImageLimits, LimitRefusal, ModelLimits, ObjectLimits, ReadingLimits,
    ScriptLimits, SearchLimits,
};
/// Links a page's text writes — URLs and e-mail addresses — behind
/// [`Page::detected_links`], and [`create_links`], which writes them as link
/// annotations through a [`DocumentEditor`].
pub use links::{create_links, DetectedLink, DetectedLinkKind, LinkOutcome};
/// A page's formulas, stated in its structure tree or read from what it
/// draws, behind [`Page::math`] (`docs/design/math-extraction.md`).
pub use math::{
    MathElement, MathOptions, MathSource, MathWarning, MathZone, MAX_MATH_DEPTH, MAX_MATH_GLYPHS,
};
pub use mdp::{Change, Modification, Modifications, Touched};
/// What a document's glyphs read as by their outlines, by font, behind
/// [`Document::outline_matches`], and [`write_matched_to_unicode`], which has
/// the fonts state it through a [`DocumentEditor`].
pub use outline_matches::{
    write_matched_to_unicode, CorrectionOutcome, MatchedFont, OutlineMatches,
};
/// Output intents, the catalog's and (PDF 2.0) a page's: what
/// `Document::output_intents` and `Page::output_intents` hand back.
///
/// `ProfileReference` and `MixingHints`, with its `Solidity` and its `DotGain`, are what
/// PDF 2.0 has one say of a profile elsewhere and of its inks, read and written
/// ([`NewOutputIntent::by_reference`], [`NewOutputIntent::mixing`]); an ink's spectral data
/// is a `SpectralData` where it is read and a `NewSpectralData` where it is written.
pub use output_intents::{OutputIntent, SpectralData, MAX_OUTPUT_INTENT_BYTES};
/// PDF/A conformance (ISO 19005), behind [`Document::validate_pdfa`].
pub use pdfa::{
    Clause, ConformanceFinding, Coverage as PdfACoverage, FindingKind, Flavour, Level, Part,
    RuleGroup as PdfARuleGroup, StagedRule, Verdict as PdfAVerdict, STAGED as PDFA_STAGED,
};
/// PDF/UA conformance (ISO 14289), behind [`Document::validate_pdfua`]: the
/// same findings, and the clauses this build abstains on, by name.
pub use pdfua::{
    Abstention as PdfUaAbstention, AbstentionClass as PdfUaAbstentionClass,
    Coverage as PdfUaCoverage, UaGap as PdfUaGap, UaPart as PdfUaPart, Verdict as PdfUaVerdict,
    STAGED as PDFUA_STAGED, UNDECIDABLE as PDFUA_UNDECIDABLE,
};
/// PDF/X conformance (ISO 15930), behind [`Document::validate_pdfx`]: the
/// 2003 levels' rules as the CGATS application notes restate them, and every
/// clause of the claimed level this build did not read, by name.
pub use pdfx::{
    Abstention as PdfXAbstention, AbstentionClass as PdfXAbstentionClass, Coverage as PdfXCoverage,
    Verdict as PdfXVerdict, XClaim as PdfXClaim, XFlavour as PdfXFlavour, XGap as PdfXGap,
    STAGED as PDFX_STAGED, UNREAD as PDFX_UNREAD,
};
/// Reading order, named — the stream's, the tree's, and one inferred from
/// geometry and labelled as such: [`Page::text_in`], [`Page::inferred_order`]
/// (`docs/design/reading-order.md`).
pub use reading_order::{
    DeclineReason, InferenceOptions, InferenceWarning, InferredBlock, InferredOrder, InferredPages,
    OrderedText, PageRegions, ReadingOrder, Region, RegionItem, RegionRole, Role,
};
/// Digital signatures, read (12.8), behind [`Document::signatures`].
pub use signature::{
    Anchor, Coverage, CoverageDefect, SecurityStore, SecurityStoreWarning, Signature,
    SignatureWarning, SubFilter, ValidationEntry,
};
/// Drawing on the pages of an opened document with everything a new page is
/// drawn with.
pub use stamps::Stamps;
/// One-file documents that are not PDFs: what [`Document::open`] does with a
/// standalone SVG, a bare image and a loose XHTML file (tier 5).
pub use standalone::Standalone;
/// Tagged PDF: the logical structure tree, and the reading-order view over it
/// (14.7, 14.8).
pub use structure::{
    NamespaceAttributes, StructElement, StructKid, StructureTree, StructureWarning, StructuredNode,
    StructuredText, TextSource,
};
/// Font subsetting on rewrite (9.6.4, 9.9).
pub use subset::{SubsetReport, Subsetted, Type3Subsetted, Untouched, UntouchedReason};
/// Tables, stated in the structure tree and inferred from what a page draws:
/// [`Page::tables`], [`Page::stated_tables`], [`Page::inferred_tables`] and the
/// rules [`Page::table_rules`] reads; a document's, joined across its pages:
/// [`Document::tables`]; the formats a table is written out in, and the writer
/// of a document's (`docs/design/table-reconstruction.md`).
pub use tables::{
    DocumentTable, DocumentTables, HeaderEvidence, InferredCell, InferredTable, InferredTables,
    NestedTable, PageTables, StatedCell, StatedTable, TableEvidence, TableFormat, TableGrid,
    TableOptions, TablePage, TablePart, TableRule, TableRules, TableSource, TableWarning,
    TableWriter, TABLE_FORMAT_VERSION,
};
/// The richer structured-text model: a page's text and the vector graphics
/// it paints, as blocks of their own, behind [`Page::text_model`], and a
/// range of pages as one value behind [`Document::text_model`], with the
/// walker that visits it (`docs/design/structured-text.md`).
pub use text_model::{
    ModelOptions, ModelPage, ModelWarning, TextModel, TextSpan, TextWalker, VectorBlock,
    VectorFlags, Walk, MAX_VECTOR_BLOCKS,
};
/// Templates of named regions, read from each page of a family of documents
/// that put their values in the same places: [`Template::apply`]
/// (`docs/features/content-and-text.md`, "Templates").
pub use text_order::{Template, TemplateValue, TemplateValues, TemplateWarning};
/// How [`Page::text_with`] reads a page: a line in logical order by default,
/// or the content stream's own order (ruling 14), and the extraction options
/// (`docs/design/extraction-options.md`).
pub use text_order::{TextClip, TextOptions, TextRect};
/// Which box a character of [`Page::text_with`] is reported with
/// ([`TextOptions::boxes`]).
pub use tinker_pdf_content::CharBoxes;
/// How each character of a page's text was drawn and what it reads as
/// ([`TextChar::flags`], `docs/design/structured-text.md`): re-exported so a
/// caller can name what it is handed (ruling 11).
pub use tinker_pdf_content::CharFlags;
/// A page's text in a search's fold, as [`TextPage::folded_lines`] hands it
/// over: re-exported so a caller can name what it is handed (ruling 11).
pub use tinker_pdf_content::FoldedLine;
/// An image a page draws as a block of its structured text, as
/// [`Page::image_blocks`] hands it to [`TextWriter::page_with_images`]:
/// re-exported so a caller can name what it is handed (ruling 11).
pub use tinker_pdf_content::ImageBlock;
/// How a [`TextWriter`] writes a page: spans kept unmerged, one per
/// text-showing operator (`docs/design/extraction-options.md`, option 11),
/// and image blocks kept (option 10).
pub use tinker_pdf_content::WriterOptions;
pub use tinker_pdf_content::{
    Alignment, HyphenCounts, MarkedProps, PlainText, PlainTextOptions, Quad, SearchOptions,
    TextBlock, TextChar, TextLine, TextPage, TextWarning, TextWord, Unmapped, WritingMode,
};
/// Search patterns: [`SearchPattern::parse`] reads the documented
/// linear-time syntax into its tree and compiles it, or names the byte a
/// pattern is malformed at, under the caps on its length, its nesting, its
/// counts and its program's states, and [`SearchPattern::matches`] finds its
/// hits in a line in one pass, and [`TextPage::search_pattern`] on a page
/// under the search options (`docs/design/regex-search.md`). The tree's
/// types are re-exported so a caller can name what [`SearchPattern::syntax`]
/// hands it (ruling 11).
pub use tinker_pdf_content::{
    Assertion, ClassMember, PatternError, PatternErrorKind, SearchPattern, Shorthand, Syntax,
    MAX_PATTERN_BYTES, MAX_PATTERN_NESTING, MAX_PATTERN_REPETITION, MAX_PATTERN_STATES,
};
/// Word boxes — a page's words in the frame of a render, and the formats
/// that write them — behind [`Page::word_boxes`] and [`Document::word_boxes`].
pub use tinker_pdf_content::{
    LineDirection, WordBlock, WordBox, WordBoxes, WordLine, WordPage, WordParagraph, TSV_HEADER,
};
/// Structured text serialisation — JSON, XML and HTML with fonts, sizes and
/// boxes — behind [`Page::text_frame`] and [`TextPage::serialize`].
pub use tinker_pdf_content::{PageFrame, TextFormat, TextWriter, TEXT_FORMAT_VERSION};
/// Selection between two points on a page's text: [`TextPage::hit`],
/// [`TextPage::select`] and [`TextPage::select_between`], snapped to
/// characters, words or lines, boxed a quad a run along each line, and
/// copied by [`TextPage::selection_text`] and [`TextPage::rectangle_text`]
/// (`docs/design/selection.md`). Re-exported so a caller can name what they
/// take and hand back (ruling 11).
pub use tinker_pdf_content::{Selection, SelectionQuad, Snap, TextPosition};
/// The caps on [`Page::layout_text`]'s grid: a gap that would carry a row or a
/// page past them is written as one space or one blank line
/// ([`LayoutWarning::Compressed`]).
pub use tinker_pdf_content::{MAX_LAYOUT_COLUMNS, MAX_LAYOUT_ROWS};
/// The character collection a composite font's descendant names (9.7.3), as
/// [`FontRequest::character_collection`] carries it to a [`FontProvider`].
/// Re-exported for [`FontKind`]'s reason: a caller names what it is handed.
pub use tinker_pdf_cos::CharacterCollection;
/// The strict validator's verdict (ruling 13), behind [`Document::validate`].
///
/// `kind_counts`, `category_counts` and `tier_counts` are how a report says *which*
/// rules a file broke, and in which part of it, without carrying every instance of
/// them.
pub use tinker_pdf_cos::{
    category_counts, kind_counts, tier_counts, Defect, DefectCategory, DefectKind, Tier,
};
pub use tinker_pdf_cos::{
    Action, Attachment, AuthError, AuthLevel, CalculatorToken, Date, DestKind, Destination,
    DocumentScript, EncryptionCipher, EncryptionReport, Field, FieldKind, FieldScripts, FieldValue,
    FileKeyError, LadderLevel, Link, Metadata, MultipleMasterInstance, OpenedBy, OutlineItem,
    OutlineStyle, PasswordEncoding, RepairError, Script, ScriptSummary, Trapped, Warning,
    WarningKind,
};
pub use tinker_pdf_cos::{
    BlendMode, CieSpace, CjkFont, CjkFontError, ColourGlyph, DeviceSpace, ExtGState, FormXObject,
    Function, Glyph, GlyphReading, MaskKind, PieceText, PlacedGlyph, Shading, ShadingPattern,
    StateMask, StatedGlyphs, TextPiece, TilingPattern, TilingType, TransparencyGroup,
};
/// Streaming open: where a document's bytes come from when they are not all
/// in hand (`docs/design/streaming-open.md`).
///
/// [`ByteSource`] is the seam a host implements to supply ranges — a mapping,
/// a file handle, an HTTP server answering range requests. It is on this
/// facade rather than left in the crate underneath because ruling 11 makes
/// this the only public surface: a host that cannot name the trait cannot
/// implement it. [`SliceSource`] is the degenerate case every existing caller
/// already uses without knowing it, which is why [`Document::open`] keeps its
/// exact signature.
pub use tinker_pdf_cos::{
    ByteSource, CountingSource, ShreddedSource, SliceSource, SourceMiss, CHUNK_SIZE,
};
pub use tinker_pdf_cos::{DotGain, MixingHints, NewSpectralData, ProfileReference, Solidity};
/// 9.6/9.7's font families and 9.9's `/FontFile*` keys, as [`Document::fonts`]
/// reports them.
///
/// Re-exported rather than twinned: both are `Copy` enums over a closed table
/// in the specification, so a facade copy would be a second enum to keep in
/// step and a `match` that stops being exhaustive without saying so. Ruling 11
/// asks that a caller be able to *name* what it is handed, and a re-export is
/// that.
pub use tinker_pdf_cos::{FontKind, ProgramKey};
/// What [`Document::revision_changes`] finds, and why it and its neighbours
/// may refuse.
pub use tinker_pdf_cos::{ObjectChange, ObjectChangeKind, RevisionChanges, RevisionError};
/// What a book's style sheets are bounded by, as [`epub::Limits`] has it.
#[cfg(feature = "html")]
pub use tinker_pdf_css::Limits as CssLimits;
pub use tinker_pdf_filters::GzipError;
/// Why a face at an instance of its axes was not made of a variable one, as an
/// [`epub::typeface::InstanceError`] says it.
pub use tinker_pdf_font::{
    cff2::{Cff2Error, Cff2Index},
    variation::VariationError,
};
/// What laying a book's boxes out is bounded by, as [`epub::Limits`] has it,
/// and what it tolerates, as a report's [`cbz::ArchiveWarning`]s say it.
#[cfg(feature = "html")]
pub use tinker_pdf_layout::{Limits as BoxLayoutLimits, Warning as BoxLayoutWarning};
/// What reading a drawing in SVG tolerates and what it refuses one for: what a
/// report's [`cbz::ArchiveWarning`]s say of a book's drawings and of one opened
/// by itself.
#[cfg(feature = "svg")]
pub use tinker_pdf_svg::{
    Limits as SvgLimits, Refusal as SvgReadRefusal, Warning as SvgReadWarning,
};
pub use tinker_pdf_xml::encoding::{MultiByte, SingleByte};
/// What reading a document's XML is bounded by, refuses and tolerates: what the
/// readers of [`epub`], [`xps`], [`cbz::comic_info`] and [`ocr`] are handed and
/// answer with.
pub use tinker_pdf_xml::{
    Construct as XmlConstruct, Error as XmlError, Limits as XmlLimits, Warning as XmlWarning,
};
pub use word_boxes::WordBoxOptions;

/// The engine's own sRGB ICC profile (`docs/design/icc.md`, "A first-party
/// sRGB profile (RC-19)"): `tinker_pdf_color::icc::SRGB_PROFILE`, on the
/// facade (ruling 11).
///
/// A version 2.4.0 display profile, `RGB ` into `XYZ `, computed when the
/// engine is built from IEC 61966-2-1's published primaries, white point and
/// transfer function — not vendored, so the ICC's own files stay refused
/// (NG-03) — and the same bytes on every target. Nothing applies it unasked; a
/// caller states it where a profile is stated:
///
/// - as an archival document's destination profile,
///   [`ArchivalProfile::destination_profile`] with
///   [`DeviceSpace::Rgb`](crate::DeviceSpace::Rgb), which every part of ISO
///   19005 the writer claims admits;
/// - as the stream of an `/ICCBased` space a scope's `/DefaultRGB` names
///   (8.6.5.6), so that `DeviceRGB` paints in a characterised space.
///
/// ```
/// use tinker_pdf::{ArchivalLevel, ArchivalPart, ArchivalProfile, DeviceSpace, SRGB_PROFILE};
///
/// let archival = ArchivalProfile {
///     part: ArchivalPart::Two,
///     level: Some(ArchivalLevel::B),
///     destination_profile: SRGB_PROFILE.to_vec(),
///     destination_space: DeviceSpace::Rgb,
///     output_condition: "sRGB IEC 61966-2-1".to_string(),
///     language: None,
/// };
/// // An ICC profile: its `acsp` signature at byte 36, its data space at 16.
/// assert_eq!(&archival.destination_profile[36..40], b"acsp");
/// assert_eq!(&archival.destination_profile[16..20], b"RGB ");
/// ```
pub const SRGB_PROFILE: &[u8] = tinker_pdf_color::icc::SRGB_PROFILE;

/// How many bytes are read to decide whether a source holds a container.
///
/// `cbz::container` tests fixed positions and reads no further than byte 262;
/// one kilobyte is that with room, and it is one head read either way. It is
/// also the window a PDF header is looked for in, which is what lets a streamed
/// PDF skip [`standalone::sniff`]'s larger one.
const CONTAINER_SNIFF: u64 = 1024;
/// What a page draws, read from its drawing rather than its pixels —
/// [`Page::analysis`] and [`DisplayList::analysis`] — and whether a render of
/// it needs colour, [`Bitmap::greyness`].
pub use analysis::{GreyThresholds, Greyness, Marks, Overprint, PageAnalysis};
/// The per-family annotation payloads (12.5.6) behind [`Annotation::payload`],
/// the types they are built from, and [`Page::annotation_list`]'s answer —
/// every one of them a field type or a return type of the read surface, so a
/// caller can name what it is handed (ruling 11).
pub use annotations::{
    AnnotationAppearance, AnnotationList, AnnotationPayload, Border, BorderEffect, FileSpec,
    Linked, RichText, Turned, MAX_ANNOTATION_BYTES,
};
/// A page rendered to one bit a pixel ([`Page::render_bilevel`]), and how
/// its pixels are decided.
pub use bilevel::{Bilevel, Screening};
pub use command_stream::{
    CommandBudgets, CommandField, CommandFields, CommandKind, CommandRecord, CommandStream,
    CommandStreamError, COMMAND_STREAM_MAJOR, COMMAND_STREAM_MINOR,
};
/// What two documents differ in, [`Document::compare_text`]; that written out
/// ([`Comparison::serialize`]), and marked on the pages of one of them
/// ([`Comparison::annotate`]).
pub use compare::{
    ChangeClass, ChangeFormat, ChangeMark, ChangeRegion, ChangeSide, CompareError, CompareWarning,
    ComparedDocument, Comparison, ComparisonChange, ComparisonFormat, IgnoredRegion,
    OverlayColours, VisualComparison, VisualObject, VisualObjectChange, VisualObjectKind,
    VisualObjectPlace, VisualObjects, VisualOptions, VisualPage, VisualPair, VisualRegion,
    VisualSide, COMPARISON_FORMAT_VERSION, MAX_COMPARED_WORDS, MAX_EDITS_SEARCHED,
    VISUAL_COMPARISON_FORMAT_VERSION,
};
/// A page rendered in bands into a sink ([`Page::render_into`]), and the
/// sink that writes a PNG as the bands arrive.
pub use display::banded::{
    Band, BandSink, BandedPage, BandedRender, PngSink, DEFAULT_BAND_ROWS, MAX_BANDED_SIDE,
};
/// A page interpreted once and drawn at any scale: [`Page::display_list`].
pub use display::{DisplayList, Progress, ProgressiveRender};
/// A whole document searched — its page text joined across lines, blocks and
/// pages — through a cursor that finds the next or previous hit:
/// [`Document::search`] (`docs/design/document-search.md`).
pub use document_search::{
    AnnotationText, AttachmentText, DocumentSearch, DocumentSearchOptions, HitPlace, PageQuads,
    SearchHit, SearchPosition, SearchSources, Unsearched, UnsearchedReason, HIT_CONTEXT,
    MAX_ATTACHMENT_BYTES, MAX_ATTACHMENT_DEPTH, MAX_SEARCHED_ATTACHMENTS,
};
/// An ICC destination a render hands its page back in
/// ([`RenderOptions::destination`]), and why profile bytes make none.
pub use icc_destination::IccDestination;
/// Images a page draws, with their samples before any colour conversion and
/// the space they are in, behind [`Page::images`], and each as a file a
/// reader opens, behind [`Page::image_file`].
pub use images::{
    ImageFile, ImageFileKind, ImageFileRefusal, ImageMask, ImageOpacity, ImagePath, ImageSpace,
    NotCarried, PageImage, SampleCodec,
};
/// How deep and how many of the parts of a mail [`Document::open_mail`] reads.
#[cfg(feature = "mail")]
pub use mail::{MAX_MAIL_NESTING, MAX_MAIL_PARTS};
/// Documents put into one, each whole: [`Merge`], which holds the editor of the
/// document they are put into (`docs/design/merge.md`).
pub use merge::{
    merge_documents, Merge, MergeError, MergeOptions, MergeRefusal, MergeSource, MergeWarning,
    MergeWarningKind, Merged, MergedDocuments, NameKind, OutlineMode, Renamed, Renaming,
};
/// Which member of the Netpbm family [`Bitmap::to_netpbm`] writes, and the
/// sink that writes one as a page's bands arrive.
pub use netpbm::{NetpbmKind, NetpbmSink};
pub use parallel::Parallelism;
/// What [`write::Appended::patch`] did to the bitmap it re-rendered, and why
/// it rendered a page whole when it did.
pub use patch::{Patch, PatchFallback};
/// The most characters of a plain text that [`Document::open_text`] sets.
#[cfg(feature = "text")]
pub use plain_text::MAX_TEXT_CHARACTERS;
/// Why [`Bitmap::from_png`] would not read a file: the decoder's own reason,
/// named rather than collapsed, because "not a PNG" and "a colour type Table
/// 11.1 does not permit" are different answers to show a person.
pub use png_read::PngReadError;
/// PWG Raster, the stream a driverless printer takes (PWG 5102.4;
/// `docs/features/rendering.md`, "PWG Raster output"): the stream in memory and
/// the sink for a page in bands, what the header of a page says and the values
/// its fields have.
pub use pwg_out::{
    PwgColorSpace, PwgEdge, PwgError, PwgImageBox, PwgMediaPosition, PwgOrientation, PwgPage,
    PwgQuality, PwgRaster, PwgSheetBack, PwgSides, PwgSink, PwgType, PwgVendor, PwgWhen,
};
/// Why [`Page::render_form`] or [`Page::render_annotation`] drew nothing.
pub use render_part::{NotDrawn, RenderPartError};
/// One image XObject's samples in its own colour space, for a writer:
/// [`Document::image_samples`].
pub use samples::{ImageSamples, SampleRefusal};
/// Separations: a page's spot colorants, behind [`Page::spot_colorants`],
/// and its plates, behind [`Page::separations`]
/// (`docs/design/overprint-separations.md`).
pub use separations::{Plate, PlateKind, SeparationOptions, Separations, SpotColorant};
/// A soft proof a render draws through ([`RenderOptions::proof`]), and the
/// output intent one may be read from ([`RenderOptions::proof_intent`]).
pub use soft_proof::{IntentProof, SoftProof};
/// What an operation counted, when it was asked to: [`Bitmap::stats`], for a
/// render whose [`RenderOptions::stats`] was on.
pub use stats::Stats;
/// A page written as SVG 1.1: [`Page::to_svg`], and what it could not say.
pub use svg_out::{Rasterised, Svg, SvgOptions, SvgWarning, MAX_SVG_BYTES};
/// The cap on an error-tolerant term's distance: [`Query::Fuzzy`].
pub use text_index::MAX_EDIT_DISTANCE;
/// A full-text index over many documents, built a document at a time from
/// the text a document search reads: [`TextIndex`]
/// (`docs/design/text-index.md`).
pub use text_index::{
    DocumentId, IndexError, IndexOptions, IndexedWord, Posting, TextIndex, MAX_DOCUMENT_WORDS,
};
/// The text index's typed queries and their hits: [`TextIndex::query`].
pub use text_index::{HitWord, IndexHit, Query, QueryError, MAX_PROXIMITY};
pub use tinker_pdf_color::icc::DestinationError;
/// What a soft proof shows its device's paper as, and why profile bytes make
/// no soft proof: [`SoftProof::new`]'s, the colour crate's own
/// (`docs/design/icc.md`, "Refused by name").
pub use tinker_pdf_color::icc::{
    CalculatorLimit, IccError, ProofDisplay, ProofError, SpectralRefusal,
};
/// The render controls' classes (`docs/design/render-controls.md`):
/// [`RenderOptions::cull`] and [`RenderOptions::black`], each asked of one
/// [`ContentClass`].
pub use tinker_pdf_content::{Black, Class as ContentClass, Cull};
/// When an annotation is shown by one of its appearances (12.5.5): what
/// [`AnnotationAppearance::kind`] says, [`annotate::set_appearance`] sets and
/// [`Page::render_annotation_appearance`] draws.
pub use tinker_pdf_cos::appearance::AppearanceKind;
/// How a push button has its icon fitted into it (12.7.7.3.2 Table 247), as an FDF file says
/// it ([`form_data::FdfField::icon_fit`]).
pub use tinker_pdf_cos::appearance::IconFit;
/// How the look of a rich text is not as that says ([`WarningKind::RichText`]).
pub use tinker_pdf_cos::appearance::RichTextFault;
/// How an annotation given as a dictionary stands turned
/// ([`DocumentEditor::update_annotation`]), of which [`Turned`] is what an
/// [`Annotation`] has.
pub use tinker_pdf_cos::appearance::Turned as TurnedBox;
/// How a field's widget looks and what a push button shows (12.5.6.19): what
/// [`NewField`] has a field made with, and what [`Document::field_look`] and
/// [`Document::button_face`] read of one.
pub use tinker_pdf_cos::appearance::{
    ButtonFace, CaptionPlace, FieldBorder, FieldBorderStyle, FieldLook,
};
/// Faces for the text of the annotations an editor draws, and of a field's rich text, for
/// the characters no font of the document's and no standard one has: what
/// [`DocumentEditor::set_stand_ins`] takes, what it is asked and what it answers with. A
/// field's plain value asks for none: it is drawn in the font the field names, and each
/// character that font does not draw is a [`WarningKind::FieldCharacterUnrepresentable`].
/// [`Document::editor`]'s editors have the build's own.
pub use tinker_pdf_cos::appearance::{StandIn, StandInAsked, StandIns};
/// The flags a form's fields are of, by their names: what [`NewField`]'s flags are made
/// of, and [`Field`]'s say.
pub use tinker_pdf_cos::form::flags as field_flags;
/// Why [`write::append`]'s reopen read the whole document again rather than
/// its update alone ([`Appended::full_open`]).
pub use tinker_pdf_cos::FullOpen;
/// What a [`Name`] is a number of, which a projection of the facade spells
/// names by.
#[doc(hidden)]
pub use tinker_pdf_cos::NameTable;
/// The functions that the scripts of a document may call, with the feature
/// `scripts`: what [`tinker_pdf_cos::script::run_in`] is handed.
#[cfg(feature = "scripts")]
pub use tinker_pdf_cos::ScriptScope;
/// The tally a counted door adds to, which several may share:
/// [`CosDocument::open_counted`] and its like. [`Work::stats`] reads it.
pub use tinker_pdf_cos::Work;
/// Writing: creation, editing and saving.
///
/// Without these on the facade a caller depending only on this crate could
/// read a document and never produce one, which is half a library.
///
/// The second block is gap 30 milestone 5's — the graphics state, transparency
/// groups, gradients, tiling patterns and glyphs addressed by index. Every one
/// of them is an *argument* to a [`DocumentBuilder`] method rather than
/// something a method hands back, and an argument type that cannot be named is
/// a method that cannot be called: without `ExtGState` on the facade,
/// `add_ext_gstate` is unreachable from outside this workspace. `DeviceSpace`
/// comes with them because `TransparencyGroup` and `Shading` are built from
/// one; it was already needed by `ImageColorSpace::Indexed` and already
/// missing, which is a gap 29 omission this closes as a side effect rather
/// than a policy this milestone changed.
///
/// `Target` is gap 31 milestone 5's, and it arrives for the same reason: it is
/// the argument to `PageBuilder::link` and the field an `OutlineEntry` carries,
/// so without it neither is callable from outside. Its view type is
/// [`DestKind`] — the **reader's** own, already on this facade — rather than a
/// second vocabulary for one concept, which is what makes a write followed by
/// a read an equality rather than a translation.
///
/// `EmbeddedWhole` and `SubsetRefusal` arrive with CFF subsetting and are the
/// return type of `DocumentBuilder::finish_reporting`, so without them on this
/// facade the method is callable and its answer is unnameable. They exist
/// because ruling 10 makes "the face went in whole" a reported fact rather
/// than an absence: a producer-made subset that this subsetter cannot beat is
/// a different event from a format it declines, and the caller is told which.
/// `EditCheckpoint` is gap 32 milestone 1's, and it is here for the reason
/// the paragraph above gives for `ExtGState` and `Target`: it is the return
/// type of [`DocumentEditor::checkpoint`] and the argument to
/// [`DocumentEditor::restore`], so without it on this facade neither method
/// can be named from outside this workspace. It is the closure-free spelling
/// of [`DocumentEditor::transaction`] — the same two functions, reachable from
/// a language that has no closures to hand across a boundary (ruling 11,
/// `docs/design/bindings-write.md`).
/// `ArchivalProfile` and the three types it is built from are milestone 6 of
/// `docs/design/pdfa.md`, and they are on this facade for the reason
/// `ExtGState` is: `DocumentBuilder::archival` cannot be called without naming
/// its argument. `ArchivalRefusal` comes with them because it is what
/// `finish_archival` returns and what `refusals` hands back — a refusal a
/// caller cannot name is a refusal they cannot match on, which is the thing
/// this whole surface exists to avoid.
///
/// `Tag` is the argument to `PageBuilder::tagged_with` and `open_tag`, the
/// tagging API that writes 14.9's properties; `is_language_tag` is the check
/// its `lang` documentation sends a caller to, `LayoutWritingMode` what its
/// `writing_mode` takes and `ListAttributes`, with its `ListNumbering`, what
/// its `list` does. `NamespaceId` is what
/// `DocumentBuilder::add_namespace` hands back and `Tag::namespace` takes, and
/// the three namespace URIs are ISO 32000-2's, which both the writer's
/// `add_namespace` and the reader's `StructElement::standard_namespace` speak.
/// `NewOutputIntent` is `PageBuilder::output_intent`'s argument, and
/// `NewAssociatedFile` the argument of every `associate_file`; the
/// `FileRelationship` it carries is the one `AssociatedFile` reads back.
///
/// `DeveloperExtension` is `DocumentBuilder::declare_extension`'s argument and
/// the editor's, and what `Document::extensions` reads back.
///
/// `StreamCoding` is what [`WriteOptions::coding`] holds, `BrotliLevel` what
/// its Brotli arm does, and `DeflateLevel` what [`WriteOptions::effort`] does;
/// `StreamRoles` is what [`WriteOptions::roles`] does, `ObjectSyntax` what
/// [`WriteOptions::syntax`] does and `FileIdentifier` what
/// [`WriteOptions::identifier`] does.
///
/// `ContentTextError` is what `DocumentBuilder::add_content_text` refuses a
/// text with, which names the line, and `ContentTextProblem` what is wrong
/// there.
pub use tinker_pdf_cos::{
    is_language_tag, is_standard_namespace, ArchivalLevel, ArchivalPart, ArchivalProfile,
    ArchivalRefusal, BrotliLevel, ContentTextError, ContentTextProblem, DeflateLevel,
    DeveloperExtension, DocumentBuilder, DocumentEditor, EditCheckpoint, EmbeddedWhole, Encryption,
    EncryptionWeakness, FileIdentifier, FileRelationship, FillError, FillRejection, ImageData,
    LayoutWritingMode, LegacyCipher, LegacyEncryption, LegacyPasswordError, ListAttributes,
    ListNumbering, NamespaceId, NewAssociatedFile, NewOutputIntent, ObjectSyntax, OutlineEntry,
    PageBuilder, SinkRefusal, SkippedWidget, StreamCoding, StreamRoles, StreamedBuilder,
    SubsetRefusal, TableAttributes, TableScope, Tag, Target, WidgetDefect, WriteMode, WriteOptions,
    MATHML_NAMESPACE, PDF_1_7_NAMESPACE, PDF_2_0_NAMESPACE,
};
/// Creating form fields (12.7.3), behind [`DocumentEditor::add_field`] and
/// [`DocumentEditor::add_fields`].
///
/// Here for the reason `ExtGState` is: [`NewField`] is the methods' argument
/// and [`AddFieldError`] their refusal, with [`AddFieldRejection`] to say which
/// of several it is of, and a method whose argument cannot be
/// named is callable by nobody outside this workspace (ruling 11). [`Rect`]
/// comes with them because every widget a field places is one; it is the
/// object model's own rectangle rather than a second spelling of four
/// numbers.
pub use tinker_pdf_cos::{
    AddFieldError, AddFieldRejection, ChoiceOption, NewField, NewFieldKind, RadioButton, Rect,
};
/// The articles of a document (12.4.3): what [`Document::article_threads`] reads
/// and [`DocumentEditor::set_article_threads`] takes, and why it may refuse them.
pub use tinker_pdf_cos::{ArticleError, ArticleThread, Bead};
/// Document operations on [`DocumentEditor`]: page labels, embedded files,
/// `/Info` and XMP, viewer preferences, the production page boundaries,
/// flattening, and sanitising.
///
/// Each is the argument or the answer of an editor method, so each is here for
/// the reason `ExtGState` is above (ruling 11): a method whose argument cannot
/// be named from outside this workspace is a method nobody outside it can
/// call. `LabelStyle` was the reader's already and was never re-exported, so
/// [`Document::page_labels`]' vocabulary arrives with the writer's.
/// [`ViewerPreferences`] and [`PageBoundary`] are the reading side's types too
/// — [`Document::viewer_preferences`] and [`Page::trim_box`] hand back the
/// same values the editor takes, so a write followed by a read is an equality.
/// So are [`PageMode`], [`PageArrangement`] and [`MarkInfo`]
/// ([`Document::page_mode`], [`Document::page_layout`], [`Document::mark_info`]).
/// [`SanitiseReport`] is what [`DocumentEditor::sanitise`] answers with, and
/// every type its entries are built from comes with it, because a report whose
/// fields cannot be named cannot be read. [`SaveRefusal`] is what
/// [`DocumentEditor::check_save`] and [`DocumentEditor::check_decrypt`]
/// answer with: whether a save would undo an encryption. [`Detached`] is what
/// [`DocumentEditor::detach_file`] answers with, [`FileHolder`] what
/// [`DocumentEditor::associate_file`] gives a file to, and [`AssociateError`] why
/// it did not. [`FlattenPolicy`] says which
/// annotations [`DocumentEditor::flatten`] is for, and [`Flattened`] what became
/// of them.
pub use tinker_pdf_cos::{
    AssociateError, AttachError, DeletedObject, Detached, Duplex, EmbeddedFile, EnforcedPreference,
    EntryHolder, FileHolder, FlattenPolicy, FlattenUsage, Flattened, KeptAnnotation, LabelStyle,
    MarkInfo, MetadataSync, NonFullScreenPageMode, PageArrangement, PageBoundary, PageLabelError,
    PageLabelRange, PageMode, PathStep, PrintScaling, ReadingDirection, Removal, RemovedEntry,
    Sanitise, SanitiseReport, SaveRefusal, TreeWriteError, ViewerPreferences, WhyKept,
};
/// Form calculations: running the `/AA` calculate actions a form carries.
///
/// The interpreter itself is [`tinker_pdf_cos::script`]; these are the types a
/// caller of [`DocumentEditor::recalculate`] handles.
///
/// [`ScriptPolicy`] and [`Trigger`] are here for the reason `ExtGState` is:
/// they are the argument to [`DocumentEditor::recalculate_under`], so without
/// them on this facade the method is callable by nobody outside this
/// workspace (ruling 11). The same argument brings [`Keystroke`], which is
/// what [`DocumentEditor::keystroke`] takes, and [`EventVerdict`],
/// [`DisplayString`] and [`ScriptBudget`], which are what the methods hand
/// back or what a host builds to ask a question with.
///
/// [`DisplayString`] is worth one more sentence, because its whole job is to
/// be a type: it is what a format action produces, it has no `Deref` and no
/// `Into<String>`, and none of the write doors will take one — which is how
/// 12.7.3.3 stopped being a convention and became a guarantee.
pub use tinker_pdf_cos::{
    CalcError, DisplayString, EventVerdict, Keystroke, Recalculation, ScriptBudget, ScriptError,
    ScriptPolicy, Trigger,
};
/// Graphics on write and on existing pages: the tint spaces and the
/// calculator a `/DeviceN` tint transform is written as, layers, and stamps.
///
/// [`CalculatorOp`] is the payload of [`Function::Calculator`] and
/// [`DeviceNAttributes`] the argument to
/// [`DocumentBuilder::add_device_n_color_space`], so without them here the
/// variant cannot be built and the method cannot be called from outside this
/// workspace — the omission the `ExtGState` paragraph above records (ruling
/// 11).
///
/// [`LayerId`] is what [`DocumentBuilder::add_layer`] hands back and what
/// [`PageBuilder::optional`] takes, so without it the two could not be joined
/// from outside this workspace.
///
/// [`StampPlacement`] is the argument to [`DocumentEditor::stamp`],
/// [`PageForm`] that to [`DocumentEditor::import_pages_as_forms`], and
/// [`LayerUsage`], with its [`PageElement`] and [`PrintElement`], that to
/// [`DocumentEditor::add_layer`], for the same reason. So are
/// [`LayerMembership`], [`NewLayerConfiguration`] and [`LayerEntry`], which
/// both the builder and the editor take: the one names a layer in them by its
/// [`LayerId`], and the other by the [`ObjRef`] of its group.
pub use tinker_pdf_cos::{
    CalculatorOp, DeviceNAttributes, LayerBase, LayerEntry, LayerExpression, LayerId,
    LayerMembership, LayerPolicy, LayerUsage, NewLayerConfiguration, PageElement, PageForm,
    PrintElement, StampPlacement,
};
/// What a signature says that reading and making one share (12.8.1), one
/// definition of each: what a `/ByteRange` covers is digested one way, so what is
/// signed and what is checked cannot drift apart.
pub use tinker_pdf_cos::{Certification, DigestAlgorithm, FieldLock};
/// The bytes-already-encoded image road: everything [`ImageData::Compressed`]
/// is built out of.
///
/// [`ImageData`] was re-exported above and its `Compressed` variant was not
/// constructible, which is the same defect the paragraphs above record for
/// `ExtGState` and `Target` one level in: the *enum* could be named and the
/// payload could not, so the variant was visible in the documentation and
/// unreachable from any caller outside this workspace. That is worse than an
/// absent variant, because it reads as a capability.
///
/// The roadmap row that named this counted four. It is **five**:
/// [`CcittParams`] is the payload of [`ImageFilter::CcittFax`] and lives in the
/// filters crate rather than in the writer's, so a grep over the writer's own
/// names does not find it — and without it that variant can be neither built
/// nor matched on. [`DeviceSpace`] was the same omission caught earlier and is
/// already here, which is why it is not a sixth.
///
/// The doctest below is the check, and it is a compile rather than an
/// assertion: it names all five through this facade and nothing else, so
/// deleting any one of them fails `cargo test --doc` rather than quietly
/// reopening the row.
///
/// ```
/// use tinker_pdf::{
///     CcittParams, CompressedImage, DeviceSpace, DocumentBuilder, ImageColorSpace, ImageData,
///     ImageFilter, SoftMask,
/// };
///
/// // Four palette entries, so the samples below are indices rather than
/// // colours: `/Indexed` is what needs `DeviceSpace` for its base.
/// let palette = [0u8, 0, 0, 255, 0, 0, 0, 255, 0, 255, 255, 255];
/// // Two by two, one index a byte, deflated — `/FlateDecode` over the samples
/// // directly, which is what `ImageFilter::Flate` names.
/// let samples = [
///     0x78, 0xda, 0x63, 0x60, 0x64, 0x62, 0x06, 0x00, 0x00, 0x0e, 0x00, 0x07,
/// ];
/// // 11.6.5.3's `/SMask`: its own geometry, its own filter, always
/// // `/DeviceGray`.
/// let alpha = [255u8, 128, 128, 0];
///
/// let mut builder = DocumentBuilder::new();
/// assert!(builder.add_image(
///     b"Im0",
///     &ImageData::Compressed(CompressedImage {
///         width: 2,
///         height: 2,
///         bits_per_component: 8,
///         color_space: ImageColorSpace::Indexed {
///             base: DeviceSpace::Rgb,
///             lookup: &palette,
///         },
///         filter: Some(ImageFilter::Flate),
///         data: &samples,
///         color_key_mask: None,
///         soft_mask: Some(SoftMask {
///             width: 2,
///             height: 2,
///             bits_per_component: 8,
///             filter: None,
///             data: &alpha,
///         }),
///     }),
/// ));
///
/// // The fifth name. 7.4.6's parameters are the filters crate's own struct
/// // rather than a second spelling of `/K`, so this is the type that has to
/// // cross the facade for `CcittFax` to be nameable at all.
/// let fax = ImageFilter::CcittFax(CcittParams {
///     k: -1,
///     columns: 8,
///     rows: 1,
///     black_is_1: false,
///     byte_align: false,
///     end_of_line: false,
///     end_of_block: true,
/// });
/// assert!(matches!(fax, ImageFilter::CcittFax(p) if p.columns == 8));
///
/// builder.add_page(20.0, 20.0, |page| page.image(b"Im0", 0.0, 0.0, 20.0, 20.0));
/// assert!(!builder.finish().is_empty());
/// ```
pub use tinker_pdf_cos::{CompressedImage, ImageColorSpace, ImageFilter, SoftMask};
/// The object model behind [`Document::cos`].
///
/// The escape hatch is only an escape hatch if the types it hands back can be
/// named without depending on the crate underneath, so they are re-exported
/// here rather than left for a caller to find.
pub use tinker_pdf_cos::{
    CosDocument, CosError, Dict, Name, ObjRef, Object, PdfString, Revision, StreamObj, XrefEntry,
    XrefTable,
};
/// What the object model hands out beside its objects: what a document is
/// encrypted by ([`CosDocument::encrypt_params`]), one that was read again
/// ([`CosDocument::reopen`]), and why neither an open nor a filter went
/// through; and a stream that [`DocumentEditor::put_stream`] takes.
pub use tinker_pdf_cos::{
    CryptFilterParams, EncryptParams, OpenError as CosOpenError, Reopened, StreamData,
};
/// Copying objects between documents, and comparing them: [`GraftMap`], which
/// [`Document::graft_map`] makes and [`DocumentEditor::graft`] and
/// [`DocumentEditor::graft_page`] copy through; and where two values part, as
/// [`DocumentEditor::difference`] and [`CosDocument::difference`] find it.
pub use tinker_pdf_cos::{Difference, DifferenceKind, GraftMap};
/// An embedded file read (7.11.4): what [`Document::embedded_file_info`] and
/// [`Document::embedded_file_data`] answer with.
pub use tinker_pdf_cos::{
    EmbeddedFileData, EmbeddedFileInfo, EncryptedPayload, FileChecksum, PayloadEncryption,
};
pub use tinker_pdf_cos::{
    EncryptedItem, EncryptedKind, EncryptionDictionary, EncryptionEntry, EncryptionEntryValue,
    HandlerFault, HostKey, SecurityHandler, Unlocked,
};
pub use tinker_pdf_cos::{EntropySource, PubSecError, PublicKeyEncryption, Recipient, SealError};
/// What becomes of a field's flags, and on what an action of it is done, as an FDF file says
/// it ([`form_data::FdfField`]).
pub use tinker_pdf_cos::{FieldEvent, FlagChange};
/// Lines, shapes and curves for [`PageBuilder::draw`]: a [`Path`] and the
/// [`Stroke`] and [`Fill`] of its [`PathStyle`]. A stroke's ends and corners
/// are the [`LineCap`] and [`LineJoin`] a page's drawings are read back with.
pub use tinker_pdf_cos::{Fill, Path, PathStyle, Stroke, QUARTER_ARC};
/// Picture files as a document holds them: [`PictureFile`] reads one of any of
/// the formats of [`PictureFormat`], and each [`Picture`] of it is an
/// [`ImageData`] for [`DocumentBuilder::add_image`] or
/// [`DocumentEditor::add_image`] — its own coded bytes where a PDF filter reads
/// them, and its samples, deflated, where none does — with what the file says of
/// how it is shown. [`Jbig2Image`] is what a page of a JBIG2 file goes in as.
/// [`DocumentBuilder::add_image_pages`] makes a page of each picture, as large as
/// its resolution has it and the way up it is shown, as [`ImagePages`] says, or an
/// [`ImagePagesError`] with an [`ImagePagesProblem`].
///
/// ```
/// use tinker_pdf::{DocumentBuilder, PictureFile};
///
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// // A grey bitmap of two pixels by one.
/// # let mut bitmap = b"BM".to_vec();
/// # for number in [1086u32, 0, 1078, 40, 2, 1] {
/// #     bitmap.extend_from_slice(&number.to_le_bytes());
/// # }
/// # bitmap.extend_from_slice(&[1, 0, 8, 0]);
/// # bitmap.extend_from_slice(&[0; 24]);
/// # bitmap.extend((0..=255u8).flat_map(|grey| [grey, grey, grey, 0]));
/// # bitmap.extend_from_slice(&[40, 200, 0, 0]);
/// let file = PictureFile::read(&bitmap)?;
/// let mut builder = DocumentBuilder::new();
/// for number in 0..file.pictures() {
///     let picture = file.picture(number)?;
///     let name = format!("Im{number}");
///     assert!(builder.add_image(name.as_bytes(), &picture.image()));
///     let (width, height) = picture.size();
///     builder.add_page(width.into(), height.into(), |page| {
///         page.image(name.as_bytes(), 0.0, 0.0, width.into(), height.into());
///     });
/// }
/// # assert_eq!(tinker_pdf::Document::open(builder.finish())?.page_count(), 1);
/// # Ok(())
/// # }
/// ```
pub use tinker_pdf_cos::{
    ImagePages, ImagePagesError, ImagePagesProblem, Jbig2Image, Picture, PictureError, PictureFile,
    PictureFormat,
};
/// What is in the journal of an editor ([`DocumentEditor::journal`]): the operations done
/// with it, each by its name and with the objects it touched; and why one is not written as
/// a file ([`DocumentEditor::save_journal`]) or not read ([`Document::resume`]).
pub use tinker_pdf_cos::{Journal, JournalEntry, JournalError};
/// A place in a document's object graph, `/Root/Pages/Kids/0`, which
/// [`DocumentEditor::object_at`], [`DocumentEditor::entry_at`],
/// [`DocumentEditor::set_entry`] and [`DocumentEditor::remove_entry`] take as
/// its text; and what they refuse. A path starts at an [`EntryHolder`] and its
/// steps are [`PathStep`]s, as a [`RemovedEntry`]'s are.
pub use tinker_pdf_cos::{ObjectPath, ObjectPathError};
/// An operation, and an edit of a document that may not all have arrived, that
/// were begun and have not ended: [`DocumentEditor::begin_operation`] and
/// [`DocumentEditor::begin_attempt`].
pub use tinker_pdf_cos::{OpenAttempt, OpenOperation};
/// The page templates of a document (12.7.7), as [`Document::page_templates`] lists them,
/// and what [`DocumentEditor::spawn_page`] makes of one, or why it makes nothing.
pub use tinker_pdf_cos::{PageTemplate, SpawnError, SpawnedPage};
/// How a page comes to the screen in a presentation (12.4.4): what
/// [`Page::transition`] reads and [`DocumentEditor::set_page_transition`] takes.
pub use tinker_pdf_cos::{
    PageTransition, TransitionDirection, TransitionLines, TransitionMotion, TransitionStyle,
};
/// Signing on an incremental save (12.8.1), behind
/// [`DocumentEditor::save_signed`], with the feature `signing`.
///
/// The key never crosses this boundary: a [`Signer`] receives a digest and
/// returns finished CMS bytes.
///
/// [`SignatureAppearance`], with the [`SignatureImage`], [`SignaturePlace`] and
/// [`SignatureLine`] it is made of, is the payload of
/// [`SigningTarget::NewVisibleField`], the signature that draws a seal: a
/// variant whose payload cannot be named is a variant nobody outside this
/// workspace can build.
#[cfg(feature = "signing")]
pub use tinker_pdf_cos::{
    SignError, SignRefused, SignatureAppearance, SignatureImage, SignatureLine, SignaturePlace,
    Signer, SigningRequest, SigningTarget, TimestampRequest, Timestamper, ValidationData,
};
/// What [`DocumentEditor::add_to_unicode`] did, and why it did nothing.
pub use tinker_pdf_cos::{ToUnicodeAdded, ToUnicodeError};
pub use tinker_pdf_crypto::{HandlerNote, Permissions};
/// 7.4.6 Table 11's `/CCITTFaxDecode` parameters, which
/// [`ImageFilter::CcittFax`] carries and this facade would otherwise leave
/// unnameable. It comes from the filters crate because there is one definition
/// of `/K` in this workspace and the decoder owns it — re-spelling it for the
/// writer is how a `/Rows` that is a strip's rather than an image's gets to
/// disagree with itself.
pub use tinker_pdf_filters::CcittParams;
/// What a picture file says of how it is shown: [`picture_shown`] reads it from a
/// JPEG's Exif and JFIF segments, a PNG's `pHYs` and `eXIf` chunks, a WebP's
/// `EXIF` chunk and a TIFF's first directory.
///
/// An [`ImageOrientation`] is which way up, what [`PageOrigin::orientation`]
/// answers with and [`DocumentBuilder::orient_image`] takes; an
/// [`ImageResolution`] is how many samples there are to a [`LengthUnit`], what
/// [`PageOrigin::resolution`] answers with; and a [`PictureShown`] is both, as
/// [`PageImage::stated`] has them of a page's JPEG.
pub use tinker_pdf_filters::{
    picture_shown, ImageOrientation, ImageResolution, LengthUnit, PictureShown,
};
pub use tinker_pdf_filters::{Capability, FilterError};
pub use tinker_pdf_filters::{ChunkType, PngError};
pub use tinker_pdf_font::cmap::{Section as CMapSection, Warning as CMapWarning};
/// One instance of a variable face, by its index among the face's named
/// instances or by user coordinates, behind
/// [`DocumentBuilder::add_embedded_font_at`] and
/// [`DocumentBuilder::add_cid_font_at`] (`docs/design/variable-fonts.md`,
/// 'Who asks for an instance').
///
/// Here for the reason `ExtGState` is: `FontInstance` is both methods'
/// argument, and an argument type that cannot be named is a method that
/// cannot be called (ruling 11). `FontCoordinate` comes with it because it
/// is the payload of its `User` arm, one axis's tag and value, and an arm
/// whose payload cannot be named cannot be built.
///
/// ```
/// use tinker_pdf::{DocumentBuilder, FontCoordinate, FontInstance};
///
/// let mut builder = DocumentBuilder::new();
/// let bold = FontInstance::User(vec![FontCoordinate::new(*b"wght", 700.0)]);
/// // Bytes that are no font are refused at any instance.
/// assert!(!builder.add_embedded_font_at(b"F0", b"Face-Bold", b"not a font", &bold));
/// assert!(!builder.add_cid_font_at(b"F1", b"Face", b"not a font", &FontInstance::Named(0)));
/// ```
pub use tinker_pdf_font::variation::{Instance as FontInstance, UserCoordinate as FontCoordinate};
pub use tinker_pdf_raster::canvas::{Color, PixelFormat, Spots, TooManySpots, MAX_SPOT_PLATES};
pub use tinker_pdf_raster::HardEdge;
pub use tinker_pdf_raster::SubpixelOrder;
/// Which hints a render fits glyphs to the pixel grid by
/// ([`RenderOptions::hinting`], `docs/design/hinting.md`).
pub use tinker_pdf_render::Hinting;
/// Why a page to be proofed through its output intent was drawn unproofed
/// ([`RenderWarning::ProofUnavailable`]).
pub use tinker_pdf_render::ProofUnavailable;
pub use tinker_pdf_render::{CancelToken, PixelRegion, PlateUse, RenderWarning, MAX_PLATE_BYTES};
/// A page's device calls as XML: [`Page::trace`], and several pages' into a writer
/// (`docs/features/rendering.md`, "The device trace").
pub use trace_out::{TraceOptions, TraceWriter, TRACE_FORMAT_VERSION};
/// How finely the text of a reflowable document is set, and how its paragraphs are broken
/// into lines ([`OpenOptions::typography`], [`PageBox::typography`]).
pub use typography::{LineBreaking, Typography};
/// Vector graphics as data — a page's fills, strokes and clips, each with its
/// paint, line state and context, clustered into drawings — behind
/// [`Page::vector_data`] and [`DisplayList::vector_data`]
/// (`docs/design/vector-data.md`); and the
/// interpreter's own path, cap, join, colour-family and group-space types an
/// item carries, re-exported so a caller can name what it is handed
/// (ruling 11).
pub use vector::{
    ColorFamily, Drawing, GroupSpace, ItemKind, LineCap, LineJoin, LineState, Paint, PathItem,
    PathSegment, VectorOptions, VectorPage, VectorScope, VectorWarning, DRAWING_PADDING,
    FRAME_SHARE, MAX_VECTOR_BYTES,
};
/// Signature verdicts (12.8), behind [`Document::verify_signatures`].
pub use verdict::{
    AuthorityCertificate, Chain, CmsState, DocumentDigest, SignatureCheck, SignerDescription,
    Stamped, TimestampVerdict, TrustAnchors, Unchecked, Verdict, Weakness,
};
/// Saving, with the font policy attached to the save rather than left to the
/// caller's memory.
///
/// The function stays behind [`write::save`], as [`subset::apply`] does: a
/// bare `save` at the crate root next to [`tinker_pdf_cos::DocumentEditor`]'s
/// own `save` would be two doors with one name, and which door you used is
/// the thing this module exists to make visible. [`write::append`], the
/// edit-and-reopen door, stays behind it too.
pub use write::{
    AppendError, AppendOptions, Appended, BilevelCodec, ContinuousCodec, EmbedReport, EmbedWarning,
    EmbeddedFont, EmbeddedFormat, FontEmbedding, FontPolicy, ImageCoding, ImageOutcome,
    ImagePolicy, ImageRecoding, ImageReport, JpegHuffman, JpegPreset, JpegProcess, JpegTables,
    LeftFont, LeftReason, MeasuredAt, Recoded, Resampling, SaveOptions, Saved, SubsetOutcome,
    UntouchedImage, UntouchedImageReason,
};
/// Pages of a document written in any format there is, by its name
/// (`docs/features/writing.md`, "Every format through one writer").
pub use writers::{
    OutputError, OutputFormat, OutputOptions, OutputPart, OutputWarning, PageWriter,
};
/// Fixed documents: the other thing a `PK\x03\x04` can be (gap 30).
#[cfg(feature = "xps")]
pub use xps::{Dialect, XpsElementDefect, XpsPageDefect};

/// The engine's version.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// What this build is and what it can do.
///
/// Reachable on purpose: the engine this replaces blocklisted its own version
/// constant from its bindings, so nothing could report which build a bug
/// report came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BuildInfo {
    /// The crate version.
    pub version: &'static str,
    /// The PDF specification this engine targets.
    pub spec: &'static str,
}

/// Describes this build.
#[must_use]
pub fn build_info() -> BuildInfo {
    BuildInfo {
        version: VERSION,
        spec: "ISO 32000-1 (PDF 1.7)",
    }
}

/// How a page should be rendered.
///
/// The middle of a page, twice as large as it is, and its paper left clear:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder};
/// use tinker_pdf::{PixelFormat, PixelRegion, RenderOptions};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.raw(b"90 40 20 20 re f"));
/// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
/// let options = RenderOptions {
///     region: Some(PixelRegion::new(100, 50, 200, 100)),
///     format: PixelFormat::Rgba8,
///     transparent: true,
///     ..RenderOptions::at_dpi(144.0)
/// };
/// let middle = page.render(&options);
/// assert_eq!((middle.width, middle.height), (200, 100));
/// assert_eq!(middle.data[3], 0, "nothing is drawn in its corner");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug)]
pub struct RenderOptions {
    /// Pixels per point, 1/72 inch, of the page's size ([`Page::size`], which
    /// has a `/UserUnit` in it). 1.0 renders at 72 dpi.
    pub scale: f64,
    /// The viewer's zoom, beside the resolution [`RenderOptions::scale`] is:
    /// 1, the default, unless the caller states one — a render at 300 dpi of
    /// a page at 100 % and one at 72 dpi of a page at 417 % have one scale
    /// and two magnifications. A value that is not a finite number above
    /// zero is read as 1.
    ///
    /// Read by 12.5.3's `/NoZoom`: an annotation flagged so keeps the size
    /// its appearance has at magnification 1, scaled by `1 / magnification`
    /// about its `/Rect`'s upper-left corner in default user space,
    /// "regardless of the page magnification". An annotation flagged
    /// `/NoRotate` is placed by the page's `/Rotate` the same way, turned
    /// about that corner so it stands upright on a turned page, whatever the
    /// magnification. Both are placed in the page's frame, so a tile draws
    /// the page's pixels (ruling 5). `docs/design/render-usage.md` reads the
    /// clause.
    ///
    /// And read by the optional-content auto-state's `/Zoom` category, in a
    /// render naming a [`RenderOptions::usage`] whose `/AS` entries list it
    /// (8.11.4.4): a group whose `/Usage /Zoom` holds `/min` and `/max` is
    /// recommended on where the magnification is at least `/min` and below
    /// `/max`, and off elsewhere. Nothing else reads it, so every other
    /// annotation and every page draws as it does at any magnification.
    pub magnification: f64,
    /// How the bitmap stores its pixels.
    ///
    /// Each 16-bit format — `Gray16`, `GrayA16`, `Rgb16`, `Rgba16`, `Bgr16`,
    /// `Bgra16`, and `CmykA16` with [`RenderOptions::allow_cmyk`] — renders
    /// the page at sixteen bits a component and hands it back at two bytes a
    /// component, big-endian, in its 8-bit format's order: each sample's top
    /// byte is the byte the 8-bit format's render holds, and the low byte
    /// refines it (`docs/design/sixteen-bit.md`). `LabA16`, `Plates16` and
    /// `CmykA16` without `allow_cmyk` come back as `Rgba16`, as their 8-bit
    /// forms come back as `Rgba8`.
    pub format: PixelFormat,
    /// Lets a caller stop a long render.
    pub cancel: Option<CancelToken>,
    /// Whether to draw annotation appearance streams over the page.
    ///
    /// On by default, because that is what a reader sees: a page rendered
    /// without its annotations is missing its highlights, its stamps and its
    /// filled-in form fields, and looks convincingly complete without them.
    ///
    /// Which annotations draw is their flags' and their `/OC`'s to say, for
    /// [`RenderOptions::usage`] (12.5.3, `docs/design/render-usage.md`):
    /// `/Hidden` never; `/Invisible` on a subtype ISO 32000 does not define,
    /// or none, never; in a print render only those whose `/Print` is set,
    /// `/NoView` or not; in every other render — view, export or none —
    /// every one but those whose `/NoView` is set. An annotation whose `/OC`,
    /// or whose appearance's, the render's optional-content states turn off is
    /// not drawn either, and is reported as
    /// [`RenderWarning::HiddenOptionalContent`] as content in that layer is.
    /// Nor is a reply to another markup annotation of the page (12.5.6.2 Table
    /// 170), which is shown in the thread that one begins ([`crate::review`]) and
    /// not by itself; a subordinate of a group is.
    ///
    /// Off, no annotation of any kind is drawn, whatever
    /// [`RenderOptions::widgets`] and [`RenderOptions::other_annotations`]
    /// say; on, those two choose between the kinds.
    pub annotations: bool,
    /// Whether the page's own content stream is drawn. On by default.
    ///
    /// Off, a render draws the page's annotations alone — the kinds
    /// [`RenderOptions::annotations`], [`RenderOptions::widgets`] and
    /// [`RenderOptions::other_annotations`] ask for — over the page's white,
    /// or over nothing on a [`RenderOptions::transparent`] page, exactly as
    /// the page whose content stream were empty draws them; its content is not
    /// read, and nothing it would have reported is.
    /// `docs/design/render-usage.md` states the parts a render draws apart.
    pub content: bool,
    /// Whether widget annotations — form fields' appearances on the page
    /// (12.5.6.19) — are drawn, where [`RenderOptions::annotations`] is on.
    /// On by default.
    ///
    /// A widget draws the normal appearance its `/AS` state names, in every
    /// usage, a print render's included: there is no highlight to leave out.
    pub widgets: bool,
    /// Whether every annotation that is not a widget is drawn — markup
    /// annotations, links, stamps and watermarks alike — where
    /// [`RenderOptions::annotations`] is on. On by default.
    pub other_annotations: bool,
    /// What is drawn of a 3D annotation, where it is drawn: the artwork it
    /// shows, from the view it opens with, or the normal appearance that is a
    /// picture of that (13.6.2, `docs/design/3d.md`). By default the artwork of
    /// those that are to be active as soon as their page is open, and the
    /// normal appearance of the others.
    ///
    /// Either stands where the other cannot, and an artwork that was to be
    /// drawn and cannot be is reported as [`RenderWarning::UndrawnArtwork`].
    /// The artwork is an image on the page, with a sample on each pixel: the
    /// options that say how images are drawn, or whether they are, are said of
    /// it too.
    pub artwork: three_d::ArtworkRendering,
    /// Which part of the page to render, or `None` for all of it.
    ///
    /// A rectangle of the **rendered bitmap's own pixels**, counting down from
    /// its top-left corner — [`PixelRegion`] argues why that unit and not
    /// points, and why that origin. The rest of the options mean exactly what
    /// they mean without it: a region changes the size of the buffer and where
    /// the page sits in it, and nothing else.
    ///
    /// # What it is for, and the promise that makes it worth having
    ///
    /// Ruling 5: **a tile is byte-equal to the corresponding sub-rectangle of
    /// the full-page render**, so a caller who cannot hold a whole page at
    /// 600 dpi can assemble one out of tiles and get the identical picture,
    /// seams included. That is a guarantee rather than an aspiration —
    /// `crates/tinker-pdf/tests/render_regions.rs` holds every fixture in that
    /// file to it at tile sizes that deliberately do not divide the page — and
    /// it is the reason a region is a rectangle of pixels rather than of
    /// points.
    ///
    /// It holds for a region trimmed by the page edge too: what comes back is
    /// the part of the ask that is on the page, which is still a sub-rectangle
    /// of the full render at the coordinates the caller named.
    ///
    /// ```
    /// # let mut builder = tinker_pdf::DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |page| page.raw(b"5 w 9 9 m 80 90 120 10 190 80 c S"));
    /// # let page = tinker_pdf::Document::open(builder.finish())?.page(0).ok_or("no page")?;
    /// let mut options = tinker_pdf::RenderOptions::at_dpi(144.0);
    /// let whole = page.render(&options);
    /// let (width, height) = page.pixel_size(&options);
    /// for top in (0..height).step_by(128) {
    ///     for left in (0..width).step_by(128) {
    ///         options.region = Some(tinker_pdf::PixelRegion::new(left, top, 128, 128));
    ///         // The 128 pixels of the whole at that place, or what there is of them at its edge.
    ///         let tile = page.render(&options);
    ///         let at = top as usize * whole.stride + left as usize * whole.components();
    ///         assert_eq!(tile.data[..tile.stride], whole.data[at..at + tile.stride]);
    ///     }
    /// }
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub region: Option<PixelRegion>,
    /// Whether a page asked for in [`PixelFormat::CmykA8`] comes back in it.
    ///
    /// Off by default, and with it off `format: CmykA8` still returns
    /// `Rgba8`, as it always has. A `Bitmap` says how many components it has
    /// and nothing about what they mean, so a consumer handed five bytes of
    /// ink and reading the first three as red, green and blue produces a
    /// picture that looks almost right — which is why ink is not a page
    /// format by accident. This is the caller saying they know it is ink. It
    /// changes nothing for any other `format`.
    ///
    /// # What the ink is
    ///
    /// The page is composited **over ink** — a `/Multiply` darkens by adding
    /// ink, 11.3.5's separable formulas applied to complemented components —
    /// on a canvas that starts with none (`0, 0, 0, 0`, opaque), and the
    /// buffer is handed back as it stands instead of being converted to light
    /// at the end.
    ///
    /// **A DeviceCMYK colour is the document's own ink.** A fill, a stroke,
    /// a glyph or a stencil mask (8.9.6.2's image painted in the fill colour)
    /// whose colour was set in DeviceCMYK — `k`, `K`, or `sc`/`scn`
    /// in a space that is DeviceCMYK, named directly or through
    /// `/ColorSpace` — composites its own components, each
    /// `round(255 × component)`: `1 0 0 0 k` arrives as `(255, 0, 0, 0)` and
    /// a rich black `1 1 1 1 k` as all four inks. Every other colour is light
    /// where its resource is read, and a CMYK buffer turns light into ink by
    /// 8.6.4.4's relation inverted with maximum undercolour removal — `K`
    /// takes all the grey it can — so `1 0 0 rg` arrives as `(0, 255, 255, 0)`.
    /// That includes what is not a flat colour — an image, a shading — and
    /// the spaces whose components are not DeviceCMYK's although they may be
    /// ink: an ICC CMYK profile, and a `/Separation` or `/DeviceN` through its
    /// alternate.
    ///
    /// **What is drawn on ink keeps its ink, wherever it is drawn.** A form
    /// is drawn on the page. A coloured tiling pattern's cell (`/PaintType 1`)
    /// is drawn into a buffer of the page's own format and composited
    /// component for component, so a `k` inside it arrives as its components
    /// and an `rg` as light turned to ink, exactly as on the page. A
    /// transparency group does the same when it composites in ink — no `/CS`,
    /// or `/CS /DeviceCMYK` — and composites in the space it names otherwise
    /// (11.6.6), so a rich black inside a `/CS /DeviceRGB` group arrives as
    /// pure `K`. An uncoloured pattern (`/PaintType 2`) paints in the colour
    /// its `scn` operands gave, and that colour is light even over a
    /// DeviceCMYK base: `[/Pattern /DeviceCMYK]` with `1 1 1 1 /P0 scn` is
    /// pure `K` too.
    ///
    /// [`Bitmap::to_png`] writes an ink page as the light it stands for,
    /// under colour type 6 — PNG has no CMYK. Where every partly covered or
    /// blended pixel is one ink and black, those are exactly the bytes the
    /// same render without this switch returns; where two inks and black
    /// share a partial pixel they are not, because compositing is linear in
    /// whichever components the canvas holds and 8.6.4.4 is a product — half
    /// a pixel of rich black is a quarter of white over ink and half of it
    /// over light.
    pub allow_cmyk: bool,
    /// Whether the page is drawn as the inks a press would put down and that
    /// composite turned into the format asked for: overprint simulation
    /// (`docs/design/overprint-separations.md`). Off by default, and with it
    /// off nothing here runs: no render pays its time or its memory.
    ///
    /// On, the page is drawn on a canvas of plates — cyan, magenta, yellow,
    /// black, and a plate for each spot colorant its resources name
    /// ([`Page::spot_colorants`]), the plates [`Page::separations`] draws —
    /// and each pixel of the composite is worked out from its own plates
    /// alone, so a tile is the page under it (ruling 5):
    ///
    /// - **Light** (`Gray8`, `GrayA8`, `Rgb8`, `Rgba8` and their blue-first
    ///   orders): the process plates' light by 8.6.4.4's relation, multiplied
    ///   channel by channel by each spot's colour alone at its tint — the
    ///   light its `/Separation` space's alternate gives its tint transform's
    ///   output there; for a spot only a `/DeviceN` names, the `/Colorants`
    ///   entry describing it, or else that space's tint transform with every
    ///   other component at zero. A spot at no tint is white.
    /// - **Ink** (`CmykA8` with [`RenderOptions::allow_cmyk`]): the process
    ///   plates, each spot's ink alone folded in as `255 − (255 − x)(255 − s)
    ///   / 255` — the same multiply in additive terms — its ink alone being
    ///   its tint transform's output where its alternate is DeviceCMYK, and
    ///   its light turned into ink with maximum undercolour removal where it
    ///   is not.
    /// - **Alpha** is the canvas's, with [`RenderOptions::transparent`].
    ///
    /// **Overprint** (8.6.7, 11.7.4): a paint whose overprint flag is set —
    /// `/op` for a fill, a glyph filled, a stencil mask and an uncoloured
    /// pattern filled, `/OP` for a stroke, a glyph stroked and an uncoloured
    /// pattern stroked — marks only the plates its colour names, and every
    /// other plate keeps what was under it: DeviceCMYK as the current colour
    /// its four process plates, or under `/OPM 1` those whose component the
    /// file gives as not zero (`0.001` is not zero, though it is no ink); a
    /// `/Separation` or `/DeviceN` the plates of its colorants, process ones
    /// among them; `/All` every plate; and a colour of any other space, or a
    /// separation reverting to its alternate, the four process plates. An
    /// image, an inline image, `sh`, a shading pattern and a mesh mark by
    /// their own space in the same way under `/op` — a shading pattern by the
    /// flag of the operation it fills or strokes — and DeviceCMYK marks its
    /// four process plates there under either mode, since 8.6.7 keeps the
    /// non-zero mode off images and shadings. A paint whose flag is clear
    /// erases every plate it names no ink for, and `/None` paints nothing.
    ///
    /// **Under transparency** (11.7.4.2 to 11.7.4.4) a paint's alpha and soft
    /// mask weigh what it marks, and a plate it leaves keeps an opaque
    /// backdrop; under a blend mode other than `Normal` it is its own
    /// non-isolated, non-knockout group composited under the mode, so a plate
    /// it leaves takes the mode against itself, darker under `Multiply`.
    /// Inside a group it overprints the group's buffer — a non-isolated
    /// group's backdrop, nothing in an isolated one, the initial backdrop in
    /// a knockout one — and a group composites every plate onto its parent.
    /// `B` and its kind, and a glyph in text mode 2 or 6, fill and stroke as
    /// one object where either flag is set: with both set and the two alphas
    /// equal the stroke overprints the fill and the two composite at the
    /// alpha under the mode; otherwise the stroke knocks the fill out under
    /// it and overprints the backdrop.
    ///
    /// Where a page's spots are more than [`MAX_SPOT_PLATES`], or than keep
    /// its plates inside [`MAX_PLATE_BYTES`] at its size, those past the cap,
    /// in inventory order, are drawn through their alternates on the process
    /// plates, and the render says so ([`RenderWarning::PlatesCapped`]). In a
    /// 16-bit [`RenderOptions::format`] the plates and their composite are of
    /// sixteen bits, two bytes a tint against that bound. A
    /// page whose transparency group declares a space other than a
    /// four-component subtractive one composites in that space, every spot
    /// through its alternate (11.7.3), as with the switch off.
    ///
    /// Read by [`Page::render`], [`Page::render_form`],
    /// [`Page::render_annotation`] and [`DisplayList::render`] alike.
    /// [`ForcedColours`] draw coverage and no colour, so under them it changes
    /// nothing; a [`CommandStream`] carries no plates and does not read it.
    ///
    /// Under a [`RenderOptions::proof`] of a grey or an RGB device, which
    /// produces no separations (8.6.7), it changes nothing either; under a
    /// CMYK proof the plates are the proof device's.
    pub simulate_overprint: bool,
    /// A soft proof to draw the page through (`docs/design/icc.md`, "Soft
    /// proofing (RC-05)"), or `None`, the default, to draw it as the screen
    /// shows it.
    ///
    /// With a proof the page is drawn as its device would reproduce it and
    /// shown on the screen: each colour is taken to the device's components
    /// where it is read — a device colour of the device's own family as it
    /// stands, every other through the proof's device leg at the rendering
    /// intent in force for it — the page composites in the device's space,
    /// on a CMYK device on its ink plates, and each finished pixel is shown
    /// through the profile's input direction, the device's paper as the
    /// display's white or as its own colour ([`SoftProof::new`]). The page's
    /// background is the device's paper, and black generation and
    /// undercolour removal give way to the proof's own separation.
    ///
    /// Read by [`Page::render`], [`Page::render_form`],
    /// [`Page::render_annotation`] and [`DisplayList::render`] alike, in every
    /// format the bitmap is handed back in, which holds the light shown.
    /// [`ForcedColours`] draw coverage and no colour, so under them it changes
    /// nothing; a [`CommandStream`] holds the page's colours as the screen
    /// shows them and does not read it.
    pub proof: Option<SoftProof>,
    /// Proof the page through its own output intent, where
    /// [`RenderOptions::proof`] names no proof (`docs/design/icc.md`, "Which
    /// output intent proofs a page"): the intent of the workflow's subtype
    /// [`IntentProof`] names — the page's own `/OutputIntents` (PDF 2.0)
    /// where they hold one, the catalog's otherwise, the first carrying a
    /// `/DestOutputProfile` — its profile compiled once a document through
    /// its cache where it keeps one, and the page drawn through it as through
    /// a caller's proof. Where no intent of the subtype is listed, none
    /// carries a profile, or the profile makes no proof, the page is drawn
    /// unproofed and the render says why
    /// ([`RenderWarning::ProofUnavailable`]). `None`, the default, proofs
    /// nothing.
    pub proof_intent: Option<IntentProof>,
    /// An ICC destination to hand the page back in
    /// (`docs/design/output-pixel-models.md`, "A destination"), or `None`,
    /// the default, for sRGB light.
    ///
    /// Built once from a profile's bytes ([`IccDestination::new`]) and shared,
    /// it takes each finished pixel's light — after the page composites and
    /// is extracted, before transfer functions and premultiplication — to the
    /// profile's device values through its output direction, alpha kept. It
    /// decides the layout: `Gray8` for a `GRAY` profile, or `GrayA8` where
    /// the asked format has alpha; `Rgb8` or `Rgba8` for `RGB `; `CmykA8` for
    /// `CMYK`; `allow_cmyk` and the blue-first orders do not apply. The
    /// bitmap says what its components are ([`Bitmap::space`]). A 1-bit
    /// render screens its grey and does not read it.
    pub destination: Option<IccDestination>,
    /// Whether edges are anti-aliased. On by default.
    ///
    /// Off, **every pixel of every shape is either wholly covered or not
    /// covered at all**: a text glyph, a filled or stroked path, a clip, an
    /// image's edge, a mesh shading's silhouette and a tiling pattern's cell
    /// all take one threshold — half a pixel's coverage — on the coverage the
    /// rasterizer already measures, so a hard edge lands where the soft one is
    /// half-way and a shape keeps its area. Two shapes sharing an edge split
    /// its pixels between them rather than leaving a gap.
    ///
    /// Only coverage is hardened. A constant alpha, a soft mask, an image's own
    /// alpha channel and the colours inside an image are the document's, and a
    /// page that uses them still has intermediate values where it asked for
    /// them. A stroke is at least one whole pixel wide with this off under the
    /// default rule (8.4.3.2's thinnest line, on a device that cannot draw
    /// part of one), because a narrower line straddling two pixels would leave
    /// each less than half covered and disappear; the other rules take floors
    /// of their own ([`RenderOptions::thinnest_line`]). A feature of a glyph narrower than half a pixel
    /// can still disappear where it straddles a pixel edge, which is the price
    /// every threshold pays.
    ///
    /// A tile is still byte-equal to the page under it (ruling 5): the
    /// threshold is a function of one pixel's coverage, and the coverage
    /// already agreed.
    ///
    /// Off, [`RenderOptions::graphics_bits`] and [`RenderOptions::text_bits`]
    /// both read as 0, whatever they say, under [`RenderOptions::hard_edge`],
    /// whose default is the threshold above: so `false` is the render it has
    /// always been.
    pub antialias: bool,
    /// The bits of coverage graphics keep, 0 to 8
    /// (`docs/design/anti-aliasing.md`). 8, the default, is the anti-aliased
    /// coverage; 1 to 7 take each pixel's coverage to the nearest of `2^bits`
    /// values spaced evenly from 0 to 255 — at 2 bits 0, 85, 170 and 255; 0
    /// makes each pixel whole or empty by [`RenderOptions::hard_edge`]. A
    /// number above 8 reads as 8.
    ///
    /// Graphics is a path's fill and stroke, a clip, an image's edge and a
    /// mesh shading's silhouette; a tiling cell's own content keeps the
    /// levels as a page does. The level applies to the coverage where it is
    /// made, before the clip and the soft mask multiply in, so a clipped edge
    /// is the product of two masks each at its own level. Only coverage is
    /// quantised: an alpha, a soft mask's levels and an image's samples are the
    /// document's. Read only with [`RenderOptions::antialias`] on. A tile is
    /// still the page under it.
    pub graphics_bits: u8,
    /// The bits of coverage text keeps, as [`RenderOptions::graphics_bits`]
    /// for graphics: every glyph shown, however it is painted — from its
    /// mask, as a path, stroked or through a pattern — and everything a text
    /// object paints or clips, a Type 3 glyph's procedure and the clipping
    /// modes among them. 8 by default.
    pub text_bits: u8,
    /// The rule a pixel is whole or empty by at level 0: [`HardEdge::Half`],
    /// the default, where a shape covers at least half the pixel;
    /// [`HardEdge::Centre`] where it holds the pixel's centre;
    /// [`HardEdge::AnyPart`] where it meets the pixel's square at all, a
    /// sliver thinner than the rasterizer's sub-scanlines included. With
    /// anti-aliasing off it applies to everything; with it on, to the class
    /// whose level is 0.
    pub hard_edge: HardEdge,
    /// The thinnest stroke the render draws, in device pixels, for every
    /// stroke: `None`, the default, takes the floor of each stroke's own level
    /// and rule (`docs/design/anti-aliasing.md`) — 0.8, or 0.6 for a stroked
    /// glyph, at 8 bits; 1 at 1 to 7 bits and at 0 under [`HardEdge::Half`];
    /// 65/64 under [`HardEdge::Centre`]; 1/256 under [`HardEdge::AnyPart`] —
    /// each the narrowest at which a zero-width line (8.4.3.2) leaves no
    /// column it crosses empty, so the defaults draw the strokes they did. A
    /// width that is not a finite number above zero reads as `None`. A tile
    /// draws the page's strokes.
    pub thinnest_line: Option<f64>,
    /// The hairline fix-up of a print render ([`Hairlines`]): the least width a
    /// line has on the paper, which a press does not hold thinner. `None`, the
    /// default, draws every line as the page has it.
    ///
    /// Read by a render that names [`Usage::Print`]
    /// ([`RenderOptions::usage`]) and by no other, and by one of a
    /// [`CommandStream`] that was written for it. A line that is thinner is
    /// drawn as one of that width is, wherever it is drawn: on the page, in a
    /// form, in a tiling cell, in an annotation's appearance and as the outline
    /// of a glyph. One that is as wide or wider keeps its pixels, and so does
    /// everything else. The width is the paper's, whatever the resolution, and
    /// a tile draws the page's lines; [`RenderOptions::thinnest_line`] says what
    /// the device can show, and the wider of the two is the floor.
    pub hairlines: Option<Hairlines>,
    /// The order of a liquid-crystal panel's red, green and blue stripes, to
    /// draw text a stripe at a time for it (`docs/design/lcd-text.md`), or
    /// `None`, the default, for grey text.
    ///
    /// With an order, a glyph's coverage is measured at three times the
    /// horizontal resolution and filtered into three coverages a pixel —
    /// five integer taps, `[1, 2, 3, 2, 1]` over nine — each colour channel
    /// composited at its own and the alpha at their mean. It applies where a
    /// glyph is filled and nothing else (text mode 0), in a solid colour
    /// under `Normal`, drawn on the page itself and in no transparency group,
    /// soft mask's group, tiling cell or Type 3 glyph, with text at eight
    /// bits ([`RenderOptions::text_bits`], [`RenderOptions::antialias`]), on
    /// a page of light that is not [`RenderOptions::transparent`]: `Rgb8`,
    /// `Rgba8`, their blue-first orders, which composite red first, and their
    /// 16-bit forms. Everywhere else text is grey exactly as without it, and
    /// so is every fill, stroke, image and shading. A glyph's fill alpha, the
    /// clip and a soft mask apply to all three coverages alike. Where a
    /// glyph's stripes are all one coverage — a solid interior, a horizontal
    /// edge — it draws exactly what grey text draws.
    ///
    /// Read by [`Page::render`], [`Page::render_form`],
    /// [`Page::render_annotation`] and [`DisplayList::render`] alike, and a
    /// tile is the page under it (ruling 5): the filter reads a pixel either
    /// side, from the page's frame. [`ForcedColours`] draw coverage in grey,
    /// and [`Page::render_bilevel`] screens a page drawn in grey, so neither
    /// reads it; nor do `to_svg` and text extraction.
    pub subpixel: Option<SubpixelOrder>,
    /// How much heavier text is drawn, 0 to 8, a number above 8 reading as 8
    /// (`docs/design/lcd-text.md`, "The contrast control"). 0, the default,
    /// draws text as it has always been drawn.
    ///
    /// Every glyph's coverage — grey, or each of the three a glyph drawn in
    /// [`RenderOptions::subpixel`]'s stripes has — is taken through one curve,
    /// `T_L(c) = c + (L·c·(255 − c) + 1020) / 2040` in integers, before the
    /// text level quantises it ([`RenderOptions::text_bits`]) and before the
    /// clip and a soft mask multiply into it: empty stays empty, whole stays
    /// whole, and a half-covered pixel, 128, is 144, 160, 176 and 192 at
    /// levels 2, 4, 6 and 8, so thin stems darken as a gamma above one would
    /// darken them. A glyph is one shown, however it is painted — filled,
    /// stroked or through a pattern, on the page, in a group or in a tiling
    /// cell. Only coverage takes the curve: a constant alpha, a soft mask and
    /// the colour stay the document's, as for [`RenderOptions::antialias`],
    /// and fills, strokes, images, a text clip and a Type 3 glyph's
    /// procedure, which paints graphics, keep their coverage. A tile is the
    /// page under it.
    pub text_contrast: u8,
    /// Whether small text is thickened before it is filled
    /// (`docs/design/hinting.md`, "Stem darkening"). Off by default, which
    /// draws every glyph as its outline is.
    ///
    /// On, each glyph shown in render mode 0, in a solid colour or a pattern,
    /// has every contour moved outward — its stems gain the amount on each
    /// side, its counters lose it — by an amount of its pixels per em `p`,
    /// the square root of its em-to-device 2x2's determinant: `clamp(24 − p,
    /// 0, 16) / 64` of a pixel across and half that down. At 8 pixels an em
    /// and below a vertical stem gains half a pixel and a horizontal one a
    /// quarter; the gain falls linearly to none at 24 pixels an em. A glyph
    /// turned a quarter turn still takes the larger amount across its own
    /// vertical stems, and one at any other angle takes the smaller on both
    /// axes. Stroked and clipping text, Type 3 glyphs, fills, images,
    /// `to_svg` and text extraction are untouched. Read by [`Page::render`],
    /// [`Page::render_form`], [`Page::render_annotation`] and
    /// [`DisplayList::render`] alike, in a group and in a tiling cell, and a
    /// tile is the page under it.
    pub stem_darkening: bool,
    /// Which hints small text is fitted to the pixel grid by before it is
    /// filled (`docs/design/hinting.md`). [`Hinting::Off`], the default, draws
    /// every glyph as its outline is.
    ///
    /// Under [`Hinting::Font`] or [`Hinting::FontOrAuto`], a glyph of a
    /// TrueType face — embedded, or a substitute's — shown in render mode 0,
    /// in a solid colour or a pattern, whose em-to-device 2x2 is axis-aligned
    /// and unstretched (no turn but upside down, no slant, no mirror left to
    /// right, no horizontal scaling) at 1 to 1 024 pixels an em, is fitted by
    /// the face's own instructions (`tinker_pdf_font::hint`) at that size,
    /// where the face's `gasp` asks for it, and drawn standing on the whole
    /// pixel its origin rounds to, which moves it by up to half a pixel on
    /// each axis; spacing still follows `/Widths`. Anti-aliased, the fitted
    /// outline is filled as an outline is; drawn whole or empty, it is made so
    /// by the TrueType scan converter's rules its instructions chose — a pixel
    /// whose centre it holds, and the dropout control `SCANCTRL` and
    /// `SCANTYPE` turn on, which keeps a stem or a stub narrower than a pixel
    /// — rather than by [`RenderOptions::hard_edge`]. Stem darkening
    /// ([`RenderOptions::stem_darkening`]) thickens it after it is fitted. A
    /// CFF glyph — bare, in an `OTTO` face or CID-keyed — and a Type 1 glyph
    /// are fitted the same way by the stems and zones they declare
    /// (`tinker_pdf_font::stem_hints`), and drawn whole or empty keep
    /// [`RenderOptions::hard_edge`]'s rule. Under [`Hinting::Font`] a face
    /// that carries no hints — a TrueType face with no `fpgm`, no `prep` and
    /// no program in the glyph, a CFF or Type 1 glyph that declares no stem
    /// and no edge hint — draws as without it; under [`Hinting::FontOrAuto`]
    /// such a glyph is fitted the same way by the autohinter
    /// (`tinker_pdf_font::autohint`), its face's zones and standard stems
    /// measured from its own outlines once a resource scope
    /// ([`Stats::faces_analysed`]), its x-height on a whole pixel and its
    /// stems whole pixels wide, and drawn whole or empty keeps
    /// [`RenderOptions::hard_edge`]'s rule. Every other glyph draws as
    /// without it; a face whose instructions break a rule of the instruction
    /// set draws those glyphs unhinted and says so
    /// ([`RenderWarning::UnhintedFont`]). `to_svg`, text extraction and a
    /// display list's recorded geometry keep the outline the font states;
    /// [`CommandStream::render`], whose stream holds outlines rather than
    /// font programs, draws them unhinted. Read by [`Page::render`],
    /// [`Page::render_form`], [`Page::render_annotation`] and
    /// [`DisplayList::render`] alike, in a group and in a tiling cell, and a
    /// tile is the page under it.
    pub hinting: Hinting,
    /// Whether the page starts with nothing painted on it rather than white.
    /// Off by default.
    ///
    /// Only a format with an alpha channel can hold *nothing* — `GrayA8`,
    /// `Rgba8`, and `CmykA8` with [`RenderOptions::allow_cmyk`] — so with
    /// `Gray8` or `Rgb8` this changes nothing, and a page comes back on white
    /// as it always has. With one of those, a pixel nothing painted is
    /// `(0, 0, 0, 0)`, a pixel a half-opaque fill covers has an alpha of half,
    /// and an anti-aliased edge has the alpha its coverage gave it: the page as
    /// a layer, for a caller who composites it over something else.
    ///
    /// The page is composited exactly as it is over white, against a backdrop
    /// of nothing instead — 11.3.6's formulas with a backdrop alpha of zero,
    /// which the canvas already computes for every transparency group, where a
    /// group's buffer starts the same way.
    pub transparent: bool,
    /// Whether colour comes back **premultiplied** by alpha. Off by default.
    ///
    /// The canvas composites in straight alpha throughout — `tinker-pdf-raster`'s
    /// compositing documents why, and it is the convention every blend formula
    /// in 11.3 is written in — so this is a conversion at the very end: each
    /// colour component `c` of a pixel with alpha `a` becomes `c·a/255`,
    /// rounded to nearest (there is never a tie: `c·a` is an integer and 255 is
    /// odd). [`Bitmap::premultiplied`] says which the bytes are.
    ///
    /// On a page composited over white every pixel is opaque, and a pixel with
    /// an alpha of 255 is the same in both conventions — so this changes
    /// nothing unless [`RenderOptions::transparent`] is on too, and it is only
    /// meaningful for a format with alpha. It is kept independent of
    /// `transparent` all the same, because a caller whose compositor takes
    /// premultiplied input wants to say so once rather than know which pages
    /// happen to be opaque.
    ///
    /// [`Bitmap::to_png`] writes straight alpha, which is the only kind PNG
    /// has; a premultiplied bitmap is divided back out on the way. That is
    /// exact for a pixel whose alpha is 255 and loses precision below it, the
    /// same precision premultiplying lost: multiplying the PNG's samples by
    /// their alpha again gives back the premultiplied bytes exactly.
    pub premultiplied: bool,
    /// Whether the render counts the work it does and hands the count back as
    /// [`Bitmap::stats`]. Off by default.
    ///
    /// On, the render carries a tally through its resource scopes and its
    /// renderer and reads it out at the end: glyphs shown and outlines
    /// painted, font dictionaries read, images decoded, and the hits and
    /// misses of the five caches a page's resources keep ([`Stats`]). A count
    /// is a property of the page, these options and this build, never of the
    /// machine or the clock, which is what lets a test hold an operation to
    /// the work its input calls for.
    ///
    /// **It changes nothing else.** Nothing reads the tally but the door that
    /// hands it back, so the pixels and the warnings are the ones the same
    /// render returns with it off; and off, there is no tally, and a render
    /// that did not ask pays one untaken branch at each place that would
    /// count, beside the two additions a glyph the renderer makes either way.
    pub stats: bool,
    /// What the render is for — [`Usage::View`], [`Usage::Print`] or
    /// [`Usage::Export`] — or `None`, the default.
    ///
    /// Named, the document's default optional-content configuration applies
    /// its `/AS` entries for that event over the initial states it gives its
    /// groups (ISO 32000-2 8.11.4.4): a group whose `/Usage` says
    /// `/PrintState /OFF`, listed in a print entry, is off in a print render.
    /// An entry's `/View`, `/Print` and `/Export` categories are read, and
    /// its `/Zoom`, `/Language` and `/User` against what the render names:
    /// [`RenderOptions::magnification`], [`LayerOptions::language`] and
    /// [`LayerOptions::user`]. A category with no entry in a group's
    /// `/Usage`, one whose input the render does not state, and one this
    /// build does not read, recommends nothing, and a group is on only if
    /// every recommendation it has is. With none, every group is in the initial
    /// state the configuration gives it — the render every page has always
    /// drawn. Either way the states are bound once a render, and every scope
    /// it opens reads them: its forms, its tiling cells, its annotations'
    /// appearances, and its annotations' own `/OC`.
    ///
    /// It decides which annotations draw by their flags too
    /// ([`RenderOptions::annotations`]): a print render draws those whose
    /// `/Print` is set, and every other — a view, an export, or a render
    /// naming none — those whose `/NoView` is clear. `docs/design/render-usage.md`
    /// reads the clauses.
    pub usage: Option<Usage>,
    /// What the render says about the document's layers: which
    /// optional-content configuration's states it draws, and the groups it
    /// turns on or off over them ([`LayerOptions`]). The default draws `/D`'s
    /// as they are, the render every page has always drawn.
    pub layers: LayerOptions,
    /// The threads a render may spend. [`Parallelism::Serial`] by default.
    ///
    /// Spent on the pages of [`Document::render_pages`], each page rendered
    /// on a thread of the engine's own pool that the call starts and joins,
    /// the bitmaps handed back in page order: each is the one
    /// [`Page::render`] returns serially, byte for byte, warnings included —
    /// a page of a walk draws serially on its thread whatever this says.
    /// And spent on the bands of one page by [`DisplayList::render`] and
    /// [`Page::render`], which records the page to draw it so: the page's
    /// rows cut into as many horizontal bands, each drawn as a region of the
    /// page on a thread of its own and written into one bitmap, the same
    /// bitmap the page drawn whole is and, for a render that runs to its end,
    /// the same warnings. No caller's behaviour changes unless it asks; on
    /// wasm32 no thread starts and the same work runs on the caller.
    pub parallelism: Parallelism,
    /// Draws the page in two colours for high contrast, or `None`, the
    /// default, for its own colours. See [`ForcedColours`].
    pub forced_colours: Option<ForcedColours>,
    /// The classes of content the render leaves out
    /// (`docs/design/render-controls.md`): text, paths, clips, images and
    /// shadings, each `true` to drop it, and the presets [`Cull::TEXT_ONLY`]
    /// and [`Cull::NO_TEXT`]. [`Cull::NONE`], the default, draws everything.
    ///
    /// A class is a kind of call, not what it depicts: text is every glyph
    /// shown, in every rendering mode, and everything a text object draws or
    /// clips — so a Type 3 glyph's paints are text; paths are every fill and
    /// stroke outside a text object, a pattern fill among them; clips are `W`,
    /// `W*` and a form's or a soft mask group's `/BBox`; images are image
    /// XObjects, image masks and inline images; shadings are `sh`. A dropped
    /// call never reaches the renderer — it paints nothing, ends no image run
    /// and raises no warning — and everything else is drawn as the page draws
    /// it, so a text-only render shows its text clipped as the page clips it.
    /// It reaches every scope a render draws: the page, its forms, groups and
    /// soft masks' groups, its tiling cells and its annotations' appearances.
    /// Read by [`Page::render`], [`Page::render_form`],
    /// [`Page::render_annotation`], [`DisplayList::render`] and
    /// [`CommandStream::render`] alike; `to_svg` and text extraction read the
    /// page as it is.
    pub cull: Cull,
    /// The classes of content the render draws in black
    /// (`docs/design/render-controls.md`): text and paths, each `true` to
    /// force it. [`Black::NONE`], the default, keeps every colour.
    ///
    /// A forced call's colour becomes `0 0 0 1 k`'s — light's black, the `K`
    /// plate alone on ink — with no pattern, and nothing else of it changes:
    /// its alpha still fades it and its blend mode still applies. Text forced
    /// black is every glyph and everything a text object paints, a Type 3
    /// glyph's paints and a stencil drawn inside text among them; paths forced
    /// black are every fill and stroke outside one. An image keeps its samples
    /// and a shading its colours. Under [`RenderOptions::forced_colours`]
    /// every paint is black already. It reaches what [`RenderOptions::cull`]
    /// reaches.
    pub black: Black,
    /// A layout-only render (`docs/design/render-controls.md`, "Images a
    /// layout-only pass does not decode"): every image, named or inline, is
    /// drawn as ruling 2's placeholder — the neutral grey `0xBF` over the
    /// image's unit square, clipped as the image would have been, which
    /// covers every pixel its decode would — and none is decoded, so the
    /// render reports no [`RenderWarning::UnsupportedImage`] and no
    /// [`RenderWarning::DamagedImage`]. For where things are rather than what
    /// they show, without the cost of a page's images. Off by default;
    /// [`RenderOptions::cull`]'s images class drops the placeholder too.
    pub layout_only: bool,
    /// The no-interpolation hint: every image is sampled as if its
    /// `/Interpolate` were false (8.9.5.3), so an image that asked to be
    /// smoothed when magnified is drawn as one that did not. Off by default.
    pub no_interpolation: bool,
    /// Culls the render to rectangles of the page's pixels
    /// (`docs/design/render-controls.md`, "Culling to rectangles"), in the
    /// coordinates [`RenderOptions::region`] takes: a fill, a stroke, a glyph,
    /// an image or an `sh` whose bounds miss every rectangle is not painted,
    /// so a viewer drawing what changed pays for what is inside it. Inside
    /// the rectangles the render is the render without them byte for byte,
    /// and nothing wholly outside them is painted; between, a mark that
    /// reaches into one is drawn whole. Clips, groups, soft masks and a
    /// tiling cell's content always run, and a 1-bit page screened by error
    /// diffusion, whose bits carry their neighbours' error, is drawn whole.
    /// `None`, the default, paints everything.
    pub cull_to: Option<Vec<PixelRegion>>,
    /// The no-cache hint (`docs/design/render-controls.md`, "The no-cache
    /// hint"): the render neither reads nor fills the caches whose hits
    /// [`Stats`] counts — the font programs, the decoded images, the compiled
    /// ICC transforms and the glyph outlines a resource scope keeps, the
    /// glyph masks a render keeps, and the document's cache under
    /// [`Document::with_cache_limits`], whose budget it still reads — so it
    /// counts no hit of any of them and leaves each as it was, a display
    /// list's among them. The form scopes, what a scope reads once a name and
    /// a render's decoded streams stay in force, since each bounds work
    /// rather than keeping a result. The pixels and the warnings are the
    /// render's without the hint. Off by default.
    pub no_cache: bool,
}

/// A page drawn in two colours by the coverage of what it paints, for high
/// contrast ([`RenderOptions::forced_colours`],
/// `docs/design/bitmap-toolbox.md`).
///
/// The page starts at `background`, and **every pixel is the background plus
/// its coverage times the difference**: each channel
/// `(foreground * (255 - v) + background * v + 127) / 255`, for `v` the grey
/// the same page draws black on white, written in the bitmap's format as a
/// canvas of it is filled and opaque — [`Bitmap::tint`]'s ramp, foreground
/// at the dark end. In that black-on-white page every fill, stroke and glyph
/// paints opaque black by its own coverage, whatever colour, ink or pattern
/// it was given, a stencil mask included; an image or a shading paints the
/// grey of its own lightness, so its darkness is its coverage too; and no
/// constant alpha, blend mode, soft mask, knockout or group colour space
/// applies, so every paint is opaque and `Normal`. The rounding is the
/// tint's alone, taken once a pixel, not at every overlap of two colours.
///
/// The page is opaque whatever [`RenderOptions::transparent`] says: forced
/// colours start it at the background. Every other option means what it
/// means without them — the scale, the region, the format, anti-aliasing,
/// cancellation, annotations — and a tile is the page's rectangle byte for
/// byte (ruling 5). A [`DisplayList`] renders it as the page does.
///
/// A page of any colours in yellow on black, for a reader who needs the contrast:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder};
/// use tinker_pdf::{Color, ForcedColours, RenderOptions};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.raw(b"0.8 0.8 1 rg 0 0 100 100 re f"));
/// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
/// let colours = ForcedColours {
///     background: Color::BLACK,
///     foreground: Color::rgb(255, 255, 0),
///     fill_to_stroke: false,
/// };
/// let options = RenderOptions { forced_colours: Some(colours), ..RenderOptions::default() };
/// let bitmap = page.render(&options);
/// // What was a pale blue on white.
/// assert_eq!((&bitmap.data[..3], &bitmap.data[597..600]), (&[255, 255, 0][..], &[0, 0, 0][..]));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ForcedColours {
    /// What the page starts at, and what a pixel nothing covers is.
    pub background: Color,
    /// What a pixel wholly covered is.
    pub foreground: Color,
    /// Whether each path fill paints the stroke of its own path in place of
    /// its interior: 8.4.3.2's thinnest line, solid, under the same clip and
    /// with the caps and joins in force — exactly what stroking the path
    /// with `0 w [] 0 d` paints. Glyphs, a Type 3 glyph's own fills among
    /// them, images and shadings are drawn as forced colours draw them.
    pub fill_to_stroke: bool,
}

impl Default for ForcedColours {
    /// Black on white, fills filled.
    fn default() -> Self {
        ForcedColours {
            background: Color::WHITE,
            foreground: Color::BLACK,
            fill_to_stroke: false,
        }
    }
}

impl Default for RenderOptions {
    fn default() -> Self {
        RenderOptions {
            scale: 1.0,
            magnification: 1.0,
            format: PixelFormat::Rgb8,
            cancel: None,
            annotations: true,
            content: true,
            widgets: true,
            other_annotations: true,
            artwork: three_d::ArtworkRendering::default(),
            region: None,
            allow_cmyk: false,
            simulate_overprint: false,
            proof: None,
            proof_intent: None,
            destination: None,
            antialias: true,
            graphics_bits: 8,
            text_bits: 8,
            hard_edge: HardEdge::Half,
            thinnest_line: None,
            hairlines: None,
            subpixel: None,
            text_contrast: 0,
            stem_darkening: false,
            hinting: Hinting::Off,
            transparent: false,
            premultiplied: false,
            stats: false,
            usage: None,
            layers: LayerOptions::default(),
            parallelism: Parallelism::Serial,
            forced_colours: None,
            cull: Cull::NONE,
            black: Black::NONE,
            layout_only: false,
            no_interpolation: false,
            cull_to: None,
            no_cache: false,
        }
    }
}

/// The hairline fix-up of a print render ([`RenderOptions::hairlines`]): what a
/// line is no thinner than.
///
/// 8.4.3.2 asks a line of width 0 for the thinnest that the device has, which on
/// a press of 2 400 dots an inch is nearly invisible and on none is sure to
/// hold; a line stated a twentieth of a point wide fares no better. The fix-up
/// draws each as a line of [`Hairlines::minimum`] is drawn, at whatever
/// resolution.
///
/// A table whose lines are too thin for a press:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder};
/// use tinker_pdf::{Hairlines, PixelFormat, RenderOptions, Usage};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.raw(b"0 w 20 50 160 0 re S 20 20 160 0.02 re f"));
/// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
/// let ink = |hairlines: Option<Hairlines>| {
///     let (usage, format) = (Some(Usage::Print), PixelFormat::Gray8);
///     let options = RenderOptions { hairlines, usage, format, ..RenderOptions::at_dpi(600.0) };
///     page.render(&options).data.iter().filter(|&&grey| grey < 128).count()
/// };
/// assert!(ink(Some(Hairlines::new(0.25))) >= 2 * ink(None));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hairlines {
    /// The least width of a line, in points on the paper, 1/72 inch: 0.25 is
    /// usual for a line of one ink, and more for one that is several inks or is
    /// left open in them. A width that is not a finite number above zero is no
    /// fix-up.
    ///
    /// A stroke of a pen that is thinner is drawn with one of this width,
    /// dashed and adjusted (10.7.5) as it is, and under a transformation that
    /// stretches one way more than another with one no thinner than this in any
    /// direction. A stroke that goes round a shape just filled in the same
    /// paint — `B`, or text made a little bolder by text rendering mode 2 — is
    /// the shape's edge and no line, and keeps its width.
    pub minimum: f64,
    /// Whether a rule drawn as a thin filled rectangle is a line too, as
    /// producers draw the borders of tables and what underlines a word.
    ///
    /// With it, a path that is filled and holds rectangles alone, however they
    /// are turned, has each side of theirs that is shorter than the minimum
    /// brought to it about the rectangle's centre; what several of one path
    /// come to share is painted, and one that cuts a line out of another leaves
    /// the path as it is. A rectangle of no height is one of them, and is seen.
    /// The filled shapes of a Type 3 font's glyphs are its letters and are left
    /// alone, as are clips, images and shadings.
    ///
    /// Without it, only what is stroked is a line. That is for artwork that is
    /// made of strips laid side by side, each its own thin rectangle: brought to
    /// the minimum they lie over one another, which moves an opaque blend by
    /// half of that width and doubles one that is seen through.
    pub filled_rules: bool,
}

impl Hairlines {
    /// Every line no thinner than `minimum` points, those drawn as thin filled
    /// rectangles among them.
    #[must_use]
    pub fn new(minimum: f64) -> Hairlines {
        Hairlines {
            minimum,
            filled_rules: true,
        }
    }
}

/// How a render will be used: the three events a document's usage
/// application dictionaries name (ISO 32000-2 8.11.4.4, Table 101), "one of
/// View, Print, or Export". See [`RenderOptions::usage`].
///
/// A word over a page that is on every print of it and on no screen:
///
/// ```
/// # use tinker_pdf::WriteOptions;
/// # use tinker_pdf::{Dict, Document, DocumentBuilder, FormXObject, LayerUsage, StampPlacement};
/// use tinker_pdf::{RenderOptions, Usage};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # let content = b"0 0 200 100 re f";
/// # let bbox = [0.0, 0.0, 200.0, 100.0];
/// # let word = FormXObject { bbox, matrix: None, group: None, content };
/// # let word = editor.add_form(&word, Dict::new()).ok_or("not a form")?;
/// # let usage = LayerUsage { view: Some(false), print: Some(true), ..LayerUsage::default() };
/// # let layer = editor.add_layer("Copy", false, &usage);
/// # editor.set_layer_of(word, Some(layer));
/// # editor.stamp(0, word, StampPlacement::Over);
/// # let document = Document::open(editor.save(&WriteOptions::default()))?;
/// # let page = document.page(0).ok_or("no page")?;
/// let is_blank = |usage: Usage| {
///     let options = RenderOptions { usage: Some(usage), ..RenderOptions::default() };
///     page.render(&options).is_unicolour()
/// };
/// assert_eq!(is_blank(Usage::View), Some(true));
/// let printed =
///     page.render(&RenderOptions { usage: Some(Usage::Print), ..RenderOptions::default() });
/// assert_eq!(printed.data[..3], [0, 0, 0]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Usage {
    /// Viewed on a screen: the `/AS` entries whose `/Event` is `/View`.
    View,
    /// Printed: the entries whose `/Event` is `/Print`.
    Print,
    /// Saved to a format that does not support optional content, a raster
    /// image among them: the entries whose `/Event` is `/Export`.
    Export,
}

impl Usage {
    /// The `/Event` name a usage application dictionary gives this usage.
    pub(crate) fn event(self) -> &'static [u8] {
        match self {
            Usage::View => b"View",
            Usage::Print => b"Print",
            Usage::Export => b"Export",
        }
    }
}

/// What a render says about a document's layers (8.11.4.3,
/// `docs/design/optional-content-config.md`). See
/// [`RenderOptions::layers`]; the default changes nothing.
///
/// A plan without its measurements, which the document itself shows:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder};
/// use tinker_pdf::{LayerOptions, RenderOptions};
///
/// # let mut builder = DocumentBuilder::new();
/// # let measurements = builder.add_layer("Measurements", true).ok_or("no layers")?;
/// # builder.add_page(200.0, 100.0, |page| {
/// #     page.optional(measurements, |page| page.raw(b"0 0 200 100 re f"));
/// # });
/// let document = Document::open(builder.finish())?;
/// let layers = document.layers();
/// let named = layers.iter().find(|layer| layer.name == "Measurements").ok_or("no such layer")?;
/// let layers =
///     LayerOptions { overrides: vec![(named.reference, false)], ..LayerOptions::default() };
///
/// let page = document.page(0).ok_or("no page")?;
/// assert_eq!(page.render(&RenderOptions::default()).data[..3], [0, 0, 0]);
/// let plan = page.render(&RenderOptions { layers, ..RenderOptions::default() });
/// assert_eq!(plan.data[..3], [255, 255, 255]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct LayerOptions {
    /// The optional-content configuration whose states the render draws:
    /// `None`, the default, for the default configuration `/D`, and `Some(i)`
    /// for the `i`th entry of `/OCProperties /Configs`, the index
    /// [`Document::layer_configurations`] lists it at.
    ///
    /// A chosen configuration is applied to the document as opened: `/D`'s
    /// initial states, then its `/BaseState` — `/ON` or `/OFF` setting every
    /// group `/OCGs` lists, `/Unchanged` leaving each as `/D` set it, a
    /// missing one `/ON` — and its own `/ON` and `/OFF` (Table 99); then its
    /// own `/AS` entries for [`RenderOptions::usage`], none where it has none,
    /// their `/Zoom`, `/Language` and `/User` categories read against
    /// [`RenderOptions::magnification`], [`LayerOptions::language`] and
    /// [`LayerOptions::user`]; and its `/Intent` decides which groups count at
    /// all (8.11.2.3), a group
    /// none of whose intents it holds reading as visible. `/D`'s `/Intent`
    /// decides the same for a render of `/D`. Every state is bound once a
    /// render and read by every scope it opens.
    ///
    /// An index past `/Configs`, or of an entry that is no dictionary,
    /// renders as `/D` and is reported as
    /// [`RenderWarning::UnreadableLayerConfiguration`].
    pub configuration: Option<usize>,
    /// Groups the render turns on (`true`) or off (`false`), each by the
    /// reference [`Document::layers`] hands out, applied in order after the
    /// configuration and its auto-state, so a later override of a group wins
    /// over an earlier one. Empty by default, which changes nothing.
    ///
    /// Turning a group on turns off every other member of each of the
    /// configuration's `/RBGroups` collections the group is in, "If one
    /// group is turned ON, all others shall be turned OFF" (Table 99) — a
    /// configuration other than `/D` that has no `/RBGroups` takes `/D`'s —
    /// and turning one off changes nothing else. The collections constrain
    /// the overrides alone: a configuration whose own `/ON` turns two members
    /// on shows both.
    ///
    /// An override of a group the configuration's `/Locked` lists is refused
    /// — the group keeps its state — and so is a radio-button consequence
    /// that would turn a locked group off; each is reported once a render as
    /// [`RenderWarning::LockedLayer`], by the group's `/Name`. The locks are
    /// the chosen configuration's own, an empty array by default. An override
    /// of a reference `/OCProperties /OCGs` does not list changes nothing, as
    /// it names no group of the document's (8.11.4.2).
    pub overrides: Vec<(ObjRef, bool)>,
    /// The application's language, a language tag such as `es-MX` (14.9.2),
    /// which the auto-state's `/Language` category reads (8.11.4.4); `None`,
    /// the default, or an empty tag, states none, and the category then
    /// recommends nothing. Nothing reads the host's locale.
    ///
    /// Within each usage application dictionary whose `/Category` names
    /// `/Language`, over the groups its `/OCGs` lists that have a readable
    /// `/Usage /Language`: where any group's `/Lang` matches the tag exactly —
    /// the whole tag, ignoring ASCII case — those groups are recommended on
    /// and the others off; where none does but some match its primary
    /// language subtag, what precedes the first hyphen, those of them whose
    /// `/Preferred` is `/ON` are recommended on and the others off; where none
    /// matches either way, all are recommended off. A group without a
    /// `/Language` entry, or with one this build cannot read, is recommended
    /// nothing.
    pub language: Option<String>,
    /// Who the render is for, which the auto-state's `/User` category reads
    /// (8.11.4.4): a group's `/Usage /User` is recommended on where one of its
    /// `/Name` strings equals, exactly, the identification of the kind its
    /// `/Type` names — `/Ind` an individual, `/Ttl` a title, `/Org` an
    /// organisation — and off where none does. One the render does not
    /// state recommends nothing; the default states none. Nothing reads the
    /// host's user.
    pub user: LayerUser,
}

/// The identification of the user a render is for, of each kind a group's
/// `/Usage /User /Type` names (8.11.4.4 Table 100). See
/// [`LayerOptions::user`]; the default states none.
///
/// A price list with a layer for one customer alone, drawn for that one and for another:
///
/// ```
/// # use tinker_pdf::Document;
/// use tinker_pdf::{LayerOptions, LayerUser, RenderOptions, Usage};
///
/// # let file = b"%PDF-1.7
/// # 1 0 obj << /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [5 0 R] /D << /AS
/// #   [<< /Event /View /Category [/User] /OCGs [5 0 R] >>] >> >> >> endobj
/// # 2 0 obj << /Type /Pages /Count 1 /Kids [3 0 R] >> endobj
/// # 3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R
/// #   /Resources << /Properties << /P 5 0 R >> >> >> endobj
/// # 4 0 obj << /Length 37 >> stream
/// # /OC /P BDC 0 0 200 100 re f EMC
/// # endstream endobj
/// # 5 0 obj << /Type /OCG /Name (Rebate) /Usage << /User
/// #   << /Type /Org /Name (Harbour Ltd) >> >> >> endobj
/// # trailer << /Root 1 0 R >>
/// # ";
/// # let document = Document::open(&file[..])?;
/// # let page = document.page(0).ok_or("no page")?;
/// let shown_to = |organisation: &str| {
///     let user =
///         LayerUser { organisation: Some(organisation.to_string()), ..LayerUser::default() };
///     let layers = LayerOptions { user, ..LayerOptions::default() };
///     let options =
///         RenderOptions { layers, usage: Some(Usage::View), ..RenderOptions::default() };
///     page.render(&options).data[0] == 0
/// };
/// assert!(shown_to("Harbour Ltd") && !shown_to("Mill & Sons"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct LayerUser {
    /// An individual's name, compared with a group's `/Name` where its
    /// `/Type` is `/Ind`.
    pub name: Option<String>,
    /// A title or position, compared where the `/Type` is `/Ttl`.
    pub title: Option<String>,
    /// An organisation, compared where the `/Type` is `/Org`.
    pub organisation: Option<String>,
}

impl RenderOptions {
    /// Options rendering at a resolution in dots per inch.
    #[must_use]
    pub fn at_dpi(dpi: f64) -> RenderOptions {
        RenderOptions {
            scale: dpi / 72.0,
            ..RenderOptions::default()
        }
    }

    /// The least width of a line in device pixels, where a point of the page is
    /// `applied` of them: that of [`RenderOptions::hairlines`] in a print
    /// render, and none in any other.
    fn least_line(&self, applied: f64) -> Option<tinker_pdf_render::LeastLine> {
        let hairlines = self
            .hairlines
            .filter(|_| self.usage == Some(Usage::Print))?;
        Some(tinker_pdf_render::LeastLine {
            width: hairlines.minimum * applied,
            filled: hairlines.filled_rules,
        })
    }
}

/// A rendered page.
///
/// A page small and in greys, for a list of documents:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder};
/// use tinker_pdf::{Bitmap, PixelFormat, RenderOptions};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.raw(b"0.8 0.1 0.1 rg 0 0 100 100 re f"));
/// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
/// let bitmap: Bitmap = page.render(&RenderOptions::default());
/// let small = bitmap.scaled(bitmap.width / 4, bitmap.height / 4).ok_or("no picture")?;
/// let grey = small.converted(PixelFormat::Gray8, false).ok_or("no picture")?;
/// assert_eq!((grey.width, grey.height, grey.components()), (50, 25, 1));
/// // The left half is a red, whose light is little, and the right one is paper.
/// assert!(grey.data[0] < 128 && grey.data[49] == 255);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug)]
pub struct Bitmap {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// How pixels are stored.
    pub format: PixelFormat,
    /// Bytes per row.
    pub stride: usize,
    /// The pixels.
    pub data: Vec<u8>,
    /// What the renderer could not do exactly (ruling 2).
    pub warnings: Vec<RenderWarning>,
    /// Whether each colour component has been multiplied by its pixel's
    /// alpha ([`RenderOptions::premultiplied`]).
    ///
    /// `false` for every format without alpha, where the question does not
    /// arise, and for every bitmap [`Bitmap::from_png`] reads, because PNG's
    /// alpha is straight.
    pub premultiplied: bool,
    /// What the render counted, when [`RenderOptions::stats`] asked it to:
    /// the steps of every kind [`Stats`] names that this render took.
    ///
    /// `None` when it was not asked, and for every bitmap made any other way
    /// — [`Bitmap::from_png`]'s, and one a caller builds by hand.
    pub stats: Option<Stats>,
    /// What the colour components are ([`BitmapSpace`]): sRGB light for
    /// every render without a destination and every bitmap
    /// [`Bitmap::from_png`] reads, 8.6.4.4's ink for a page asked for in
    /// `CmykA8` with [`RenderOptions::allow_cmyk`], and a destination's
    /// device values for a render through one.
    pub space: BitmapSpace,
}

/// What a bitmap's colour components are ([`Bitmap::space`];
/// `docs/design/output-pixel-models.md`, "The layout and the label"): a
/// layout says how many there are, and nothing about what they mean.
///
/// What there is to do with a picture before it is shown on a screen:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder};
/// use tinker_pdf::{BitmapSpace, PixelFormat, RenderOptions};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
/// let to_do = |space: &BitmapSpace| match space {
///     BitmapSpace::Srgb => "nothing",
///     BitmapSpace::Ink => "turn its inks into light",
///     _ => "take it through its profile",
/// };
/// let format = PixelFormat::CmykA8;
/// let inks = RenderOptions { format, allow_cmyk: true, ..RenderOptions::default() };
/// assert_eq!(to_do(&page.render(&inks).space), "turn its inks into light");
/// assert_eq!(to_do(&page.render(&RenderOptions::default()).space), "nothing");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum BitmapSpace {
    /// sRGB light, or its grey: every render without a destination.
    Srgb,
    /// 8.6.4.4's ink: a page asked for in `CmykA8` with `allow_cmyk`.
    Ink,
    /// A destination's device values: its data space (`GRAY`, `RGB `,
    /// `CMYK`) and the profile they are values of.
    Device {
        /// The profile's data colour space, as its signature.
        data_space: [u8; 4],
        /// The profile's bytes.
        profile: Arc<[u8]>,
    },
}

impl BitmapSpace {
    /// What a bitmap of `format` a render handed back without a destination
    /// holds: ink for `CmykA8`, sRGB light for every other format.
    pub(crate) fn of_format(format: PixelFormat) -> BitmapSpace {
        if format == PixelFormat::CmykA8 {
            BitmapSpace::Ink
        } else {
            BitmapSpace::Srgb
        }
    }
}

impl Bitmap {
    /// How many bytes each pixel occupies: a byte a component, and two at
    /// sixteen bits.
    #[must_use]
    pub fn components(&self) -> usize {
        self.format.pixel_bytes()
    }

    /// The toolbox's view of this bitmap: its fields, beside its bytes.
    fn layout(&self) -> tinker_pdf_raster::toolbox::Layout {
        tinker_pdf_raster::toolbox::Layout {
            format: self.format,
            width: self.width,
            height: self.height,
            stride: self.stride,
            premultiplied: self.premultiplied,
        }
    }

    // ---- The toolbox (`docs/design/bitmap-toolbox.md`) ----------------------
    //
    // Each is one call into `tinker_pdf_raster::toolbox`, where the arithmetic
    // is, beside that of the canvas. Every map acts on straight colour — a
    // premultiplied bitmap is straightened a pixel at a time and premultiplied
    // again — never writes an alpha byte or a row's padding, and changes
    // nothing on a bitmap that is not a picture, `to_png`'s condition; every
    // reduction answers `None` for one. A bitmap of sixteen bits goes through
    // all of it at sixteen bits, the top byte of each sample of what comes out
    // the one that the bitmap of bytes has there.

    /// Every tone component through gamma's table, `floor(255 * pow(v / 255,
    /// gamma) + 0.5)`: a grey or an RGB component `v` becomes `T[v]`, an ink
    /// `255 - T[255 - v]` (an ink is the light it takes away), a Lab bitmap's
    /// `L*` byte `T[v]` with `a*` and `b*` kept. One is the identity, below one
    /// lightens and above darkens; a `gamma` that is not finite and greater
    /// than zero changes nothing.
    ///
    /// A sample `S` of sixteen bits goes through the same curve over all of its
    /// bits, `floor(65 535 * pow(S / 65 535, gamma) + 0.5)`, and its top byte is
    /// the one that a bitmap of bytes has there. So it is with everything that
    /// is done to a bitmap here (`docs/design/bitmap-toolbox.md`, "At sixteen
    /// bits").
    ///
    /// Grey writing that is to be darker, on paper that stays white:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder, PixelFormat, RenderOptions};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(100.0, 100.0, |page| page.raw(b"0.6 g 0 0 50 100 re f"));
    /// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
    /// # let options = RenderOptions { format: PixelFormat::Gray8, ..RenderOptions::default() };
    /// let mut bitmap = page.render(&options);
    /// let was = (bitmap.data[0], bitmap.data[99]);
    /// bitmap.gamma(2.0);
    /// assert_eq!((was, (bitmap.data[0], bitmap.data[99])), ((153, 255), (92, 255)));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn gamma(&mut self, gamma: f64) {
        let layout = self.layout();
        tinker_pdf_raster::toolbox::gamma(&layout, &mut self.data, gamma);
    }

    /// Every colour byte `v` becomes `255 - v`, in every format: light
    /// complemented, ink the ink of the complementary light, Lab's `L*` turned
    /// over and `a*` and `b*` reflected. A sample of sixteen bits becomes
    /// `65 535 - S`.
    pub fn invert(&mut self) {
        let layout = self.layout();
        tinker_pdf_raster::toolbox::invert(&layout, &mut self.data);
    }

    /// Lightness inverted and chroma kept, for a dark reading mode: each sRGB
    /// component `c` becomes `clamp(c + 255 - 2Y, 0, 255)` for the pixel's
    /// lightness `Y` ([`Color::luma`]) — T.871's YCbCr with `Y` turned over —
    /// a grey `255 - v`, and a Lab bitmap's `L*` byte `255 - L` with `a*` and
    /// `b*` kept. An ink bitmap goes through light and back, so its split is
    /// re-derived: a rich black comes back as black ink alone.
    ///
    /// A page for reading at night, whose red stays a red, where [`Bitmap::invert`] makes a green
    /// of it:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder, RenderOptions};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(100.0, 100.0, |page| page.raw(b"0.8 0.1 0.1 rg 0 0 50 100 re f"));
    /// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
    /// let mut night = page.render(&RenderOptions::default());
    /// let mut negative = night.clone();
    /// night.invert_luminance();
    /// negative.invert();
    /// for picture in [&night, &negative] {
    ///     assert_eq!(picture.data[297..300], [0, 0, 0], "the paper is black");
    /// }
    /// assert!(night.data[0] > night.data[1] && negative.data[0] < negative.data[1]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn invert_luminance(&mut self) {
        let layout = self.layout();
        tinker_pdf_raster::toolbox::invert_luminance(&layout, &mut self.data);
    }

    /// Every pixel's lightness `Y` placed on the ramp from `dark` to `light`,
    /// each sRGB channel `(dark * (255 - Y) + light * Y + 127) / 255`, and the
    /// ramp's colour written in this bitmap's format as a canvas of it is
    /// filled. Black goes to `dark` and white to `light`; the two colours'
    /// alphas are not read.
    ///
    /// Brown on cream, as an old book has it:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder, RenderOptions};
    /// use tinker_pdf::Color;
    ///
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(100.0, 100.0, |page| page.raw(b"0 0 50 100 re f"));
    /// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
    /// let mut bitmap = page.render(&RenderOptions::default());
    /// bitmap.tint(Color::rgb(80, 50, 20), Color::rgb(250, 240, 220));
    /// assert_eq!(bitmap.data[..3], [80, 50, 20]);
    /// assert_eq!(bitmap.data[297..300], [250, 240, 220]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn tint(&mut self, dark: Color, light: Color) {
        let layout = self.layout();
        tinker_pdf_raster::toolbox::tint(&layout, &mut self.data, dark, light);
    }

    /// Every pixel its own lightness, in its own format: RGB `(Y, Y, Y)`, ink
    /// black ink alone, Lab its `L*` with `a*` and `b*` neutral; a grey bitmap
    /// is unchanged.
    pub fn grayscale(&mut self) {
        let layout = self.layout();
        tinker_pdf_raster::toolbox::grayscale(&layout, &mut self.data);
    }

    /// How many distinct pixels this bitmap holds, every byte compared as
    /// stored — alpha included, premultiplied or not — or `limit` once that
    /// many are found: counting stops there, so it holds at most `limit`
    /// pixels however large the bitmap is.
    #[must_use]
    pub fn colour_count(&self, limit: usize) -> Option<usize> {
        tinker_pdf_raster::toolbox::colour_count(&self.layout(), &self.data, limit)
    }

    /// Whether every pixel is the same, every byte compared as stored.
    #[must_use]
    pub fn is_unicolour(&self) -> Option<bool> {
        tinker_pdf_raster::toolbox::is_unicolour(&self.layout(), &self.data)
    }

    /// Whether every pixel is opaque black or opaque white: its sRGB `(0, 0,
    /// 0)` or `(255, 255, 255)`, read as a canvas reads its format, and its
    /// alpha, where the format has one, 255. An ink pixel of all four inks is
    /// black, as one of black ink alone is. At sixteen bits a white is 65 535 in
    /// each, and one a bit short of that is none.
    ///
    /// How little a page can be kept in:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder, RenderOptions};
    /// use tinker_pdf::Bitmap;
    ///
    /// fn kept(page: &Bitmap) -> Option<&'static str> {
    ///     Some(match () {
    ///         () if page.is_unicolour()? => "nothing",
    ///         () if page.is_monochrome()? => "a bit for each pixel",
    ///         () if page.colour_count(257)? <= 256 => "a palette",
    ///         () => "all of its colours",
    ///     })
    /// }
    ///
    /// # let mut builder = DocumentBuilder::new();
    /// # for content in ["", "20 20 60 60 re f", "20 20 60 60 re f 1 0 0 rg 80 80 9 9 re f"] {
    /// #     builder.add_page(100.0, 100.0, |page| page.raw(content.as_bytes()));
    /// # }
    /// # let document = Document::open(builder.finish())?;
    /// let pages = document.pages().into_iter().map(|page| page.render(&RenderOptions::default()));
    /// let all: Option<Vec<&str>> = pages.map(|page| kept(&page)).collect();
    /// assert_eq!(all, Some(vec!["nothing", "a bit for each pixel", "a palette"]));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn is_monochrome(&self) -> Option<bool> {
        tinker_pdf_raster::toolbox::is_monochrome(&self.layout(), &self.data)
    }

    /// This bitmap resized to `width` by `height` through the image sampler's
    /// area filter: every pixel the average of the rectangle of this bitmap it
    /// covers — `[x · W / width, (x + 1) · W / width)` across, and likewise
    /// down — each pixel under it weighted by how much of it the rectangle
    /// covers and each component rounded half up. That is one rule down and up, at
    /// any ratio: shrunk, a pixel is an exact average; grown, a pixel inside
    /// one of this bitmap's is that pixel, and one across a boundary the two
    /// weighted by their share.
    ///
    /// Colour is averaged premultiplied, so a transparent pixel's colour
    /// carries no weight, and handed back as this bitmap holds it, straight
    /// or premultiplied; every channel of every format, ink and Lab
    /// included, takes the same weights, and alpha is averaged as a channel.
    /// The result's rows are packed, and it keeps this bitmap's format,
    /// premultiplied flag and warnings; its `stats` is `None`.
    ///
    /// A scale to this bitmap's own size is a copy of it, stride and all.
    /// `None` on a bitmap that is not a picture, `to_png`'s condition, for a
    /// width or height of zero, and for a result whose bytes cannot be
    /// allocated.
    #[must_use]
    pub fn scaled(&self, width: u32, height: u32) -> Option<Bitmap> {
        let (layout, data) =
            tinker_pdf_raster::toolbox::scale(&self.layout(), &self.data, width, height)?;
        Some(self.with_pixels(layout, data))
    }

    /// One pixel of each `x` by `y` block of this bitmap, the first: the
    /// result is `ceil(width / x)` by `ceil(height / y)`, and its pixel
    /// `(X, Y)` is this bitmap's `(X · x, Y · y)`, every byte as it is stored.
    /// The result's rows are packed, and it keeps this bitmap's format,
    /// premultiplied flag and warnings; its `stats` is `None`.
    ///
    /// A factor of one on both axes is a copy of this bitmap, stride and all.
    /// `None` on a bitmap that is not a picture, for a factor of zero, and
    /// for a result whose bytes cannot be allocated.
    ///
    /// How dark a page is, from one pixel in sixty-four:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder, RenderOptions};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |page| page.raw(b"0 0 0.4 rg 0 0 50 100 re f"));
    /// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
    /// let bitmap = page.render(&RenderOptions::at_dpi(288.0));
    /// let mut sample = bitmap.subsampled(8, 8).ok_or("no picture")?;
    /// sample.grayscale();
    /// let lightness: Vec<u8> = sample.data.iter().step_by(3).copied().collect();
    /// let dark = lightness.iter().filter(|&&one| one < 128).count();
    /// assert_eq!((lightness.len(), dark), (5000, 1250), "a quarter of it");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn subsampled(&self, x: u32, y: u32) -> Option<Bitmap> {
        let (layout, data) =
            tinker_pdf_raster::toolbox::subsample(&self.layout(), &self.data, x, y)?;
        Some(self.with_pixels(layout, data))
    }

    /// This bitmap re-expressed in `format`, premultiplied when
    /// `premultiplied` asks and `format` has an alpha: each pixel decoded to
    /// straight sRGB and alpha as a canvas of this bitmap's format reads it —
    /// a premultiplied pixel straightened first, ink through 8.6.4.4's
    /// relation, Lab back out of `L*a*b*` — and written as a canvas of
    /// `format` is filled: grey by [`Color::luma`], ink by the
    /// maximum-undercolour-removal inverse, Lab through `L*a*b*`, `Bgr8` and
    /// `Bgra8` blue first. The alpha is carried where both formats have one,
    /// is 255 where this bitmap has none, and is dropped, the straight colour
    /// kept, where `format` has none.
    ///
    /// A same-format conversion never goes through a colour, so an ink
    /// bitmap's split survives it: its colour is only straightened or
    /// premultiplied, byte by byte, and a format converted to itself,
    /// premultiplied as it already is, is a copy of this bitmap, stride and
    /// all. Otherwise the result's rows are packed; it carries this bitmap's
    /// warnings, and its `stats` is `None`.
    ///
    /// Between two formats of sixteen bits it is the same relation over the
    /// whole of each sample. A byte becomes the sample `257 * v`, which is as
    /// much of 65 535 as it is of 255; and into a format of bytes it is the top
    /// bytes that are converted.
    ///
    /// `None` on a bitmap that is not a picture, `to_png`'s condition, for a
    /// `format` of [`PixelFormat::Plates`] — tints of colorants a colour does
    /// not name — and for a result whose bytes cannot be allocated.
    #[must_use]
    pub fn converted(&self, format: PixelFormat, premultiplied: bool) -> Option<Bitmap> {
        let (layout, data) =
            tinker_pdf_raster::toolbox::convert(&self.layout(), &self.data, format, premultiplied)?;
        Some(self.with_pixels(layout, data))
    }

    /// A bitmap of the toolbox's `layout` and `data`, carrying this one's
    /// warnings: the picture is still the render they describe.
    fn with_pixels(&self, layout: tinker_pdf_raster::toolbox::Layout, data: Vec<u8>) -> Bitmap {
        // The toolbox reads components as light: a layout it keeps keeps
        // what they mean, and one it converts to is what that layout holds.
        let space = if layout.format == self.format {
            self.space.clone()
        } else {
            BitmapSpace::of_format(layout.format)
        };
        Bitmap {
            width: layout.width,
            height: layout.height,
            format: layout.format,
            stride: layout.stride,
            data,
            warnings: self.warnings.clone(),
            premultiplied: layout.premultiplied,
            stats: None,
            space,
        }
    }

    /// This bitmap as a complete PNG file (ISO/IEC 15948), 8 bits a component.
    ///
    /// `None` exactly when the bitmap is not a picture: a zero `width` or
    /// `height`, a `stride` narrower than one row, or a `data` shorter than
    /// the rows the other three fields promise. There is nothing to degrade
    /// to — a PNG with no pixels is not a smaller PNG. A bitmap in
    /// [`PixelFormat::Plates`], which no render returns and only a caller
    /// builds, is not a picture either: its spot channels are tints of
    /// colorants whose colours it does not carry, so it has no light to
    /// write.
    ///
    /// [`Page::render`] produces a picture for every page, at every scale, and
    /// for every [`RenderOptions::region`] that meets the page: a page is at
    /// least one pixel and its buffer is sized from its own dimensions. The one
    /// way to render a bitmap that is not a picture is to ask for a region
    /// wholly off the page, which trims to nothing and says so with
    /// [`RenderWarning::RegionClamped`]. `Bitmap`'s fields are public besides,
    /// so a caller may always build one by hand.
    ///
    /// # Every format, and the three that cannot be written as they are
    ///
    /// PNG has five colour types — 0 grey, 2 truecolour, 3 indexed, 4 grey
    /// with alpha, 6 truecolour with alpha — and **no CMYK and no Lab**. Four
    /// of the nine [`PixelFormat`]s are one of those layouts already and are
    /// written byte for byte, and two are those layouts blue first, written
    /// red first as PNG stores them. Two more are converted here, and the
    /// conversion is the point rather than a detail; the last is plates,
    /// which has no light to write:
    ///
    /// | `PixelFormat` | Colour type | What happens |
    /// | --- | --- | --- |
    /// | `Gray8` | 0 | the bytes, unchanged |
    /// | `Rgb8` | 2 | the bytes, unchanged |
    /// | `GrayA8` | 4 | the bytes, unchanged |
    /// | `Rgba8` | 6 | the bytes, unchanged |
    /// | `Bgr8` | 2 | reordered red first: the `Rgb8` render's file |
    /// | `Bgra8` | 6 | reordered red first, alpha kept: the `Rgba8` render's file |
    /// | `CmykA8` | 6 | 8.6.4.4's device relation, ink to light; alpha kept |
    /// | `LabA8` | 6 | `L*a*b*` decoded back to sRGB; alpha kept |
    /// | `Plates` | — | `None`: tints of colorants whose colours the bitmap does not carry |
    /// | `Gray16` | 0 | the top bytes: the `Gray8` render's file |
    /// | `Rgb16` | 2 | the top bytes: the `Rgb8` render's file |
    /// | `GrayA16` | 4 | the top bytes: the `GrayA8` render's file |
    /// | `Rgba16` | 6 | the top bytes: the `Rgba8` render's file |
    /// | `Bgr16` | 2 | the top bytes reordered red first: the `Rgb8` render's file |
    /// | `Bgra16` | 6 | the top bytes reordered red first: the `Rgba8` render's file |
    /// | `CmykA16` | 6 | the top bytes, ink to light as `CmykA8`'s are |
    /// | `LabA16` | 6 | the top bytes, decoded back to sRGB as `LabA8`'s are |
    /// | `Plates16` | — | `None`, as `Plates` |
    ///
    /// `tinker_pdf_render::page_format`'s own doc already argues why this must
    /// happen rather than being refused or passed through: a `Bitmap` says how
    /// many components it has and **nothing about what they mean**, so a
    /// consumer reading three bytes and calling them red, green and blue is
    /// handed ink and produces a picture that looks almost right. That is why
    /// `CmykA8` is a page format only for a caller who asks for it by name
    /// *and* sets [`RenderOptions::allow_cmyk`]. It is constructible besides —
    /// the fields are public, and a transparency group compositing over ink
    /// (11.6.6) is a real buffer of this shape — so this method has to be
    /// total over all eighteen, and writing four components under colour type 6
    /// would put cyan, magenta and yellow into a file labelled RGB. An ink page
    /// written here is the light it stands for, byte for byte what the same
    /// render without `allow_cmyk` would have returned.
    ///
    /// # Eight bits, and what the round trip is therefore at
    ///
    /// Table 11.1 permits 16-bit components for four of the five colour types
    /// and this writes none: a 16-bit bitmap is written as its top bytes,
    /// which are the 8-bit render's bytes, so its file is that render's file
    /// until FO-05 writes the sixteen bits (`docs/design/sixteen-bit.md`).
    /// **A 16-bit PNG read into a `Bitmap` and written back out comes back at
    /// 8-bit precision**, which is the precision [`Bitmap::from_png`] reads.
    ///
    /// [`Bitmap::from_png`] is the other direction, and for the four formats
    /// written byte for byte it is an exact inverse: dimensions, stride and
    /// bytes all come back as they went out.
    ///
    /// ```
    /// # let mut builder = tinker_pdf::DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |page| page.raw(b"0.2 0.3 0.6 rg 20 20 60 60 re f"));
    /// # let page = tinker_pdf::Document::open(builder.finish())?.page(0).ok_or("no page")?;
    /// let bitmap = page.render(&tinker_pdf::RenderOptions::at_dpi(150.0));
    /// let file: Vec<u8> = bitmap.to_png().ok_or("not a picture")?;
    /// assert_eq!(tinker_pdf::Bitmap::from_png(&file)?.data, bitmap.data);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn to_png(&self) -> Option<Vec<u8>> {
        self.png(None, 0)
    }

    /// [`Bitmap::to_png`], counting: the file, and what writing it held
    /// ([`Stats`]) — `png_image_scratch`, the most bytes held at once in
    /// buffers sized from the image, and `png_peak`, the most held at once
    /// with the file. A bitmap in one of the four layouts PNG has is written
    /// with none of the first, its rows streamed into the file; a
    /// premultiplied one holds its straightened copy, a `Bgr8` or `Bgra8` one
    /// its copy reordered red first, and a `CmykA8` or `LabA8` one its RGBA
    /// copy. Beside `None`, nothing was written and the counts are zero.
    ///
    /// A layout that PNG has is written as it stands, and one that it has not from a copy:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder, PixelFormat, RenderOptions};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |page| page.raw(b"20 20 60 60 re f"));
    /// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
    /// let copied = |format| {
    ///     let bitmap = page.render(&RenderOptions { format, ..RenderOptions::default() });
    ///     let (file, stats) = bitmap.to_png_counted();
    ///     file.map(|_| stats.png_image_scratch)
    /// };
    /// assert_eq!(copied(PixelFormat::Rgb8), Some(0));
    /// assert_eq!(copied(PixelFormat::Bgr8), Some(200 * 100 * 3));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn to_png_counted(&self) -> (Option<Vec<u8>>, Stats) {
        let work = stats::begin();
        let png = self.png(Some(&work), 0);
        (png, work.stats())
    }

    /// The PNG file, `copies` bytes of copies of the image held beside it,
    /// what it held counted into `work` when it is counting: a destination's
    /// grey or RGB device values written as they are with their profile in
    /// an `iCCP` chunk (ISO/IEC 15948 11.3.3.3), so a reader that manages
    /// colour reads them as the light they are, and its CMYK device values
    /// not at all — PNG has no colour type for them, and writing them as
    /// light would be a conversion through the profile this does not make.
    fn png(&self, work: Option<&stats::Work>, copies: usize) -> Option<Vec<u8>> {
        match &self.space {
            BitmapSpace::Device {
                data_space,
                profile,
            } => {
                if data_space == b"CMYK" {
                    return None;
                }
                let file = self.png_written(work, copies)?;
                tinker_pdf_filters::png_with_profile(&file, b"ICC profile", profile)
            }
            BitmapSpace::Srgb | BitmapSpace::Ink => self.png_written(work, copies),
        }
    }

    /// [`Bitmap::png`]'s file of the samples as they stand.
    fn png_written(&self, work: Option<&stats::Work>, copies: usize) -> Option<Vec<u8>> {
        use tinker_pdf_filters::{png_encode_counted, PngColour, PngSource};

        // PNG's alpha is straight, so premultiplied colour is divided back
        // out first, into a copy; see `RenderOptions::premultiplied` for what
        // that keeps.
        // A 16-bit bitmap is written below as its top bytes, which are
        // straightened there.
        if self.premultiplied && !self.format.is_wide() {
            let straight = self.straightened()?;
            return straight.png_written(work, copies + straight.data.capacity());
        }

        // The four formats PNG already has a colour type for: no copy, and the
        // stride is handed through rather than flattened, because a padded
        // buffer's padding is not pixels.
        let direct = |colour: PngColour| PngSource {
            width: self.width,
            height: self.height,
            colour,
            stride: self.stride,
            data: &self.data,
        };
        let converted: Vec<u8>;
        let (source, copies) = match self.format {
            PixelFormat::Gray8 => (direct(PngColour::Grey), copies),
            PixelFormat::GrayA8 => (direct(PngColour::GreyAlpha), copies),
            PixelFormat::Rgb8 => (direct(PngColour::Rgb), copies),
            PixelFormat::Rgba8 => (direct(PngColour::Rgba), copies),
            // Light in another order: PNG's is red first, so a copy reordered.
            PixelFormat::Bgr8 | PixelFormat::Bgra8 => {
                converted = self.red_first()?;
                let colour = if self.format.has_alpha() {
                    PngColour::Rgba
                } else {
                    PngColour::Rgb
                };
                let source = PngSource {
                    width: self.width,
                    height: self.height,
                    colour,
                    stride: self.width as usize * self.format.components(),
                    data: &converted,
                };
                (source, copies + converted.capacity())
            }
            // Plates are tints of colorants a bitmap does not name, so there
            // is no light to write: see `Bitmap::to_png`.
            PixelFormat::Plates { .. } | PixelFormat::Plates16 { .. } => return None,
            // Sixteen bits a component: the top bytes, as the 8-bit format's
            // file, until FO-05 writes the sixteen (`docs/design/sixteen-bit.md`).
            PixelFormat::Gray16
            | PixelFormat::GrayA16
            | PixelFormat::Rgb16
            | PixelFormat::Rgba16
            | PixelFormat::CmykA16
            | PixelFormat::LabA16
            | PixelFormat::Bgr16
            | PixelFormat::Bgra16 => {
                let top = self.top_bytes()?;
                return top.png_written(work, copies + top.data.capacity());
            }
            PixelFormat::CmykA8 | PixelFormat::LabA8 => {
                converted = self.to_rgba()?;
                let source = PngSource {
                    width: self.width,
                    height: self.height,
                    colour: PngColour::Rgba,
                    stride: self.width as usize * 4,
                    data: &converted,
                };
                (source, copies + converted.capacity())
            }
        };
        let (file, held) = png_encode_counted(&source).ok()?;
        stats::png_held(work, copies + held.image_scratch, copies + held.peak);
        Some(file)
    }

    /// Multiplies every colour component by its pixel's alpha, in place, and
    /// records that it has. A format without alpha, or a bitmap that already
    /// is, is left alone.
    ///
    /// Row by row over `stride`, so a padded buffer's padding is not touched,
    /// and a row the buffer is too short to hold is skipped rather than read
    /// past (ruling 1: the fields are public).
    fn premultiply(&mut self) {
        if self.premultiplied || !self.format.has_alpha() {
            return;
        }
        if self.format.is_wide() {
            self.premultiply_wide();
            return;
        }
        let components = self.format.components();
        let colours = components - 1;
        let row_bytes = (self.width as usize).saturating_mul(components);
        for y in 0..self.height as usize {
            let Some(row) = y
                .checked_mul(self.stride)
                .and_then(|at| self.data.get_mut(at..at.checked_add(row_bytes)?))
            else {
                break;
            };
            for pixel in row.chunks_exact_mut(components) {
                // `chunks_exact_mut` hands out exactly `components` bytes, so
                // the alpha is the one byte after the colours.
                let (colour, alpha) = pixel.split_at_mut(colours);
                let a = u32::from(alpha.first().copied().unwrap_or(255));
                for c in colour {
                    // round(c·a/255): `c·a` is an integer and 255 is odd, so
                    // the fraction is never exactly a half.
                    *c = ((u32::from(*c) * a + 127) / 255) as u8;
                }
            }
        }
        self.premultiplied = true;
    }

    /// [`Bitmap::premultiply`] at sixteen bits (`docs/design/sixteen-bit.md`):
    /// each colour sample `C` of a pixel with alpha `A` becomes `mul16(C, A)`,
    /// `(C·A + 32 767) / 65 535`, held to today's `round(c·a/255)` of the top
    /// bytes, so the top bytes are the 8-bit render's premultiplied bytes.
    fn premultiply_wide(&mut self) {
        let pixel_bytes = self.format.pixel_bytes();
        let colours = self.format.components() - 1;
        let row_bytes = (self.width as usize).saturating_mul(pixel_bytes);
        let sample = |bytes: &[u8]| match bytes {
            [high, low, ..] => u32::from(u16::from_be_bytes([*high, *low])),
            _ => 0,
        };
        for y in 0..self.height as usize {
            let Some(row) = y
                .checked_mul(self.stride)
                .and_then(|at| self.data.get_mut(at..at.checked_add(row_bytes)?))
            else {
                break;
            };
            for pixel in row.chunks_exact_mut(pixel_bytes) {
                let (colour, alpha) = pixel.split_at_mut(2 * colours);
                let a = sample(alpha);
                for c in colour.chunks_exact_mut(2) {
                    let value = sample(c);
                    // `c·a` is an integer and 255 is odd: never a tie.
                    let today = ((value >> 8) * (a >> 8) + 127) / 255;
                    let product = ((u64::from(value) * u64::from(a) + 32_767) / 65_535) as u32;
                    let held = product.clamp(256 * today, 256 * today + 255);
                    c.copy_from_slice(&(held as u16).to_be_bytes());
                }
            }
        }
        self.premultiplied = true;
    }

    /// A straight-alpha copy of a premultiplied bitmap: [`Bitmap::converted`]
    /// to its own format, straight — `round(c·255/a)`, clamped to 255 for a
    /// component the premultiplied convention does not allow (`c > a`), and
    /// zero where the alpha is: nothing is painted there and there is no
    /// colour to recover.
    ///
    /// `None` when the bitmap is not a picture, the same condition
    /// [`Bitmap::to_png`] answers `None` for.
    fn straightened(&self) -> Option<Bitmap> {
        let (layout, data) =
            tinker_pdf_raster::toolbox::convert(&self.layout(), &self.data, self.format, false)?;
        Some(Bitmap {
            warnings: Vec::new(),
            stats: None,
            ..self.with_pixels(layout, data)
        })
    }

    /// A blue-first bitmap's rows packed red first, its alpha kept where it
    /// was: what PNG's colour types 2 and 6 store — [`Bitmap::converted`] to
    /// `Rgb8` or `Rgba8`, straight.
    ///
    /// `None` when the bitmap is not a picture, the same condition
    /// [`Bitmap::to_png`] answers `None` for.
    fn red_first(&self) -> Option<Vec<u8>> {
        let format = if self.format.has_alpha() {
            PixelFormat::Rgba8
        } else {
            PixelFormat::Rgb8
        };
        tinker_pdf_raster::toolbox::convert(&self.layout(), &self.data, format, false)
            .map(|(_, data)| data)
    }

    /// The two formats PNG cannot carry, as straight RGBA: [`Bitmap::converted`]
    /// to `Rgba8`, ink through 8.6.4.4's relation and Lab back out of the
    /// `L/100`, `(a + 128)/255`, `(b + 128)/255` encoding `PixelFormat::LabA8`
    /// documents, each the canvas's own reading of its format.
    ///
    /// Both keep their alpha, which is what makes truecolour-with-alpha the
    /// right target for each: a `CmykA8` pixel is five bytes and a `LabA8` one
    /// is four, and both carry an alpha that a three-component target would
    /// have to drop or composite against a background nobody asked for.
    ///
    /// `None` when the bitmap is not a picture — the same condition
    /// [`Bitmap::to_png`] answers `None` for, found here first because this
    /// is where the bytes are read.
    fn to_rgba(&self) -> Option<Vec<u8>> {
        tinker_pdf_raster::toolbox::convert(&self.layout(), &self.data, PixelFormat::Rgba8, false)
            .map(|(_, data)| data)
    }

    /// A 16-bit bitmap's top bytes in its 8-bit format, packed, its
    /// premultiplied flag and space kept: by (A) the 8-bit render's bytes
    /// (`docs/design/sixteen-bit.md`). `None` where a row the fields promise
    /// is not in the bytes.
    fn top_bytes(&self) -> Option<Bitmap> {
        let format = self.format.narrow();
        let row = (self.width as usize).checked_mul(format.components())?;
        let mut data = Vec::with_capacity(row.checked_mul(self.height as usize)?);
        for y in 0..self.height as usize {
            let start = y.checked_mul(self.stride)?;
            let wide = self
                .data
                .get(start..start.checked_add(row.checked_mul(2)?)?)?;
            data.extend(wide.iter().step_by(2));
        }
        Some(Bitmap {
            width: self.width,
            height: self.height,
            format,
            stride: row,
            data,
            warnings: Vec::new(),
            premultiplied: self.premultiplied,
            stats: None,
            space: self.space.clone(),
        })
    }
}

/// Why a document could not be opened.
///
/// **`#[non_exhaustive]`**, from gap 29 milestone 4, which is what let
/// milestone 5 add [`OpenError::UnsupportedArchive`] without a second break.
/// Gaps 30 and 31 expect their own. `Copy`, `PartialEq` and `Eq` are kept,
/// because `tests/tinker_parity.rs` compares values of this type by ruling 12.
/// `Clone` but not `Copy`: [`OpenError::SourceUnavailable`] carries the range
/// that was wanted, and a range is not `Copy`. Naming the bytes is worth more
/// than the convenience — a host told only "a range was missing" has to guess
/// which one to fetch, which is the whole question it needed answered.
///
/// What to say to a person whose file does not open:
///
/// ```
/// use tinker_pdf::{ArchiveRefusal, Document, OpenError};
///
/// let told = |bytes: &[u8]| match Document::open(bytes) {
///     Ok(document) => format!("{} pages", document.page_count()),
///     Err(OpenError::NotAPdf | OpenError::Empty) => "This is no document.".to_string(),
///     Err(OpenError::UnsupportedArchive(ArchiveRefusal::Encrypted)) => {
///         "This needs a password that cannot be given here.".to_string()
///     }
///     Err(other) => format!("This cannot be opened: {other}."),
/// };
/// assert_eq!(told(b"Dear Sir,"), "This is no document.");
/// assert!(told(b"PK\x03\x04 and no more").starts_with("This cannot be opened: "));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum OpenError {
    /// Nothing in the bytes resembles a PDF: not one indirect object could be
    /// found, even after a full rescan.
    ///
    /// Failing to be a PDF is not the same as failing to be a *document*: a
    /// container this build recognises and cannot page gets its own answer
    /// rather than being collapsed into this one.
    ///
    /// Remedy: look at what the file is. It is no format that the engine opens,
    /// or nothing of one is left in it.
    NotAPdf,
    /// The bytes are empty.
    ///
    /// Distinguished from [`OpenError::NotAPdf`] because it is almost always a
    /// caller's bug — a path that did not exist, a stream not read to the end —
    /// rather than a bad document, and telling the two apart is the difference
    /// between checking the file and checking the code.
    ///
    /// Remedy: get the file again: there is nothing in it.
    Empty,
    /// The bytes are a container this build recognises and cannot open as a
    /// document.
    ///
    /// The reason is named rather than collapsed into [`OpenError::NotAPdf`],
    /// because "I do not read CBR" and "this is not a document" are different
    /// answers and a host shows different things for them. See
    /// [`ArchiveRefusal`].
    UnsupportedArchive(ArchiveRefusal),
    /// The bytes are of a format that this build was made without what opens it:
    /// a build with this part of the engine opens them, or says what is wrong with
    /// them.
    ///
    /// Remedy: build the engine with the feature that [`BuildFeature::name`] names, which
    /// the features it has by default all are.
    NotInThisBuild(BuildFeature),
    /// The bytes are a gzip file (RFC 1952) that does not read, or that wraps more
    /// than one open takes out of it. What a whole one wraps is opened as any other
    /// bytes are, and refused by that one's error.
    Gzip(GzipRefusal),
    /// A [`ByteSource`] could not supply the bytes an open must have.
    ///
    /// Only [`Document::open_streaming`] produces it, and the right response
    /// is the opposite of [`OpenError::NotAPdf`]'s: fetch the range the
    /// [`SourceMiss`] names and call again. Collapsing the two — which this
    /// enum did until the C ABI needed to tell a host which one had happened —
    /// makes the seam unusable for the thing it exists for, because "not a
    /// PDF" is a reason to stop.
    ///
    /// Only the head window produces it, and anything further in where
    /// [`OpenOptions::refuse_repair`] has the whole file be read. Else a miss there
    /// has the rescan ladder underneath it and degrades (ruling 2) rather than
    /// failing.
    SourceUnavailable(SourceMiss),
    /// The document is one that is read otherwise than it is written, and
    /// [`OpenOptions::refuse_repair`] asks for one that is not: the first thing
    /// that had to be repaired, and where it is.
    NeedsRepair(Warning),
    /// What [`OpenOptions::security_handler`] answered for the document cannot
    /// be used, and which way: a fault of the host's, not of the file's.
    SecurityHandler(HandlerFault),
    /// One of [`OpenOptions::limits`] is past the most that it may be: which one, what was
    /// asked and what may be. Nothing was read.
    Limit(LimitRefusal),
}

/// Why a document could not be *used* after it opened.
///
/// Separate from [`OpenError`]: a document that needs a password has opened
/// perfectly well, and a caller has to be able to tell that from bytes that
/// were never a PDF. Collapsing both into one variant meant every failure
/// looked like a corrupt file.
///
/// What to ask for before a page is shown:
///
/// ```
/// use tinker_pdf::{Document, DocumentError};
///
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/encrypted-aes256.pdf");
/// # let bytes = std::fs::read(path)?;
/// let document = Document::open(bytes)?;
/// if let Err(DocumentError::PasswordRequired) = document.readable() {
///     document.authenticate("open-sesame")?; // Whatever is typed.
/// }
/// assert_eq!(document.readable(), Ok(()));
/// assert!(document.is_encrypted());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocumentError {
    /// The document is encrypted and no password has been accepted yet.
    ///
    /// Call [`Document::authenticate`]; the empty string is the right first
    /// try, since a document encrypted only to restrict permissions has no
    /// user password.
    ///
    /// Remedy: authenticate the document (`Document::authenticate`).
    PasswordRequired,
    /// The document is encrypted with a handler this build does not implement,
    /// and no handler of the host's answered for it
    /// ([`OpenOptions::security_handler`]).
    ///
    /// Remedy: hand in a handler that knows it with
    /// `OpenOptions::with_security_handler`.
    UnsupportedEncryption,
}

impl core::fmt::Display for DocumentError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            DocumentError::PasswordRequired => f.write_str("a password is required"),
            DocumentError::UnsupportedEncryption => {
                f.write_str("the encryption handler is not supported")
            }
        }
    }
}

impl std::error::Error for DocumentError {}

impl core::fmt::Display for OpenError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            OpenError::NotAPdf => f.write_str("not a PDF: no indirect objects found"),
            OpenError::Empty => f.write_str("no bytes to read"),
            OpenError::UnsupportedArchive(why) => write!(f, "not opened as a document: {why}"),
            OpenError::NotInThisBuild(feature) => {
                let what = feature.what();
                write!(
                    f,
                    "not opened as a document: this build opens no {what} (it was made without \
                     the feature `{feature}`)"
                )
            }
            OpenError::Gzip(why) => write!(f, "not opened as a document: {why}"),
            OpenError::SourceUnavailable(miss) => write!(f, "the source could not supply {miss}"),
            OpenError::NeedsRepair(why) => write!(f, "not opened without a repair: {why}"),
            OpenError::SecurityHandler(why) => write!(f, "not opened: {why}"),
            OpenError::Limit(why) => write!(f, "not opened: {why}"),
        }
    }
}

impl std::error::Error for OpenError {}

impl From<Refused> for OpenError {
    fn from(why: Refused) -> OpenError {
        match why {
            Refused::LeftOut(feature) => OpenError::NotInThisBuild(feature),
            why => OpenError::UnsupportedArchive(why.into()),
        }
    }
}

/// What a document is opened with: above all, what a **reflowable** one needs
/// decided before it has any pages.
///
/// A PDF, a comic and an XPS have a page geometry of their own, and ignore
/// [`OpenOptions::page`] and [`OpenOptions::font_size`]. Of every other field its
/// own words say which documents it is for.
///
/// # Why this is stated at `open` and not later
///
/// A PDF page is fixed and a reflowable book is not, so somebody has to choose
/// the box a book is laid out into, and that choice decides how many pages
/// there are. No later call can make it:
///
/// 1. [`RenderOptions`] is a parameter of [`Page::render`], which comes
///    **after** pagination; its `scale` is a resolution and not a page box.
/// 2. [`Document::with_fonts`] comes **after** `open`, and lines are broken by
///    advance widths: a book opened with no provider is laid out by widths that
///    a render with one then does not use. A provider attached late changes no
///    page and is warned of by name
///    ([`ArchiveWarning::FontsAttachedAfterPagination`]); one that is to decide
///    anything goes here.
///
/// **For a reflowable EPUB the page count is a function of these numbers and is
/// not a property of the file.** Two hosts that pass different boxes get
/// different books, on purpose, and [`ArchiveReport::layout`] is where a caller
/// reads back which numbers produced the page count it is holding.
///
/// ```
/// use tinker_pdf::{Document, OpenOptions};
///
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/book.epub");
/// # let bytes = std::fs::read(path)?;
/// let mut options = OpenOptions::default();
/// options.page = (300.0, 400.0);
/// options.font_size = 14.0;
/// let book = Document::open_with(bytes, &options)?;
/// assert_eq!(book.page(0).ok_or("no page")?.size(), (300.0, 400.0));
/// let layout = book.archive().and_then(|report| report.layout()).ok_or("it is no book")?;
/// assert_eq!((layout.page, layout.font_size), (options.page, options.font_size));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone)]
#[non_exhaustive]
pub struct OpenOptions {
    /// The page box a reflowable document is laid out into, in points.
    ///
    /// [`epub::DEFAULT_PAGE`] — 432 × 648, six inches by nine — and that number
    /// is argued where it is declared rather than here.
    pub page: (f64, f64),
    /// The base font size, in points, that `1rem` and an unstyled paragraph
    /// resolve to. [`epub::DEFAULT_FONT_SIZE`].
    pub font_size: f64,
    /// Faces for text the document does not embed.
    ///
    /// Here rather than only on [`Document::with_fonts`], because a substituted
    /// face's advance widths decide where every line breaks and therefore how
    /// many pages a reflowable document has. For a PDF, a comic and a fixed
    /// document it does exactly what `with_fonts` does and arrives earlier.
    pub fonts: Option<Arc<dyn FontProvider>>,
    /// Whether a face [`OpenOptions::fonts`] substitutes for a font the
    /// document does not embed is drawn metric-matched — each glyph fitted
    /// to the width the document states and the face sheared, scaled and
    /// emboldened towards what the font's descriptor states
    /// (`docs/design/metric-substitution.md`). Off by default:
    /// [`Document::with_metric_matching`] says what it does.
    pub metric_matching: bool,
    /// The most bytes the document keeps across its renders
    /// ([`CacheLimits`]), or `None` — the default — to keep nothing past the
    /// render that made it, as [`Document::open`] does.
    ///
    /// Stated here, the budget holds the document's parsed objects too: they
    /// and what its renders compute are charged to it together, and leave it
    /// in one order, least recently requested first — an object only where no
    /// caller holds it, to be parsed again, to an equal value, when it is next
    /// read. [`Document::with_cache_limits`] on the opened document holds its
    /// cache alone.
    pub cache_limits: Option<CacheLimits>,
    /// What answers for the resources the document names outside itself: the
    /// style sheets, pictures and faces a loose HTML, SVG, Markdown or FB2
    /// file names beside itself, and an EPUB's remote ones, each by its
    /// [`ResourceName`] and once in an open ([`host_resources`]).
    ///
    /// `None`, the default, asks for nothing: each is missing, and a warning
    /// of [`Document::archive`]'s says so. The engine performs no I/O either
    /// way.
    pub resources: Option<Arc<dyn ResourceProvider>>,
    /// Where the document lies, for the references it makes to resolve
    /// against: a path below the root [`OpenOptions::resources`] serves
    /// (`notes/2026/note.html`), or an absolute URL
    /// (`https://example.com/notes/note.html`).
    ///
    /// `None`, the default, is a document at that root, whose `style.css` is
    /// asked for as `style.css`, and whose `../style.css` and `/style.css` are
    /// not asked for. An address that is neither a path nor such a URL is read
    /// as `None` and named, by [`epub::BookOptionDefect::Address`].
    pub address: Option<String>,
    /// How finely the text of a reflowable document is set ([`Typography`]). A page of a
    /// book that states its own layout, a pre-paginated one, is as its publisher set it.
    pub typography: Typography,
    /// Whether a PDF is refused where anything in it would have to be repaired to
    /// be read ([`OpenError::NeedsRepair`]). Off by default: a damaged file opens
    /// wherever anything can be recovered.
    ///
    /// Every object is read at the open, so what would be repaired late, when an
    /// object is first asked for, is refused there too, and a document that opens
    /// is read as it is written from then on. A streamed one is fetched whole. What
    /// is in the object streams of an encrypted document is not read before it is
    /// authenticated: [`Document::first_repair`] tells of it after that. A document
    /// of another format is read by the rules of that and ignores this.
    pub refuse_repair: bool,
    /// The host's own makers of documents, asked in this order for a file that
    /// nothing here opens ([`DocumentHandler`]): a format the engine does not read,
    /// or a container it knows and refuses. The first that makes a document of it
    /// has made this one, and [`Document::handled_by`] says which it was.
    ///
    /// None by default. [`Document::open_with`] and
    /// [`Document::open_streaming_with`] ask them, and of a gzip file for what it
    /// wraps before the file itself. What they make is opened as a PDF is: by
    /// these options, and with no report of [`Document::archive`]'s, since nothing
    /// was converted here.
    pub handlers: Vec<Arc<dyn DocumentHandler>>,
    /// What opens a PDF whose `/Filter` names a security handler this engine
    /// does not have: the host's own ([`SecurityHandler`]).
    ///
    /// Asked once, as such a document is opened, and with its encryption
    /// dictionary alone. Where it answers, the document is open when this
    /// returns: [`Document::auth_level`] says how far, and
    /// [`Document::encryption`] what opened it. Where it does not, and with
    /// `None`, the default, the document is locked, and
    /// [`Document::readable`] says why. A document of any other handler never
    /// comes to it.
    pub security_handler: Option<Arc<dyn SecurityHandler>>,
    /// What the document is held to while it is open ([`DocumentLimits`]): how much of
    /// anything its bytes may ask for, whatever format it is of.
    ///
    /// The engine's own caps by default. One past the most that it may be is
    /// [`OpenError::Limit`], before a byte is read. What is made of the document is held to
    /// the same: a document reopened with an update, an earlier revision of it, a view of an
    /// edited one, and one that is attached to it and searched.
    pub limits: DocumentLimits,
}

impl Default for OpenOptions {
    fn default() -> Self {
        OpenOptions {
            page: book::DEFAULT_PAGE,
            font_size: book::DEFAULT_FONT_SIZE,
            fonts: None,
            metric_matching: false,
            cache_limits: None,
            resources: None,
            address: None,
            typography: Typography::default(),
            refuse_repair: false,
            handlers: Vec::new(),
            security_handler: None,
            limits: DocumentLimits::DEFAULT,
        }
    }
}

impl OpenOptions {
    /// Options laying a reflowable document into a page box, in points.
    ///
    /// A book on a narrow page and on a wide one, which has fewer:
    ///
    /// ```
    /// # use tinker_pdf::{Document, OpenOptions};
    /// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/book.epub");
    /// # let book = std::fs::read(path)?;
    /// let pages = |options: &OpenOptions| {
    ///     Document::open_with(&book[..], options).map(|it| it.page_count())
    /// };
    /// let phone = pages(&OpenOptions::at_page(150.0, 250.0))?;
    /// assert!(phone > pages(&OpenOptions::at_page(600.0, 800.0))?);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn at_page(width: f64, height: f64) -> OpenOptions {
        OpenOptions {
            page: (width, height),
            ..OpenOptions::default()
        }
    }

    /// The same options with a font provider attached.
    ///
    /// A text set as well as it can be, in faces of the program's own, and kept as it is read again
    /// and again:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf::{Document, OpenOptions};
    /// use tinker_pdf::{CacheLimits, LineBreaking, SimpleFontProvider, Typography};
    ///
    /// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
    /// # let program = std::fs::read(path)?;
    /// let mut typography = Typography::default();
    /// typography.line_breaking = LineBreaking::Optimal;
    /// let options = OpenOptions::at_page(300.0, 400.0)
    ///     .with_fonts(Arc::new(SimpleFontProvider::new(program)))
    ///     .with_metric_matching(true)
    ///     .with_typography(typography)
    ///     .with_cache_limits(CacheLimits::new(1 << 20))
    ///     .with_address("https://example.org/notes/tides.md");
    /// let document = Document::open_markdown(&b"# Tides"[..], &options)?;
    /// assert!(document.metric_matching() && document.cache_limits().is_some());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn with_fonts(mut self, provider: Arc<dyn FontProvider>) -> OpenOptions {
        self.fonts = Some(provider);
        self
    }

    /// The same options with metric matching on or off
    /// ([`OpenOptions::metric_matching`]).
    #[must_use]
    pub fn with_metric_matching(mut self, on: bool) -> OpenOptions {
        self.metric_matching = on;
        self
    }

    /// The same options with a cache budget stated ([`CacheLimits`]).
    #[must_use]
    pub fn with_cache_limits(mut self, limits: CacheLimits) -> OpenOptions {
        self.cache_limits = Some(limits);
        self
    }

    /// The same options with a host answering for the resources the document
    /// names outside itself ([`OpenOptions::resources`]).
    ///
    /// Notes with a picture beside them, from the folder that the notes are in:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// use tinker_pdf::{Document, OpenOptions, ResourceName, ResourceProvider};
    ///
    /// /// The files that lie beside a document, here one of them.
    /// struct Folder(Vec<u8>);
    ///
    /// impl ResourceProvider for Folder {
    ///     fn resource(&self, name: &ResourceName) -> Option<Vec<u8>> {
    ///         (name.as_str() == "plan.png").then(|| self.0.clone())
    ///     }
    /// }
    ///
    /// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/picture.png");
    /// # let picture = std::fs::read(path)?;
    /// let options = OpenOptions::default().with_resources(Arc::new(Folder(picture)));
    /// let notes = Document::open_markdown(&b"![The plan](plan.png)"[..], &options)?;
    /// assert_eq!(notes.page(0).ok_or("no page")?.image_blocks().len(), 1);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn with_resources(mut self, provider: Arc<dyn ResourceProvider>) -> OpenOptions {
        self.resources = Some(provider);
        self
    }

    /// The same options with where the document lies
    /// ([`OpenOptions::address`]).
    #[must_use]
    pub fn with_address(mut self, address: impl Into<String>) -> OpenOptions {
        self.address = Some(address.into());
        self
    }

    /// The same options with the text of a reflowable document set so finely
    /// ([`OpenOptions::typography`]).
    #[must_use]
    pub fn with_typography(mut self, typography: Typography) -> OpenOptions {
        self.typography = typography;
        self
    }

    /// The same options with a PDF refused where anything in it would have to be
    /// repaired to be read, or not ([`OpenOptions::refuse_repair`]).
    ///
    /// A file whose table says another place for each object than they are at, taken as it is
    /// meant and by one who takes nothing but what is right:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder};
    /// use tinker_pdf::{LadderLevel, OpenError, OpenOptions};
    ///
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut bytes = builder.finish();
    /// # bytes.splice(9..9, *b"% put in by an editor of text\n");
    /// let document = Document::open(&bytes[..])?;
    /// assert_ne!(document.ladder_level(), LadderLevel::Trust);
    /// assert!(document.first_repair()?.is_some());
    ///
    /// let strict = OpenOptions::default().with_repair_refused(true);
    /// let refused = Document::open_with(&bytes[..], &strict);
    /// assert!(matches!(refused, Err(OpenError::NeedsRepair(_))));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn with_repair_refused(mut self, on: bool) -> OpenOptions {
        self.refuse_repair = on;
        self
    }

    /// The same options with one more maker of documents, asked after those there
    /// are ([`OpenOptions::handlers`]).
    ///
    /// A picture of a kind that nothing here reads, which another library turns into one that is
    /// read:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf::{Document, OpenOptions};
    /// use tinker_pdf::DocumentHandler;
    ///
    /// # fn convert(_: &[u8]) -> Option<Vec<u8>> {
    /// #     let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/picture.png");
    /// #     let picture = Document::open(std::fs::read(path).ok()?).ok()?;
    /// #     Some(picture.editor().save(&tinker_pdf::WriteOptions::default()))
    /// # }
    /// struct Icons;
    ///
    /// impl DocumentHandler for Icons {
    ///     fn recognises(&self, head: &[u8]) -> bool {
    ///         head.starts_with(&[0, 0, 1, 0])
    ///     }
    ///
    ///     fn document(&self, bytes: &[u8]) -> Option<Vec<u8>> {
    ///         convert(bytes) // The other library's.
    ///     }
    /// }
    ///
    /// let options = OpenOptions::default().with_handler(Arc::new(Icons));
    /// let icon = Document::open_with(vec![0, 0, 1, 0, 1, 0], &options)?;
    /// assert_eq!((icon.page_count(), icon.handled_by()), (1, Some(0)));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn with_handler(mut self, handler: Arc<dyn DocumentHandler>) -> OpenOptions {
        self.handlers.push(handler);
        self
    }

    /// The same options with a security handler of the host's own
    /// ([`OpenOptions::security_handler`]).
    ///
    /// A document of a vendor's, whose key a server gives to who may have it:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf::{Document, OpenOptions};
    /// use tinker_pdf::{
    ///     DocumentError, EncryptionCipher, EncryptionDictionary, HostKey, SecurityHandler,
    ///     Unlocked,
    /// };
    ///
    /// struct Vendor;
    ///
    /// impl SecurityHandler for Vendor {
    ///     fn unlock(&self, dictionary: &EncryptionDictionary) -> Unlocked {
    ///         match dictionary.handler() == b"Vendor.Secure" {
    ///             true => Unlocked::Key(HostKey::new(vec![7; 16], EncryptionCipher::Aes128)),
    ///             false => Unlocked::No,
    ///         }
    ///     }
    /// }
    ///
    /// # let file = b"%PDF-1.7
    /// # 1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj
    /// # 2 0 obj << /Type /Pages /Count 1 /Kids [3 0 R] >> endobj
    /// # 3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] >> endobj
    /// # 4 0 obj << /Filter /Vendor.Secure /V 4 >> endobj
    /// # trailer << /Root 1 0 R /Encrypt 4 0 R /ID [(a) (a)] >>
    /// # ";
    /// let locked = Document::open(&file[..])?;
    /// assert_eq!(locked.readable(), Err(DocumentError::UnsupportedEncryption));
    /// let options = OpenOptions::default().with_security_handler(Arc::new(Vendor));
    /// assert_eq!(Document::open_with(&file[..], &options)?.readable(), Ok(()));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn with_security_handler(mut self, handler: Arc<dyn SecurityHandler>) -> OpenOptions {
        self.security_handler = Some(handler);
        self
    }

    /// The same options with what the document is held to
    /// ([`OpenOptions::limits`]).
    ///
    /// ```
    /// use tinker_pdf::{Document, DocumentBuilder, DocumentLimits, OpenOptions};
    ///
    /// # let mut builder = DocumentBuilder::new();
    /// # (0..3).for_each(|_| builder.add_page(200.0, 100.0, |_| {}));
    /// # let file = builder.finish();
    /// let mut limits = DocumentLimits::default();
    /// limits.model.max_pages = 2;
    /// let options = OpenOptions::default().with_limits(limits);
    /// // Of its three pages two are read.
    /// assert_eq!(Document::open_with(file, &options)?.page_count(), 2);
    /// # Ok::<(), tinker_pdf::OpenError>(())
    /// ```
    #[must_use]
    pub fn with_limits(mut self, limits: DocumentLimits) -> OpenOptions {
        self.limits = limits;
        self
    }

    /// Refuses limits that are past the most they may be.
    fn check_limits(&self) -> Result<(), OpenError> {
        self.limits.checked().map_err(OpenError::Limit)
    }

    /// Asks the host's security handler for `inner`, where it is one for it.
    fn unlock(&self, inner: &CosDocument) -> Result<(), OpenError> {
        if let Some(handler) = &self.security_handler {
            inner
                .unlock_with(handler)
                .map_err(OpenError::SecurityHandler)?;
        }
        Ok(())
    }

    /// Refuses `inner` where these options do for what had to be repaired in it.
    fn check_repairs(&self, inner: &CosDocument) -> Result<(), OpenError> {
        if !self.refuse_repair {
            return Ok(());
        }
        match inner.first_repair().map_err(OpenError::SourceUnavailable)? {
            Some(why) => Err(OpenError::NeedsRepair(why)),
            None => Ok(()),
        }
    }

    /// How a book in a ZIP is laid out, all of it or a part of it, and which of these
    /// options could not be used for it.
    #[cfg(any(feature = "epub", feature = "fb2"))]
    fn book_layout(&self) -> (BookLayout, Vec<BookOptionDefect>) {
        BookLayout::sanitised(self.page, self.font_size)
    }

    /// What answers for a document's resources in one open, and which of these
    /// options could not be used for it.
    fn host(&self) -> (Option<HostResources>, Option<BookOptionDefect>) {
        let Some(provider) = &self.resources else {
            return (None, None);
        };
        let limits = self.limits.zip;
        let here = || HostResources::new(Arc::clone(provider)).within(limits);
        match &self.address {
            None => (Some(here()), None),
            Some(address) => match HostResources::at(Arc::clone(provider), address) {
                Some(host) => (Some(host.within(limits)), None),
                None => (Some(here()), Some(BookOptionDefect::Address)),
            },
        }
    }

    /// The document cache these options ask for: one of the budget stated,
    /// or none.
    fn cache(&self) -> Option<Arc<cache::DocumentCache>> {
        self.cache_limits
            .map(|limits| Arc::new(cache::DocumentCache::new(limits)))
    }

    /// The document cache these options ask for, with `inner`'s parsed objects
    /// charged to its budget beside it (`docs/design/performance.md`, P-16,
    /// "Parsed objects under pressure").
    fn cache_over(&self, inner: &CosDocument) -> Option<Arc<cache::DocumentCache>> {
        let cache = self.cache()?;
        // A document just opened has never been charged, so this takes.
        inner.charge_objects_to(cache.accountant());
        Some(cache)
    }
}

impl core::fmt::Debug for OpenOptions {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("OpenOptions")
            .field("page", &self.page)
            .field("font_size", &self.font_size)
            .field("fonts", &self.fonts.is_some())
            .field("metric_matching", &self.metric_matching)
            .field("cache_limits", &self.cache_limits)
            .field("resources", &self.resources.is_some())
            .field("address", &self.address)
            .field("typography", &self.typography)
            .field("refuse_repair", &self.refuse_repair)
            .field("handlers", &self.handlers.len())
            .field("security_handler", &self.security_handler.is_some())
            .field("limits", &self.limits)
            .finish()
    }
}

/// An open document.
///
/// Cheap to clone: the bytes, the object store and the document's cache are
/// shared.
///
/// What there is to say of a file somebody chose, and the same file with its title put right:
///
/// ```
/// use tinker_pdf::{Document, WriteOptions};
///
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.set_info(b"Title", "untitled");
/// # builder.add_page(200.0, 100.0, |_| {});
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let bytes = builder.finish();
/// let document = Document::open(bytes)?;
/// let title = document.metadata().title.unwrap_or_default();
/// let line = format!("{title}: {} pages, {}", document.page_count(), document.pdf_version());
/// assert_eq!(line, "untitled: 2 pages, PDF 1.7");
///
/// let mut editor = document.editor();
/// let _ = editor.set_title("Harbour rules");
/// let named = Document::open(editor.save(&WriteOptions::default()))?;
/// assert_eq!(named.metadata().title.as_deref(), Some("Harbour rules"));
/// assert_eq!(document.metadata().title.as_deref(), Some("untitled"), "it is as it was opened");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone)]
pub struct Document {
    /// The PDF it is, or the container that one is made of as its pages are asked for.
    inner: Inner,
    /// Where glyphs come from for fonts the document does not embed, and
    /// whether they are drawn metric-matched.
    ///
    /// None by default: the engine bundles no faces and reads no font
    /// directories, so a host that wants text drawn for such documents says
    /// where to find it. See [`fonts`].
    fonts: Option<Arc<fonts::Faces>>,
    /// The metric-matching switch ([`Document::with_metric_matching`]), kept
    /// beside the faces so that a provider attached later draws under it.
    metric_matching: bool,
    /// What the glyphs of its text are looked up among by their outlines
    /// ([`TextOptions::match_outlines`]), and what each was found to be:
    /// shared by every clone and every page handed out.
    outlines: Arc<glyph_match::OutlineMatching>,
    /// Present only when this document was **synthesised** from a container
    /// rather than parsed from a PDF. See [`Document::archive`]. Where the container is
    /// one that is read by ranges, it is that which has the report ([`Inner::Arriving`]).
    archive: Option<Arc<ArchiveReport>>,
    /// Whether a provider was attached to a container that is read by ranges since it was
    /// opened, which its report is to say.
    late_fonts: bool,
    /// See [`Document::gzip_layers`].
    gzip_layers: usize,
    /// See [`Document::handled_by`].
    handled_by: Option<usize>,
    /// What the document keeps across its renders, where its caller stated a
    /// budget ([`CacheLimits`]); shared by every clone and every page handed
    /// out. `None` keeps everything a render's own, as it always was.
    cache: Option<Arc<cache::DocumentCache>>,
}

/// Opens a recognised container **once** and routes it by what it holds.
///
/// One `Archive::open` for all three formats, which is gap 30 milestone 3's own
/// exit criterion rather than a nicety: opening it to sniff and again to read
/// doubles the central-directory walk and creates a window in which the two
/// reads could disagree about the same bytes. [`xps::route`] and [`epub::route`]
/// each hand the archive back **unread** when it is not theirs, and the cheap
/// half of both decisions costs no read at all.
///
/// # The order, and why each step is where it is
///
/// **XPS first, unchanged.** ECMA-388 E.3's three steps, all of them, exactly
/// as gap 30 wrote them. Its step 2 asks for `[Content_Types].xml` and
/// `_rels/.rels`, and gap 31's milestone 1 measured that **no** EPUB carries
/// either — 0 of 26 books — so an EPUB fails E.3 at step 2's first check having
/// read nothing, and this step is a comparison per entry for a book as it
/// already was for a comic.
///
/// **EPUB second**, by the presence of `META-INF/container.xml` (OCF 3.3
/// §4.2.6.3). It goes after XPS rather than before because E.3 is a
/// specification's own recipe and this is not: nothing in OCF says a container
/// may not also carry OPC's two items, and a file that satisfies both tests is
/// better read by the standard that describes how to recognise itself.
///
/// **The comic path is the fallthrough**, which is what E.3's own text asks
/// for. A ZIP that is neither is a bag of images, and that is the reading gap
/// 29 shipped.
///
/// `options` reaches only the EPUB step, because it is the only format here
/// whose page geometry its own file does not state. The two before it read
/// their sizes out of the package and ignore every field.
fn open_container(
    what: Container,
    bytes: &[u8],
    options: &OpenOptions,
) -> Result<(Vec<u8>, ArchiveReport), Refused> {
    if let Some(feature) = gates::left_out_by(what) {
        return Err(Refused::LeftOut(feature));
    }
    let comic = options.limits.comics();
    #[cfg(feature = "comics")]
    if what != Container::Zip {
        // **One routing table, and this is the delegation that keeps it one.**
        // Before tier 4 this line was `Err(NotAZip)` and `cbz::synthesise`
        // carried the same sentence a second time, so the two would have
        // disagreed about which containers are readable the moment either
        // gained a format — and the disagreement compiles.
        //
        // Only a ZIP can be an XPS or an EPUB: OPC and OCF are both ZIP by
        // definition, so the three-step route below is a question about ZIPs.
        // Every other container this build recognises is a comic archive and
        // nothing else, which is why the delegation is safe as well as short.
        return Ok(cbz::synthesise(what, bytes, &comic)?);
    }
    open_zip(cbz::open_archive(bytes, &comic.zip)?, options)
}

/// Routes an open ZIP by what it holds, in [`open_container`]'s order. One of a format whose
/// reader this build was made without is refused before the others are asked, each of which
/// takes what those before it hand on.
#[cfg_attr(
    not(any(feature = "epub", feature = "fb2")),
    allow(
        unused_variables,
        reason = "a comic and a fixed document are laid out as they are"
    )
)]
fn open_zip(
    archive: cbz::ZipArchive<'_>,
    options: &OpenOptions,
) -> Result<(Vec<u8>, ArchiveReport), Refused> {
    if let Some(feature) = gates::left_out_of(&archive) {
        return Err(Refused::LeftOut(feature));
    }
    #[cfg(feature = "xps")]
    let archive = match xps::routed(archive, &options.limits.fixed_documents())? {
        Routed::Document(pdf, report) => return Ok((pdf, report)),
        Routed::Another(archive) => archive,
    };
    // A caller's number is checked once, here, before any book is read: the
    // defects belong in the report of the document that was laid out at the
    // replacement, and a book that turns out not to be one never sees them.
    #[cfg(any(feature = "epub", feature = "fb2"))]
    let (layout, unusable) = {
        let (layout, mut unusable) = options.book_layout();
        unusable.extend(options.host().1);
        (layout, unusable)
    };
    #[cfg(feature = "epub")]
    let archive = {
        let (limits, (host, _)) = (options.limits.books(), options.host());
        match epub::routed(archive, &limits, &layout, options.typography, host)? {
            Routed::Document(pdf, mut report) => {
                for defect in unusable {
                    report.warn(ArchiveWarning::UnusableOption(defect));
                }
                return Ok((pdf, report));
            }
            Routed::Another(archive) => archive,
        }
    };
    // **FB2's own packaging, before the comic fallthrough.** An `.fb2.zip` is
    // a ZIP of exactly one file, and that file is a FictionBook document —
    // decided by the sniff of its bytes and never by its name, for
    // `cbz::image_format`'s reason. Anything else, a one-image comic
    // included, is a comic as it always was; that comic's one entry is then
    // inflated twice, which `MAX_ZIP_ENTRY_BYTES` (128 MiB) twice over keeps
    // well inside the archive's 1 GiB `MAX_ZIP_INFLATED`.
    let mut archive = archive;
    let files: Vec<usize> = archive
        .entries()
        .iter()
        .enumerate()
        .filter(|(_, entry)| !entry.name.ends_with('/'))
        .map(|(at, _)| at)
        .collect();
    if let [only] = files[..] {
        if let Ok(inner) = cbz::read_entry(&mut archive, only) {
            let prolog = options.limits.formats.max_prolog_bytes;
            if standalone::sniff_within(&inner, prolog) == Some(Standalone::Fb2) {
                if let Some(feature) = gates::left_out_alone(Standalone::Fb2) {
                    return Err(Refused::LeftOut(feature));
                }
                #[cfg(feature = "fb2")]
                {
                    let (host, _) = options.host();
                    let (pdf, mut report) = standalone::synthesise(
                        Standalone::Fb2,
                        &inner,
                        &layout,
                        options.typography,
                        &options.limits,
                        host,
                    )?;
                    for warning in archive.warnings() {
                        report.warn(ArchiveWarning::Zip(*warning));
                    }
                    for defect in unusable {
                        report.warn(ArchiveWarning::UnusableOption(defect));
                    }
                    return Ok((pdf, report));
                }
            }
        }
    }
    #[cfg(feature = "comics")]
    return cbz::all_pages(archive, &options.limits.comics());
    // One with a picture in it is a comic, which was left out before.
    #[cfg(not(feature = "comics"))]
    Err(ArchiveRefusal::NoImages.into())
}

/// The first `end` bytes of a source, or as many as it holds.
///
/// **A loop, because a source may answer a range in pieces** — `ByteSource`
/// permits a short read and [`ShreddedSource`] serves exactly one byte. The
/// container sniff used to be one `read`, and over a source that splits its
/// answers it saw one byte of `PK\x03\x04`, so a comic archive streamed from
/// one was "not a PDF". A source that ends early ends the loop rather than
/// spinning on it: end of file is an answer, not a miss.
fn filled(source: &dyn ByteSource, end: u64) -> Result<Vec<u8>, OpenError> {
    let end = end.min(source.len());
    let mut bytes = Vec::with_capacity(usize::try_from(end).unwrap_or(0));
    let mut at = 0u64;
    while at < end {
        let got = source.read(at..end).map_err(OpenError::SourceUnavailable)?;
        if got.is_empty() {
            break;
        }
        at += got.len() as u64;
        bytes.extend_from_slice(&got);
    }
    Ok(bytes)
}

impl Document {
    /// Opens a document from bytes.
    ///
    /// Bytes rather than a path because `wasm32-unknown-unknown` has no
    /// filesystem and is a first-class target; native callers read the file
    /// themselves, or memory-map it and pass the mapping.
    ///
    /// A damaged file opens anyway wherever anything can be recovered — see
    /// [`Document::ladder_level`] and [`Document::warnings`] for what that
    /// cost.
    ///
    /// # Containers
    ///
    /// Bytes that **begin** with a container signature are not read as a PDF.
    /// A tar and a 7z become comic documents through `tinker-pdf-archive`
    /// (tier 4); RAR is refused by name. A ZIP is **one signature over five
    /// formats**, so it is opened once and then asked what it is: an XPS
    /// package becomes a document whose pages are its fixed pages (gap 30), an
    /// EPUB becomes a document whose pages are its spine (gap 31), and anything
    /// else is synthesised into a document whose pages are its images (gap 29).
    ///
    /// **A book paginates at a page box this call does not state**, so it gets
    /// the default: 432 × 648 points, from [`epub::DEFAULT_PAGE`]. See
    /// [`Document::open_with`] and [`OpenOptions`], where the page count stops
    /// being a property of the file.
    ///
    /// The order is not arbitrary and it is argued in [`open_container`]: the
    /// XPS test is ECMA-388 E.3's, all three steps of it, the EPUB test is
    /// OCF's `META-INF/container.xml`, and the comic path is the fallthrough —
    /// because an XPS or an EPUB mis-routed to the comic path is gap 30's and
    /// gap 31's headline defect, where a comic mis-routed either way would be a
    /// refusal where a document used to open.
    ///
    /// The signatures are tested at a fixed position and nowhere else, so a PDF
    /// that happens to carry `PK\x03\x04` inside a stream is unaffected — see
    /// [`cbz::container`].
    ///
    /// A **gzip file** is opened as what it wraps, whatever that is
    /// ([`Document::gzip_layers`]).
    ///
    /// # Errors
    /// [`OpenError::Empty`] for no bytes, [`OpenError::UnsupportedArchive`] for
    /// a container this build recognises and cannot open as a document,
    /// [`OpenError::NotInThisBuild`] for a file of a format that this build was
    /// made without, [`OpenError::Gzip`] for a gzip file that does not read, and
    /// [`OpenError::NotAPdf`] when not one indirect object could be found.
    pub fn open(bytes: impl Into<Arc<[u8]>>) -> Result<Document, OpenError> {
        Document::open_with(bytes, &OpenOptions::default())
    }

    /// Opens a document, stating what a **reflowable** one needs decided before
    /// it has any pages.
    ///
    /// Identical to [`Document::open`] for a PDF, a comic archive and a fixed
    /// document, whose page geometry their own files state — except that
    /// [`OpenOptions::fonts`] is honoured for all of them, which is
    /// [`Document::with_fonts`] arriving early enough to matter.
    ///
    /// For an EPUB it is the difference between one book and another: **the
    /// page count is a function of [`OpenOptions::page`] and is not a property
    /// of the file.** See that type for why the seam is here rather than at
    /// `render` or at `with_fonts`.
    ///
    /// [`Document::open`]'s own signature is unchanged by this, deliberately:
    /// ruling 12's `tinker_parity.rs` compares it, and every existing caller
    /// keeps the defaults. `open(bytes)` *is* `open_with(bytes,
    /// &OpenOptions::default())`, which is written that way rather than
    /// duplicated so the two can never drift.
    ///
    /// A file that nothing here opens is offered to [`OpenOptions::handlers`],
    /// which are the host's own makers of documents.
    ///
    /// # Errors
    /// As [`Document::open`].
    ///
    /// A file of a kind of the program's own, each line of it a page:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// use tinker_pdf::{Document, DocumentBuilder, DocumentHandler, OpenOptions};
    ///
    /// /// A page for each line of a file, as wide as the line says.
    /// struct Strips;
    ///
    /// impl DocumentHandler for Strips {
    ///     fn recognises(&self, head: &[u8]) -> bool {
    ///         head.starts_with(b"STRIPS")
    ///     }
    ///
    ///     fn document(&self, bytes: &[u8]) -> Option<Vec<u8>> {
    ///         let mut builder = DocumentBuilder::new();
    ///         for line in std::str::from_utf8(bytes).ok()?.lines().skip(1) {
    ///             builder.add_page(line.parse().ok()?, 20.0, |_| {});
    ///         }
    ///         Some(builder.finish())
    ///     }
    /// }
    ///
    /// let options = OpenOptions::default().with_handler(Arc::new(Strips));
    /// let document = Document::open_with(&b"STRIPS\n120\n90\n"[..], &options)?;
    /// assert_eq!((document.page_count(), document.handled_by()), (2, Some(0)));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn open_with(
        bytes: impl Into<Arc<[u8]>>,
        options: &OpenOptions,
    ) -> Result<Document, OpenError> {
        options.check_limits()?;
        let mut met = Vec::new();
        let mut wrappings = Unwrapping::under(&options.limits);
        let opened = Document::open_bytes(bytes.into(), options, &mut wrappings, &mut met);
        let refusal = match opened {
            Err(
                refusal @ (OpenError::NotAPdf
                | OpenError::UnsupportedArchive(_)
                | OpenError::NotInThisBuild(_)
                | OpenError::Gzip(_)),
            ) => refusal,
            opened => return opened,
        };
        // What was wrapped last says what the file is, before what wraps it.
        for (gzip_layers, bytes) in met.iter().enumerate().rev() {
            if let Some((place, pdf)) = document_handlers::made(&options.handlers, bytes) {
                // What a host answers with is a PDF or nothing this opens.
                let inner = CosDocument::open_held(pdf, options.limits.held())
                    .map_err(|_| OpenError::NotAPdf)?;
                let mut document = Document::parsed(inner, options)?;
                document.gzip_layers = gzip_layers;
                document.handled_by = Some(place);
                return Ok(document);
            }
        }
        Err(refusal)
    }

    /// Opens what a reader here is for, by what may yet be taken out of gzip files;
    /// and puts the bytes that were met on the way into `met`, the file's own first,
    /// where the host has handlers to ask for them.
    fn open_bytes(
        bytes: Arc<[u8]>,
        options: &OpenOptions,
        wrappings: &mut Unwrapping,
        met: &mut Vec<Arc<[u8]>>,
    ) -> Result<Document, OpenError> {
        if bytes.is_empty() {
            return Err(OpenError::Empty);
        }
        if !options.handlers.is_empty() {
            met.push(Arc::clone(&bytes));
        }

        if let Some(container) = cbz::container(&bytes) {
            let synthesised = open_container(container, &bytes, options)?;
            return Document::synthesised(synthesised, options);
        }
        // A signature at a fixed position too, over bytes that are to be read by
        // nothing here: what they are is asked of what they wrap.
        if let Some(unwrapped) = wrappings.unwrap(&bytes) {
            let opened = unwrapped
                .map_err(OpenError::Gzip)
                .and_then(|inner| Document::open_bytes(inner.into(), options, wrappings, met));
            return match opened {
                Ok(mut document) => {
                    document.gzip_layers += 1;
                    Ok(document)
                }
                Err(refusal) => Document::in_the_clear(bytes, options).ok_or(refusal),
            };
        }
        // After the containers, because every signature there is a fixed
        // position a one-file document cannot also hold, and before the PDF
        // parser, because that parser's rescan would read an SVG as a damaged
        // PDF with no objects. `sniff` answers `None` for anything with a PDF
        // header where the COS parser looks for one, so a PDF never reaches
        // this.
        if let Some(kind) = standalone::sniff_first(&bytes) {
            return Document::open_one_file(kind, &bytes, options);
        }

        match CosDocument::open_held(Arc::clone(&bytes), options.limits.held()) {
            Ok(inner) => Document::parsed(inner, options),
            // No object in all of them, so whatever they are they are no PDF:
            // now what they begin with may say, however little it is.
            Err(_) => match standalone::sniff_last(&bytes, options.limits.formats.max_prolog_bytes)
            {
                Some(kind) => Document::open_one_file(kind, &bytes, options),
                None => Err(OpenError::NotAPdf),
            },
        }
    }

    /// The PDF that lies in the clear in a gzip file which wraps no document that
    /// opens, where there is one.
    ///
    /// A deflater stores what it cannot make shorter (RFC 1951 3.2.4), so a PDF of
    /// pictures may be all there between the wrapping's own bytes, junk in front of
    /// it and in it, which the parser reads as it reads any damaged file; and a
    /// checksum that is wrong takes nothing of that away. What a compressor left in
    /// the clear of a file it did shorten is no document, though: a few objects and
    /// no page of them, which would open as nothing where the refusal says what is
    /// wrong.
    fn in_the_clear(bytes: Arc<[u8]>, options: &OpenOptions) -> Option<Document> {
        let has_header = standalone::has_pdf_header(&bytes);
        let inner = CosDocument::open_held(bytes, options.limits.held()).ok()?;
        let document = Document::parsed(inner, options).ok()?;
        let is_there = has_header || document.is_encrypted() || document.page_count() > 0;
        is_there.then_some(document)
    }

    /// The one-file document the sniff took `bytes` for.
    fn open_one_file(
        kind: Standalone,
        bytes: &[u8],
        options: &OpenOptions,
    ) -> Result<Document, OpenError> {
        if let Some(feature) = gates::left_out_alone(kind) {
            return Err(OpenError::NotInThisBuild(feature));
        }
        let (layout, mut unusable) = BookLayout::sanitised(options.page, options.font_size);
        let (host, unplaced) = options.host();
        unusable.extend(unplaced);
        let (typography, limits) = (options.typography, &options.limits);
        let made = standalone::synthesise(kind, bytes, &layout, typography, limits, host);
        let (pdf, mut report) = made.map_err(OpenError::UnsupportedArchive)?;
        // A bare image's page is its own pixels and never the caller's
        // box, so a bad box is only news for a document laid out into one.
        if report.layout().is_some() {
            for defect in unusable {
                report.warn(ArchiveWarning::UnusableOption(defect));
            }
        }
        Document::synthesised((pdf, report), options)
    }

    /// A document over a PDF as the parser read it, from a buffer or a source.
    fn parsed(inner: CosDocument, options: &OpenOptions) -> Result<Document, OpenError> {
        let cache = options.cache_over(&inner);
        options.unlock(&inner)?;
        options.check_repairs(&inner)?;
        Ok(Document {
            inner: Arc::new(inner).into(),
            fonts: fonts::Faces::of(options.fonts.clone(), options.metric_matching),
            metric_matching: options.metric_matching,
            outlines: Arc::default(),
            archive: None,
            late_fonts: false,
            gzip_layers: 0,
            handled_by: None,
            cache,
        })
    }

    /// A document over a PDF this crate synthesised, and the report saying
    /// where its pages came from.
    fn synthesised(
        (pdf, report): (Vec<u8>, ArchiveReport),
        options: &OpenOptions,
    ) -> Result<Document, OpenError> {
        // These bytes came out of this repository's own writer moments ago, so
        // a parse failure is a defect here rather than a claim about the
        // input — but ruling 1 forbids asserting it, and `Damaged` is the
        // honest thing to say to a caller who cannot act on the difference
        // either way.
        let inner = CosDocument::open_held(pdf, options.limits.held())
            .map_err(|_| OpenError::UnsupportedArchive(ArchiveRefusal::Damaged))?;
        let cache = options.cache_over(&inner);
        Ok(Document {
            inner: Arc::new(inner).into(),
            fonts: fonts::Faces::of(options.fonts.clone(), options.metric_matching),
            metric_matching: options.metric_matching,
            outlines: Arc::default(),
            archive: Some(Arc::new(report)),
            late_fonts: false,
            gzip_layers: 0,
            handled_by: None,
            cache,
        })
    }

    /// `inner`, this document with an update appended or taken off, under
    /// everything this one was opened or set up with.
    pub(crate) fn with_inner(&self, inner: CosDocument) -> Document {
        self.as_edited(Arc::new(inner))
    }

    /// `inner`, this document as an editor has it by now, under everything this
    /// one was opened or set up with.
    pub(crate) fn as_edited(&self, inner: Arc<CosDocument>) -> Document {
        // A cache of its own under this one's budget: an entry this one kept
        // may be of an object the update replaces. Where that budget was
        // stated at open, so that it charges the parsed objects, it charges
        // `inner`'s too, as an open does; an object read through this document
        // stays charged where it is held.
        let cache = self
            .cache_limits()
            .map(|limits| Arc::new(cache::DocumentCache::new(limits)));
        if let Some(cache) = cache.as_ref().filter(|_| self.inner.objects_charged()) {
            inner.charge_objects_to(cache.accountant());
        }
        Document {
            inner: inner.into(),
            // This document's own, already made effective: a `bundled-fonts`
            // build's faces are chained behind a provider once, at open.
            fonts: self.fonts.clone(),
            metric_matching: self.metric_matching,
            outlines: Arc::new(self.outlines.of_another()),
            archive: match &self.inner {
                Inner::Here(_) => self.archive.clone(),
                Inner::Arriving(_) => self.archive().cloned().map(Arc::new),
            },
            late_fonts: false,
            gzip_layers: self.gzip_layers,
            handled_by: self.handled_by,
            cache,
        }
    }

    /// Opens bytes as a **Markdown** document (CommonMark 0.31.2, tier 5's
    /// formats row), laid out as a loose XHTML file is.
    ///
    /// A separate entry point rather than a branch of [`Document::open`],
    /// because Markdown has no signature: it is text, and a sniff that called
    /// text Markdown would turn every file that is not a PDF into a document of
    /// its own bytes — where `open` answers [`OpenError::NotAPdf`] for them,
    /// and `tinker_parity.rs` holds it to that. The caller who knows the bytes
    /// are Markdown says so here. See [`markdown`] for what is and is not
    /// CommonMark, and [`standalone::TranslationDefect`] for what the report
    /// names.
    ///
    /// A gzip file is read as the Markdown it wraps.
    ///
    /// # Errors
    /// [`OpenError::Empty`] for no bytes,
    /// [`OpenError::UnsupportedArchive`]`(`[`ArchiveRefusal::TooLarge`]`)` for a
    /// document past the synthesised-document ceiling, and [`OpenError::Gzip`] for a
    /// gzip file that does not read. Nothing else refuses.
    ///
    /// Notes as the pages of a small book:
    ///
    /// ```
    /// # use tinker_pdf::{Document, OpenOptions};
    /// let notes = "# Harbour rules\n\nNo swimming.\n\n## Tides\n\nTwice a day.\n";
    /// let document =
    ///     Document::open_markdown(notes.as_bytes(), &OpenOptions::at_page(300.0, 400.0))?;
    /// assert_eq!(document.page(0).ok_or("no page")?.size(), (300.0, 400.0));
    /// let text = document.page(0).ok_or("no page")?.text().plain_text();
    /// assert!(text.contains("No swimming.") && !text.contains('#'));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[cfg(feature = "markdown")]
    pub fn open_markdown(
        bytes: impl Into<Arc<[u8]>>,
        options: &OpenOptions,
    ) -> Result<Document, OpenError> {
        options.check_limits()?;
        let bytes: Arc<[u8]> = bytes.into();
        let (bytes, gzip_layers) = Unwrapping::under(&options.limits)
            .innermost(bytes)
            .map_err(OpenError::Gzip)?;
        if bytes.is_empty() {
            return Err(OpenError::Empty);
        }
        let (layout, mut unusable) = BookLayout::sanitised(options.page, options.font_size);
        let (host, unplaced) = options.host();
        unusable.extend(unplaced);
        let (typography, limits) = (options.typography, &options.limits);
        let (pdf, mut report) = standalone::markdown(&bytes, &layout, typography, limits, host)
            .map_err(OpenError::UnsupportedArchive)?;
        for defect in unusable {
            report.warn(ArchiveWarning::UnusableOption(defect));
        }
        let mut document = Document::synthesised((pdf, report), options)?;
        document.gzip_layers = gzip_layers;
        Ok(document)
    }

    /// Opens a **plain text** by name, laid out into `options`' page.
    ///
    /// By name and not by sniff, as [`Document::open_markdown`] is, and for its
    /// reason. The text is read in the encoding its byte-order mark names, as UTF-8
    /// where it is that, and as windows-1252 where it is not; and set in a fixed
    /// pitch, a line to a line and a page to a form feed, with the characters that
    /// boxes are drawn with drawn to meet. It is set at [`OpenOptions::font_size`],
    /// or as much smaller, to half of it, as has more of its lines fit where they are
    /// of up to eighty columns; and a line that is longer than the page goes on below.
    /// What did not arrive as itself is named by [`Document::archive`]'s report,
    /// under [`standalone::TranslationDefect`].
    ///
    /// The host is asked for nothing, since a text names nothing. A gzip file is read
    /// as the text it wraps.
    ///
    /// # Errors
    /// [`OpenError::Empty`] for no bytes,
    /// [`OpenError::UnsupportedArchive`]`(`[`ArchiveRefusal::TooLarge`]`)` for a text
    /// of more than [`MAX_TEXT_CHARACTERS`], of more pages than the 65 536 one layout
    /// has or past the synthesised-document ceiling, and [`OpenError::Gzip`] for a gzip
    /// file that does not read. Nothing else refuses.
    ///
    /// A log, line for line, which nothing in its bytes tells from another kind of text:
    ///
    /// ```
    /// # use tinker_pdf::{Document, OpenError, OpenOptions};
    /// let log = &b"08.15 The ferry leaves.\n08.40 It arrives.\n"[..];
    /// assert!(matches!(Document::open(log), Err(OpenError::NotAPdf)));
    /// let document = Document::open_text(log, &OpenOptions::default())?;
    /// let text = document.page(0).ok_or("no page")?.text().plain_text();
    /// assert_eq!(text.lines().nth(1), Some("08.40 It arrives."));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[cfg(feature = "text")]
    pub fn open_text(
        bytes: impl Into<Arc<[u8]>>,
        options: &OpenOptions,
    ) -> Result<Document, OpenError> {
        Document::open_named(bytes.into(), options, standalone::text)
    }

    /// Opens a **mail** by name, an Internet Message (RFC 5322, an `.eml` file) with the
    /// parts that MIME gives it, laid out into `options`' page.
    ///
    /// The pages are what a mail program prints: the fields that say who wrote it, to
    /// whom, when and of what, and below them its text, or its markup laid out as a
    /// loose HTML file is with the pictures it has for itself; and a message in it on
    /// pages of its own. **Every part that is a file is an attachment** of the document
    /// ([`Document::attachments`]), its bytes as they were before they were coded to be
    /// sent, by the last of the names that its own is a path of. `/Title` is its subject
    /// and `/Author` whoever it is from. What did not arrive as itself is named by
    /// [`Document::archive`]'s report, under [`standalone::TranslationDefect`].
    ///
    /// **Nothing is fetched**, by the host either: a picture that is on a server is how
    /// whoever sent a message is told that it was read, and it is reported as missing. A
    /// gzip file is read as the mail it wraps.
    ///
    /// # Errors
    /// [`OpenError::Empty`] for no bytes,
    /// [`OpenError::UnsupportedArchive`]`(`[`ArchiveRefusal::NotAMail`]`)` for bytes that
    /// do not begin with a field of a message's header, and with
    /// [`ArchiveRefusal::TooLarge`] for one with more text than [`MAX_TEXT_CHARACTERS`] or
    /// past the synthesised-document ceiling, and [`OpenError::Gzip`] for a gzip file
    /// that does not read. Nothing else refuses: a message that is damaged is read as far
    /// as it can be.
    ///
    /// A mail with the file that came with it:
    ///
    /// ```
    /// # use tinker_pdf::{Document, OpenOptions};
    /// let mail = b"From: Ada <ada@example.org>\r\nSubject: Tides\r\nMIME-Version: 1.0\r\n\
    /// Content-Type: multipart/mixed; boundary=b\r\n\r\n\
    /// --b\r\n\r\nThey are attached.\r\n\
    /// --b\r\nContent-Type: text/csv\r\nContent-Disposition: attachment; filename=t.csv\r\n\r\n\
    /// 1,4.2\r\n--b--\r\n";
    /// let document = Document::open_mail(&mail[..], &OpenOptions::default())?;
    /// assert_eq!(document.metadata().title.as_deref(), Some("Tides"));
    /// let text = document.page(0).ok_or("no page")?.text().plain_text();
    /// assert!(text.contains("They are attached."));
    /// assert_eq!(document.attachments()[0].name, "t.csv");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[cfg(feature = "mail")]
    pub fn open_mail(
        bytes: impl Into<Arc<[u8]>>,
        options: &OpenOptions,
    ) -> Result<Document, OpenError> {
        Document::open_named(bytes.into(), options, standalone::mail)
    }

    /// Opens what a host names the format of, which is translated by `translate` and asks
    /// the host for nothing: in a gzip file or not, for `options`' page.
    #[cfg(feature = "text")]
    fn open_named(
        bytes: Arc<[u8]>,
        options: &OpenOptions,
        translate: fn(
            &[u8],
            &BookLayout,
            Typography,
            &DocumentLimits,
        ) -> Result<standalone::Made, ArchiveRefusal>,
    ) -> Result<Document, OpenError> {
        options.check_limits()?;
        let unwrapped = Unwrapping::under(&options.limits).innermost(bytes);
        let (bytes, gzip_layers) = unwrapped.map_err(OpenError::Gzip)?;
        if bytes.is_empty() {
            return Err(OpenError::Empty);
        }
        let (layout, unusable) = BookLayout::sanitised(options.page, options.font_size);
        let translated = translate(&bytes, &layout, options.typography, &options.limits);
        let (pdf, mut report) = translated.map_err(OpenError::UnsupportedArchive)?;
        for defect in unusable {
            report.warn(ArchiveWarning::UnusableOption(defect));
        }
        let mut document = Document::synthesised((pdf, report), options)?;
        document.gzip_layers = gzip_layers;
        Ok(document)
    }

    /// Opens a document whose bytes are fetched from `source` as they are
    /// needed (`docs/design/streaming-open.md`).
    ///
    /// The same document as [`Document::open`] over the same bytes: the same
    /// pages, the same warnings, the same ladder level and the same pixels.
    /// A source is where bytes come from, never what they mean, and ruling 4
    /// makes that a contract rather than an intention -- the determinism
    /// fingerprints are run over a source that answers one byte at a time and
    /// must come out bit-identical.
    ///
    /// # A book, a fixed document and a comic
    ///
    /// Of a ZIP the directory is read, which is at its end, and what is in it as it
    /// is asked for. [`Document::page`] makes one page of what that is made of: a fixed
    /// page, an entry of a comic, or the first chapter of a book, whose later pages
    /// are numbered after all of the chapters before them and so take all of the book.
    /// Whatever is asked of the document rather than of a page, [`Document::cos`] and
    /// [`Document::editor`] among it, is answered by the one that holds all of its
    /// pages, which is made then, of the bytes [`Document::open`] would make it of. While
    /// some of those have not come it has nothing in it, and is asked for again the next
    /// time. How many pages there are ([`Document::page_count`]) a book says once
    /// all of it has been read, and the other two before.
    ///
    /// Every other container is whole-file, and so is a ZIP whose directory cannot be
    /// read: what is in a tar, a 7z or a RAR is known by reading through it, or packed
    /// all together, so a recognised one fetches every byte before it is opened.
    /// That is declared rather than hidden: [`Document::whole_file_fetched`]
    /// answers true afterwards.
    ///
    /// Where a streamed document and a buffered one of the same bytes differ is said in one
    /// place, `docs/features/opening.md`.
    ///
    /// # Errors
    /// As [`Document::open`], and [`OpenError::SourceUnavailable`] for a source
    /// that cannot supply the bytes the open path needs, which names them. A container
    /// whose pages pass a total together that nothing read at the open states is not
    /// refused: it opens, with those of its pages that can be had one at a time
    /// ([`ArchiveWarning::PagesApart`]).
    ///
    /// The first page of a long file, of which little is fetched for it:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf::{Document, DocumentBuilder, RenderOptions, WriteOptions};
    /// use tinker_pdf::{CountingSource, SliceSource};
    ///
    /// # let mut builder = DocumentBuilder::new();
    /// # for page in 0..300u32 {
    /// #     let data = page.wrapping_mul(7919).to_string().repeat(400);
    /// #     let content = format!("% {data}\n0 0 50 50 re f");
    /// #     builder.add_page(200.0, 100.0, |page| page.raw(content.as_bytes()));
    /// # }
    /// # let options = WriteOptions { linearize: true, ..WriteOptions::default() };
    /// # let file = Document::open(builder.finish())?.editor().save(&options);
    /// # let whole = file.len() as u64;
    /// // Or a source over a network.
    /// let source = Arc::new(CountingSource::new(SliceSource::new(file)));
    /// let document = Document::open_streaming(source.clone())?;
    /// let first = document.page(0).ok_or("no page")?.render(&RenderOptions::default());
    /// assert!(first.warnings.is_empty() && source.bytes_read() < whole / 4);
    /// assert!(document.is_streamed() && !document.whole_file_fetched());
    ///
    /// // What the next page takes, for a program that fetches ahead of its reader.
    /// let next = document.prefetch_ranges(1);
    /// assert!(document
    ///     .first_page_end()
    ///     .is_some_and(|end| next.iter().any(|range| range.start >= end)));
    /// assert!(!document.main_table_fetched());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn open_streaming(source: Arc<dyn ByteSource>) -> Result<Document, OpenError> {
        Document::open_streaming_with(source, &OpenOptions::default())
    }

    /// [`Document::open_streaming`], stating what a reflowable document needs
    /// decided before it has any pages.
    ///
    /// # Errors
    /// As [`Document::open_streaming`].
    ///
    /// A book over a slow line, laid out for a narrow page:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf::{Document, OpenOptions};
    /// use tinker_pdf::SliceSource;
    ///
    /// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/book.epub");
    /// let source = Arc::new(SliceSource::new(std::fs::read(path)?)); // Or one over a network.
    /// let book = Document::open_streaming_with(source, &OpenOptions::at_page(300.0, 400.0))?;
    /// assert!(!book.whole_file_fetched());
    /// assert_eq!(book.page(0).ok_or("no page")?.size(), (300.0, 400.0));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn open_streaming_with(
        source: Arc<dyn ByteSource>,
        options: &OpenOptions,
    ) -> Result<Document, OpenError> {
        options.check_limits()?;
        if source.is_empty() {
            return Err(OpenError::Empty);
        }
        // The signatures are tested at a fixed position and nowhere else, so
        // one head window answers the question for every container this build
        // recognises -- `cbz::container` reads no further than byte 262.
        let head = filled(&*source, CONTAINER_SNIFF)?;
        if cbz::container(&head) == Some(Container::Zip) {
            if let Some(document) = Document::open_by_ranges(&source, &head, options)? {
                return Ok(document);
            }
        }
        // A one-file document is whole-file for a container's reason: an SVG's
        // and an XHTML file's last element can be its first page's, and a bare
        // image is one picture. Its sniff looks further in than the container
        // one, so it is asked only when the first window holds no PDF header —
        // which keeps a PDF whose header is in its first kilobyte to the reads
        // it always made. One with more junk in front than that costs the read
        // of the head window the parser searches for its header anyway, and
        // `sniff` answers `None` for it there, as it does buffered. A file that
        // may be one all the same once the parser has refused it is read whole
        // here, since the parser would have it whole before it refused, and
        // opens as the bytes it is; and so is one that a handler of the host's
        // knows by its beginning.
        let is_whole = cbz::container(&head).is_some()
            || is_gzip(&head)
            || !head.windows(5).any(|w| w == b"%PDF-") && {
                let wider = filled(&*source, standalone::SNIFF_WINDOW as u64)?;
                let goes_on = (wider.len() as u64) < source.len();
                standalone::sniff_first(&wider).is_some()
                    || standalone::may_be_told_last(&wider, goes_on)
                    || document_handlers::any_recognises(&options.handlers, &wider)
            };
        if is_whole {
            return Document::open_whole(&*source, options);
        }

        match CosDocument::open_source_held(Arc::clone(&source), options.limits.held()) {
            Ok(inner) => Document::parsed(inner, options),
            Err(tinker_pdf_cos::OpenError::SourceUnavailable(miss)) => {
                Err(OpenError::SourceUnavailable(miss))
            }
            // Behind a PDF's header there may be a format of the host's.
            Err(tinker_pdf_cos::OpenError::NoObjects) => {
                let head = filled(&*source, standalone::SNIFF_WINDOW as u64)?;
                if document_handlers::any_recognises(&options.handlers, &head) {
                    return Document::open_whole(&*source, options);
                }
                Err(OpenError::NotAPdf)
            }
        }
    }

    /// Opens a ZIP that begins with `head` by its ranges, or not, where only all of its bytes
    /// say what it holds or a handler of the host's is to be asked for it.
    fn open_by_ranges(
        source: &Arc<dyn ByteSource>,
        head: &[u8],
        options: &OpenOptions,
    ) -> Result<Option<Document>, OpenError> {
        let cache = options.cache();
        let source = Arc::clone(source);
        let opened = arriving::Container::open(source, head, options, cache.clone());
        let container = match opened {
            Ok(arriving::Opened::Arriving(container)) => container,
            Ok(arriving::Opened::Made(made)) => {
                return Document::synthesised(*made, options).map(Some)
            }
            Ok(arriving::Opened::Whole) => return Ok(None),
            Err(arriving::Unopened::Missed(miss)) => {
                return Err(OpenError::SourceUnavailable(miss))
            }
            Err(arriving::Unopened::Refused(_)) if !options.handlers.is_empty() => return Ok(None),
            Err(arriving::Unopened::Refused(why)) => return Err(why.into()),
        };
        Ok(Some(Document {
            inner: Inner::Arriving(Arc::new(*container)),
            fonts: fonts::Faces::of(options.fonts.clone(), options.metric_matching),
            metric_matching: options.metric_matching,
            outlines: Arc::default(),
            archive: None,
            late_fonts: false,
            gzip_layers: 0,
            handled_by: None,
            cache,
        }))
    }

    /// Opens what is whole-file by contract, and the only honest way to read it.
    fn open_whole(source: &dyn ByteSource, options: &OpenOptions) -> Result<Document, OpenError> {
        // But for one that this build was made without what opens it, where its
        // beginning says so and no handler of the host's is to have all of it.
        if options.handlers.is_empty() && gates::is_any_left_out() {
            let head = filled(source, standalone::SNIFF_WINDOW as u64)?;
            if let Some(feature) = gates::left_out_at_sight(&head) {
                return Err(OpenError::NotInThisBuild(feature));
            }
        }
        let bytes = filled(source, source.len())?;
        if bytes.len() as u64 != source.len() {
            return Err(OpenError::NotAPdf);
        }
        Document::open_with(bytes, options)
    }

    /// What this document is held to: what it was opened under
    /// ([`OpenOptions::limits`]).
    ///
    /// ```
    /// use tinker_pdf::{Document, DocumentLimits};
    ///
    /// # let mut builder = tinker_pdf::DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let file = builder.finish();
    /// // The engine's own caps, where its opener said nothing.
    /// assert_eq!(Document::open(file)?.limits(), DocumentLimits::default());
    /// # Ok::<(), tinker_pdf::OpenError>(())
    /// ```
    #[must_use]
    pub fn limits(&self) -> DocumentLimits {
        *limits::of(self.inner.cover())
    }

    /// Whether this document's bytes are fetched from a [`ByteSource`].
    #[must_use]
    pub fn is_streamed(&self) -> bool {
        matches!(self.inner, Inner::Arriving(_)) || self.inner.is_streamed()
    }

    /// Where the first page's objects end (Annex F `/E`), when this document
    /// was opened on the linearized fast path.
    ///
    /// `None` for every other document. A caller measuring what a page-one
    /// render cost asks this for where the tail starts, rather than assuming
    /// a fraction of the file.
    #[must_use]
    pub fn first_page_end(&self) -> Option<u64> {
        self.inner.cover().first_page_end()
    }

    /// The byte ranges that a linearized file's hint tables say the page at `index` is made
    /// of (Annex F): its own objects, and after them each group of shared ones that it names.
    ///
    /// For a host that fetches ahead of what its [`ByteSource`] is asked for: when that is
    /// worth it is for the host to say, and nothing but the tables is read here. What is read
    /// of a page is asked for in whole chunks of [`CHUNK_SIZE`], so a host that has each of
    /// these ranges widened to those has all that the page takes besides the head of the file
    /// ([`Document::first_page_end`]). They are the file's own word, and may be wrong.
    ///
    /// None for a document that was not opened from the head of a linearized file, for a page
    /// that the tables do not have, and where they do not read or have not come.
    #[must_use]
    pub fn prefetch_ranges(&self, index: u32) -> Vec<core::ops::Range<u64>> {
        self.inner.cover().prefetch_ranges(index)
    }

    /// Whether the main cross-reference table has been fetched.
    ///
    /// Always true for a document that did not open on Annex F's head-only
    /// path, which has one table and read it at open. For one that did, this
    /// is how a caller sees whether a page was reached through the hint
    /// tables, which cost that page's own bytes, or through the page tree,
    /// which costs the table at `/T` and therefore the tail.
    #[must_use]
    pub fn main_table_fetched(&self) -> bool {
        self.inner.cover().main_table_fetched()
    }

    /// Whether every byte of the document has been fetched.
    ///
    /// Always true for one opened from a buffer. For a streamed one it is how
    /// a caller sees that a whole-file operation has happened: of a book, a fixed document
    /// or a comic that is read by ranges, that all of its pages are made, for which all that
    /// they show was fetched.
    #[must_use]
    pub fn whole_file_fetched(&self) -> bool {
        self.inner.arriving().is_none() && self.inner.whole_file_fetched()
    }

    /// How many gzip files, one inside the other, this document was taken out of:
    /// none where the bytes it was opened from are the document.
    ///
    /// For a caller that goes on writing to the file it opened. The bytes a
    /// document has ([`CosDocument::bytes`]) are those that were wrapped, so an
    /// update of it is appended to them, and appended to the file it would be a
    /// gzip file no more.
    ///
    /// A document in a gzip file, which it is saved out of:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder, WriteOptions};
    /// # // A gzip file of one stored block (RFC 1951 3.2.4), its checksum by RFC 1952's own table.
    /// # fn gzip(data: &[u8]) -> Vec<u8> {
    /// #     let mut sum = u32::MAX;
    /// #     for byte in data {
    /// #         sum ^= u32::from(*byte);
    /// #         for _ in 0..8 {
    /// #             sum = (sum >> 1) ^ (0xEDB8_8320 & (sum & 1).wrapping_neg());
    /// #         }
    /// #     }
    /// #     let length = data.len() as u16;
    /// #     let mut file = vec![31, 139, 8, 0, 0, 0, 0, 0, 0, 255, 1];
    /// #     file.extend([length.to_le_bytes(), (!length).to_le_bytes()].concat());
    /// #     file.extend(data);
    /// #     file.extend([(!sum).to_le_bytes(), (data.len() as u32).to_le_bytes()].concat());
    /// #     file
    /// # }
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let pdf = builder.finish();
    /// let document = Document::open(gzip(&pdf))?;
    /// assert_eq!((document.gzip_layers(), document.page_count()), (1, 1));
    /// // Written whole, since an update would be appended to a file that is no gzip file then.
    /// let saved = document.editor().save(&WriteOptions::default());
    /// assert!(saved.starts_with(b"%PDF-"));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn gzip_layers(&self) -> usize {
        self.gzip_layers
    }

    /// Which of [`OpenOptions::handlers`] made this document, by its place among
    /// them; `None` where a reader of the engine's opened it.
    ///
    /// The bytes it has ([`CosDocument::bytes`]) are of the PDF that was made, and
    /// none of the file's.
    #[must_use]
    pub fn handled_by(&self) -> Option<usize> {
        self.handled_by
    }

    /// Where this document's pages came from, when it was synthesised from a
    /// container rather than parsed from a PDF.
    ///
    /// `None` for an ordinary PDF, which is how a caller tells the two apart.
    /// [`Document::cos`] answers the same for both, on purpose: the synthesised
    /// document is a real one, with a real catalog, a real page tree and real
    /// image XObjects, and it is what the renderer was given.
    ///
    /// Which picture each page of a comic is, and what else its file holds:
    ///
    /// ```
    /// # use tinker_pdf::Document;
    /// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/comic.cbz");
    /// # let comic = std::fs::read(path)?;
    /// let document = Document::open(comic)?;
    /// let report = document.archive().ok_or("it is no archive")?;
    /// assert_eq!(report.pages().len() as u32, document.page_count());
    /// assert!(report.comic_info().is_some());
    /// # let mut builder = tinker_pdf::DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let pdf = builder.finish();
    /// assert!(Document::open(pdf)?.archive().is_none());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn archive(&self) -> Option<&ArchiveReport> {
        match &self.inner {
            Inner::Here(_) => self.archive.as_deref(),
            Inner::Arriving(container) if self.late_fonts => {
                Some(container.report_with_late_fonts())
            }
            Inner::Arriving(container) => Some(container.report()),
        }
    }

    /// Supplies fonts for documents that do not embed their own.
    ///
    /// Without one, such a document extracts its text perfectly — the
    /// standard-14 metrics are built in — and draws none of it, reporting
    /// [`RenderWarning::UnreadableFont`]. The engine bundles no faces and
    /// reads no font directories: bundling is a licensing decision and
    /// reading a directory is an operating-system dependency, and
    /// `wasm32-unknown-unknown` has neither.
    ///
    /// # On a reflowable document this is **too late**, and it says so
    ///
    /// A book's line breaks were decided when it was paginated, at `open`, from
    /// the metrics available then. A provider attached here still supplies
    /// glyphs; what it cannot do is change how many pages there are or which
    /// page a sentence is on. Silently accepting a provider that changes
    /// nothing is precisely the invisible partial implementation gap 31 exists
    /// to prevent, so this records
    /// [`ArchiveWarning::FontsAttachedAfterPagination`] on the document's own
    /// report — and [`OpenOptions::fonts`] is the route that works.
    ///
    /// Nothing is warned about for a PDF, a comic or a fixed document, whose
    /// pages this cannot move.
    ///
    /// A document with a cache budget ([`CacheLimits`]) is handed back with
    /// a cache of its own under the same budget: what the old one kept was
    /// drawn with the old faces. The parsed objects are shared with this
    /// document, and stay charged where they were.
    ///
    /// A document that brings no fonts, drawn with a face that the program has:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf::{Document, DocumentBuilder, RenderOptions};
    /// use tinker_pdf::SimpleFontProvider;
    ///
    /// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
    /// # let program = std::fs::read(path)?;
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_base_font(b"F", b"Helvetica");
    /// # builder.add_page(200.0, 100.0, |page| page.text(b"F", 60.0, 20.0, 20.0, "A"));
    /// # let bytes = builder.finish();
    /// let faces = Arc::new(SimpleFontProvider::new(program));
    /// let document = Document::open(bytes)?.with_fonts(faces);
    /// let drawn = document.page(0).ok_or("no page")?.render(&RenderOptions::default());
    /// assert_eq!(drawn.is_unicolour(), Some(false));
    ///
    /// // Each letter as wide as the document has it, whatever the face's own is.
    /// let fitted = document.with_metric_matching(true);
    /// assert!(fitted.metric_matching());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn with_fonts(mut self, provider: Arc<dyn FontProvider>) -> Document {
        // Through the same seam `open_with` uses, so the two cannot disagree
        // about whether a `bundled-fonts` build's own faces apply.
        self.fonts = fonts::Faces::of(Some(provider), self.metric_matching);
        self.late_fonts |= matches!(self.inner, Inner::Arriving(_));
        if let Some(report) = self.archive.as_mut() {
            if report.layout().is_some() {
                Arc::make_mut(report).warn(ArchiveWarning::FontsAttachedAfterPagination);
            }
        }
        if let Some(limits) = self.cache_limits() {
            self.cache = Some(Arc::new(cache::DocumentCache::new(limits)));
        }
        self
    }

    /// This document, its substituted faces drawn metric-matched or not
    /// (`docs/design/metric-substitution.md`).
    ///
    /// **Off by default** (ruling 23's answer to H-147). On, a glyph a
    /// provider's face draws for a font the document does not embed, in a
    /// font that writes horizontally, is fitted horizontally so that its
    /// advance is the width the document states for its code — `/Widths`,
    /// `/W` or a standard face's published width, a default such as
    /// `/MissingWidth` or `/DW` fitting nothing — and the pen moves by that
    /// width as it always did. An embedded program is drawn as written,
    /// whatever its widths say, and a Type 3 font is never substituted. A
    /// glyph the switch changes is drawn from its em outline, unhinted,
    /// whatever [`RenderOptions::hinting`] says.
    ///
    /// The setting is the document's, as its provider is, so every output
    /// that draws its substituted glyphs — renders, tiles and bands, display
    /// lists, command streams, the page analysis and [`Page::to_svg`] —
    /// draws them one way. A document with a cache budget ([`CacheLimits`])
    /// whose setting changes is handed back with a cache of its own under
    /// the same budget, as [`Document::with_fonts`] does, so nothing kept
    /// under one setting is drawn under the other.
    #[must_use]
    pub fn with_metric_matching(mut self, on: bool) -> Document {
        if self.metric_matching == on {
            return self;
        }
        self.metric_matching = on;
        self.fonts = self
            .fonts
            .as_deref()
            .map(|faces| Arc::new(faces.matching(on)));
        if let Some(limits) = self.cache_limits() {
            self.cache = Some(Arc::new(cache::DocumentCache::new(limits)));
        }
        self
    }

    /// Whether this document draws its substituted faces metric-matched
    /// ([`Document::with_metric_matching`]).
    #[must_use]
    pub fn metric_matching(&self) -> bool {
        self.metric_matching
    }

    /// This document, a glyph whose code it states no text for looked up
    /// among the glyphs of `faces`, where a text extraction reads glyphs by
    /// their outlines ([`TextOptions::match_outlines`]): in the order given,
    /// after the document's own fonts and before the faces the build carries,
    /// and in place of any faces handed in before.
    ///
    /// A face says what its glyphs are by its `cmap`, or, a CFF or a Type 1
    /// program without one, by their names. Its glyphs are read once, by the
    /// first look-up among them, however many documents it is handed to.
    /// Nothing is drawn with it: [`Document::with_fonts`] supplies the faces
    /// a render draws.
    ///
    /// ```
    /// # use tinker_pdf::{DocumentBuilder, Glyph};
    /// use tinker_pdf::{Document, FontMetrics, TextOptions};
    ///
    /// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
    /// # let face = std::fs::read(path)?;
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_cid_font(b"F", b"Unnamed", &face);
    /// # builder.add_page(200.0, 100.0, |page| {
    /// #     page.glyphs(b"F", 12.0, 20.0, 40.0, &[Glyph { id: 1, text: "" }]);
    /// # });
    /// # let bytes = builder.finish();
    /// let document = Document::open(bytes)?;
    /// let page = document.page(0).ok_or("no page")?;
    /// assert_ne!(page.text().plain_text().trim(), "A", "its font does not say it");
    ///
    /// let known = document.with_known_faces(vec![FontMetrics::from_bytes(face)?]);
    /// let options = TextOptions { match_outlines: true, ..TextOptions::default() };
    /// let page = known.page(0).ok_or("no page")?;
    /// assert_eq!(page.text_with(&options).plain_text().trim(), "A");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn with_known_faces(mut self, faces: Vec<FontMetrics>) -> Document {
        self.outlines = Arc::new(self.outlines.among(faces));
        self
    }

    /// What the glyphs this document shows and states no text for read as by
    /// their outlines, by font, for [`write_matched_to_unicode`] to have the
    /// fonts state: every code shown on any page, whatever the page shows it
    /// with — a form, a pattern's cell, a soft mask, any appearance of an
    /// annotation, text drawn invisible — looked up once, among the glyphs
    /// [`TextOptions::match_outlines`] has a page's text look it up among.
    ///
    /// The document is as it was opened: an editor's changes are not in it.
    ///
    /// How much of a document has a font that does not say what its letters are:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder};
    /// use tinker_pdf::OutlineMatches;
    ///
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_base_font(b"F", b"Helvetica");
    /// # builder.add_page(200.0, 100.0, |page| page.text(b"F", 12.0, 20.0, 40.0, "Tides"));
    /// let document = Document::open(builder.finish())?;
    /// let matches: OutlineMatches = document.outline_matches();
    /// assert!(matches.fonts.is_empty(), "each of them says it");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn outline_matches(&self) -> OutlineMatches {
        OutlineMatches::of(&self.inner, &self.outlines)
    }

    /// This document, sharing its bytes, keeping what its renders compute
    /// across renders, pages and clones under `limits` (`CacheLimits`), in a
    /// cache of its own: the decoded images of every render through it, its
    /// pages and their display lists, while the bytes fit.
    ///
    /// The budget holds the cache alone. The parsed objects are shared with
    /// this document and every other document handed back from its open, so
    /// they are charged only by a budget stated at open
    /// ([`OpenOptions::cache_limits`]), which holds both. Whatever the
    /// budget, a page draws the same pixels and reports the same warnings as
    /// it does with none: a kept entry is what computing it again would
    /// compute.
    ///
    /// A page that is drawn again and again, as a reader zooms, with its picture decoded once:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder, PictureFile, RenderOptions};
    /// use tinker_pdf::CacheLimits;
    ///
    /// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/picture.png");
    /// # let picture = std::fs::read(path)?;
    /// # let picture = PictureFile::read(&picture)?.picture(0)?;
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_image(b"Im", &picture.image());
    /// # builder.add_page(200.0, 100.0, |page| page.image(b"Im", 20.0, 20.0, 60.0, 60.0));
    /// let document =
    ///     Document::open(builder.finish())?.with_cache_limits(CacheLimits::new(1 << 20));
    /// assert_eq!(document.cache_limits(), Some(CacheLimits::new(1 << 20)));
    /// let page = document.page(0).ok_or("no page")?;
    /// let decoded = |dpi: f64| {
    ///     let options = RenderOptions { stats: true, ..RenderOptions::at_dpi(dpi) };
    ///     page.render(&options).stats.map(|stats| stats.images_decoded)
    /// };
    /// assert_eq!((decoded(72.0), decoded(96.0)), (Some(1), Some(0)));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn with_cache_limits(mut self, limits: CacheLimits) -> Document {
        self.cache = Some(Arc::new(cache::DocumentCache::new(limits)));
        self
    }

    /// The budget this document's cache holds to, or `None` where none was
    /// stated and nothing is kept past a render.
    #[must_use]
    pub fn cache_limits(&self) -> Option<CacheLimits> {
        self.cache.as_ref().map(|cache| cache.limits())
    }

    /// Whether the bytes look like a PDF, without opening them.
    ///
    /// A PDF, specifically. [`Document::open`] also opens a comic archive, and
    /// this answers `false` for one — [`cbz::container`] is the question to ask
    /// about those.
    ///
    /// What a program makes of a file before it opens it:
    ///
    /// ```
    /// # use tinker_pdf::Document;
    /// assert!(Document::sniff(b"%PDF-1.7\n1 0 obj"));
    /// assert!(!Document::sniff(b"PK\x03\x04"), "a comic, which opens all the same");
    /// ```
    #[must_use]
    pub fn sniff(bytes: &[u8]) -> bool {
        let window = bytes.get(..1024.min(bytes.len())).unwrap_or_default();
        window.windows(5).any(|w| w == b"%PDF-")
    }

    /// This document repaired before it is worked on: every object found where the
    /// file has it, whatever its cross-reference says, as a file none of whose
    /// tables can be read opens ([`LadderLevel::Rescan`]).
    ///
    /// Every object is read, so nothing is left for a later read to repair, and
    /// [`Document::warnings`] says all that was. It has the security, the fonts and
    /// the limits of this one, and [`Document::editor`] over it writes a file that
    /// states every object, so no edit is lost to a repair of what it is saved in.
    ///
    /// Nothing that only a table says is kept: an object that the table of a revision
    /// frees, and whose bytes the file still has, is there again. One that
    /// [`DocumentEditor::delete`] took out is not, since it is written as null.
    ///
    /// ```
    /// # use tinker_pdf::DocumentBuilder;
    /// use tinker_pdf::{Document, WriteOptions};
    ///
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut damaged = builder.finish();
    /// # damaged.splice(9..9, *b"% put in by an editor of text\n");
    /// let document = Document::open(damaged)?.repaired()?;
    /// assert!(!document.warnings().is_empty(), "it says what it mended");
    /// let sound = document.editor().save(&WriteOptions::default());
    /// assert_eq!(Document::open(sound)?.first_repair()?, None);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    /// [`RepairError`]: an encrypted document is authenticated first, and a
    /// streamed one is fetched whole.
    pub fn repaired(&self) -> Result<Document, RepairError> {
        Ok(self.with_inner(self.inner.repaired()?))
    }

    /// The first thing in the document that is read otherwise than it is written,
    /// once every object is read, or `None` where nothing is: its syntax, its
    /// cross-reference and its trailer, where an object is or how far a stream's
    /// data goes ([`WarningKind::is_a_repair`]).
    ///
    /// It is what [`OpenOptions::refuse_repair`] refuses a document for. What a
    /// stream's data decodes to and what the objects mean are not read, and what is in
    /// the object streams of an encrypted document only once it is authenticated.
    ///
    /// # Errors
    /// What a streamed document's source could not supply, which is fetched whole.
    pub fn first_repair(&self) -> Result<Option<Warning>, SourceMiss> {
        self.inner.cover().first_repair()
    }

    /// How much repair opening the document needed.
    ///
    /// What to say of a file that opened, for whoever sent it:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder};
    /// use tinker_pdf::LadderLevel;
    ///
    /// let told = |document: &Document| match document.ladder_level() {
    ///     LadderLevel::Trust => "sound",
    ///     LadderLevel::Patch => "damaged, and read by what is left of its table",
    ///     LadderLevel::Rescan => "damaged, and read by going through all of it",
    /// };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let file = builder.finish();
    /// let whole = Document::open(&file[..])?;
    /// let cut = Document::open(&file[..file.len() / 2])?;
    /// assert_eq!((told(&whole), cut.ladder_level()), ("sound", LadderLevel::Rescan));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn ladder_level(&self) -> LadderLevel {
        self.inner.cover().ladder_level()
    }

    /// Everything the engine tolerated, in the order it happened.
    #[must_use]
    pub fn warnings(&self) -> Vec<Warning> {
        self.inner.cover().warnings()
    }

    /// Reads the file again strictly, and reports what a tolerant read let
    /// through (ruling 13).
    ///
    /// [`Document::warnings`] says what the *reader* repaired. This says what
    /// is wrong with the file, which is a larger set: the reader's repairs
    /// plus every structure it never consults — the cross-reference sections
    /// as the bytes spell them, stream extents against `endstream`, the
    /// trailer against Table 15. An empty verdict is the strongest statement
    /// this repository makes about a file it wrote.
    ///
    /// Authenticate an encrypted document first: a stream that cannot be
    /// decrypted reads as one that does not decode.
    ///
    /// A file that opens, and one that is right as well:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder};
    /// use tinker_pdf::Defect;
    ///
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |page| page.raw(b"0 0 50 50 re f"));
    /// # let file = builder.finish();
    /// let defects: Vec<Defect> = Document::open(&file[..])?.validate();
    /// assert!(defects.is_empty());
    ///
    /// let cut = Document::open(&file[..file.len() - 30])?;
    /// assert_eq!(cut.page_count(), 1);
    /// assert!(!cut.warnings().is_empty() && !cut.validate().is_empty());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn validate(&self) -> Vec<Defect> {
        tinker_pdf_cos::validate(&self.inner)
    }

    /// How many revisions the file holds: the one it was first written as, and
    /// one for every update appended to it (7.5.6), numbered from 1 to this,
    /// the file as it is.
    ///
    /// ```
    /// use tinker_pdf::{Document, DocumentBuilder, WriteMode, WriteOptions};
    ///
    /// let mut builder = DocumentBuilder::new();
    /// builder.add_page(200.0, 100.0, |_| {});
    /// let first = builder.finish();
    /// let mut editor = Document::open(first.clone())?.editor();
    /// editor.rotate_page(0, 90);
    /// let saved = editor.save(&WriteOptions {
    ///     mode: WriteMode::Incremental,
    ///     ..WriteOptions::default()
    /// });
    ///
    /// let doc = Document::open(saved)?;
    /// assert_eq!(doc.revision_count(), 2);
    /// assert_eq!(doc.revision_bytes(1)?, &first[..]);
    /// let before = doc.at_revision(1)?;
    /// assert_eq!(before.page(0).map(|page| page.rotation()), Some(0));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn revision_count(&self) -> u32 {
        self.inner.revision_count()
    }

    /// The bytes revision `number` added to the file: what its save wrote,
    /// from the end of the revision before it to the end of the line its
    /// `%%EOF` is on (7.5.5).
    ///
    /// # Errors
    /// [`RevisionError::NoSuchRevision`], and
    /// [`RevisionError::SourceUnavailable`] on a streamed document, of whose
    /// bytes it reads the ones the lines end in.
    ///
    /// How much each save of a file added to it:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder, WriteMode, WriteOptions};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let first = builder.finish();
    /// # let length = first.len() as u64;
    /// # let mut editor = Document::open(first)?.editor();
    /// # editor.rotate_page(0, 90);
    /// # let update = WriteOptions { mode: WriteMode::Incremental, ..WriteOptions::default() };
    /// let document = Document::open(editor.save(&update))?;
    /// let mut added = Vec::new();
    /// for number in 1..=document.revision_count() {
    ///     let range = document.revision_range(number)?;
    ///     added.push(range.end - range.start);
    /// }
    /// assert_eq!((added[0], added.len()), (length, 2));
    /// assert!(document.revision_range(3).is_err());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn revision_range(&self, number: u32) -> Result<core::ops::Range<u64>, RevisionError> {
        self.inner.revision_range(number)
    }

    /// The file as revision `number` left it: its own bytes from the first to
    /// the last that revision wrote ([`Document::revision_range`]). A streamed
    /// document is fetched whole for them.
    ///
    /// # Errors
    /// [`RevisionError::NoSuchRevision`], and
    /// [`RevisionError::SourceUnavailable`] on a streamed document whose bytes
    /// cannot all be fetched.
    pub fn revision_bytes(&self, number: u32) -> Result<&[u8], RevisionError> {
        self.inner.revision_bytes(number)
    }

    /// The document as revision `number` left it, opened from
    /// [`Document::revision_bytes`] under the settings this one has: its
    /// fonts, its metric matching and its cache budget, over a cache of its
    /// own. A streamed document's is streamed, and an encrypted document's
    /// unlocked as far as this one is.
    ///
    /// # Errors
    /// [`RevisionError::NoSuchRevision`]; [`RevisionError::NoObjects`] where
    /// those bytes are no document, as [`OpenError::NotAPdf`] is; and
    /// [`RevisionError::SourceUnavailable`] on a streamed document.
    pub fn at_revision(&self, number: u32) -> Result<Document, RevisionError> {
        Ok(self.with_inner(self.inner.at_revision(number)?))
    }

    /// The document rolled back to revision `number`: an editor over it as that
    /// revision left it, with every later save undone.
    ///
    /// What those saves appended is left out, and that is the change the editor
    /// begins with. An incremental save with nothing edited writes
    /// [`Document::revision_bytes`] and not a byte more, so a signature over
    /// the whole of that revision covers the whole of the file again; and what
    /// is edited is appended to them, as though no later save had been made. A
    /// rewrite, or a save that cuts the embedded fonts down
    /// ([`FontPolicy::Subset`]), writes more than that.
    ///
    /// ```
    /// use tinker_pdf::{Document, DocumentBuilder, WriteMode, WriteOptions};
    ///
    /// let update = WriteOptions {
    ///     mode: WriteMode::Incremental,
    ///     ..WriteOptions::default()
    /// };
    /// let mut builder = DocumentBuilder::new();
    /// builder.add_page(200.0, 100.0, |_| {});
    /// let first = builder.finish();
    /// let mut editor = Document::open(first.clone())?.editor();
    /// editor.rotate_page(0, 90);
    /// let turned = Document::open(editor.save(&update))?;
    ///
    /// assert_eq!(turned.roll_back(1)?.save(&update), first);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    /// Those of [`Document::at_revision`]. A streamed document is fetched
    /// whole, since the bytes are what a save writes.
    pub fn roll_back(&self, number: u32) -> Result<DocumentEditor, RevisionError> {
        let editor = self.inner.roll_back(number)?;
        Ok(stand_ins::outfitted(editor))
    }

    /// What changed from revision `from` to revision `to`, by value: every
    /// object one has and the other has not, and every one whose value is not
    /// the same in both, with where in it they part.
    ///
    /// An object a save wrote again as it was is not listed, however it is
    /// spelled or compressed now, and neither is one for what became of an
    /// object it refers to, which is listed itself. Either revision may be the
    /// earlier, and a streamed document is fetched whole.
    ///
    /// ```
    /// use tinker_pdf::{Document, DocumentBuilder, ObjectChangeKind, PathStep, WriteMode, WriteOptions};
    ///
    /// let mut builder = DocumentBuilder::new();
    /// builder.add_page(200.0, 100.0, |_| {});
    /// let mut editor = Document::open(builder.finish())?.editor();
    /// editor.rotate_page(0, 90);
    /// let saved = editor.save(&WriteOptions {
    ///     mode: WriteMode::Incremental,
    ///     ..WriteOptions::default()
    /// });
    ///
    /// let changes = Document::open(saved)?.revision_changes(1, 2)?;
    /// assert_eq!(changes.objects.len(), 1, "the page");
    /// let ObjectChangeKind::Changed(places) = &changes.objects[0].kind else {
    ///     panic!("it was there before");
    /// };
    /// assert_eq!(places[0].path, [PathStep::Key(b"Rotate".to_vec())]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    /// [`RevisionError::NoSuchRevision`]; [`RevisionError::Locked`] on an
    /// encrypted document no password has opened; [`RevisionError::NoObjects`]
    /// where either is no document; and [`RevisionError::SourceUnavailable`]
    /// on a streamed document whose bytes cannot all be fetched.
    pub fn revision_changes(&self, from: u32, to: u32) -> Result<RevisionChanges, RevisionError> {
        self.inner.revision_changes(from, to)
    }

    /// Whether the document is encrypted.
    #[must_use]
    pub fn is_encrypted(&self) -> bool {
        self.inner.cover().is_encrypted()
    }

    /// How far the accepted password got.
    #[must_use]
    pub fn auth_level(&self) -> AuthLevel {
        self.inner.cover().auth_level()
    }

    /// The document's permission flags, respecting the authentication level.
    ///
    /// An unencrypted document and one opened with the owner password both
    /// permit everything. Note that PDF permissions are advisory: a document
    /// that says printing is denied is asking, not enforcing.
    ///
    /// Whether a program shows its button for printing, before the owner has said who they are and
    /// after:
    ///
    /// ```
    /// # use tinker_pdf::Document;
    /// use tinker_pdf::AuthLevel;
    ///
    /// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/permissions-noprint.pdf");
    /// let document = Document::open(std::fs::read(path)?)?;
    /// document.authenticate("user")?;
    /// assert_eq!(
    ///     (document.auth_level(), document.permissions().print()),
    ///     (AuthLevel::User, false)
    /// );
    /// document.authenticate("owner")?;
    /// assert_eq!(
    ///     (document.auth_level(), document.permissions().print()),
    ///     (AuthLevel::Owner, true)
    /// );
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn permissions(&self) -> Permissions {
        self.inner.cover().permissions()
    }

    /// Tries a password.
    ///
    /// Reports **which** password matched, which the engine this replaces
    /// could not: its binding collapsed the C API's bitmask to a boolean, so
    /// "the owner password lifts every restriction" was unimplementable.
    ///
    /// Takes `&self`, so it works on a document that has already been shared —
    /// cloned, or had a page taken from it, which every caller does. Requiring
    /// unique ownership made the most ordinary sequence in the API
    /// (look at a page, then supply the password) report an encrypted document
    /// as unencrypted.
    ///
    /// Before revision 5 of the standard handler a password is bytes, and a
    /// file does not say in which encoding. So one that is not ASCII is tried
    /// as it is given, in UTF-8, then in PDFDocEncoding, then as Windows and as
    /// Mac OS would have spelled it ([`PasswordEncoding`]);
    /// [`Document::encryption`] says which one it was.
    pub fn authenticate(&self, password: &str) -> Result<AuthLevel, AuthError> {
        self.inner.cover().authenticate(password)
    }

    /// Opens an encrypted document with its file key: the key everything in it
    /// is encrypted with, which a password or a recipient's private key only
    /// leads to, and which [`Document::file_key`] gives of a document that is
    /// open.
    ///
    /// For a document whose passwords are lost and whose key was kept, and for
    /// one of a security handler this engine does not have, whose `/V` and
    /// crypt filters say the ciphers all the same (7.6.1, 7.6.5). A file key
    /// says nothing of who holds it, so the document is opened with the user's
    /// authority and no more.
    ///
    /// # Errors
    /// [`FileKeyError`]: a key of another length than the document's, or one
    /// that is not the document's. Only the standard handler's documents can
    /// tell: one of any other handler opens to noise under a wrong key.
    ///
    /// A document that is opened again later by its key, so that nobody types the password twice
    /// and no program keeps it:
    ///
    /// ```
    /// # use tinker_pdf::Document;
    /// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/encrypted-aes256.pdf");
    /// # let bytes = std::fs::read(path)?;
    /// let first = Document::open(&bytes[..])?;
    /// assert!(first.is_encrypted() && first.file_key().is_none());
    /// first.authenticate("open-sesame")?;
    /// let key = first.file_key().ok_or("it is not encrypted")?;
    ///
    /// let later = Document::open(&bytes[..])?;
    /// assert!(later.authenticate_with_file_key(&[0; 32]).is_err());
    /// later.authenticate_with_file_key(&key)?;
    /// assert_eq!(later.readable(), Ok(()));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn authenticate_with_file_key(&self, key: &[u8]) -> Result<AuthLevel, FileKeyError> {
        self.inner.authenticate_with_file_key(key)
    }

    /// The file key of an encrypted document that is open, or `None` where it
    /// is not encrypted or nothing has opened it.
    ///
    /// **A secret.** Whoever has it reads the document, and every later version
    /// saved by appending to it, without a password and for as long as the
    /// file is encrypted under it. It is given to whoever asks for it here and
    /// is in nothing else this crate reports or prints.
    #[must_use]
    pub fn file_key(&self) -> Option<Vec<u8>> {
        Some(self.inner.file_key()?.key().to_vec())
    }

    /// How the document is encrypted, and what opened it: `None` where it is
    /// not encrypted.
    ///
    /// Answered whether or not the document has been opened, since `/Encrypt`
    /// is in clear. Neither a password nor a key is in it.
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder, Encryption, WriteOptions};
    /// use tinker_pdf::{EncryptionCipher, OpenedBy, PasswordEncoding};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let bytes = Document::open(builder.finish())?.editor().save(&WriteOptions {
    /// #     encryption: Some(Encryption {
    /// #         user_password: "open".into(),
    /// #         owner_password: "own".into(),
    /// #         permissions: -1,
    /// #         entropy: [7; 48],
    /// #     }),
    /// #     ..WriteOptions::default()
    /// # });
    /// let document = Document::open(bytes)?;
    /// document.authenticate("open")?;
    /// let encryption = document.encryption().expect("it is encrypted");
    /// assert_eq!((encryption.version, encryption.revision), (5, Some(6)));
    /// assert_eq!(encryption.streams, EncryptionCipher::Aes256);
    /// assert_eq!(
    ///     encryption.opened_by,
    ///     Some(OpenedBy::UserPassword(PasswordEncoding::Utf8))
    /// );
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn encryption(&self) -> Option<EncryptionReport> {
        self.inner.cover().encryption()
    }

    /// Whether the document can be read, or what it wants first.
    ///
    /// A caller that opens a file and immediately asks for its text needs to
    /// know the difference between "this is not a PDF" and "this is a PDF and
    /// it wants a password". `open` answers the first; this answers the
    /// second, which it cannot, because a document that needs a password has
    /// opened perfectly well.
    ///
    /// Until it is given, the document tells what it has and not what that says:
    /// its pages, its layers and its fields can be counted, and every text of
    /// theirs that is encrypted is empty. The data of a stream is handed out as
    /// it was encrypted.
    ///
    /// # Errors
    /// [`DocumentError::PasswordRequired`] when the document is encrypted and
    /// nothing has been authenticated, and
    /// [`DocumentError::UnsupportedEncryption`] when the handler is one this
    /// build does not implement.
    pub fn readable(&self) -> Result<(), DocumentError> {
        if !self.is_encrypted() {
            return Ok(());
        }
        if self.auth_level() == AuthLevel::None {
            // No password is going to open a document of a handler that is
            // neither the engine's nor one its host has.
            if self.inner.cover().has_foreign_handler() {
                return Err(DocumentError::UnsupportedEncryption);
            }
            // An empty user password is the common case for a document
            // encrypted only to restrict permissions, and `open` does not try
            // it — trying it here would hide the distinction this exists for.
            return Err(DocumentError::PasswordRequired);
        }
        Ok(())
    }

    /// The number of pages.
    ///
    /// The first count walks the page tree and keeps what it found as the
    /// document's page index, which every clone of the document shares: every
    /// page lookup after it reads its page out of the index rather than the
    /// tree, so a loop that counts the pages and then looks each one up reads
    /// the tree once.
    #[must_use]
    pub fn page_count(&self) -> u32 {
        match self.inner.arriving() {
            Some(container) => container.page_count(),
            None => cos_pages::count(&self.inner),
        }
    }

    /// [`Document::page_count`], counting: the count, and what it did
    /// ([`Stats`]) — the walk that builds the page index and each node it
    /// reads, or, once the index is built, nothing. Counted for this count
    /// alone.
    ///
    /// A count that is worked out once, and a page that is found by it:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder};
    /// # let mut builder = DocumentBuilder::new();
    /// # for _ in 0..100 {
    /// #     builder.add_page(200.0, 100.0, |_| {});
    /// # }
    /// let document = Document::open(builder.finish())?;
    /// let (count, stats) = document.page_count_counted();
    /// assert!(count == 100 && stats.page_nodes_visited >= 100);
    /// assert_eq!(document.page_count_counted().1.page_nodes_visited, 0);
    ///
    /// let (page, stats) = document.page_counted(40);
    /// assert_eq!((page.map(|page| page.index()), stats.page_nodes_visited), (Some(40), 0));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn page_count_counted(&self) -> (u32, Stats) {
        let work = stats::begin();
        let count = match self.inner.arriving() {
            Some(container) => container.page_count(),
            None => cos_pages::count_counted(&self.inner, Some(&work)),
        };
        (count, work.stats())
    }

    /// Every page, in document order.
    #[must_use]
    pub fn pages(&self) -> Vec<Page> {
        let container = self.inner.arriving();
        if let Some(container) = container.filter(|container| container.is_refused()) {
            let pages = 0..container.page_count();
            return pages.filter_map(|index| self.page(index)).collect();
        }
        let read = self.inner.misses().from_now();
        let pages = cos_pages::collect(&self.inner).into_iter();
        let is_whole = read.is_whole();
        pages.map(|inner| self.page_of(inner, is_whole)).collect()
    }

    /// The page that `inner` is, read whole or without some of its bytes.
    fn page_of(&self, inner: cos_pages::Page, is_whole: bool) -> Page {
        Page {
            doc: Arc::clone(&self.inner),
            inner,
            is_whole,
            fonts: self.fonts.clone(),
            outlines: Arc::clone(&self.outlines),
            cache: self.cache.clone(),
            proofs: Arc::default(),
            among: None,
        }
    }

    /// One page by zero-based index.
    #[must_use]
    pub fn page(&self, index: u32) -> Option<Page> {
        self.page_at(index, None)
    }

    /// [`Document::page`], counting: the page, and what finding it did
    /// ([`Stats`]) — the objects a linearized file's first-page entry or its
    /// hint tables read; or, once a count has built the page index, one entry
    /// copied out of it; or the `/Count` descent's walk of the nodes on the
    /// page's path and the kids before them, falling back to the walk that
    /// gathers `index + 1` pages where a count does not hold up. A lookup past
    /// the last page finds nothing.
    ///
    /// Counted for this lookup alone, never on the document, which many
    /// threads may read at once.
    #[must_use]
    pub fn page_counted(&self, index: u32) -> (Option<Page>, Stats) {
        let work = stats::begin();
        let page = self.page_at(index, Some(&work));
        (page, work.stats())
    }

    /// One page by zero-based index, counting into `work` when the lookup is
    /// counting.
    fn page_at(&self, index: u32, work: Option<&stats::Work>) -> Option<Page> {
        if let Some(container) = self.inner.arriving() {
            match container.page(index) {
                arriving::Found::Here(found) => {
                    return Some(Page {
                        doc: found.document,
                        inner: found.page,
                        is_whole: true,
                        fonts: self.fonts.clone(),
                        // What is found and kept is so by the numbers of a document's
                        // objects, which this has of its own.
                        outlines: Arc::new(self.outlines.of_another()),
                        cache: None,
                        proofs: Arc::default(),
                        among: Some(arriving::Among {
                            container: Arc::clone(container),
                            first: found.first,
                        }),
                    });
                }
                arriving::Found::Nowhere => return None,
                arriving::Found::InWhole => {}
            }
        }
        // Through the bounded walk rather than `pages()`, which collects every
        // page: on a streamed document opened through Annex F's head-only
        // path, the rest of the page tree is the rest of the file, and asking
        // for page one would spend all of it.
        let read = self.inner.misses().from_now();
        let inner = cos_pages::at_counted(&self.inner, index, work)?;
        Some(self.page_of(inner, read.is_whole()))
    }

    /// The document's logical structure tree (14.7.2).
    ///
    /// `None` when the catalog has no `/StructTreeRoot`, which is what most
    /// documents are. **Nothing is inferred for them**: 14.7 describes
    /// structure a producer writes down, and a tree guessed from geometry
    /// would be this engine's opinion about reading order presented as the
    /// file's own statement of it.
    ///
    /// Bound on every call rather than cached. A structure tree is read by
    /// callers that want one, which is a small fraction of them, and a cache
    /// on a `Clone` handle over a shared object store is a lifetime question
    /// this does not need to answer to be correct.
    ///
    /// Whether a document can be read aloud, by what it says of itself and by what its tags are:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder};
    /// use tinker_pdf::StructureTree;
    ///
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.set_language("en-GB");
    /// # builder.add_page(200.0, 100.0, |page| {
    /// #     page.tagged(b"H1", |page| page.raw(b"20 60 90 12 re f"));
    /// #     page.tagged(b"Figure", |page| page.raw(b"20 20 30 30 re f"));
    /// # });
    /// let document = Document::open(builder.finish())?;
    /// assert_eq!(
    ///     (document.mark_info().marked, document.language()),
    ///     (Some(true), Some("en-GB".into()))
    /// );
    /// let tree: StructureTree = document.structure().ok_or("it has no tags")?;
    /// let figures =
    ///     tree.elements().into_iter().filter(|element| element.standard_type == "Figure");
    /// let silent = figures.filter(|figure| figure.alt.is_none()).count();
    /// assert_eq!(silent, 1, "nobody is told what this picture shows");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn structure(&self) -> Option<StructureTree> {
        structure::bind(&self.inner)
    }

    /// The document's information dictionary.
    #[must_use]
    pub fn metadata(&self) -> Metadata {
        cos_outline::metadata(self.inner.cover())
    }

    /// The version, as "PDF 1.7".
    ///
    /// The later of the header's (7.5.2) and the catalog's (7.7.2), never
    /// absent: a document stating neither reports the 1.7 baseline and says
    /// so with a `HeaderMissing` warning.
    #[must_use]
    pub fn pdf_version(&self) -> String {
        cos_outline::version_string(&self.inner)
    }

    /// The outline tree; empty when the document has none.
    ///
    /// The bookmarks of a document as a list, each as far in as it lies deep:
    ///
    /// ```
    /// # use tinker_pdf::Document;
    /// use tinker_pdf::OutlineItem;
    ///
    /// fn write(items: &[OutlineItem], depth: usize, out: &mut Vec<String>) {
    ///     for item in items {
    ///         out.push("  ".repeat(depth) + &item.title);
    ///         write(&item.children, depth + 1, out);
    ///     }
    /// }
    ///
    /// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/outline-3level.pdf");
    /// let document = Document::open(std::fs::read(path)?)?;
    /// let mut lines = Vec::new();
    /// write(&document.outline(), 0, &mut lines);
    /// assert!(lines.iter().any(|line| line.starts_with("    ")), "it goes three deep");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn outline(&self) -> Vec<OutlineItem> {
        cos_outline::outline(&self.inner)
    }

    /// The document's article threads (12.4.3): each a text that runs on over
    /// parts of pages, with the parts in the order it is read in. Empty where the
    /// document has none.
    ///
    /// [`DocumentEditor::set_article_threads`] writes them.
    ///
    /// A story that begins on the first page of a paper and goes on on its last:
    ///
    /// ```
    /// # use tinker_pdf::{Bead, Document, DocumentBuilder, Metadata, Rect, WriteOptions};
    /// use tinker_pdf::ArticleThread;
    ///
    /// # let mut builder = DocumentBuilder::new();
    /// # for _ in 0..4 {
    /// #     builder.add_page(200.0, 100.0, |_| {});
    /// # }
    /// # let mut editor = Document::open(builder.finish())?.editor();
    /// # let bead = |page| Bead { page, rect: Rect { x0: 20.0, y0: 20.0, x1: 90.0, y1: 80.0 } };
    /// # let info = Metadata { title: Some("The new quay".into()), ..Metadata::default() };
    /// # editor.set_article_threads(&[ArticleThread { info, beads: vec![bead(0), bead(3)] }])?;
    /// let paper = Document::open(editor.save(&WriteOptions::default()))?;
    /// let stories: Vec<ArticleThread> = paper.article_threads();
    /// let story = stories.first().ok_or("it has none")?;
    /// let pages: Vec<u32> = story.beads.iter().map(|bead| bead.page + 1).collect();
    /// assert_eq!((story.info.title.as_deref(), pages), (Some("The new quay"), vec![1, 4]));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn article_threads(&self) -> Vec<ArticleThread> {
        tinker_pdf_cos::article_threads(&self.inner)
    }

    /// Page labels, when the document defines them.
    ///
    /// A book whose foreword is numbered by itself, in small roman numerals:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder, WriteOptions};
    /// use tinker_pdf::{LabelStyle, PageLabelRange};
    ///
    /// # let mut builder = DocumentBuilder::new();
    /// # for _ in 0..4 {
    /// #     builder.add_page(200.0, 100.0, |_| {});
    /// # }
    /// let range =
    ///     |first_page, style| PageLabelRange { first_page, style, prefix: None, start: 1 };
    /// let ranges = [range(0, LabelStyle::RomanLower), range(2, LabelStyle::Decimal)];
    /// let mut editor = Document::open(builder.finish())?.editor();
    /// editor.set_page_labels(&ranges)?;
    /// let book = Document::open(editor.save(&WriteOptions::default()))?;
    /// assert_eq!(book.page_labels(), ["i", "ii", "1", "2"]);
    /// assert_eq!(book.page_label_ranges(), ranges);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn page_labels(&self) -> Vec<String> {
        cos_outline::page_labels(&self.inner, self.page_count())
    }

    /// The ranges the document labels its pages by (12.4.2), in the order of the
    /// pages, as [`DocumentEditor::set_page_labels`] takes them; empty when it
    /// defines no labels.
    ///
    /// Otherwise every page is in one: pages before the document's first range
    /// have no label, and are in one of no style and no prefix.
    #[must_use]
    pub fn page_label_ranges(&self) -> Vec<PageLabelRange> {
        cos_outline::page_label_ranges(self.inner.as_ref(), self.page_count())
    }

    /// Every file attached to the document (7.11.4).
    ///
    /// Attachments are how a PDF carries a spreadsheet next to the report made
    /// from it, and how some invoicing standards carry their machine-readable
    /// half. The bytes are not read here — listing what a document carries
    /// should not cost what extracting it costs — so each entry hands back the
    /// stream reference to read through [`Document::embedded_file_data`].
    #[must_use]
    pub fn attachments(&self) -> Vec<Attachment> {
        tinker_pdf_cos::attachments(&self.inner)
    }

    /// How the document is shown as a portfolio (12.3.5): what is listed of each of its
    /// files and by what they are sorted, which is opened first, and the folders they
    /// are in. `None` where it is no portfolio.
    #[must_use]
    pub fn portfolio(&self) -> Option<portfolio::Portfolio> {
        tinker_pdf_cos::collection::portfolio(self.inner.as_ref())
    }

    /// The files of the document as its portfolio has them, in the order of the names they
    /// are filed under: each of [`Document::attachments`], with the folder it is in and
    /// what is listed of it. Of a document that is no portfolio each is in no folder.
    ///
    /// The files of a document, whether it lists them for a reader or not:
    ///
    /// ```
    /// # use tinker_pdf::Document;
    /// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/annotations.pdf");
    /// let document = Document::open(std::fs::read(path)?)?;
    /// assert_eq!(document.portfolio(), None);
    /// let files = document.portfolio_files();
    /// assert_eq!(files.len(), document.attachments().len());
    /// assert!(files.iter().all(|file| file.folder.is_none()));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn portfolio_files(&self) -> Vec<portfolio::PortfolioFile> {
        tinker_pdf_cos::collection::portfolio_files(self.inner.as_ref())
    }

    /// The encrypted document this one is a wrapper of ([`wrapper`]), or `None`
    /// where it carries none: an attached file whose file specification says that
    /// it is an encrypted payload, the one the document's collection opens first
    /// where there are several.
    ///
    /// Its bytes are [`Document::embedded_file_data`]'s to read, and are opened as
    /// any document's are, with a password or by a security handler of the host's
    /// ([`OpenOptions::security_handler`]).
    ///
    /// What to tell a reader who has opened the cover of a document and not the document:
    ///
    /// ```
    /// # use tinker_pdf::wrapper::{self, NewEncryptedPayload};
    /// # use tinker_pdf::{
    /// #     Document, DocumentBuilder, Encryption, PayloadEncryption, WriteOptions,
    /// # };
    /// # let blank = || {
    /// #     let mut builder = DocumentBuilder::new();
    /// #     builder.add_page(200.0, 100.0, |_| {});
    /// #     Document::open(builder.finish())
    /// # };
    /// # let encryption = Encryption {
    /// #     user_password: "open".into(),
    /// #     owner_password: "own".into(),
    /// #     permissions: -1,
    /// #     entropy: [7; 48],
    /// # };
    /// # let options = WriteOptions { encryption: Some(encryption), ..WriteOptions::default() };
    /// # let sealed = blank()?.editor().save(&options);
    /// # let mut editor = blank()?.editor();
    /// # let payload = NewEncryptedPayload::new(sealed, PayloadEncryption::new("Vault"));
    /// # wrapper::wrap(&mut editor, &payload)?;
    /// # let options = WriteOptions { version: (2, 0), ..WriteOptions::default() };
    /// let cover = Document::open(editor.save(&options))?;
    /// let payload = cover.encrypted_payload().ok_or("it is no cover")?;
    /// let program = payload.subtype.unwrap_or("another program".to_string());
    /// assert_eq!(format!("Open this with {program}."), "Open this with Vault.");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn encrypted_payload(&self) -> Option<EncryptedPayload> {
        tinker_pdf_cos::encrypted_payload(self.inner.as_ref())
    }

    /// What `stream`, an embedded file stream (7.11.4), says of its file: its media
    /// type, its size, its dates and its checksum, none of the bytes read. `None` where
    /// it is no stream.
    ///
    /// [`Attachment::stream`], [`AssociatedFile::stream`] and [`FileSpec::embedded`]
    /// each name one.
    ///
    /// The files that came with a document, in a list, none of them read for it:
    ///
    /// ```
    /// # use tinker_pdf::Document;
    /// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/annotations.pdf");
    /// let document = Document::open(std::fs::read(path)?)?;
    /// let mut list = Vec::new();
    /// for file in document.attachments() {
    ///     let info = file.stream.and_then(|stream| document.embedded_file_info(stream));
    ///     let info = info.ok_or("it is not in the document")?;
    ///     list.push(format!("{}, {} bytes", file.name, info.size.ok_or("it does not say")?));
    /// }
    /// assert_eq!(list.len(), 2);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn embedded_file_info(&self, stream: ObjRef) -> Option<EmbeddedFileInfo> {
        tinker_pdf_cos::embedded_file_info(self.inner.as_ref(), stream)
    }

    /// The bytes of the file that `stream`, an embedded file stream (7.11.4), is, and how
    /// they stand to the checksum it states.
    ///
    /// A file whose bytes are not those its checksum is of, or not as many as its stream
    /// says, is handed over all the same, and [`Document::warnings`] has the stream with
    /// [`WarningKind::EmbeddedFileChecksum`] or [`WarningKind::EmbeddedFileSize`].
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder, EmbeddedFile, FileChecksum, WriteOptions};
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 200.0, |_| {});
    /// # let mut editor = Document::open(builder.finish())?.editor();
    /// # let (name, data) = ("table.csv".to_string(), b"a,b\n".to_vec());
    /// # editor.attach_file(&EmbeddedFile { name, data, ..EmbeddedFile::default() })?;
    /// # let bytes = editor.save(&WriteOptions::default());
    /// let document = Document::open(bytes)?;
    /// for attachment in document.attachments() {
    ///     let Some(stream) = attachment.stream else {
    ///         continue;
    ///     };
    ///     let file = document.embedded_file_data(stream)?;
    ///     if file.checksum == FileChecksum::Differs {
    ///         eprintln!("{} was damaged or changed", attachment.name);
    ///     }
    ///     println!("{}: {} bytes", attachment.filename, file.data.len());
    /// }
    /// # assert!(document.warnings().is_empty());
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// [`CosError`]: `stream` is no stream, or one that this build cannot decode.
    pub fn embedded_file_data(&self, stream: ObjRef) -> Result<EmbeddedFileData, CosError> {
        tinker_pdf_cos::embedded_file_data(self.inner.as_ref(), stream)
    }

    /// The document's XMP metadata as the bytes the catalog's `/Metadata`
    /// stream has (14.3.2). [`Document::xmp`] reads them.
    #[must_use]
    pub fn xmp_metadata(&self) -> Option<Vec<u8>> {
        tinker_pdf_cos::xmp_metadata(&self.inner)
    }

    /// The document's XMP metadata as the properties it states: `None` where
    /// the catalog has no `/Metadata` stream (14.3.2), or one whose filters do
    /// not give its data.
    ///
    /// A packet that is damaged is read as far as it can be, and says so
    /// ([`XmpPacket::defects`]). To have an edited one be the document's, hand
    /// what it writes to [`DocumentEditor::set_xmp_metadata`].
    ///
    /// ```
    /// # use tinker_pdf::{DocumentBuilder, WriteOptions};
    /// use tinker_pdf::xmp::{XmpName, XmpValue};
    /// use tinker_pdf::Document;
    ///
    /// const DC: &str = "http://purl.org/dc/elements/1.1/";
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = Document::open(builder.finish())?.editor();
    /// # let mut packet = tinker_pdf::xmp::XmpPacket::new();
    /// # packet.set(XmpName::new(DC, "source"), XmpValue::text("The log"))?;
    /// # editor.set_xmp_metadata(&packet.to_bytes()).ok_or("no packet")?;
    /// # let bytes = editor.save(&WriteOptions::default());
    /// let document = Document::open(bytes)?;
    /// let mut packet = document.xmp().ok_or("it has none")?;
    /// assert_eq!(packet.property(DC, "source").and_then(XmpValue::as_text), Some("The log"));
    ///
    /// packet.set(XmpName::new(DC, "source"), XmpValue::text("The harbour's log"))?;
    /// let mut editor = document.editor();
    /// editor.set_xmp_metadata(&packet.to_bytes()).ok_or("not a packet")?;
    /// assert_ne!(document.xmp_metadata(), Some(packet.to_bytes()), "it is as it was opened");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// [`XmpPacket::defects`]: crate::xmp::XmpPacket::defects
    #[must_use]
    pub fn xmp(&self) -> Option<xmp::XmpPacket> {
        let limits = &limits::of(self.inner.cover()).xml;
        Some(xmp::XmpPacket::read_within(&self.xmp_metadata()?, limits))
    }

    /// How the document asks to be shown and printed (12.2, Table 147).
    ///
    /// Every entry typed and every one an `Option`: `None` is the document
    /// saying nothing, which a viewer answers with the table's default, and is
    /// not the same file as one stating that default. Most documents state
    /// none of them.
    ///
    /// How a document asks to be opened: with its bookmarks beside it, two pages side by side and
    /// its title above:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder, WriteOptions};
    /// use tinker_pdf::{PageArrangement, PageMode, ViewerPreferences};
    ///
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = Document::open(builder.finish())?.editor();
    /// # editor.set_page_mode(Some(PageMode::UseOutlines));
    /// # editor.set_page_layout(Some(PageArrangement::TwoPageRight));
    /// # let asked =
    /// #     ViewerPreferences { display_doc_title: Some(true), ..ViewerPreferences::default() };
    /// # editor.set_viewer_preferences(&asked);
    /// let document = Document::open(editor.save(&WriteOptions::default()))?;
    /// assert_eq!(document.page_mode(), Some(PageMode::UseOutlines));
    /// assert_eq!(document.page_layout(), Some(PageArrangement::TwoPageRight));
    /// let preferences: ViewerPreferences = document.viewer_preferences();
    /// assert_eq!((preferences.display_doc_title, preferences.fit_window), (Some(true), None));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn viewer_preferences(&self) -> ViewerPreferences {
        tinker_pdf_cos::viewer_preferences(self.inner.as_ref())
    }

    /// The language the document states for its content, the catalog's `/Lang`
    /// (14.9.2): a language tag such as `en-GB`, or an empty text where it states
    /// that the language is not known. `None` where it states none.
    #[must_use]
    pub fn language(&self) -> Option<String> {
        settings::language(self.inner.cover().as_ref())
    }

    /// The panel the document asks to open with, the catalog's `/PageMode`
    /// (7.7.2). `None` where it asks for none, which is [`PageMode::UseNone`] to a
    /// viewer, or for one the standard does not have.
    #[must_use]
    pub fn page_mode(&self) -> Option<PageMode> {
        settings::page_mode(self.inner.as_ref())
    }

    /// How the document asks for its pages to be arranged when it opens, the
    /// catalog's `/PageLayout` (7.7.2). `None` where it does not say, which is
    /// [`PageArrangement::SinglePage`] to a viewer, or says what the standard does
    /// not have.
    #[must_use]
    pub fn page_layout(&self) -> Option<PageArrangement> {
        settings::page_layout(self.inner.as_ref())
    }

    /// What the document says of its tags, the catalog's `/MarkInfo` (14.7.1).
    ///
    /// It is what the file claims, which [`Document::validate_pdfua`] holds to the
    /// tags there are.
    #[must_use]
    pub fn mark_info(&self) -> MarkInfo {
        settings::mark_info(self.inner.as_ref())
    }

    /// Every developer extension the document declares: the catalog's
    /// `/Extensions` (7.12), in the file's order.
    ///
    /// What a document says it uses beyond its version of the standard: the
    /// developer's prefix, the version extended, the developer's number for
    /// the extension, and since PDF 2.0 where it is documented and at which
    /// revision — every field as the file states it, and `None` where it
    /// states nothing usable. A prefix whose value is PDF 2.0's array gives
    /// one entry for each dictionary in it. Empty when none is declared.
    ///
    /// Whether a document has something in it that only its maker's programs know:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder};
    /// use tinker_pdf::DeveloperExtension;
    ///
    /// # let mut builder = DocumentBuilder::with_version(2, 0);
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # builder.declare_extension(&DeveloperExtension::new("ACME", (2, 0), 1));
    /// let document = Document::open(builder.finish())?;
    /// let declared: Vec<DeveloperExtension> = document.extensions();
    /// let known = ["ADBE", "ISO_"];
    /// let other = declared.iter().find(|one| !known.contains(&one.prefix.as_str()));
    /// assert_eq!(other.and_then(|one| one.level), Some(1));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn extensions(&self) -> Vec<DeveloperExtension> {
        tinker_pdf_cos::extensions(self.inner.as_ref())
    }

    /// Every font the document's pages can reach (9.5 to 9.9).
    ///
    /// Name, family, whether the program is embedded, the subset tag, and
    /// where the program is — the bytes themselves only when
    /// [`DocumentFont::program_bytes`] is called, because a font program is
    /// routinely a megabyte and a caller who wanted a list did not ask for
    /// one. See [`crate::fontlist`] for the whole projection argument.
    ///
    /// Each font once, however many pages and resource names reach it, with
    /// the names it answered to on [`DocumentFont::resource_names`]. A
    /// composite font is one entry: 9.7.4 makes the descendant CIDFont part
    /// of it rather than a font of its own.
    ///
    /// Reachable means what an interpreter could bind — the pages'
    /// `/Resources`, the form XObject, tiling pattern, Type 3 and
    /// annotation-appearance scopes those open, and the form's `/DR`
    /// (12.7.3.3), where a field's `/DA` resolves its font and where a face
    /// no page mentions can be the only one a document carries.
    ///
    /// **This adds nothing to [`Document::warnings`].** Listing is a read,
    /// and a read that changed what the document reports about itself would
    /// make the answer depend on the order the caller asked in.
    ///
    /// The fonts that a document has to be read with where it does not bring them:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder};
    /// use tinker_pdf::DocumentFont;
    ///
    /// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
    /// # let program = std::fs::read(path)?;
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_base_font(b"Text", b"Helvetica");
    /// # builder.add_embedded_font(b"Signs", b"TwoColours", &program);
    /// # builder.add_page(200.0, 100.0, |page| {
    /// #     page.text(b"Text", 12.0, 20.0, 60.0, "Berth");
    /// #     page.text(b"Signs", 12.0, 20.0, 40.0, "A");
    /// # });
    /// let document = Document::open(builder.finish())?;
    /// let fonts: Vec<DocumentFont> = document.fonts();
    /// let missing: Vec<&str> = fonts
    ///     .iter()
    ///     .filter(|font| !font.is_embedded())
    ///     .map(|font| font.name.as_str())
    ///     .collect();
    /// assert_eq!((missing, fonts.len()), (vec!["Helvetica"], 2));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn fonts(&self) -> Vec<DocumentFont> {
        fontlist::of_document(&self.inner)
    }

    /// The document's optional content groups, in `/OCProperties /OCGs` order
    /// (8.11).
    ///
    /// Each with its `/Name` and whether the **default** configuration `/D`
    /// shows it (8.11.4.3) — the same answer, from the same bound
    /// configuration, that decides what [`Page::render`] paints. Empty for
    /// the great majority of documents, which declare no optional content.
    ///
    /// Read only: groups are written by [`DocumentBuilder::add_layer`] and
    /// [`DocumentEditor::add_layer`], and a group's state in `/D` by
    /// [`DocumentEditor::set_layer_visible`]; a render draws another
    /// configuration's states by [`RenderOptions::layers`].
    #[must_use]
    pub fn layers(&self) -> Vec<OptionalGroup> {
        layers::of_document(&self.inner, None)
    }

    /// The document's layers as one of its configurations has them: [`Document::layers`], each
    /// shown and locked as `/D` says for `None`, and for `Some(i)` as the `i`th entry of
    /// `/Configs` does, the index [`LayerOptions::configuration`] takes. An index naming no
    /// configuration reads `/D`'s, as a render naming it draws `/D`'s.
    ///
    /// [`Document::layer_tree`] says of them which that configuration lists for a reader's user,
    /// and in which order.
    #[must_use]
    pub fn layers_in(&self, configuration: Option<usize>) -> Vec<OptionalGroup> {
        layers::of_document(&self.inner, configuration)
    }

    /// The document's alternate optional-content configurations, the entries
    /// of `/OCProperties /Configs` in their array's order (8.11.4.3): each its
    /// `/Name` and `/Creator`, or `None` for an entry that is no dictionary,
    /// so the index a caller reads off the list is the index
    /// [`LayerOptions::configuration`] takes. Read 256 entries in, past which
    /// a render renders `/D`; empty for a document with no `/Configs`, which
    /// is nearly every document. [`DocumentBuilder::add_layer_configuration`]
    /// and [`DocumentEditor::add_layer_configuration`] write one.
    #[must_use]
    pub fn layer_configurations(&self) -> Vec<Option<LayerConfiguration>> {
        layers::configurations_of(&self.inner)
    }

    /// The tree a layer panel shows for a configuration — `None` for `/D`,
    /// `Some(i)` for the `i`th entry of `/Configs`, the index
    /// [`LayerOptions::configuration`] takes — read from its `/Order`
    /// (8.11.4.3 Table 99), or from `/D`'s where an entry of `/Configs` has
    /// none ([`LayerTree`]).
    ///
    /// Each [`LayerNode`] is a group — its reference, its `/Name` and its
    /// state under that configuration, with no usage and no override — or a
    /// label, or a nested array with neither: a nested array whose first
    /// entry is a text string is a collection under that label, one without
    /// a label after a group is that group's sublayers, and one after no group
    /// is a node of its own. A group listed twice appears twice; a text
    /// string elsewhere is a label with no children; anything else in the
    /// array is passed over. The tree is read sixteen arrays deep and to
    /// 4 096 nodes, past which [`LayerTree::cut`] says it stopped, and an
    /// array that contains itself is read once. An index naming no
    /// configuration reads `/D`'s, as a render naming it draws `/D`'s; a
    /// document with no optional content has an empty tree.
    ///
    /// Read only: an order is written by [`DocumentBuilder::set_layer_order`]
    /// and [`DocumentEditor::set_layer_order`], as [`LayerEntry`]s.
    ///
    /// What a panel of layers shows, by default and as the document has it for a print:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder, NewLayerConfiguration};
    /// use tinker_pdf::{LayerNode, LayerTree};
    ///
    /// # let mut builder = DocumentBuilder::new();
    /// # let walls = builder.add_layer("Walls", true).ok_or("no layers")?;
    /// # let notes = builder.add_layer("Notes", true).ok_or("no layers")?;
    /// # let mut print = NewLayerConfiguration::new("For print");
    /// # print.off.push(notes);
    /// # builder.add_layer_configuration(&print);
    /// # builder.add_page(200.0, 100.0, |page| {
    /// #     page.optional(walls, |page| page.raw(b"20 20 160 60 re S"));
    /// # });
    /// let document = Document::open(builder.finish())?;
    /// let named = document.layer_configurations();
    /// assert_eq!(named[0].as_ref().and_then(|one| one.name.as_deref()), Some("For print"));
    ///
    /// let shown = |tree: LayerTree| -> Vec<String> {
    ///     let nodes = tree.nodes.into_iter();
    ///     nodes
    ///         .filter_map(|node| match node {
    ///             LayerNode::Group { name, visible: true, .. } => Some(name),
    ///             _ => None,
    ///         })
    ///         .collect()
    /// };
    /// assert_eq!(shown(document.layer_tree(None)), ["Walls", "Notes"]);
    /// assert_eq!(shown(document.layer_tree(Some(0))), ["Walls"]);
    /// assert!(document.layers()[1].visible && !document.layers_in(Some(0))[1].visible);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn layer_tree(&self, configuration: Option<usize>) -> LayerTree {
        layers::tree_of(&self.inner, configuration)
    }

    /// The pages that the document has under a name, for others to be made of them (12.7.7):
    /// its page templates, those that it shows before those that are hidden, each by its
    /// name.
    ///
    /// [`DocumentEditor::spawn_page`] makes a page of one, and
    /// [`DocumentEditor::page_templates`] lists those of a document that is edited.
    ///
    /// A form with a sheet that is added when there is more to say:
    ///
    /// ```
    /// # use tinker_pdf::{Document, WriteOptions};
    /// use tinker_pdf::PageTemplate;
    ///
    /// # let file = b"%PDF-1.7
    /// # 1 0 obj << /Type /Catalog /Pages 2 0 R /Names << /Templates
    /// #   << /Names [(sheet) 4 0 R] >> >> >> endobj
    /// # 2 0 obj << /Type /Pages /Count 1 /Kids [3 0 R] >> endobj
    /// # 3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] >> endobj
    /// # 4 0 obj << /Type /Template /MediaBox [0 0 200 100] >> endobj
    /// # trailer << /Root 1 0 R >>
    /// # ";
    /// let form = Document::open(&file[..])?;
    /// let templates: Vec<PageTemplate> = form.page_templates();
    /// let sheet = templates.first().ok_or("it has none")?;
    /// assert_eq!((form.page_count(), sheet.page), (1, None), "it is not among the pages");
    ///
    /// let mut editor = form.editor();
    /// editor.spawn_page(&sheet.name, 1)?;
    /// assert_eq!(Document::open(editor.save(&WriteOptions::default()))?.page_count(), 2);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn page_templates(&self) -> Vec<PageTemplate> {
        tinker_pdf_cos::templates::page_templates(&self.inner)
    }

    /// The document's interactive form fields (12.7).
    ///
    /// Empty when the document has no `/AcroForm`, which is most documents.
    ///
    /// What a filled form says:
    ///
    /// ```
    /// # use tinker_pdf::{Document, WriteOptions};
    /// use tinker_pdf::{Field, FieldKind, FieldValue};
    ///
    /// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/form-fields.pdf");
    /// # let mut editor = Document::open(std::fs::read(path)?)?.editor();
    /// # editor.fill_field("notes", "By the north quay")?;
    /// let form = Document::open(editor.save(&WriteOptions::default()))?;
    /// let fields: Vec<Field> = form.form_fields();
    /// let texts = fields.iter().filter(|field| field.kind == FieldKind::Text);
    /// let said: Vec<(&str, &FieldValue)> =
    ///     texts.map(|field| (&*field.name, &field.value)).collect();
    /// assert!(said.contains(&("notes", &FieldValue::Text("By the north quay".to_string()))));
    /// assert_eq!(fields.len(), 4);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn form_fields(&self) -> Vec<Field> {
        tinker_pdf_cos::fields(&self.inner)
    }

    /// How `widget`, one of a field's ([`Field::widgets`]), looks: its ground and its
    /// border, and the colour of what is in it. `None` where it is no dictionary.
    ///
    /// An editor reads its own, [`DocumentEditor::field_look`].
    #[must_use]
    pub fn field_look(&self, widget: ObjRef) -> Option<FieldLook> {
        FieldLook::of(self.inner.as_ref(), widget)
    }

    /// What `widget`, a push button's, shows: its caption and its icon. `None` where it is
    /// no push button's.
    ///
    /// An editor reads its own, [`DocumentEditor::button_face`].
    ///
    /// A button as a program of its own draws it, of the words and the colours that the form gives
    /// it:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder, NewField, NewFieldKind, Rect, WriteOptions};
    /// use tinker_pdf::{ButtonFace, FieldLook};
    ///
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = Document::open(builder.finish())?.editor();
    /// # let rect = Rect { x0: 20.0, y0: 20.0, x1: 90.0, y1: 44.0 };
    /// # let face = ButtonFace::Caption("Send".to_string());
    /// # let mut send = NewField::new("send", NewFieldKind::PushButton { page: 0, rect, face });
    /// # send.look = FieldLook { background: Some(vec![0.9]), ..FieldLook::default() };
    /// # editor.add_field(&send)?;
    /// let form = Document::open(editor.save(&WriteOptions::default()))?;
    /// let widget = form.form_fields()[0].widgets[0];
    /// let face: ButtonFace = form.button_face(widget).ok_or("it is no button")?;
    /// let look: FieldLook = form.field_look(widget).ok_or("it is no field")?;
    /// assert_eq!((face.caption(), look.background), (Some("Send"), Some(vec![0.9])));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn button_face(&self, widget: ObjRef) -> Option<ButtonFace> {
        ButtonFace::of(self.inner.as_ref(), widget)
    }

    /// Opens a public-key-encrypted document with the caller's key (7.6.5).
    ///
    /// `/Adobe.PubSec` seals the file key to certificates rather than to a
    /// password, so there is nothing to type: the caller implements
    /// [`Recipient`], is handed the sealed key and the identifier saying whose
    /// it is, and does the one private-key operation this engine refuses to be
    /// able to do. Returning `None` from it means "not addressed to me".
    ///
    /// # Errors
    /// [`PubSecError`], which tells "this document is somebody else's" apart
    /// from every other way it can fail.
    ///
    /// A document that was sealed to a certificate, opened with the card that has its key:
    ///
    /// ```
    /// # use tinker_pdf::{
    /// #     Document, DocumentBuilder, EntropySource, PublicKeyEncryption, WriteOptions,
    /// # };
    /// use tinker_pdf::{AuthLevel, Recipient};
    ///
    /// # /// A certificate in DER, of a key too short for any other use.
    /// # const CERTIFICATE: &str = "\
    /// # 3081ce3081b8020107300d06092a864886f70d01010b050030133111300f06035504030c0841\
    /// # 2e20436c65726b301e170d3235303130313030303030305a170d333530313031303030303030\
    /// # 5a30133111300f06035504030c08412e20436c65726b305a300d06092a864886f70d01010105\
    /// # 000349003046024100ba5dd41a98d218d10538b469383d245084e55af16e1fdbcaf03dc168cf\
    /// # 6239351cd82da7c6b68dc0c7c8219494f1fedd4bdacc5be5f22399041973c24d5d0afb020103\
    /// # 300d06092a864886f70d01010b050003020000";
    /// # fn bytes(hex: &str) -> Vec<u8> {
    /// #     let pairs = (0..hex.len()).step_by(2).map(|at| &hex[at..at + 2]);
    /// #     pairs.map(|pair| u8::from_str_radix(pair, 16).unwrap()).collect()
    /// # }
    /// # struct Random;
    /// # impl EntropySource for Random {
    /// #     fn fill(&mut self, out: &mut [u8]) -> bool {
    /// #         out.fill(7);
    /// #         true
    /// #     }
    /// # }
    /// # impl Card {
    /// #     /// What comes out of the card here: the key that `Random` gave.
    /// #     fn decrypt(&self, _: &[u8]) -> Option<Vec<u8>> {
    /// #         Some(vec![7; 32])
    /// #     }
    /// # }
    /// /// A card with one key, which says itself whether it is the one.
    /// struct Card;
    ///
    /// impl Recipient for Card {
    ///     fn unseal(&self, sealed: &[u8], _: Option<&[u8]>, _: Option<&[u8]>) -> Option<Vec<u8>> {
    ///         self.decrypt(sealed)
    ///     }
    /// }
    ///
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let editor = Document::open(builder.finish())?.editor();
    /// # let sealed = PublicKeyEncryption::seal(&[bytes(CERTIFICATE)], -4, &mut Random)?;
    /// # let file = editor.save_sealed(&WriteOptions::default(), &sealed)?;
    /// let document = Document::open(file)?;
    /// assert!(document.readable().is_err());
    /// assert_eq!(document.authenticate_with_recipient(&Card), Ok(AuthLevel::User));
    /// assert_eq!(document.page_count(), 1);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn authenticate_with_recipient(
        &self,
        recipient: &dyn Recipient,
    ) -> Result<AuthLevel, PubSecError> {
        self.inner.authenticate_with_recipient(recipient)
    }

    /// The document's digital signatures (12.8), in field order.
    ///
    /// One entry per signature field that carries a `/V`; a signature field
    /// with no value is a place for a signature rather than a signature, and
    /// [`Document::form_fields`] already lists it.
    ///
    /// Nothing here is verified. Each entry says what the file claims and what
    /// checking that claim against the file established — in particular
    /// [`Signature::coverage`], which is the difference between a signature
    /// over this document and a signature over some of it.
    ///
    /// What to tell a reader of a document that has been signed, and what has not been looked at:
    ///
    /// ```
    /// # use tinker_pdf::{
    /// #     Document, DocumentBuilder, SignRefused, Signer, SigningRequest, SigningTarget,
    /// # };
    /// # use tinker_pdf::{WriteMode, WriteOptions};
    /// use tinker_pdf::{Certification, Coverage, DigestAlgorithm, Signature};
    ///
    /// # struct Card;
    /// # impl Signer for Card {
    /// #     fn digest_algorithm(&self) -> DigestAlgorithm {
    /// #         DigestAlgorithm::Sha256
    /// #     }
    /// #     fn sign(&self, _: &[u8]) -> Result<Vec<u8>, SignRefused> {
    /// #         Ok(vec![0x30, 0x03, 0x02, 0x01, 0x01])
    /// #     }
    /// # }
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = Document::open(builder.finish())?.editor();
    /// # let target = SigningTarget::NewInvisibleField { name: "Harbour master".to_string() };
    /// # let mut request = SigningRequest::new(target, &Card);
    /// # request.certification = Some(Certification::NoChanges);
    /// # let update = WriteOptions { mode: WriteMode::Incremental, ..WriteOptions::default() };
    /// let document = Document::open(editor.save_signed(&update, &request)?)?;
    /// let all: Vec<Signature> = document.signatures();
    /// let signature = all.first().ok_or("nobody has signed it")?;
    /// assert_eq!(signature.field.as_deref(), Some("Harbour master"));
    /// assert_eq!(signature.coverage, Coverage::WholeFile);
    /// assert_eq!(document.certification(), Some(Certification::NoChanges));
    /// // What a verdict would need has yet to be put into the document.
    /// assert_eq!(document.security_store(), None);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn signatures(&self) -> Vec<Signature> {
        signature::signatures(self)
    }

    /// What every signature in this document turns out to prove (12.8).
    ///
    /// One [`Verdict`] per signature, in the order [`Document::signatures`]
    /// returns them. `anchors` are the certificates the *caller* trusts —
    /// with none, the chain result is [`Chain::NoAnchors`], which is honest:
    /// without something trusted to reach, a chain proves that a key signed
    /// something and not whose key it was.
    ///
    /// `at` is the instant to judge certificate validity at, in seconds since
    /// the Unix epoch. `None` reports the windows and judges nothing, which is
    /// the default because ruling 4 bans a clock from this engine and because
    /// "expired" is a claim about now.
    ///
    /// Any number of signatures may say that they cover nearly all of the
    /// file, so what is digested and verified for them all is bounded by its
    /// length: what a document that is signed again and again takes is far from
    /// there, and past it a check is [`Unchecked::TooMuchToVerify`]
    /// ([`verdict::MAX_SIGNATURE_WORK_MULTIPLE`]).
    ///
    /// Whether a document is what somebody signed, with nobody's certificate trusted yet:
    ///
    /// ```
    /// # use tinker_pdf::{DigestAlgorithm, Document, DocumentBuilder, SignRefused, Signer};
    /// # use tinker_pdf::{SigningRequest, SigningTarget, WriteMode, WriteOptions};
    /// use tinker_pdf::{CmsState, TrustAnchors, Verdict};
    ///
    /// # /// Hands back what no program can read.
    /// # struct Card;
    /// # impl Signer for Card {
    /// #     fn digest_algorithm(&self) -> DigestAlgorithm {
    /// #         DigestAlgorithm::Sha256
    /// #     }
    /// #     fn sign(&self, _: &[u8]) -> Result<Vec<u8>, SignRefused> {
    /// #         Ok(vec![0x30, 0x03, 0x02, 0x01, 0x01])
    /// #     }
    /// # }
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = Document::open(builder.finish())?.editor();
    /// # let target = SigningTarget::NewInvisibleField { name: "Seal".to_string() };
    /// # let update = WriteOptions { mode: WriteMode::Incremental, ..WriteOptions::default() };
    /// # let signed = editor.save_signed(&update, &SigningRequest::new(target, &Card))?;
    /// let document = Document::open(signed)?;
    /// let verdicts: Vec<Verdict> = document.verify_signatures(&TrustAnchors::new(), None);
    /// assert_eq!(verdicts.len(), document.signatures().len());
    /// // This one is of a program that does not write what a signature is.
    /// assert!(matches!(verdicts[0].cms, CmsState::Unreadable(_)));
    /// assert!(!verdicts[0].is_trusted());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn verify_signatures(&self, anchors: &TrustAnchors, at: Option<i64>) -> Vec<Verdict> {
        verdict::verdicts(self, anchors, at)
    }

    /// The document security store (ISO 32000-2 12.8.4.3): the long-term
    /// validation material the catalog's `/DSS` carries, as references to its
    /// streams, and the `/VRI` entries filing some of it under particular
    /// signatures ([`SecurityStore::entry_for`]). `None` when there is none:
    /// no `/DSS`, a null one, or a reference to no object (7.3.10). A `/DSS`
    /// that is something other than a dictionary is an empty store whose
    /// warnings say so, and every member skipped for its type is named the
    /// same way ([`SecurityStoreWarning`]).
    ///
    /// Surfaced and never evaluated: nothing here reads a CRL or an OCSP
    /// response, and the verdict does not consult the store.
    #[must_use]
    pub fn security_store(&self) -> Option<SecurityStore> {
        signature::security_store(self)
    }

    /// What this build makes of the document's PDF/A claim (ISO 19005).
    ///
    /// A list of findings rather than a verdict: conformance is
    /// [`PdfAVerdict::found_nothing`], an empty list of findings from rules that
    /// were held to the whole document ([`PdfAVerdict::unreached`]), **and**
    /// [`PdfACoverage::is_complete`] being true. A caller reaching for a boolean
    /// should read both.
    ///
    /// Whether a letter is the archival document that it says it is, and one that says nothing:
    ///
    /// ```
    /// # use tinker_pdf::{ArchivalLevel, ArchivalPart, ArchivalProfile, DeviceSpace, Document};
    /// # use tinker_pdf::{DocumentBuilder, SRGB_PROFILE};
    /// use tinker_pdf::PdfAVerdict;
    ///
    /// # let mut builder = DocumentBuilder::archival(ArchivalProfile {
    /// #     part: ArchivalPart::Two,
    /// #     level: Some(ArchivalLevel::B),
    /// #     destination_profile: SRGB_PROFILE.to_vec(),
    /// #     destination_space: DeviceSpace::Rgb,
    /// #     output_condition: "sRGB".to_string(),
    /// #     language: None,
    /// # });
    /// # builder.add_page(200.0, 100.0, |page| page.raw(b"20 20 60 60 re f"));
    /// let letter = Document::open(builder.finish())?;
    /// let verdict: PdfAVerdict = letter.validate_pdfa();
    /// assert!(verdict.flavour.is_some() && verdict.found_nothing(), "{:?}", verdict.findings);
    ///
    /// # let mut plain = DocumentBuilder::new();
    /// # plain.add_page(200.0, 100.0, |_| {});
    /// let plain = Document::open(plain.finish())?;
    /// assert_eq!(plain.validate_pdfa().flavour, None);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn validate_pdfa(&self) -> PdfAVerdict {
        pdfa::validate(self, PdfACoverage::IMPLEMENTED, None)
    }

    /// [`Document::validate_pdfa`], running only the rule groups in `groups`.
    ///
    /// The design doc requires that a syntax-only sweep over the whole veraPDF
    /// corpus never builds the machinery the other groups need, and a
    /// requirement nothing can ask for is a requirement nothing can check. This
    /// is how it is asked for: [`PdfACoverage::SYNTAX`] parses no XMP packet at
    /// all, and the verdict's own `coverage` reports back exactly which groups
    /// ran, so a caller cannot read a short sweep as a clean bill of health.
    ///
    /// Asking for a group this build has no rules for is not an error and does
    /// not make the verdict claim it ran — `coverage` is what actually
    /// happened, never what was requested.
    ///
    /// The fonts of a document and nothing else of it, for a program that mends those:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder};
    /// use tinker_pdf::PdfACoverage;
    ///
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let document = Document::open(builder.finish())?;
    /// let fonts = PdfACoverage {
    ///     metadata: false,
    ///     syntax: false,
    ///     structure: false,
    ///     fonts: true,
    ///     colour: false,
    /// };
    /// let verdict = document.validate_pdfa_with(fonts);
    /// assert!(!verdict.coverage.is_complete(), "nothing is said of the rest");
    /// let (again, stats) = document.validate_pdfa_counted(fonts);
    /// assert_eq!((again.findings.len(), stats.pages_interpreted), (verdict.findings.len(), 0));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn validate_pdfa_with(&self, groups: PdfACoverage) -> PdfAVerdict {
        pdfa::validate(self, groups, None)
    }

    /// [`Document::validate_pdfa_with`], counting: the verdict, and what
    /// reaching it did ([`Stats`]) — each walk of the page tree a rule made,
    /// and the font dictionaries the width rule's scopes resolved.
    ///
    /// A counted sibling rather than a flag, because the groups are all a
    /// validation is asked with and the verdict reports them back as what
    /// ran. The verdict is the one [`Document::validate_pdfa_with`] returns
    /// for the same groups.
    #[must_use]
    pub fn validate_pdfa_counted(&self, groups: PdfACoverage) -> (PdfAVerdict, Stats) {
        let work = Arc::new(stats::begin());
        let verdict = pdfa::validate(self, groups, Some(&work));
        (verdict, work.stats())
    }

    /// What this build makes of the document's PDF/UA claim (ISO 14289).
    ///
    /// Findings for the clauses a reader decides, numbered by the part the
    /// file claims, and — in the same struct — every clause this build did
    /// not decide, as [`PdfUaVerdict::abstained`], each staged or
    /// undecidable with its reason. An empty finding list is "nothing this
    /// build decides was broken", never "it conforms": most of ISO 14289 is
    /// a judgement about meaning no reader makes (`docs/design/pdfua.md`). And
    /// it is that of the whole document where [`PdfUaVerdict::unreached`] is
    /// empty too, which names what no rule was held to.
    ///
    /// Whether what a document says of itself holds, that everybody can read it:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder};
    /// use tinker_pdf::{PdfUaCoverage, PdfUaVerdict};
    ///
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// let document = Document::open(builder.finish())?;
    /// let verdict: PdfUaVerdict = document.validate_pdfua();
    /// assert_eq!(verdict.part, None, "it does not say so");
    ///
    /// // Its tags alone, as an editor asks after each change of them.
    /// let tags = PdfUaCoverage { syntax: false, metadata: false, structure: true, fonts: false };
    /// let (tagged, _) = document.validate_pdfua_counted(tags);
    /// assert_eq!(tagged.coverage, tags);
    /// assert_eq!(tagged.findings, document.validate_pdfua_with(tags).findings);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn validate_pdfua(&self) -> PdfUaVerdict {
        pdfua::validate(self, PdfUaCoverage::IMPLEMENTED, None)
    }

    /// [`Document::validate_pdfua`], running only the rule groups in
    /// `groups`; the verdict's own `coverage` says which ran.
    #[must_use]
    pub fn validate_pdfua_with(&self, groups: PdfUaCoverage) -> PdfUaVerdict {
        pdfua::validate(self, groups, None)
    }

    /// [`Document::validate_pdfua_with`], counting, as
    /// [`Document::validate_pdfa_counted`] counts: the verdict and what
    /// reaching it did ([`Stats`]).
    #[must_use]
    pub fn validate_pdfua_counted(&self, groups: PdfUaCoverage) -> (PdfUaVerdict, Stats) {
        let work = Arc::new(stats::begin());
        let verdict = pdfua::validate(self, groups, Some(&work));
        (verdict, work.stats())
    }

    /// What this build makes of the document's PDF/X claim (ISO 15930).
    ///
    /// The claim is `/Info`'s `GTS_PDFXVersion`, read with no XML parse.
    /// Rules run under PDF/X-1a:2003 and PDF/X-3:2003 only — transcribed from
    /// the CGATS application notes, the one free restatement of those levels —
    /// and [`PdfXVerdict::abstained`] names every clause of the claimed level
    /// this build did not decide. No annotated PDF/X corpus exists, so these
    /// rules have a false-positive bar and no false-negative one
    /// (`docs/design/pdfx.md`): an empty finding list is "nothing this build
    /// looked for was broken", never "it conforms", and of the whole document
    /// where [`PdfXVerdict::unreached`] is empty too. A file claiming nothing is
    /// not judged.
    ///
    /// What a printer asks of a file that is to be printed as it is:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder};
    /// use tinker_pdf::{PdfXCoverage, PdfXVerdict};
    ///
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// let document = Document::open(builder.finish())?;
    /// let verdict: PdfXVerdict = document.validate_pdfx();
    /// assert!(verdict.claim.is_none(), "it is not made for that");
    ///
    /// let print = PdfXCoverage { syntax: false, print: true, fonts: false };
    /// let (boxes, _) = document.validate_pdfx_counted(print);
    /// assert_eq!(boxes.findings, document.validate_pdfx_with(print).findings);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn validate_pdfx(&self) -> PdfXVerdict {
        pdfx::validate(self, PdfXCoverage::IMPLEMENTED, None)
    }

    /// [`Document::validate_pdfx`], running only the rule groups in
    /// `groups`; the verdict's own `coverage` says which ran.
    #[must_use]
    pub fn validate_pdfx_with(&self, groups: PdfXCoverage) -> PdfXVerdict {
        pdfx::validate(self, groups, None)
    }

    /// [`Document::validate_pdfx_with`], counting, as
    /// [`Document::validate_pdfa_counted`] counts: the verdict and what
    /// reaching it did ([`Stats`]).
    #[must_use]
    pub fn validate_pdfx_counted(&self, groups: PdfXCoverage) -> (PdfXVerdict, Stats) {
        let work = Arc::new(stats::begin());
        let verdict = pdfx::validate(self, groups, Some(&work));
        (verdict, work.stats())
    }

    /// The strictest certification any signature in this document declares
    /// (12.8.2.2), or `None` when none of them certifies it.
    ///
    /// A shortcut past `signatures()` for the common question "is this
    /// document certified, and how tightly".
    #[must_use]
    pub fn certification(&self) -> Option<Certification> {
        mdp::strictest(self)
    }

    /// What the form's calculations depend on, in the order they run
    /// (12.7.2, table 218).
    ///
    /// The references are field objects; match them against
    /// [`Field::reference`]. Empty for a form that declares no order, which
    /// includes forms whose fields calculate anyway.
    #[must_use]
    pub fn calculation_order(&self) -> Vec<ObjRef> {
        tinker_pdf_cos::calculation_order(&self.inner)
    }

    /// The document-level scripts, from `/Names /JavaScript` (7.7.4).
    #[must_use]
    pub fn document_scripts(&self) -> Vec<DocumentScript> {
        tinker_pdf_cos::document_scripts(&self.inner)
    }

    /// The catalog's `/AA` additional actions (12.6.3, table 200).
    #[must_use]
    pub fn catalog_scripts(&self) -> Vec<DocumentScript> {
        tinker_pdf_cos::catalog_scripts(&self.inner)
    }

    /// How much script this document's form carries — the fields' `/AA`,
    /// `/CO`, `/Names /JavaScript` and the catalog's `/AA` — for a caller that
    /// has to say so before it fills anything.
    ///
    /// Not every script the document carries: `/OpenAction`, page and
    /// annotation actions, outline actions and `/Next` chains are not counted
    /// ([`tinker_pdf_cos::script_summary`]). Reading a script runs nothing.
    ///
    /// What to say to a person before a form with scripts is filled:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder, WriteOptions};
    /// use tinker_pdf::{DocumentScript, ScriptSummary};
    ///
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = Document::open(builder.finish())?.editor();
    /// # editor.set_document_script("prices", "var day = 12.5;")?;
    /// let form = Document::open(editor.save(&WriteOptions::default()))?;
    /// let summary: ScriptSummary = form.script_summary();
    /// if summary.document_scripts + summary.catalog_actions > 0 {
    ///     let scripts: Vec<DocumentScript> = form.document_scripts();
    ///     assert_eq!(scripts[0].name, "prices");
    ///     assert!(form.catalog_scripts().is_empty());
    /// }
    /// // No field of it is worked out from others.
    /// assert_eq!((summary.document_scripts, form.calculation_order().len()), (1, 0));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn script_summary(&self) -> ScriptSummary {
        tinker_pdf_cos::script_summary(&self.inner)
    }

    /// The underlying object model, for callers that need raw access.
    ///
    /// An entry of a document that no call here reads, and a share of its objects that outlives it:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// let document = Document::open(builder.finish())?;
    /// let catalog = document.cos().catalog().ok_or("it has none")?;
    /// assert!(!catalog.contains_key(document.cos().intern(b"SpiderInfo")));
    ///
    /// let objects = document.shared_cos();
    /// drop(document);
    /// assert_eq!(objects.catalog(), Some(catalog));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn cos(&self) -> &CosDocument {
        &self.inner
    }

    /// The same object model, as the share of it this document holds: for a
    /// caller that keeps it longer than a borrow of the document lasts.
    #[must_use]
    pub fn shared_cos(&self) -> Arc<CosDocument> {
        Arc::clone(&self.inner)
    }

    /// An editor over this document, for callers that want to write it back.
    ///
    /// [`Document::cos`] *lends* the object model and [`DocumentEditor`] needs
    /// to *share* it, so without this a caller who opened a document through
    /// this facade could read it and never save it — including a document
    /// synthesised from a comic archive, which is the one thing gap 29 wanted a
    /// third party to be able to check.
    ///
    /// The text of an appearance it draws is in a face this build carries where no
    /// font of the document's and no standard one has a character for it, embedded
    /// with the appearance; [`DocumentEditor::set_stand_ins`] gives it others. What it
    /// draws a rich text for shows that with its styles ([`rich_text`]).
    #[must_use]
    pub fn editor(&self) -> DocumentEditor {
        stand_ins::outfitted(DocumentEditor::new(self.shared_cos()))
    }

    /// The editor whose journal `journal` is, gone on with: one that
    /// [`DocumentEditor::save_journal`] wrote beside the bytes this document was opened from.
    ///
    /// It stands where that editor stood, with every edit it had made, and undoes and does
    /// again what that would have. What it edits is the file that one was opened over,
    /// whichever update of it this document is. Like [`Document::editor`]'s, it draws the
    /// text of an appearance in a face of this build's where it needs one.
    ///
    /// ```
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// use tinker_pdf::Document;
    ///
    /// # let mut builder = tinker_pdf::DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let file = builder.finish();
    /// let document = Document::open(file.clone())?;
    /// let mut editor = document.editor();
    /// editor.keep_journal();
    /// editor.rotate_page(0, 90);
    /// // Both are kept, and the session is over.
    /// let journal = editor.save_journal(&file)?;
    ///
    /// let mut editor = Document::open(file)?.resume(&journal)?;
    /// assert_eq!(editor.undo().as_deref(), Some("rotate_page"));
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Errors
    /// Those of [`DocumentEditor::resume`]: [`JournalError::OtherBytes`] for a journal of any
    /// other bytes, and one of the rest for one that is not read.
    pub fn resume(&self, journal: &[u8]) -> Result<DocumentEditor, JournalError> {
        let resumed = DocumentEditor::resume(self.shared_cos(), journal)?;
        Ok(stand_ins::outfitted(resumed))
    }

    /// A map for copying this document's objects and pages into another's
    /// editor, so that what they share there they share here:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder};
    /// # fn pages(count: u32) -> Document {
    /// #     let mut builder = DocumentBuilder::new();
    /// #     for _ in 0..count {
    /// #         builder.add_page(200.0, 100.0, |_| {});
    /// #     }
    /// #     Document::open(builder.finish()).expect("it was just written")
    /// # }
    /// let (source, target) = (pages(2), pages(1));
    /// let mut editor = target.editor();
    /// let mut map = source.graft_map();
    /// for page in 0..source.page_count() {
    ///     let end = editor.page_count();
    ///     editor.graft_page(&mut map, page, end).ok_or("no such page")?;
    /// }
    /// assert_eq!(editor.page_count(), 3);
    /// # Ok::<(), &str>(())
    /// ```
    #[must_use]
    pub fn graft_map(&self) -> GraftMap {
        GraftMap::new(self.shared_cos())
    }
}

impl core::fmt::Debug for Document {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Document")
            .field("pages", &self.page_count())
            .field("encrypted", &self.is_encrypted())
            .field("ladder", &self.ladder_level())
            .finish()
    }
}

/// The rectangle of the page's pixels a render draws, and its scale
/// ([`Page::view`]).
#[derive(Clone, Copy, Debug)]
pub(crate) struct View {
    /// The scale asked for.
    pub(crate) scale: f64,
    /// The scale used, the page's size clamped (`PageScaledDown`).
    pub(crate) applied: f64,
    /// The whole page's pixels across, at `applied`.
    pub(crate) full_width: u32,
    /// And down.
    pub(crate) full_height: u32,
    /// The pixels drawn: the region asked for, or the part's own rectangle,
    /// or the page, trimmed to the page.
    pub(crate) view: PixelRegion,
    /// The region the caller asked for, if any.
    pub(crate) asked: Option<PixelRegion>,
}

/// What one render met, in the parts its warnings are assembled from
/// ([`Met::warnings`]): kept apart so the bands of one page can merge theirs
/// into the list the page drawn whole reports
/// (`docs/design/parallelism.md`, "Warnings equal the serial render's").
pub(crate) struct Met {
    /// The renderer's list: what it met, in the order it first met each, then
    /// what it adds at the end of the render.
    pub(crate) renderer: Vec<RenderWarning>,
    /// Whether the resources met a font they could not resolve.
    pub(crate) missing_fonts: bool,
    /// The scripts the reading path reported rather than drew, each with the
    /// font it was met in ([`RenderWarning::ScriptNotDrawn`]).
    pub(crate) refused: Vec<resources::Refusal>,
    /// The images the resources decoded with something tolerated, as
    /// `(resource name, what was tolerated)`, in the order they were met.
    pub(crate) damaged: Vec<(String, String)>,
    /// The colour spaces the resources read with a repair, likewise.
    pub(crate) repaired: Vec<(String, String)>,
    /// The images drawn from a decode the document's budget reduced, as
    /// `(resource name, reduction)`, likewise.
    pub(crate) reduced: Vec<(String, u32)>,
    /// The scale asked for and the scale used, where the page was too large.
    pub(crate) scaled_down: Option<(f64, f64)>,
    /// The region asked for and the part of it that is on the page, where the
    /// two differ.
    pub(crate) clamped: Option<(PixelRegion, PixelRegion)>,
    /// The configuration the render named where it is none the document has
    /// (`RenderOptions::layers`), so `/D` was drawn.
    pub(crate) unreadable_configuration: Option<usize>,
    /// The locked groups the render's overrides would have changed, each
    /// once, labelled as `RenderWarning::LockedLayer` names them, in the
    /// order the overrides met them.
    pub(crate) locked: Vec<String>,
    /// How many spots a render simulating overprint asked a plate for and
    /// how many kept one, where its caps drew the rest as composites.
    pub(crate) plates_capped: Option<(usize, usize)>,
    /// [`RenderWarning::ProofUnavailable`], where the page was to be proofed
    /// through its own output intent and was drawn unproofed.
    pub(crate) proof_unavailable: Option<RenderWarning>,
}

impl Met {
    /// The render's warnings, in the order a bitmap carries them: the
    /// renderer's, then `UnreadableFont` for a font the resources could not
    /// resolve, each damaged image, each repaired space and each image drawn
    /// reduced once, an optional-content configuration that could not be
    /// read, the page scaled down, the region clamped, and the spots a render
    /// simulating overprint drew as composites past its caps — last, where a
    /// separations render reports them.
    pub(crate) fn warnings(&self) -> Vec<RenderWarning> {
        let mut warnings = self.renderer.clone();
        // A glyph a font could not name is reported here rather than by the
        // renderer, which counts only the glyphs it was handed nothing for.
        // `.notdef` *is* an outline, so drawing it — which is what the spec
        // asks for — never reaches that counter, and the page would come out
        // blank in that spot with nothing said about why.
        if self.missing_fonts && !warnings.contains(&RenderWarning::UnreadableFont) {
            warnings.push(RenderWarning::UnreadableFont);
        }
        // Each script the reading path reported rather than drew, once for
        // each font, in the order of the font and the script, which a page
        // drawn in bands meets in no one order.
        let mut refused = self.refused.clone();
        crate::sort::ascending(&mut refused);
        refused.dedup();
        for (font, script) in refused {
            let warning = RenderWarning::ScriptNotDrawn { font, script };
            if !warnings.contains(&warning) {
                warnings.push(warning);
            }
        }
        // Ruling 10: an image that decoded with a damaged row replicated, or
        // short, is drawn *and* named. The decoders have always returned these
        // and the image path has always thrown them away, so a scan missing
        // half its rows rendered identically to a scan of blank paper.
        for (name, reason) in &self.damaged {
            let warning = RenderWarning::DamagedImage {
                name: name.clone(),
                reason: reason.clone(),
            };
            if !warnings.contains(&warning) {
                warnings.push(warning);
            }
        }
        // And a colour space read with a repair, for the same reason: the
        // colours are drawn, and "read as written" stays distinguishable.
        for (name, reason) in &self.repaired {
            let warning = RenderWarning::RepairedColorSpace {
                name: name.clone(),
                reason: reason.clone(),
            };
            if !warnings.contains(&warning) {
                warnings.push(warning);
            }
        }
        // And an image drawn coarser than its drawn size asks, because the
        // document's budget would not hold the decode that size asks for: the
        // page is drawn, and the picture is not mistaken for the image.
        for (name, factor) in &self.reduced {
            let warning = RenderWarning::ReducedImage {
                name: name.clone(),
                factor: *factor,
            };
            if !warnings.contains(&warning) {
                warnings.push(warning);
            }
        }
        if let Some(index) = self.unreadable_configuration {
            warnings.push(RenderWarning::UnreadableLayerConfiguration { index });
        }
        for layer in &self.locked {
            warnings.push(RenderWarning::LockedLayer {
                layer: layer.clone(),
            });
        }
        if let Some((requested, applied)) = self.scaled_down {
            warnings.push(RenderWarning::PageScaledDown { requested, applied });
        }
        if let Some((requested, applied)) = self.clamped {
            warnings.push(RenderWarning::RegionClamped { requested, applied });
        }
        if let Some((named, kept)) = self.plates_capped {
            let capped = RenderWarning::PlatesCapped { named, kept };
            if !warnings.contains(&capped) {
                warnings.push(capped);
            }
        }
        if let Some(unavailable) = &self.proof_unavailable {
            if !warnings.contains(unavailable) {
                warnings.push(unavailable.clone());
            }
        }
        warnings
    }
}

/// One render's pixels, in the format handed back and premultiplied where
/// asked, and what it met ([`Page::draw_layer`]).
pub(crate) struct Layer {
    /// The bitmap, its warnings not yet assembled.
    pub(crate) pixels: Bitmap,
    /// What the render met.
    pub(crate) met: Met,
}

impl Layer {
    /// The bitmap, with its warnings.
    pub(crate) fn into_bitmap(self) -> Bitmap {
        let mut bitmap = self.pixels;
        bitmap.warnings = self.met.warnings();
        bitmap
    }
}

/// Whether a render of `options` drawing through `proof` simulates overprint
/// ([`RenderOptions::simulate_overprint`]): the switch is on, forced
/// colours, which draw coverage and no colour, are off, and the render draws
/// through no soft proof of a grey or an RGB device, which produces no
/// separations (8.6.7).
pub(crate) fn simulates_overprint(options: &RenderOptions, proof: Option<&SoftProof>) -> bool {
    options.simulate_overprint
        && options.forced_colours.is_none()
        && proof.is_none_or(SoftProof::inks)
}

/// The format a render of `options` drawing through `proof` hands its bitmap
/// back in: `CmykA8` where the caller asked for ink by name and said they
/// know it is ink, and otherwise a format that stores light
/// (`tinker_pdf_render::page_format`) — always light under a soft proof,
/// which hands back what the screen shows.
pub(crate) fn handed_back(options: &RenderOptions, proof: Option<&SoftProof>) -> PixelFormat {
    if let Some(destination) = &options.destination {
        return destination_layout(destination, options.format);
    }
    if options.allow_cmyk && options.format.narrow() == PixelFormat::CmykA8 && proof.is_none() {
        options.format
    } else {
        tinker_pdf_render::page_format(options.format)
    }
}

/// The layout a destination's device values are handed back in: `Gray8`,
/// `Rgb8` or `CmykA8` by its data space, the first two with alpha where the
/// `asked` format has it, `CmykA8` always.
pub(crate) fn destination_layout(destination: &IccDestination, asked: PixelFormat) -> PixelFormat {
    let alpha = asked.has_alpha();
    match (destination.channels(), alpha) {
        (1, false) => PixelFormat::Gray8,
        (1, true) => PixelFormat::GrayA8,
        (4, _) => PixelFormat::CmykA8,
        (_, false) => PixelFormat::Rgb8,
        (_, true) => PixelFormat::Rgba8,
    }
}

/// `canvas`, light in `Rgb8` or `Rgba8`, through `destination` into `layout`
/// (`docs/design/output-pixel-models.md`, "Applied per pixel"): each pixel's
/// light to the device's values, a pixel read alone, its alpha kept — 255 in
/// a `CmykA8` pixel of a canvas without alpha.
fn through_destination(
    canvas: &tinker_pdf_raster::canvas::Canvas,
    destination: &IccDestination,
    layout: PixelFormat,
) -> tinker_pdf_raster::canvas::Canvas {
    let mut out = tinker_pdf_raster::canvas::Canvas::new(
        canvas.width,
        canvas.height,
        layout,
        tinker_pdf_raster::canvas::Color::TRANSPARENT,
    )
    .at_origin(canvas.origin().0, canvas.origin().1);
    let from = canvas.format.components();
    let to = layout.components();
    let alpha_in = canvas.format.has_alpha();
    let mut memo = tinker_pdf_color::icc::DestinationMemo::default();
    for row in 0..canvas.height as usize {
        for col in 0..canvas.width as usize {
            let at = row * canvas.stride + col * from;
            let Some(pixel) = canvas.data.get(at..at + from) else {
                continue;
            };
            let alpha = if alpha_in { pixel[3] } else { 255 };
            let device = destination
                .destination()
                .apply_with([pixel[0], pixel[1], pixel[2]], &mut memo);
            let mut word = [0u8; 5];
            let channels = device.channels();
            word[..channels.len()].copy_from_slice(channels);
            if layout.has_alpha() {
                word[channels.len()] = alpha;
            }
            let target = row * out.stride + col * to;
            if let (Some(slot), Some(word)) =
                (out.data.get_mut(target..target + to), word.get(..to))
            {
                slot.copy_from_slice(word);
            }
        }
    }
    out
}

/// One page.
///
/// What a viewer asks of a page before it shows it, and what it draws then:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder};
/// use tinker_pdf::{Page, RenderOptions};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| {
/// #     page.set_rotation(90);
/// #     page.raw(b"0 0 200 100 re f");
/// # });
/// let document = Document::open(builder.finish())?;
/// let page: Page = document.page(0).ok_or("no page")?;
/// assert_eq!((page.index(), page.rotation(), page.size()), (0, 90, (100.0, 200.0)));
///
/// let options = RenderOptions::at_dpi(144.0);
/// assert_eq!(page.pixel_size(&options), (200, 400));
/// let bitmap = page.render(&options);
/// assert_eq!((bitmap.width, bitmap.height), (200, 400));
/// assert!(bitmap.warnings.is_empty());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone)]
pub struct Page {
    doc: Arc<CosDocument>,
    inner: cos_pages::Page,
    /// Whether all of what it was read from was here, for a streamed document:
    /// what is made of a page that is short of something is that page's alone.
    is_whole: bool,
    fonts: Option<Arc<fonts::Faces>>,
    /// The document's: what the page's glyphs are looked up among by their
    /// outlines, where a text extraction reads them so.
    outlines: Arc<glyph_match::OutlineMatching>,
    /// The document's cache, where it has one: every render of the page
    /// keeps what it computes there.
    cache: Option<Arc<cache::DocumentCache>>,
    /// What the last render asking for an output intent's proof drew
    /// through, by what it asked ([`Page::proofed`]): shared by every copy of
    /// the page, so its renders compile the intent's profile once.
    proofs: Arc<Mutex<Option<(IntentProof, soft_proof::Proofed)>>>,
    /// What this is a page of where it was made by itself, in a document which has none
    /// of the others ([`Page::among_all`]).
    among: Option<arriving::Among>,
}

impl Page {
    /// The table a [`Name`] of the page's document is a number of, which a
    /// projection of the facade spells names by.
    #[doc(hidden)]
    pub fn name_table(&self) -> Arc<NameTable> {
        self.doc.name_table()
    }

    /// What is read of the page's document from here on, where what is made of
    /// it may be kept past the call that reads it ([`cache::may_keep`]).
    fn read_from_now(&self) -> Option<ReadSince> {
        self.is_whole.then(|| self.doc.misses().from_now())
    }

    /// This page in the document that has them all, for what it says of the others and what
    /// they say of it. It is itself where it was not made without them, and where that
    /// document is not to be had, which the document says when it is asked
    /// ([`CosDocument::misses`]).
    pub(crate) fn among_all(&self) -> Cow<'_, Page> {
        let Some(among) = &self.among else {
            return Cow::Borrowed(self);
        };
        let doc = among.container.whole();
        match cos_pages::at(doc, self.index()) {
            Some(inner) => Cow::Owned(Page {
                doc: Arc::clone(doc),
                inner,
                among: None,
                ..self.clone()
            }),
            None => Cow::Borrowed(self),
        }
    }

    /// Zero-based position in the document.
    #[must_use]
    pub fn index(&self) -> u32 {
        let first = self.among.as_ref().map_or(0, |among| among.first);
        first.saturating_add(self.inner.index)
    }

    /// `/MediaBox`, as `(x0, y0, x1, y1)` in the page's default user space,
    /// a unit of which is [`Page::user_unit`] points.
    #[must_use]
    pub fn media_box(&self) -> (f64, f64, f64, f64) {
        let r = self.inner.media_box;
        (r.x0, r.y0, r.x1, r.y1)
    }

    /// `/CropBox`, clipped to the media box, in the space
    /// [`Page::media_box`] is in.
    #[must_use]
    pub fn crop_box(&self) -> (f64, f64, f64, f64) {
        let r = self.inner.crop_box;
        (r.x0, r.y0, r.x1, r.y1)
    }

    /// Has the crop box, as large as it is, `x` and `y` further on in the
    /// space it is in.
    pub(crate) fn move_crop_box(&mut self, x: f64, y: f64) {
        let crop = &mut self.inner.crop_box;
        (crop.x0, crop.x1) = (crop.x0 + x, crop.x1 + x);
        (crop.y0, crop.y1) = (crop.y0 + y, crop.y1 + y);
    }

    /// `/BleedBox` (14.11.2): the page's own, clipped to the media box, and
    /// the crop box when the page states none.
    ///
    /// Never inherited from the page tree: 7.7.3.3 Table 30 does not make the
    /// three production boxes inheritable, so a value on a `/Pages` node
    /// describes no page.
    #[must_use]
    pub fn bleed_box(&self) -> (f64, f64, f64, f64) {
        self.boundary(PageBoundary::BleedBox)
    }

    /// `/TrimBox` (14.11.2): the finished page after trimming, under
    /// [`Page::bleed_box`]'s rules.
    #[must_use]
    pub fn trim_box(&self) -> (f64, f64, f64, f64) {
        self.boundary(PageBoundary::TrimBox)
    }

    /// `/ArtBox` (14.11.2): the extent of the page's meaningful content, under
    /// [`Page::bleed_box`]'s rules.
    #[must_use]
    pub fn art_box(&self) -> (f64, f64, f64, f64) {
        self.boundary(PageBoundary::ArtBox)
    }

    /// Any of the five boundaries, as `(x0, y0, x1, y1)` in the space
    /// [`Page::media_box`] is in.
    ///
    /// A sheet for a printer, whose colour goes nine units over the edge that it is cut at:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder};
    /// use tinker_pdf::PageBoundary;
    ///
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(240.0, 140.0, |page| {
    /// #     page.set_trim_box(20.0, 20.0, 220.0, 120.0);
    /// #     page.set_bleed_box(11.0, 11.0, 229.0, 129.0);
    /// # });
    /// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
    /// let (cut, bleed) = (page.trim_box(), page.bleed_box());
    /// assert_eq!((cut.0 - bleed.0, bleed.2 - cut.2), (9.0, 9.0));
    /// assert_eq!(page.boundary(PageBoundary::TrimBox), cut);
    /// // What it does not say of itself is the whole of it.
    /// assert_eq!(page.media_box(), (0.0, 0.0, 240.0, 140.0));
    /// assert_eq!((page.crop_box(), page.art_box()), (page.media_box(), page.media_box()));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn boundary(&self, boundary: PageBoundary) -> (f64, f64, f64, f64) {
        let r = self.inner.boundary(boundary);
        (r.x0, r.y0, r.x1, r.y1)
    }

    /// `/Rotate`, normalized to 0, 90, 180 or 270.
    #[must_use]
    pub fn rotation(&self) -> u16 {
        self.inner.rotation
    }

    /// How the page comes to the screen in a presentation, its `/Trans` (12.4.4), or
    /// `None` where it states nothing: it is there in the place of the one before.
    /// [`transitions::frame`] makes what is seen of the two meanwhile.
    ///
    /// What a transition says that Table 162 does not have is read as the default
    /// that table has for it.
    #[must_use]
    pub fn transition(&self) -> Option<PageTransition> {
        tinker_pdf_cos::transition::page_transition(self.doc.as_ref(), self.inner.reference)
    }

    /// How many seconds the page stays on the screen in a presentation before the
    /// next one comes unasked, its `/Dur` (12.4.4), or `None` where it stays until it
    /// is left.
    ///
    /// A show of pages that goes by itself but for its last page:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder, WriteOptions};
    /// use tinker_pdf::{PageTransition, TransitionStyle};
    ///
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// let mut editor = Document::open(builder.finish())?.editor();
    /// let dissolve = PageTransition { style: TransitionStyle::Dissolve, duration: 0.5 };
    /// assert!(editor.set_page_transition(0, Some(&dissolve)));
    /// assert!(editor.set_page_duration(0, Some(8.0)));
    ///
    /// let show = Document::open(editor.save(&WriteOptions::default()))?;
    /// let steps: Vec<_> =
    ///     show.pages().iter().map(|page| (page.transition(), page.display_duration())).collect();
    /// assert_eq!(steps, [(Some(dissolve), Some(8.0)), (None, None)]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn display_duration(&self) -> Option<f64> {
        tinker_pdf_cos::transition::page_duration(self.doc.as_ref(), self.inner.reference)
    }

    /// `/UserUnit` (Table 30): how many points, seventy-seconds of an inch,
    /// one unit of the page's default user space is — the page's own positive
    /// number, and 1 where it states none, which is almost every page.
    ///
    /// Everything placed on the page is in those units: its boxes, the quads
    /// of [`Page::text`], a link's and an annotation's rectangle, a
    /// destination, a selection, and every coordinate an edit takes. What is
    /// measured on paper has the unit in it already: [`Page::size`] and a
    /// [`CommandStream`]'s are in points, and the pixels of a render, of
    /// [`Page::pixel_size`], [`Page::word_boxes`] and [`Page::user_to_view`]
    /// are that many to a point.
    ///
    /// A banner of ten metres, which its own space has in units of ten points:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(2834.6, 283.46, |page| assert!(page.set_user_unit(10.0)));
    /// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
    /// let metres = |points: f64| points / 72.0 * 0.0254;
    /// assert_eq!(metres(page.size().0).round(), 10.0);
    /// let (left, _, right, _) = page.media_box();
    /// assert_eq!(metres((right - left) * page.user_unit()).round(), 10.0);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn user_unit(&self) -> f64 {
        self.inner.user_unit
    }

    /// The page's size in points after rotation, which is what a viewer lays
    /// out: the crop box's sides by [`Page::user_unit`].
    #[must_use]
    pub fn size(&self) -> (f64, f64) {
        self.inner.size()
    }

    /// The size in pixels of the bitmap [`Page::render`] produces for these
    /// options, **ignoring `options.region`**: the whole page, at this scale.
    ///
    /// The rounding is not arithmetic a caller can do for themselves from
    /// [`Page::size`] and [`RenderOptions::scale`], which is why this exists
    /// rather than being left as folklore: the sides round *outward*, a
    /// non-finite or non-positive scale is read as 1.0, and a page whose area
    /// would pass `MAX_PAGE_PIXELS` is scaled down to fit. A caller who wants
    /// to tile needs the real answer to all three, because a tile lattice
    /// computed from a wrong page size leaves a strip of the page unrendered
    /// and nothing says so.
    #[must_use]
    pub fn pixel_size(&self, options: &RenderOptions) -> (u32, u32) {
        self.sheet().pixel_size(options)
    }

    /// A point on a picture of the page carried back into default user
    /// space, the space a [`TextPage`]'s quads are in and a selection's
    /// points and a copied rectangle are given in (`docs/design/selection.md`,
    /// *The frame*): `(x, y)` in the pixels of a render at `resolution`
    /// pixels an inch, `y` down from the picture's top-left corner, taken
    /// through the inverse of the transform [`Page::render`] and
    /// [`Page::word_boxes`] place the page with — `/Rotate`, the crop box's
    /// origin and the render's clamp for an enormous page included. A
    /// resolution that is not a finite positive number is 72.
    ///
    /// Whether the pointer is on a word, and where on the screen the word is:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_base_font(b"F", b"Helvetica");
    /// # builder.add_page(200.0, 100.0, |page| page.text(b"F", 12.0, 20.0, 40.0, "Tides"));
    /// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
    /// let screen = 144.0; // Dots an inch.
    /// let (left, bottom, right, top) = page.text().search("Tides").remove(0).bounds();
    /// let (x, y) = page.view_to_user(60.0, 116.0, screen);
    /// assert!((left..right).contains(&x) && (bottom..top).contains(&y));
    ///
    /// let (x, _) = page.user_to_view(left, top, screen);
    /// assert_eq!(x.round(), 40.0);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn view_to_user(&self, x: f64, y: f64, resolution: f64) -> (f64, f64) {
        Page::taken_back(&self.view_transform(resolution), (x, y))
    }

    /// The point of default user space that a render which draws at `applied` pixels a point
    /// puts at `at`: [`Page::base_at`] undone.
    pub(crate) fn placed_from(&self, applied: f64, at: (f64, f64)) -> (f64, f64) {
        Page::taken_back(&self.base_at(applied), at)
    }

    /// The point that `view`, which places a page on a picture, carries to `(x, y)`.
    fn taken_back(view: &Matrix, (x, y): (f64, f64)) -> (f64, f64) {
        let determinant = view.a * view.d - view.b * view.c;
        let (dx, dy) = (x - view.e, y - view.f);
        (
            (dx * view.d - dy * view.c) / determinant,
            (dy * view.a - dx * view.b) / determinant,
        )
    }

    /// A point of default user space carried onto a picture of the page at
    /// `resolution` pixels an inch: where [`Page::render`] draws it, and
    /// [`Page::view_to_user`]'s inverse. A quad's corners are carried out
    /// one at a time.
    #[must_use]
    pub fn user_to_view(&self, x: f64, y: f64, resolution: f64) -> (f64, f64) {
        self.view_transform(resolution).apply(x, y)
    }

    /// The transform a render at `resolution` pixels an inch places the page
    /// with, at the scale the render draws at.
    fn view_transform(&self, resolution: f64) -> Matrix {
        let asked = if resolution.is_finite() && resolution > 0.0 {
            resolution
        } else {
            72.0
        };
        let render = RenderOptions {
            scale: asked / 72.0,
            ..RenderOptions::default()
        };
        let (_, scale) = self.scales(&render);
        self.base_at(scale)
    }

    /// The scale asked for and the scale that will be used, in that order
    /// ([`Sheet::scales`]).
    pub(crate) fn scales(&self, options: &RenderOptions) -> (f64, f64) {
        self.sheet().scales(options)
    }

    /// What a render reads of this page's geometry: its crop box, its
    /// rotation and its unit ([`Sheet`]), its size held by its area.
    pub(crate) fn sheet(&self) -> Sheet {
        Sheet {
            crop: self.crop_box(),
            rotation: self.rotation(),
            unit: self.user_unit(),
            clamp: Clamp::Area(limits::of(&self.doc).drawing.max_page_pixels),
        }
    }

    /// The rectangle of the page's pixels a render of `options` draws, and
    /// the scale it draws them at: its sheet's ([`Sheet::view`]).
    pub(crate) fn view(
        &self,
        options: &RenderOptions,
        frame: Option<(f64, f64, f64, f64)>,
    ) -> View {
        self.sheet().view(options, frame)
    }

    /// The transform from the page's default space to its pixels at
    /// `applied`: its sheet's ([`Sheet::base_at`]).
    pub(crate) fn base_at(&self, applied: f64) -> Matrix {
        self.sheet().base_at(applied)
    }

    /// Renders the page to a bitmap.
    ///
    /// The bitmap's size is the page's *displayed* size — the crop box, with
    /// its axes swapped for a quarter-turn `/Rotate` — scaled and **rounded
    /// outward** so a page never loses its last row or column: A4 at 150 dpi
    /// is 1240×1755. [`RenderOptions::region`] narrows it to a rectangle of
    /// those pixels, and then the bitmap is that rectangle's size.
    ///
    /// With [`RenderOptions::parallelism`] asking for two threads or more, the
    /// page is recorded once ([`Page::display_list`]) and drawn from the
    /// recording in horizontal bands on that many threads
    /// ([`DisplayList::render`]): the same bitmap, and for a render that runs
    /// to its end the same warnings.
    #[must_use]
    pub fn render(&self, options: &RenderOptions) -> Bitmap {
        if matches!(options.parallelism, Parallelism::Threads(threads) if threads >= 2) {
            // Recorded with its colours' colorants where the render simulates
            // overprint, which draws by them.
            let proofed = self.proofed(options);
            let colorants = simulates_overprint(options, proofed.proof.as_ref());
            return self
                .display_list_in(
                    options.usage,
                    &options.layers,
                    options.magnification,
                    colorants,
                    proofed.proof.as_ref(),
                    options.no_cache,
                )
                .render(options);
        }
        self.render_reaching(options).0
    }

    /// [`Page::render`] drawn directly on the caller's thread, whatever
    /// [`RenderOptions::parallelism`] asks, and what its canvas could not see
    /// of the page's image runs ([`tinker_pdf_render::RunReach`]): nothing,
    /// for a render of the whole page. A patch grows the rectangle it renders
    /// until it sees all of it ([`crate::patch`]); only a direct render's
    /// renderer can say what it could not see.
    pub(crate) fn render_reaching(
        &self,
        options: &RenderOptions,
    ) -> (Bitmap, tinker_pdf_render::RunReach) {
        // The operation is made before the content is decoded, so the decode
        // counts too; it binds the optional-content states the render's usage
        // and configuration give once, for every scope the render opens, and
        // keeps what it computes in the document's cache where the document
        // has one.
        self.render_reaching_in(options, self.render_operation(options, options.usage))
    }

    /// [`Page::render_reaching`] in `op`, an operation made for this render
    /// — one a display list has already bound the render's states in, to
    /// compare them with its own.
    pub(crate) fn render_reaching_in(
        &self,
        options: &RenderOptions,
        op: resources::Operation,
    ) -> (Bitmap, tinker_pdf_render::RunReach) {
        // A render that leaves the content out does not read it.
        let content = if options.content {
            stats::content(&self.doc, &self.inner, op.work())
        } else {
            Vec::new()
        };
        let mut reach = tinker_pdf_render::RunReach::default();
        let bitmap = self.render_layer(options, None, op, |renderer, resources| {
            self.paint_page(options, &content, renderer, resources);
            reach = renderer.run_reach();
        });
        (bitmap, reach)
    }

    /// What a render of the whole page draws, as `options` asks: its content
    /// stream, `content`, decoded, and its annotations over it.
    pub(crate) fn paint_page(
        &self,
        options: &RenderOptions,
        content: &[u8],
        renderer: &mut tinker_pdf_render::Renderer<'_>,
        resources: &resources::PageResources,
    ) {
        // The content and the annotations through a filter each: a text object
        // the content leaves open ends with its stream, and makes no
        // appearance drawn after it text (`docs/design/render-controls.md`).
        if options.content {
            through_controls!(options.cull, options.black, &mut *renderer, |device| {
                interpret(content, Matrix::IDENTITY, device, resources);
            });
        }
        if options.annotations {
            // After the content, because an annotation sits on top of the
            // page rather than under it.
            through_controls!(options.cull, options.black, renderer, |device| {
                annots::draw(
                    &self.doc,
                    &self.inner,
                    self.fonts.as_ref(),
                    device,
                    resources.operation(),
                    annots::Placement::new(options.magnification, self.inner.rotation),
                    annots::Kinds::of(options),
                );
            });
        }
    }

    /// The operation one render of this page is, as `options` asks, for a
    /// render naming `usage`: counting when it asks for stats, binding the
    /// optional-content states `usage`, the layer options and the
    /// magnification give once for every scope the render opens, keeping what
    /// it computes in the document's cache where the document has one, and
    /// handing its decodes' independent parts to the threads
    /// `options.parallelism` names — which a band, drawn on a worker, runs
    /// there.
    pub(crate) fn render_operation(
        &self,
        options: &RenderOptions,
        usage: Option<Usage>,
    ) -> resources::Operation {
        self.operation(
            stats::tally(options.stats),
            usage,
            &options.layers,
            options.magnification,
        )
        .on(options.parallelism)
        .proofing(self.proofed(options).proof.as_ref())
        .uncached(options.no_cache)
        .sharp(options.no_interpolation)
    }

    /// [`Page::render_operation`], counting into `work`: a tally the parts of
    /// one render share, a band's among them, binding the states `layers`
    /// gives at `magnification`.
    pub(crate) fn operation(
        &self,
        work: Option<Arc<stats::Work>>,
        usage: Option<Usage>,
        layers: &LayerOptions,
        magnification: f64,
    ) -> resources::Operation {
        resources::Operation::rendering(work, usage)
            .with_layers(layers.clone())
            .at_magnification(magnification)
            .with_cache(self.cache.as_ref(), self.read_from_now())
    }

    /// The configuration `options` names where the document has no such
    /// configuration — an index past `/Configs` or of an entry that is no
    /// dictionary — which the render reports, having drawn `/D`.
    pub(crate) fn unreadable_configuration(&self, options: &RenderOptions) -> Option<usize> {
        options
            .layers
            .configuration
            .filter(|&index| !optional::configuration_readable(&self.doc, index))
    }

    /// The locked groups `options`' overrides would have changed, which the
    /// render reports, read off the render's one binding of its states. A
    /// render with no overrides has none to report, and asks the binding
    /// nothing, so one whose scopes never asked binds nothing.
    pub(crate) fn locked_layers(
        &self,
        options: &RenderOptions,
        resources: &resources::PageResources,
    ) -> Vec<String> {
        if options.layers.overrides.is_empty() {
            return Vec::new();
        }
        resources.operation().optional(&self.doc).refused().to_vec()
    }

    /// **The one pipeline every render of this page goes through** — the page
    /// itself, a form on it ([`Page::render_form`]) and one of its annotations
    /// ([`Page::render_annotation`]) — differing only in what `paint` draws and
    /// in `frame`, the rectangle of default user space that is the viewport
    /// when `options.region` names none.
    ///
    /// Ruling 5 is the reason there is one: a part of a page is the page with
    /// less in it, never a second implementation, so a part and the page under
    /// it cannot disagree about the scale clamp, the view transform, the canvas,
    /// the warnings or the conversion at the end.
    ///
    /// It serves `op`, the operation the door made: the streams it decodes
    /// once, and the tally [`RenderOptions::stats`] asked for — made by the
    /// door rather than here, because each door reads and counts work of its
    /// own before the render: the page's content decoded, the scope
    /// [`Page::render_form`] reads the form's name in, the appearance
    /// [`Page::render_annotation`] decodes.
    pub(crate) fn render_layer(
        &self,
        options: &RenderOptions,
        frame: Option<(f64, f64, f64, f64)>,
        op: resources::Operation,
        paint: impl FnOnce(&mut tinker_pdf_render::Renderer<'_>, &resources::PageResources),
    ) -> Bitmap {
        let resources =
            resources::PageResources::new_in(&self.doc, &self.inner, self.fonts.as_ref(), op);
        self.render_layer_with(options, frame, &resources, paint)
    }

    /// [`Page::render_layer`] over resources the caller keeps — a
    /// [`DisplayList`], whose decoded images, glyph outlines and nested
    /// scopes outlive one render so the next one does not pay for them again.
    ///
    /// The render counts into the tally `resources` carry, which they carry
    /// exactly when `options.stats` asked, and hands it back on the bitmap.
    pub(crate) fn render_layer_with(
        &self,
        options: &RenderOptions,
        frame: Option<(f64, f64, f64, f64)>,
        resources: &resources::PageResources,
        paint: impl FnOnce(&mut tinker_pdf_render::Renderer<'_>, &resources::PageResources),
    ) -> Bitmap {
        let simulation = self.simulation_for(options);
        self.draw_layer(
            options,
            frame,
            resources,
            stats::Draws::Counted,
            simulation,
            paint,
        )
        .into_bitmap()
    }

    /// What a render at `options` simulates overprint by
    /// ([`RenderOptions::simulate_overprint`]), or `None` where it does not:
    /// the switch is off, or forced colours, which draw coverage and no
    /// colour, are on.
    pub(crate) fn simulation_for(
        &self,
        options: &RenderOptions,
    ) -> Option<separations::Simulation> {
        simulates_overprint(options, self.proofed(options).proof.as_ref())
            .then(|| self.simulation(options))
    }

    /// [`Page::render_layer_with`]'s render, its pixels in the format handed
    /// back and what it met kept in the parts its warnings are assembled from
    /// ([`Met`]), which the bands of one page merge: [`draw_sheet`] over this
    /// page's sheet and the space its own group composites in, simulating
    /// overprint by `simulation` where there is one
    /// ([`Page::simulation_for`]), which the bands of one render share.
    pub(crate) fn draw_layer(
        &self,
        options: &RenderOptions,
        frame: Option<(f64, f64, f64, f64)>,
        resources: &resources::PageResources,
        draws: stats::Draws,
        simulation: Option<separations::Simulation>,
        paint: impl FnOnce(&mut tinker_pdf_render::Renderer<'_>, &resources::PageResources),
    ) -> Layer {
        self.draw_layer_on(
            self.sheet(),
            options,
            frame,
            resources,
            draws,
            simulation,
            paint,
        )
    }

    /// [`Page::draw_layer`] on `sheet`, this page's [`Page::sheet`] with its
    /// size held as `sheet` holds it: by its area, or, for a band of a render
    /// in bands, by each side ([`Sheet::in_bands`]).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_layer_on(
        &self,
        sheet: Sheet,
        options: &RenderOptions,
        frame: Option<(f64, f64, f64, f64)>,
        resources: &resources::PageResources,
        draws: stats::Draws,
        simulation: Option<separations::Simulation>,
        paint: impl FnOnce(&mut tinker_pdf_render::Renderer<'_>, &resources::PageResources),
    ) -> Layer {
        // The proof the page draws through, and where its output intent was
        // asked for and gave none, the warning the render says it with.
        let proofed = self.proofed(options);
        let mut layer = draw_sheet(
            sheet,
            resources.page_group_space(&self.inner),
            options,
            frame,
            resources,
            draws,
            self.unreadable_configuration(options),
            self.locked_layers(options, resources),
            simulation,
            proofed.proof.as_ref(),
            resources.operation().hands_back_grey(),
            paint,
        );
        layer.met.proof_unavailable = proofed.unavailable;
        layer
    }

    /// [`Page::draw_layer`]'s drawing on plates by `plan`, for
    /// [`Page::separations`]: the same pipeline ([`draw_canvas`]), its canvas
    /// handed back as it composited, before any conversion.
    pub(crate) fn draw_plates(
        &self,
        options: &RenderOptions,
        resources: &resources::PageResources,
        plan: Arc<tinker_pdf_render::PlatePlan>,
        paint: impl FnOnce(&mut tinker_pdf_render::Renderer<'_>, &resources::PageResources),
    ) -> Sheeted {
        draw_canvas(
            self.sheet(),
            resources.page_group_space(&self.inner),
            options,
            None,
            resources,
            stats::Draws::Counted,
            self.unreadable_configuration(options),
            self.locked_layers(options, resources),
            Inks::Separations(plan),
            None,
            paint,
        )
    }

    /// The page's link annotations, in `/Annots` order (12.5.6.5).
    ///
    /// Only links. Every other annotation subtype belongs to the annotation
    /// model rather than to navigation.
    ///
    /// Where the links of a page go:
    ///
    /// ```
    /// # use tinker_pdf::{DestKind, Document, DocumentBuilder, Target};
    /// use tinker_pdf::{Action, Destination};
    ///
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |page| {
    /// #     let next = Target::Page { index: 1, view: DestKind::Fit };
    /// #     page.link(20.0, 20.0, 80.0, 40.0, &next);
    /// #     let ferry = Target::Uri("https://example.org/ferry".to_string());
    /// #     page.link(20.0, 60.0, 80.0, 80.0, &ferry);
    /// # });
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
    /// let mut goes_to = Vec::new();
    /// for link in page.links() {
    ///     goes_to.push(match link.target {
    ///         Some(Action::GoTo(Destination::Explicit { page_index: Some(index), .. })) => {
    ///             format!("page {}", index + 1)
    ///         }
    ///         Some(Action::Uri(address)) => String::from_utf8(address)?,
    ///         _ => "nowhere that this knows of".to_string(),
    ///     });
    /// }
    /// assert_eq!(goes_to, ["page 2", "https://example.org/ferry"]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn links(&self) -> Vec<Link> {
        let page = self.among_all();
        tinker_pdf_cos::links(&page.doc, page.inner.reference)
    }

    /// Every entry of the page's `/Annots`, in the array's own order (12.5).
    ///
    /// **Total by construction**, up to ruling 1's bound of 4 096 entries per
    /// page: one [`Annotation`] per array entry, however malformed. Past the
    /// bound the list is shortened; [`Page::annotation_list`] is the same
    /// read with the count of what the bound left out, which a read cannot
    /// put on [`Document::warnings`] without changing what the document
    /// reports about itself, and [`Page::annotations_from`] reads the rest.
    /// The corpus's largest page carries 122.
    ///
    /// A subtype ISO 32000 does not define comes back as
    /// [`AnnotationKind::Other`] carrying the name the file used, a
    /// dictionary with no `/Subtype` as [`AnnotationKind::Unnamed`], and an
    /// entry that is not a dictionary at all as
    /// [`AnnotationKind::Unreadable`]. Nothing is dropped, so a caller
    /// auditing a file can count what this build does not model instead of
    /// wondering what went missing (ruling 10).
    ///
    /// Carries 12.5.2 Table 164's common entries and Table 170's markup ones
    /// — `/Contents`, `/T`, `/M`, `/F`, `/Rect`, `/Popup`, `/Parent`, `/C`,
    /// `/BS` or `/Border`, `/AS`, `/NM`, `/CA`, `/RC`, `/Subj`,
    /// `/CreationDate`, `/IRT`, `/RT`, `/IT` — with 12.5.6.14's rule applied:
    /// a pop-up's text and colour come from its parent. The family's own
    /// entries — `/QuadPoints`, `/InkList`, `/Vertices`, `/L`, `/DA`, `/IC`,
    /// `/CL`, `/FS`, … — are [`Annotation::payload`], one
    /// [`AnnotationPayload`] variant per 12.5.6 family.
    ///
    /// [`Page::links`] is the narrower navigation view over the same array
    /// and is unchanged: it returns `/Link` annotations with their targets
    /// **resolved**, which is a question about destinations rather than about
    /// annotations (ruling 6).
    #[must_use]
    pub fn annotations(&self) -> Vec<Annotation> {
        self.annotation_list().annotations
    }

    /// [`Page::annotations`], with what the listing's two bounds left out
    /// counted in the value it returns.
    ///
    /// [`AnnotationList::dropped`] is how many `/Annots` entries lay past the
    /// 4 096 the listing reads, and [`AnnotationList::incomplete`] how many
    /// annotations were read with an entry left out because the page spent
    /// [`MAX_ANNOTATION_BYTES`] on copies. The first is zero on every page the
    /// corpus held when it was measured, the busiest carrying 122; the census
    /// asserts both are, and the second has not yet been measured there. The
    /// counts are part of the answer rather than warnings,
    /// so reading a page twice says the same thing twice and
    /// [`Document::warnings`] is left as it was.
    #[must_use]
    pub fn annotation_list(&self) -> AnnotationList {
        self.annotations_from(0)
    }

    /// [`Page::annotation_list`] from the entry at `first` of the page's
    /// `/Annots` on, counted from zero: as many again, with
    /// [`AnnotationList::dropped`] the entries after those.
    ///
    /// The two bounds are a listing's, so a page of any number of annotations
    /// is read whole a listing at a time, each from where the one before it
    /// ended. Past the end of `/Annots` the list is empty.
    ///
    /// All of a page's annotations, however many there are, each kind counted:
    ///
    /// ```
    /// # use tinker_pdf::Document;
    /// use std::collections::BTreeMap;
    ///
    /// use tinker_pdf::AnnotationList;
    ///
    /// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/annotations.pdf");
    /// # let page = Document::open(std::fs::read(path)?)?.page(0).ok_or("no page")?;
    /// let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    /// let mut read = 0;
    /// loop {
    ///     let list: AnnotationList = page.annotations_from(read);
    ///     for annotation in &list.annotations {
    ///         *kinds.entry(format!("{:?}", annotation.kind)).or_default() += 1;
    ///     }
    ///     read += list.annotations.len();
    ///     if list.dropped == 0 {
    ///         break;
    ///     }
    /// }
    /// assert_eq!((kinds["Text"], kinds["Square"]), (2, 1));
    /// // One listing has them all, as it does of nearly every page.
    /// assert_eq!(page.annotation_list().annotations.len(), read);
    /// assert_eq!(page.annotations().len(), read);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn annotations_from(&self, first: usize) -> AnnotationList {
        let page = self.among_all();
        annotations::of_page(
            &*page.doc,
            page.inner.reference,
            first,
            annotations::MAX_ANNOTS,
        )
    }

    /// The page's text, every line in **logical** order (ruling 14,
    /// `docs/rulings.md`).
    ///
    /// A page draws right-to-left text in visual order, so a line holding a
    /// right-to-left character is put back into the order it is read in:
    /// marks kept with their base, the line sorted along its baseline, and
    /// UAX #9's rule L2 applied to it. A line with none is exactly as the
    /// content stream showed it. [`TextPage::plain_text`],
    /// [`TextPage::search`], [`Page::structured_text`] and every
    /// [`TextWriter`] format read this one extraction, so they agree.
    ///
    /// [`Page::text_with`] is the opt-out.
    ///
    /// What a page says, and what it says in the order that it was drawn in:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder};
    /// use tinker_pdf::TextOptions;
    ///
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_base_font(b"F", b"Helvetica");
    /// # builder.add_page(200.0, 100.0, |page| {
    /// #     page.text(b"F", 12.0, 20.0, 60.0, "The ferry leaves");
    /// #     page.text(b"F", 12.0, 20.0, 44.0, "from the north quay.");
    /// # });
    /// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
    /// let text = page.text().plain_text();
    /// assert_eq!(text.lines().next(), Some("The ferry leaves"));
    /// let as_drawn = TextOptions { content_order: true, ..TextOptions::default() };
    /// assert_eq!(page.text_with(&as_drawn).plain_text(), text);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn text(&self) -> TextPage {
        self.text_with(&TextOptions::default())
    }

    /// The page's text, read as `options` asks.
    ///
    /// With [`TextOptions::default`] this is [`Page::text`]. With
    /// [`TextOptions::content_order`] every line's characters are in the order
    /// the content stream showed them, which is what [`Page::text`] returned
    /// before ruling 14. Either way an `/ActualText` on a marked-content
    /// property list stands where the glyphs it encloses do (14.9.4), and in a
    /// tagged document a line ends with the table cell it is in, however near
    /// the next cell's text stands (`docs/design/structured-text.md`). The
    /// extraction options each change what is read only where they ask
    /// (`docs/design/extraction-options.md`): [`TextOptions::unmapped`] keeps a
    /// glyph whose code maps to no text as a character standing for its code
    /// or its glyph, [`TextOptions::boxes`] reports each character in its em
    /// box, the font's metrics or its outline, [`TextOptions::split_ligatures`]
    /// splits a ligature into its letters and
    /// [`TextOptions::normalize_whitespace`] writes white space as spaces.
    #[must_use]
    pub fn text_with(&self, options: &TextOptions) -> TextPage {
        self.text_ordered(options, None)
    }

    /// [`Page::text_with`], counting: the page's text, and what extracting it
    /// did ([`Stats`]) — the font dictionaries the page's scope resolved, the
    /// lookup of its font's dictionary each glyph made, and each form's scope
    /// asked for.
    ///
    /// A counted sibling rather than a switch on [`TextOptions`], which says
    /// how the text is ordered and what threads a walk of it spends and
    /// nothing about counting. The text is the one [`Page::text_with`]
    /// returns for the same options, to the byte.
    ///
    /// Whether a page that was slow to read has many fonts:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder};
    /// use tinker_pdf::TextOptions;
    ///
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_base_font(b"F", b"Helvetica");
    /// # builder.add_base_font(b"Bold", b"Helvetica-Bold");
    /// # builder.add_page(200.0, 100.0, |page| {
    /// #     page.text(b"Bold", 12.0, 20.0, 60.0, "Notice");
    /// #     page.text(b"F", 12.0, 20.0, 40.0, "The ferry leaves at 8.15.");
    /// # });
    /// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
    /// let (text, stats) = page.text_counted(&TextOptions::default());
    /// assert_eq!(text.lines().len(), 2);
    /// assert_eq!(stats.font_dictionaries_resolved, 2);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn text_counted(&self, options: &TextOptions) -> (TextPage, Stats) {
        let work = Arc::new(stats::begin());
        let page = self.text_ordered(options, Some(&work));
        (page, work.stats())
    }

    /// The page's text, ordered as `options` asks, counting into `work` when
    /// the operation is counting.
    fn text_ordered(&self, options: &TextOptions, work: Option<&Arc<stats::Work>>) -> TextPage {
        let (page, held) = self.text_in_content_order(options, work);
        let page = self.text_in_order(page, options);
        self.text_in_boxes(page, held, options)
    }

    /// `page`, this page's text as the text device made it, read in the
    /// order `options` asks: the facade's first steps after the device,
    /// which [`Page::text_with`] and the model's tee (`text_model`) both take.
    pub(crate) fn text_in_order(&self, mut page: TextPage, options: &TextOptions) -> TextPage {
        // Each `/ActualText` span's text is placed where its glyphs stand,
        // unless the caller reads the glyphs (14.9.4).
        if options.content_order {
            text_order::flag_overprinted_copies(&mut page);
            let declared = structure::declarations(
                &self.doc,
                self.inner.reference,
                &std::collections::BTreeSet::new(),
                &text_order::sequences_without_language(&page),
                &std::collections::BTreeSet::new(),
            );
            self.state_languages(&mut page, &declared.languages);
            if !options.ignore_actual_text {
                text_order::state_in_content_order(&mut page);
            }
        } else {
            self.put_in_logical_order_reading(&mut page, options.ignore_actual_text, true);
        }
        page
    }

    /// `page`, read in order ([`Page::text_in_order`]), with the boxes a box
    /// option asked for (`held`) put in and the character options applied:
    /// the facade's last steps, which [`Page::text_with`] and the model's tee
    /// both take.
    pub(crate) fn text_in_boxes(
        &self,
        mut page: TextPage,
        held: tinker_pdf_content::HeldBoxes,
        options: &TextOptions,
    ) -> TextPage {
        // The boxes a box option asked for go in once the page is read with
        // the em box, so they change no decision ruling 14 makes; and the
        // character options then read every character, the ones an
        // `/ActualText` states among them, in the boxes the caller reads.
        held.apply(&mut page);
        tinker_pdf_content::text::apply_character_options(
            &mut page,
            &options.extraction(self.crop_box()),
        );
        page
    }

    /// `page`, this page's text, put into logical order (ruling 14), each
    /// line in the direction its structure elements declare where they
    /// declare one (`structure::declarations`), which is looked up
    /// only for a page with a line that holds a right-to-left character.
    pub(crate) fn put_in_logical_order(&self, page: &mut TextPage) {
        self.put_in_logical_order_reading(page, false, true);
    }

    /// [`Page::put_in_logical_order`], every unit read as drawn and no
    /// `/ActualText` placed where `as_drawn` says so
    /// ([`TextOptions::ignore_actual_text`]), and the lines of one table cell
    /// kept apart from those of another only where `in_cells` does, as the
    /// device that read them ended them with their cells
    /// ([`Page::ending_lines_with_cells`]) or not.
    fn put_in_logical_order_reading(&self, page: &mut TextPage, as_drawn: bool, in_cells: bool) {
        // Read before the order, off the characters as the device drew them.
        text_order::flag_overprinted_copies(page);
        let read = text_order::sequences_read(page);
        let nothing = std::collections::BTreeSet::new();
        let celled = if in_cells { &read } else { &nothing };
        let unstated = text_order::sequences_without_language(page);
        let page_itself = self.inner.reference;
        let declarations =
            structure::declarations(&self.doc, page_itself, &read, &unstated, celled);
        self.state_languages(page, &declarations.languages);
        let declared = Some(text_order::Declared::BySequence(&declarations));
        if as_drawn {
            text_order::into_logical_order_as_drawn(page, declared);
        } else {
            text_order::into_logical_order(page, declared);
        }
    }

    /// Gives each character of `page` the device left with no language the
    /// one 14.9.2 gives it next (`docs/design/structured-text.md`,
    /// "Language"): the language `languages` holds for the structure element
    /// that claims its sequence, else the document's, the catalog's `/Lang`,
    /// read once a page; else none.
    fn state_languages(
        &self,
        page: &mut TextPage,
        languages: &std::collections::BTreeMap<(u64, u32), Arc<str>>,
    ) {
        let document = settings::language(self.doc.as_ref()).map(Arc::<str>::from);
        if document.is_none() && languages.is_empty() {
            return;
        }
        for line in page
            .blocks_mut()
            .iter_mut()
            .flat_map(|block| block.lines.iter_mut())
        {
            for c in line.chars.iter_mut().filter(|c| c.lang.is_none()) {
                c.lang = c
                    .mcid
                    .and_then(|mcid| languages.get(&(c.stream, mcid)).cloned())
                    .or_else(|| document.clone());
            }
        }
    }

    /// What the content stream showed, in the order it showed it, read as
    /// `options` asks, its characters in their em boxes, and the boxes a box
    /// option asked for held beside it.
    fn text_in_content_order(
        &self,
        options: &TextOptions,
        work: Option<&Arc<stats::Work>>,
    ) -> (TextPage, tinker_pdf_content::HeldBoxes) {
        let content = stats::content(&self.doc, &self.inner, work);
        // Text extraction needs no glyph outlines — the widths come from the
        // font dictionary — so no provider is consulted here, and by default
        // no font program is parsed. The glyph-id fallback asks the embedded
        // program which glyph a code selects, a box option its ascent and its
        // glyphs' outlines, and matching what an outline is
        // (`Device::glyph_queries`); those lookups report no unresolved
        // glyph: they read what a glyph stands for and where its ink is, and
        // draw nothing.
        let resources = resources::PageResources::new_in(
            &self.doc,
            &self.inner,
            None,
            self.text_operation(options, work),
        );

        let device = TextDevice::with_options(&options.extraction(self.crop_box()));
        let mut device = self.ending_lines_with_cells(device);
        // Text is reported in PDF user space, y upward, which is the space the
        // page's own boxes are in; a device transform is the renderer's job.
        interpret(&content, Matrix::IDENTITY, &mut device, &resources);

        // Ruling 2 applies to text as much as to pixels: extraction reports
        // what it had to tolerate rather than returning a shorter string and
        // leaving the caller to wonder.
        for name in resources.missing_fonts() {
            device.warn(TextWarning::UnknownFont { name });
        }
        device.finish_held()
    }

    /// `device`, each line of it ending with the table cell the structure tree has
    /// it in (`docs/design/structured-text.md`, "A line ends with its table cell"):
    /// for every reading of the page's text but one that infers what it says of
    /// itself, which is not to be told of the cells it states.
    pub(crate) fn ending_lines_with_cells(&self, device: TextDevice) -> TextDevice {
        let page = self.inner.reference;
        let mut cells = structure::PageCells::new(Arc::clone(&self.doc), page);
        device.ending_lines_with(move |sequence| Some(structure::part_of(cells.of(sequence)?)))
    }

    /// One reading of the page's text as `options` asks, counting into `work`
    /// when it is counting: one operation, so a form drawn three times, a Type
    /// 3 glyph shown fifty and a font the page and its forms both read are
    /// each decoded once; and, where the options read glyphs by their
    /// outlines, one reading's look-ups among the document's.
    pub(crate) fn text_operation(
        &self,
        options: &TextOptions,
        work: Option<&Arc<stats::Work>>,
    ) -> resources::Operation {
        let operation = resources::Operation::new(work.cloned()).reporting_no_glyphs();
        if !options.match_outlines {
            return operation;
        }
        let lookups = glyph_match::Lookups::of(&self.outlines, &self.doc);
        operation.matching_outlines(Arc::new(lookups))
    }

    /// What a serialisation of [`Page::text`] needs to know about the page:
    /// its index, its crop box — the space the text's coordinates are in —
    /// and its `/Rotate`, which those coordinates do not have applied.
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder};
    /// use tinker_pdf::{TextFormat, TextWriter};
    ///
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_base_font(b"F", b"Helvetica");
    /// # builder.add_page(200.0, 100.0, |page| page.text(b"F", 12.0, 20.0, 40.0, "Tides"));
    /// let document = Document::open(builder.finish())?;
    /// let mut writer = TextWriter::new(TextFormat::Json);
    /// for page in document.pages() {
    ///     writer.page(&page.text_frame(), &page.text());
    /// }
    /// let json = writer.finish();
    /// assert!(json.starts_with('{') && json.contains("Tides"));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn text_frame(&self) -> PageFrame {
        PageFrame {
            index: self.index(),
            bounds: self.crop_box(),
            rotation: self.rotation(),
        }
    }

    /// The page's text in **structure order**, joined with the document's
    /// structure tree (14.7.4, 14.8).
    ///
    /// `None` when the document has no structure tree, which is the same
    /// answer [`Document::structure`] gives and for the same reason.
    ///
    /// This is a *second view* over the extraction [`Page::text`] already
    /// produces, not a second extractor: the same [`TextPage`] is built, and
    /// [`TextPage::plain_text`] on it is unchanged by a byte. What differs is
    /// the order the characters come back in, that an element's `/ActualText`
    /// replaces what it encloses (14.9.4) — a property list's already has, in
    /// [`Page::text`] — that `/Alt` and `/E` surface, and that content
    /// the structure tree does not claim is **counted** rather than appended —
    /// see [`StructuredText::orphans`].
    ///
    /// An annotation's appearance is the annotation's and not the page's, so
    /// [`Page::text`] reads none; but a reference whose `/StmOwn` names an
    /// annotation the page draws, and whose `/Stm` names the appearance
    /// stream that drew a sequence, claims that sequence in structure order
    /// (14.7.4.2), its characters [`Page::annotation_text`]'s. They count in
    /// [`StructuredText::matched`]; [`StructuredText::orphans`] and
    /// [`StructuredText::unmarked`] count the page's own. Only the
    /// annotations some reference on the page names are read.
    ///
    /// A page whose title was drawn last, in the order that it is read in:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder};
    /// use tinker_pdf::StructuredText;
    ///
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_base_font(b"F", b"Helvetica");
    /// # builder.add_page(200.0, 100.0, |page| {
    /// #     page.tagged_keyed(b"P", 2, 2, |page| {
    /// #         page.text(b"F", 12.0, 20.0, 40.0, "Twice a day.")
    /// #     });
    /// #     page.tagged_keyed(b"H1", 1, 1, |page| page.text(b"F", 18.0, 20.0, 60.0, "Tides"));
    /// # });
    /// # let page = Document::open(builder.finish())?.page(0).ok_or("no page")?;
    /// let read: StructuredText = page.structured_text().ok_or("it is not tagged")?;
    /// let said = read.nodes.iter().filter(|node| !node.text.is_empty());
    /// let said: Vec<_> =
    ///     said.map(|node| (node.standard_type.as_str(), node.text.trim())).collect();
    /// assert_eq!(said, [("H1", "Tides"), ("P", "Twice a day.")]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn structured_text(&self) -> Option<StructuredText> {
        // By itself a page has no link to another part, and so no element for one.
        let page = self.among_all();
        let tree = structure::bind(&page.doc)?;
        let index = page.inner.index;
        let owned = page.owned_appearance_texts(&tree.stream_owners(index));
        Some(tree.text_for_page_joined(index, &page.text(), &TextOptions::default(), &owned))
    }

    /// The text of each annotation in `/Annots` whose reference, packed as
    /// `structure::stream_id` packs one, is in `owners`, read as
    /// [`Page::annotation_text`] reads it, each once, beside its owner key;
    /// an annotation that draws nothing has no text to join.
    pub(crate) fn owned_appearance_texts(
        &self,
        owners: &std::collections::BTreeSet<u64>,
    ) -> Vec<(u64, TextPage)> {
        let mut out: Vec<(u64, TextPage)> = Vec::new();
        if owners.is_empty() {
            return out;
        }
        for (index, entry) in self.annots_entries().iter().enumerate() {
            let Some(annotation) = self.doc.object_named(entry) else {
                continue;
            };
            let owner = structure::stream_id(annotation);
            if !owners.contains(&owner) || out.iter().any(|(read, _)| *read == owner) {
                continue;
            }
            if let Ok(text) = self.annotation_text(index) {
                out.push((owner, text));
            }
        }
        out
    }
}

/// What a render reads of the page it draws, apart from the page: its crop
/// box, its `/Rotate` and its `/UserUnit` — the view a render's pixels are a
/// rectangle of and the transform it draws through. A page has one
/// ([`Page::sheet`]) and so does a command stream, whose `Page` record holds
/// all three, so both draw through [`draw_sheet`], the one pipeline
/// (ruling 5).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Sheet {
    /// The crop box, clipped to the media box, as `(x0, y0, x1, y1)` in
    /// default user space.
    pub(crate) crop: (f64, f64, f64, f64),
    /// `/Rotate`, normalized to 0, 90, 180 or 270.
    pub(crate) rotation: u16,
    /// `/UserUnit`: the points a unit of default user space is.
    pub(crate) unit: f64,
    /// How the page's size is held: by its area, as every render drawn whole
    /// and [`Page::pixel_size`] hold it, or by each side, as a render in bands
    /// holds it ([`Sheet::in_bands`]).
    pub(crate) clamp: Clamp,
}

/// How a render holds a page's size ([`Sheet::scales`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Clamp {
    /// By its area: a page whose area at the asked scale would pass so many
    /// pixels, its document's [`DrawingLimits::max_page_pixels`], is scaled down
    /// to fit, because a render drawn whole allocates the page.
    Area(u64),
    /// By each side alone, held to [`MAX_BANDED_SIDE`]: a render in bands
    /// allocates a band (RC-16.5, `docs/design/banded-output.md`).
    Side,
}

impl Sheet {
    /// The size in points after rotation: [`Page::size`]'s.
    pub(crate) fn size(&self) -> (f64, f64) {
        let (x0, y0, x1, y1) = self.crop;
        let (w, h) = ((x1 - x0) * self.unit, (y1 - y0) * self.unit);
        if self.rotation == 90 || self.rotation == 270 {
            (h, w)
        } else {
            (w, h)
        }
    }

    /// This sheet with its size held by each side, as a render in bands
    /// holds it: the page drawn at the asked scale whatever its area, each
    /// side up to [`MAX_BANDED_SIDE`].
    pub(crate) fn in_bands(self) -> Sheet {
        Sheet {
            clamp: Clamp::Side,
            ..self
        }
    }

    /// [`Page::pixel_size`]'s answer, for a sheet held by its area.
    pub(crate) fn pixel_size(&self, options: &RenderOptions) -> (u32, u32) {
        let (w, h) = self.size();
        self.pixels(w, h, self.scales(options).1)
    }

    /// The page's pixels at `applied`, its sides `w` by `h` points, each
    /// rounded outward and held as the sheet holds them.
    fn pixels(&self, w: f64, h: f64, applied: f64) -> (u32, u32) {
        match self.clamp {
            Clamp::Area(most) => tinker_pdf_render::page_pixels_within(w, h, applied, most),
            Clamp::Side => {
                let side = |v: f64| {
                    if !v.is_finite() || v <= 0.0 {
                        return 1u32;
                    }
                    // Within `1..=MAX_BANDED_SIDE` by the clamp, so the cast
                    // is exact.
                    (v * applied).ceil().clamp(1.0, f64::from(MAX_BANDED_SIDE)) as u32
                };
                (side(w), side(h))
            }
        }
    }

    /// The scale asked for and the scale that will be used, in that order.
    ///
    /// One spelling for both, because [`Page::pixel_size`] and [`Page::render`]
    /// have to agree about the answer exactly — a caller tiles by the first and
    /// is handed pixels by the second, and a lattice computed against a
    /// different clamp than the one the renderer applied leaves a strip of the
    /// page nothing ever asks for.
    pub(crate) fn scales(&self, options: &RenderOptions) -> (f64, f64) {
        let (w, h) = self.size();
        let scale = if options.scale.is_finite() && options.scale > 0.0 {
            options.scale
        } else {
            1.0
        };
        // The canvas is clamped for an enormous page; the transform has to be
        // clamped by the same factor or the content is drawn full-size onto a
        // smaller surface, which crops instead of scaling.
        let applied = match self.clamp {
            Clamp::Area(most) => tinker_pdf_render::page_scale_within(w, h, scale, most),
            Clamp::Side => side_scale(w, h, scale),
        };
        (scale, applied)
    }

    /// The rectangle of the page's pixels a render of `options` draws, and
    /// the scale it draws them at, `frame` a part's own rectangle of default
    /// user space where the caller names no region.
    pub(crate) fn view(
        &self,
        options: &RenderOptions,
        frame: Option<(f64, f64, f64, f64)>,
    ) -> View {
        let (w, h) = self.size();
        let (scale, applied) = self.scales(options);

        // Ruling 5. The whole page's pixel rectangle is computed first,
        // because it is what a region is a rectangle *of*: the region's
        // coordinates only mean anything against the bitmap the caller would
        // otherwise have got, so the clamp needs that size and not the page's
        // points.
        //
        // `None` is not a special case in what follows — it is the region
        // covering the whole page, whose translation is zero — so a tile and a
        // page take one code path here as well as in the renderer, and there is
        // no un-tiled spelling left for a defect to hide in.
        let (full_width, full_height) = self.pixels(w, h, applied);
        let full = PixelRegion::new(0, 0, full_width, full_height);
        // A part's own rectangle, as the page's pixels it covers, when the
        // caller named no region. Already trimmed to the page, so it is never
        // "clamped" in `RegionClamped`'s sense: what lies off the page is what
        // the page render does not show either.
        let frame = frame.map(|rect| frame_region(&self.base_at(applied), rect, full));
        let asked = options.region;
        let view = asked
            .or(frame)
            .unwrap_or(full)
            .clamped_to(full_width, full_height);
        View {
            scale,
            applied,
            full_width,
            full_height,
            view,
            asked,
        }
    }

    /// The transform from the page's default space to its pixels at
    /// `applied`, pixels a point — rotation, the crop box's origin and the
    /// unit in it, never a region (ruling 5).
    pub(crate) fn base_at(&self, applied: f64) -> Matrix {
        tinker_pdf_render::page_view_transform(self.crop, self.rotation, applied * self.unit)
    }
}

/// The scale a render in bands draws a page `w` by `h` points at, asked
/// `scale` (finite and positive): `scale` where each side, rounded outward as
/// `page_pixels` rounds it, is within [`MAX_BANDED_SIDE`], and otherwise
/// scaled down by the longer side's share of it, keeping the page's aspect.
/// `sqrt`-free and in IEEE 754's four operations, which are correctly rounded
/// on every target (ruling 4).
fn side_scale(w: f64, h: f64, scale: f64) -> f64 {
    let side = |v: f64| {
        if !v.is_finite() || v <= 0.0 {
            1.0
        } else {
            (v * scale).ceil().max(1.0)
        }
    };
    let longest = side(w).max(side(h));
    let most = f64::from(MAX_BANDED_SIDE);
    if longest <= most {
        scale
    } else {
        scale * (most / longest)
    }
}

/// The resources a render draws through, as the pipeline reads them once the
/// paint is done ([`draw_sheet`]): a page's resources, or a command stream's
/// tables.
pub(crate) trait Drawn: tinker_pdf_render::GlyphSource + Sized {
    /// Whether the resources met a font they could not resolve.
    fn met_missing_fonts(&self) -> bool;
    /// The scripts they reported rather than drew, each with its font
    /// ([`RenderWarning::ScriptNotDrawn`]): none for a source with no
    /// unembedded font to draw.
    fn refused_scripts(&self) -> Vec<resources::Refusal> {
        Vec::new()
    }
    /// The images they decoded with something tolerated, in the order met.
    fn damaged_images(&self) -> Vec<(String, String)>;
    /// The colour spaces they read with a repair, in the order met.
    fn repaired_spaces(&self) -> Vec<(String, String)>;
    /// The images they drew from a decode the document's budget reduced, as
    /// `(resource name, reduction)`, in the order met.
    fn reduced_images(&self) -> Vec<(String, u32)>;
    /// The tally they count into, when the render is counting.
    fn work(&self) -> Option<&Arc<stats::Work>>;
    /// Whether the render screens its grey by the document's halftones
    /// (`Screening::Halftones`): false for a source that never does.
    fn screens_by_halftones(&self) -> bool {
        false
    }
    /// The cell a 1-bit render at `resolution` device pixels an inch
    /// screens with where `halftone` is in force, its first threshold at
    /// device pixel `origin` of the page, or the halftone's type and why it
    /// screens as the default ([`resources::PageResources::halftone_cell`]);
    /// a source that never screens refuses every one.
    fn halftone_cell(
        &self,
        _halftone: &tinker_pdf_content::Halftone,
        _origin: (i32, i32),
        _resolution: f64,
    ) -> Result<tinker_pdf_raster::halftone::Cell, (i64, &'static str)> {
        Err((0, "NoCell"))
    }
}

impl Drawn for resources::PageResources {
    fn screens_by_halftones(&self) -> bool {
        self.operation().screens_by_halftones()
    }

    fn halftone_cell(
        &self,
        halftone: &tinker_pdf_content::Halftone,
        origin: (i32, i32),
        resolution: f64,
    ) -> Result<tinker_pdf_raster::halftone::Cell, (i64, &'static str)> {
        resources::PageResources::halftone_cell(self, halftone, origin, resolution)
    }

    fn met_missing_fonts(&self) -> bool {
        !self.missing_fonts().is_empty()
    }

    fn refused_scripts(&self) -> Vec<resources::Refusal> {
        resources::PageResources::refused_scripts(self)
    }

    fn damaged_images(&self) -> Vec<(String, String)> {
        resources::PageResources::damaged_images(self)
    }

    fn repaired_spaces(&self) -> Vec<(String, String)> {
        resources::PageResources::repaired_spaces(self)
    }

    fn reduced_images(&self) -> Vec<(String, u32)> {
        resources::PageResources::reduced_images(self)
    }

    fn work(&self) -> Option<&Arc<stats::Work>> {
        resources::PageResources::work(self)
    }
}

/// **The one pipeline every render goes through**, a page's, a form's, an
/// annotation's or a command stream's ([`Page::draw_layer`]): `sheet`'s view
/// at `options`, a canvas in the format `group`, the page group's space
/// (11.4.7), composites in, a renderer over `source`, `paint`'s calls, and the
/// bitmap in the format handed back with what the render met. What the
/// renderer drew is counted where `draws` says it is the render's;
/// `unreadable` is the optional-content configuration the render named where
/// the document has none such, so `/D`'s states were drawn, and `locked` the
/// locked groups the render's overrides would have changed.
///
/// With `simulation`, a render simulating overprint
/// ([`RenderOptions::simulate_overprint`]): the page is drawn on plates by its
/// plan, and the plates are converted to the format handed back by the
/// composite (`docs/design/overprint-separations.md`, "The composite"), pixel
/// by pixel, each spot multiplied in by its colour alone.
///
/// With `proof`, a render through a soft proof ([`RenderOptions::proof`]):
/// the page composites in the proof device's space — on a CMYK device on
/// its process plates, or on its simulation's plates — and each finished
/// pixel is shown through the proof's display leg, read alone
/// (`docs/design/icc.md`, "Where each leg runs", item 5), before the format
/// handed back is made of it.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_sheet<S: Drawn>(
    sheet: Sheet,
    group: Option<tinker_pdf_content::GroupSpace>,
    options: &RenderOptions,
    frame: Option<(f64, f64, f64, f64)>,
    source: &S,
    draws: stats::Draws,
    unreadable: Option<usize>,
    locked: Vec<String>,
    simulation: Option<separations::Simulation>,
    proof: Option<&SoftProof>,
    grey: bool,
    paint: impl FnOnce(&mut tinker_pdf_render::Renderer<'_>, &S),
) -> Layer {
    let (inks, colours, capped) = sheet_inks(simulation, proof);
    let mut sheeted = draw_canvas(
        sheet, group, options, frame, source, draws, unreadable, locked, inks, proof, paint,
    );
    sheeted.met.plates_capped = capped;
    end_sheet(sheeted, options, source, proof, grey, colours)
}

/// What [`draw_sheet`] draws a page's inks on, the spot colours a
/// simulation's composite turns its plates into, and the plates it capped:
/// by `simulation`, where the render simulates overprint, and by a CMYK
/// `proof`.
pub(crate) fn sheet_inks(
    simulation: Option<separations::Simulation>,
    proof: Option<&SoftProof>,
) -> (
    Inks,
    Arc<[tinker_pdf_raster::SpotColour]>,
    Option<(usize, usize)>,
) {
    match (simulation, proof) {
        (Some(simulation), _) => (
            Inks::Simulated(simulation.plan),
            simulation.colours,
            simulation.capped,
        ),
        // A CMYK device composites on its process plates.
        (None, Some(proof)) if proof.inks() => (
            Inks::Proofed(separations::process_plan()),
            Arc::from(Vec::new()),
            None,
        ),
        (None, _) => (Inks::Asked, Arc::from(Vec::new()), None),
    }
}

/// The end of [`draw_sheet`], the one pipeline's: what [`draw_canvas`] drew,
/// `sheeted`, handed back as `options` asks — its format, a destination's
/// values, a soft proof's display, forced colours' tint, the transfer
/// functions, a halftone screen and premultiplication — beside what the
/// render met. A finished render ends here, and a partial result of a render
/// in progress is taken through it too (`docs/design/progressive-render.md`).
pub(crate) fn end_sheet<S: Drawn>(
    sheeted: Sheeted,
    options: &RenderOptions,
    source: &S,
    proof: Option<&SoftProof>,
    grey: bool,
    colours: Arc<[tinker_pdf_raster::SpotColour]>,
) -> Layer {
    let forced = options.forced_colours;
    // A render handing back its composite's grey (a 1-bit render's,
    // `docs/design/output-pixel-models.md`) extracts the light it composited
    // to `Gray8`, the grey transfer function then applying to it.
    // A destination is handed its light — `Rgb8`, or `Rgba8` where the
    // asked format has alpha — and turns it into the device's values in its
    // own layout (`docs/design/output-pixel-models.md`, "A destination").
    let destination = options.destination.as_ref().filter(|_| !grey);
    let wanted = if grey {
        PixelFormat::Gray8
    } else if destination.is_some() {
        if options.format.has_alpha() {
            PixelFormat::Rgba8
        } else {
            PixelFormat::Rgb8
        }
    } else {
        handed_back(options, proof)
    };
    let Sheeted {
        canvas,
        mut met,
        parameters,
        scale,
    } = sheeted;

    // Back to something a caller can read. A page group composited over
    // ink comes back as light, which is 11.4.7's own last step — unless
    // the caller asked for ink by name *and* said they know it is ink.
    // Forced colours' black-on-white coverage is tinted into the format
    // asked for instead, foreground at the dark end — once a pixel, so the
    // rounding is the tint's alone — and no transfer function applies to
    // it: the page's colours are what forced colours replace.
    let (width, height) = (canvas.width, canvas.height);
    let at = canvas.origin();
    let (format, stride, data) = match forced {
        Some(forced) => {
            let grey = tinker_pdf_raster::toolbox::Layout {
                format: canvas.format,
                width,
                height,
                stride: canvas.stride,
                premultiplied: false,
            };
            // Tinted into bytes, whatever is asked for: a 16-bit format is
            // handed the tint widened, as a flat colour is.
            match tinker_pdf_raster::toolbox::tint_grey(
                &grey,
                &canvas.data,
                forced.foreground,
                forced.background,
                wanted.narrow(),
            ) {
                Some((layout, data)) => match destination {
                    // The tinted light, through the destination.
                    Some(destination) => {
                        let mut light = tinker_pdf_raster::canvas::Canvas::new(
                            width,
                            height,
                            wanted,
                            tinker_pdf_raster::canvas::Color::TRANSPARENT,
                        );
                        light.data = data;
                        light.stride = layout.stride;
                        let device = through_destination(
                            &light,
                            destination,
                            destination_layout(destination, options.format),
                        );
                        (device.format, device.stride, device.data)
                    }
                    None if wanted.is_wide() => {
                        let mut tinted = tinker_pdf_raster::canvas::Canvas::new(
                            width,
                            height,
                            wanted.narrow(),
                            tinker_pdf_raster::canvas::Color::TRANSPARENT,
                        );
                        tinted.data = data;
                        tinted.stride = layout.stride;
                        let wide = tinted.widened();
                        (wide.format, wide.stride, wide.data)
                    }
                    None => (wanted, layout.stride, data),
                },
                // A region off the page has no pixels to tint.
                None => {
                    let format = destination.map_or(wanted, |destination| {
                        destination_layout(destination, options.format)
                    });
                    (
                        format,
                        (width as usize).saturating_mul(format.pixel_bytes()),
                        Vec::new(),
                    )
                }
            }
        }
        None => {
            let layout = destination
                .map(|destination| (destination, destination_layout(destination, options.format)));
            let mut canvas = match (proof, layout) {
                // Through a soft proof onto a destination: the proof device's
                // pixels taken through the connection space once, onto the
                // destination's device (`docs/design/icc.md`, "With RC-06's
                // output pixel models").
                (Some(proof), Some((destination, layout))) => canvas.proofed_onto(
                    proof.proof(),
                    destination.destination(),
                    &mut tinker_pdf_color::icc::DestinationMemo::default(),
                    soft_proof::BOUNDARY_INTENT,
                    &colours,
                    layout,
                    options.format.has_alpha(),
                ),
                _ => {
                    // Through a soft proof, the device's pixels shown on the
                    // display, each spot of a simulation multiplied in by its
                    // colour alone.
                    let canvas = match proof {
                        Some(proof) => canvas.proofed(
                            proof.proof(),
                            &mut tinker_pdf_color::icc::ProofMemo::default(),
                            soft_proof::BOUNDARY_INTENT,
                            &colours,
                        ),
                        None => canvas,
                    };
                    let canvas = if canvas.format == wanted {
                        canvas
                    } else if matches!(canvas.format.narrow(), PixelFormat::Plates { .. }) {
                        // Overprint simulated: the composite of the plates,
                        // each pixel from its own channels alone (ruling 5).
                        canvas.composite_plates_into(wanted, &colours)
                    } else {
                        canvas.extract(canvas.origin(), width, height, wanted)
                    };
                    // The light through a destination, into its device's
                    // values.
                    match layout {
                        Some((destination, layout)) => {
                            through_destination(&canvas, destination, layout)
                        }
                        None => canvas,
                    }
                }
            };
            // 10.5 and 11.7.5.2: the transfer functions of each point's
            // topmost fully opaque object, on the output's own components,
            // now that the final colour there is known and in the
            // output's space.
            if let Some(parameters) = &parameters {
                parameters.apply(&mut canvas);
            }
            (canvas.format, canvas.stride, canvas.data)
        }
    };
    // A 1-bit render screened by the document's halftones is screened here,
    // where each point's halftone is known (10.6, 11.7.5.2), its grey handed
    // back as the screen's black and white. Forced colours draw no colour of
    // the page's and read none of its halftones.
    let data = if grey && source.screens_by_halftones() {
        bilevel::screen_by_halftones(
            source,
            bilevel::Grey {
                data: &data,
                width,
                height,
                stride,
                at,
            },
            parameters.as_ref().filter(|_| forced.is_none()),
            72.0 * scale,
            &mut met.renderer,
        )
    } else {
        data
    };

    let space = match destination {
        Some(destination) => BitmapSpace::Device {
            data_space: destination.data_space(),
            profile: destination.shared_profile(),
        },
        None => BitmapSpace::of_format(format),
    };
    let mut pixels = Bitmap {
        width,
        height,
        format,
        stride,
        data,
        warnings: Vec::new(),
        premultiplied: false,
        stats: source.work().map(|work| work.stats()),
        space,
    };
    if options.premultiplied {
        pixels.premultiply();
    }
    Layer { pixels, met }
}

/// What [`draw_canvas`] drew, before it is handed back: the canvas in the
/// format it composited in, standing at the region's corner of the page,
/// what the render met, and the page's rendering parameters per point.
pub(crate) struct Sheeted {
    /// The canvas.
    pub(crate) canvas: tinker_pdf_raster::canvas::Canvas,
    /// What the render met.
    pub(crate) met: Met,
    /// 11.7.5.2's parameters per point, where a paint set one.
    pub(crate) parameters: Option<tinker_pdf_render::DeviceParameters>,
    /// The scale the page was drawn at, the one asked or, for a page too
    /// large at it, the smaller one applied: device pixels a point.
    pub(crate) scale: f64,
}

/// What a render draws a page's inks on ([`draw_canvas`];
/// `docs/design/overprint-separations.md`).
#[derive(Clone, Debug)]
pub(crate) enum Inks {
    /// The canvas the options' format composites in: light, or ink where the
    /// caller asked for ink.
    Asked,
    /// A separations render's plates by its plan, handed back as they
    /// composited.
    Separations(Arc<tinker_pdf_render::PlatePlan>),
    /// A render simulating overprint: plates by its plan, turned into the
    /// format asked for at the end by the composite.
    Simulated(Arc<tinker_pdf_render::PlatePlan>),
    /// A render through a CMYK soft proof: the device's process plates by a
    /// plan of no spots, shown through the proof at the end.
    Proofed(Arc<tinker_pdf_render::PlatePlan>),
}

impl Inks {
    /// The plate plan the page is drawn by, where it is drawn on plates.
    fn plan(&self) -> Option<&Arc<tinker_pdf_render::PlatePlan>> {
        match self {
            Inks::Asked => None,
            Inks::Separations(plan) | Inks::Simulated(plan) | Inks::Proofed(plan) => Some(plan),
        }
    }
}

/// The drawing half of [`draw_sheet`], the one pipeline: `sheet`'s view at
/// `options`, a canvas in the format `group`, the page group's space
/// (11.4.7), composites in, a renderer over `source`, `paint`'s calls, and
/// the canvas with what the render met.
///
/// With `inks` of a plate plan — a separations render's
/// (`docs/design/overprint-separations.md`, "Plates handed out"), or a render
/// simulating overprint's ("The switch") — a page of no transparency group,
/// or of one whose `/CS` is a four-component subtractive space, is drawn on
/// plates carrying the plan's spots, the renderer handed the plan; a page
/// group of another space composites in that space, its spots through their
/// alternates (11.7.3), and the caller turns it into plates or light. Forced
/// colours draw the page's own colours on a separations render's plates,
/// which they replace only in light.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_canvas<S: Drawn>(
    sheet: Sheet,
    group: Option<tinker_pdf_content::GroupSpace>,
    options: &RenderOptions,
    frame: Option<(f64, f64, f64, f64)>,
    source: &S,
    draws: stats::Draws,
    unreadable: Option<usize>,
    locked: Vec<String>,
    inks: Inks,
    proof: Option<&SoftProof>,
    paint: impl FnOnce(&mut tinker_pdf_render::Renderer<'_>, &S),
) -> Sheeted {
    let (mut renderer, opened) = open_canvas(
        sheet,
        group,
        options,
        frame,
        source,
        &inks,
        proof,
        |canvas, base| tinker_pdf_render::Renderer::new(canvas, base, source),
    );
    paint(&mut renderer, source);
    close_canvas(renderer, opened, source, draws, unreadable, locked)
}

/// What [`close_canvas`] reads of the render [`open_canvas`] opened.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Opened {
    /// The scale asked for.
    scale: f64,
    /// The scale applied, smaller where the page was too large at `scale`.
    applied: f64,
    /// The pixels drawn.
    view: PixelRegion,
    /// The region the caller asked for, if any.
    asked: Option<PixelRegion>,
}

/// The beginning of [`draw_canvas`], the one pipeline's: `sheet`'s view at
/// `options`, the canvas in the format `group` composites in, and the
/// renderer over it — made by `make`, over a borrowed source or a shared one
/// — carrying every option. A direct render, a replay and a progressive
/// render all begin here (`docs/design/progressive-render.md`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn open_canvas<'g, S: Drawn>(
    sheet: Sheet,
    group: Option<tinker_pdf_content::GroupSpace>,
    options: &RenderOptions,
    frame: Option<(f64, f64, f64, f64)>,
    source: &S,
    inks: &Inks,
    proof: Option<&SoftProof>,
    make: impl FnOnce(tinker_pdf_raster::canvas::Canvas, Matrix) -> tinker_pdf_render::Renderer<'g>,
) -> (tinker_pdf_render::Renderer<'g>, Opened) {
    let plates = inks.plan().cloned();
    let View {
        scale,
        applied,
        full_width,
        full_height,
        view,
        asked,
    } = sheet.view(options, frame);

    // The rotation and the crop-box origin belong in the transform, not
    // only in the canvas size: sizing for a rotated page and then drawing
    // it upright fills a sideways canvas with clipped, upright content.
    // The region is *not* in the transform: the page is drawn through the
    // one transform whatever part of it is asked for, and the canvas
    // stands at the region's corner of the displayed picture (ruling 5).
    let base = sheet.base_at(applied);

    // 11.4.7: the page itself may declare a transparency group, and its
    // `/CS` is the space the *whole page* composites in. Nothing invokes
    // it, so it is read here rather than reaching the device through a
    // `Do` — and, unlike a form's group, it decides the format of the page
    // canvas itself rather than of a buffer over it. The bitmap is
    // converted back for the caller at the end; 11.4.7 says the page group
    // is composited and then converted to the output device's space, which
    // is exactly those two steps.
    //
    // Forced colours draw the page's coverage black on white into grey,
    // whatever space it composites in, and tint it into the format asked
    // for at the end ([`ForcedColours`]). A separations render draws the
    // page's own colours, as plates.
    let forced = options.forced_colours.filter(|_| plates.is_none());
    let page_space = group;
    // A blue-first order is an output order: the page composites red
    // first and is reordered by the `extract` in `draw_sheet`.
    // Plates that are composited at the end are of the depth asked for
    // (`docs/design/sixteen-bit.md`, "Plates composited"); those handed back, and
    // a proof's, whose display is worked out in bytes, are of eight bits.
    let is_wide = matches!(inks, Inks::Simulated(_)) && options.format.is_wide();
    let canvas_format = match &plates {
        // RC-04.1: a page of no group, or of an ink one, on its plates; one
        // of another space in that space, its spots through their alternates.
        Some(plan) => match page_space {
            None | Some(tinker_pdf_content::GroupSpace::Cmyk) => {
                let spots = plan.spots();
                match is_wide {
                    true => PixelFormat::Plates16 { spots },
                    false => PixelFormat::Plates { spots },
                }
            }
            Some(space) => tinker_pdf_render::group_format(space, is_wide),
        },
        None if forced.is_some() => PixelFormat::Gray8,
        None => page_space
            .map(|space| tinker_pdf_render::group_format(space, options.format.is_wide()))
            .unwrap_or_else(|| {
                let asked = tinker_pdf_render::canvas_format(options.format);
                // A grey or an RGB device composites on today's canvases of its
                // own family (`docs/design/icc.md`, "Where each leg runs").
                match (proof.map(SoftProof::channels), asked.has_alpha()) {
                    (Some(1), false) => PixelFormat::Gray8,
                    (Some(1), true) => PixelFormat::GrayA8,
                    (Some(3), false) => PixelFormat::Rgb8,
                    (Some(3), true) => PixelFormat::Rgba8,
                    _ => asked,
                }
            }),
    };
    // What the caller is handed, decided before the canvas exists: a page
    // may start with nothing on it only if the format it comes back in can
    // say so. A transparent canvas converted to `Rgb8` at the end would
    // drop an alpha of zero and keep the black stored under it. Plates
    // handed back carry an alpha; a simulated composite is handed back in
    // the format asked for.
    let wanted = match &inks {
        Inks::Separations(plan) => PixelFormat::Plates {
            spots: plan.spots(),
        },
        Inks::Asked | Inks::Simulated(_) | Inks::Proofed(_) => handed_back(options, proof),
    };
    let clear = options.transparent && wanted.has_alpha() && canvas_format.has_alpha();
    let canvas = if clear {
        tinker_pdf_render::region_canvas_clear(view, canvas_format)
    } else {
        tinker_pdf_render::region_canvas_in(view, canvas_format)
    };

    // LCD text (`docs/design/lcd-text.md`) needs a backdrop under every pixel
    // to be judged against, so a page that starts transparent keeps its text
    // grey; the renderer says where else text gives way to grey.
    let mut renderer = make(canvas, base)
        .with_page_size(full_width, full_height)
        .with_antialias(options.antialias)
        .with_levels(options.graphics_bits, options.text_bits)
        .with_hard_edge(options.hard_edge)
        .with_thinnest_line(options.thinnest_line)
        .with_least_line(options.least_line(applied))
        .with_subpixel(options.subpixel.filter(|_| !clear))
        .with_text_contrast(options.text_contrast)
        .with_stem_darkening(options.stem_darkening)
        .with_hinting(options.hinting)
        .with_controls(options.cull, options.black)
        .with_layout_only(options.layout_only)
        .with_no_interpolation(options.no_interpolation)
        .with_cull_to(options.cull_to.as_deref())
        .with_no_cache(options.no_cache)
        .with_halftones(source.screens_by_halftones());
    if let Some(cancel) = &options.cancel {
        renderer = renderer.with_cancel(cancel.clone());
    }
    if let Some(forced) = forced {
        renderer = renderer.with_forced_colours(forced.fill_to_stroke);
    }
    if let Some(plan) = plates {
        // A render simulating overprint draws each paint through the
        // channels it marks; a separations render's plates knock out.
        renderer = renderer
            .with_plates(plan)
            .with_overprint(matches!(inks, Inks::Simulated(_)));
    }
    if let Some(proof) = proof {
        renderer = renderer.with_proof(Arc::clone(proof.proof()));
    }
    (
        renderer,
        Opened {
            scale,
            applied,
            view,
            asked,
        },
    )
}

/// The end of [`draw_canvas`], the one pipeline's: `renderer` finished, and
/// its canvas with what the render met — the renderer's warnings and
/// `source`'s — counted into `source`'s tally by `draws`.
pub(crate) fn close_canvas<S: Drawn>(
    renderer: tinker_pdf_render::Renderer<'_>,
    opened: Opened,
    source: &S,
    draws: stats::Draws,
    unreadable: Option<usize>,
    locked: Vec<String>,
) -> Sheeted {
    let (canvas, warnings, counts, parameters) = renderer.finish_with_parameters();
    stats::add_render(source.work().map(|work| &**work), counts, draws);
    sheeted(
        canvas, warnings, parameters, opened, source, unreadable, locked,
    )
}

/// A canvas a render drew, with what the render met: the renderer's
/// `warnings` beside `source`'s, and the leniencies of how `opened` opened
/// it. What a finished render's [`close_canvas`] hands on, and what a partial
/// result of a render in progress is (`docs/design/progressive-render.md`).
pub(crate) fn sheeted<S: Drawn>(
    canvas: tinker_pdf_raster::canvas::Canvas,
    warnings: Vec<RenderWarning>,
    parameters: Option<tinker_pdf_render::DeviceParameters>,
    opened: Opened,
    source: &S,
    unreadable: Option<usize>,
    locked: Vec<String>,
) -> Sheeted {
    let Opened {
        scale,
        applied,
        view,
        asked,
    } = opened;
    // Ruling 2: the caller gets a whole page rather than a fragment, and
    // is told the resolution is not the one they asked for.
    let scaled_down = applied < scale;
    let met = Met {
        renderer: warnings,
        missing_fonts: source.met_missing_fonts(),
        refused: source.refused_scripts(),
        damaged: source.damaged_images(),
        repaired: source.repaired_spaces(),
        reduced: source.reduced_images(),
        scaled_down: scaled_down.then_some((scale, applied)),
        // Ruling 10: a bitmap smaller than the rectangle asked for is a
        // leniency, and a leniency is named. Only when the trim actually
        // changed the ask — a region inside the page reports nothing,
        // which is every tile of a well-formed lattice.
        clamped: asked
            .filter(|requested| *requested != view)
            .map(|requested| (requested, view)),
        unreadable_configuration: unreadable,
        locked,
        // The caller's, which knows the plan it drew by.
        plates_capped: None,
        // The page's, which knows the intent it was asked to proof by.
        proof_unavailable: None,
    };
    Sheeted {
        canvas,
        met,
        parameters,
        scale: applied,
    }
}

/// A rectangle of the page's default user space as the pixels of the page's
/// own render it covers: its corners through `view`, the page's view transform
/// — the same one `Page::render` draws with ([`Sheet::base_at`]) — bounded,
/// rounded outward and trimmed to the page.
///
/// A rectangle with a non-finite corner is the whole page, which is what a
/// form with no usable `/BBox` draws over; one wholly off the page is no
/// pixels, which is what the page render shows of it.
fn frame_region(view: &Matrix, rect: (f64, f64, f64, f64), full: PixelRegion) -> PixelRegion {
    let (x0, y0, x1, y1) = rect;
    let corners = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)].map(|(x, y)| view.apply(x, y));
    if corners
        .iter()
        .any(|(x, y)| !x.is_finite() || !y.is_finite())
    {
        return full;
    }
    let lo = |pick: fn(&(f64, f64)) -> f64| corners.iter().map(pick).fold(f64::INFINITY, f64::min);
    let hi =
        |pick: fn(&(f64, f64)) -> f64| corners.iter().map(pick).fold(f64::NEG_INFINITY, f64::max);
    // `floor`, `ceil` and the clamp are all exact (ruling 4), and a clamped
    // value is inside `0..=limit`, so the casts cannot wrap.
    let within = |v: f64, limit: u32| v.clamp(0.0, f64::from(limit)) as u32;
    let left = within(lo(|c| c.0).floor(), full.width);
    let right = within(hi(|c| c.0).ceil(), full.width);
    let top = within(lo(|c| c.1).floor(), full.height);
    let bottom = within(hi(|c| c.1).ceil(), full.height);
    PixelRegion::new(
        left,
        top,
        right.saturating_sub(left),
        bottom.saturating_sub(top),
    )
}

impl core::fmt::Debug for Page {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Page")
            .field("index", &self.index())
            .field("size", &self.size())
            .field("rotation", &self.rotation())
            .finish()
    }
}

// The validate-on-save helper's facade reading names this crate, and a test
// module under `src` cannot otherwise name the crate it is in; in this crate's
// own unit-test build the name is the crate itself, and nowhere else
// (`docs/design/validate-on-save.md`).
#[cfg(test)]
extern crate self as tinker_pdf;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sniffing_recognizes_a_header() {
        assert!(Document::sniff(b"%PDF-1.7\n..."));
        assert!(
            Document::sniff(b"junk before the header %PDF-1.4"),
            "leading junk is routine"
        );
        assert!(!Document::sniff(b"not a pdf at all"));
        assert!(!Document::sniff(b""));
    }

    #[test]
    fn opening_nonsense_reports_it_rather_than_panicking() {
        // Empty input is its own answer: it is a caller's bug far more often
        // than a bad document, and it used to be reported as `NotAPdf`, which
        // sent people to look at the file.
        assert_eq!(Document::open(b"".to_vec()).err(), Some(OpenError::Empty));
        assert_eq!(
            Document::open(b"hello".to_vec()).err(),
            Some(OpenError::NotAPdf)
        );
    }

    #[test]
    fn build_info_is_reachable() {
        let info = build_info();
        assert_eq!(info.version, VERSION);
        assert!(info.spec.contains("32000"));
    }

    /// **A render in bands holds a page by each side**: a page whose sides at
    /// the asked scale are within `MAX_BANDED_SIDE` is drawn at that scale,
    /// whatever its area, where a render drawn whole scales it down; and one
    /// whose longer side passes it is scaled down by that side's share,
    /// keeping its aspect, its sides at most the clamp.
    #[test]
    fn the_banded_side_clamp_scales_a_side_past_it_down() {
        let at = |scale: f64| RenderOptions {
            scale,
            ..RenderOptions::default()
        };
        let square = Sheet {
            crop: (0.0, 0.0, 100.0, 100.0),
            rotation: 0,
            unit: 1.0,
            clamp: Clamp::Area(tinker_pdf_render::MAX_PAGE_PIXELS),
        };
        let banded = square.in_bands();
        assert_eq!(banded.scales(&at(82.0)), (82.0, 82.0));
        assert_eq!(banded.pixel_size(&at(82.0)), (8_200, 8_200));
        let (_, whole) = square.scales(&at(82.0));
        assert!(
            whole < 82.0,
            "drawn whole, the page is scaled down: {whole}"
        );
        let (width, height) = square.pixel_size(&at(82.0));
        assert!(u64::from(width) * u64::from(height) <= tinker_pdf_render::MAX_PAGE_PIXELS);

        let tall = Sheet {
            crop: (0.0, 0.0, 1.0, 1000.0),
            ..banded
        };
        let (asked, applied) = tall.scales(&at(200_000.0));
        assert_eq!(asked, 200_000.0);
        assert!(
            applied < asked,
            "past the side clamp, the page is scaled down"
        );
        let (width, height) = tall.pixel_size(&at(200_000.0));
        assert!(
            height <= MAX_BANDED_SIDE && height + 1 >= MAX_BANDED_SIDE,
            "the longer side at the clamp: {height}"
        );
        assert_eq!(
            width,
            (applied).ceil() as u32,
            "the other side by the same factor"
        );
        assert_eq!(MAX_BANDED_SIDE, 134_217_727);
    }
}
