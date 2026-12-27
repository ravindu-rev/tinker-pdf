//! PDF file syntax: lexer, object model, cross-reference tables in every flavor, object streams, the repair scanner, and the serializers.
//!
//! Feature documentation: `docs/features/opening.md`,
//! `docs/features/document-model.md` and `docs/features/writing.md`.
//!
//! Two layers live here. The bottom one is pure syntax — the token grammar of
//! 7.2 and the object grammar of 7.3 — and knows nothing beyond the bytes it
//! is pointed at: [`parse_object_at`] takes a buffer and an offset and returns
//! an object plus typed warnings, never a failure. The top one is
//! [`CosDocument`], which owns a buffer, merges the cross-reference tables of
//! every revision over it, and hands out `Arc<Object>` lazily and safely from
//! any number of threads.
//!
//! Neither layer panics on untrusted input, and neither reads a file: bytes go
//! in, values come out, because wasm32-unknown-unknown has no filesystem and
//! is a first-class target.
//!
//! ```
//! use tinker_pdf_cos::{CosDocument, LadderLevel, Name};
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let bytes = b"%PDF-1.7\n\
//! 1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
//! 2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n\
//! xref\n0 3\n\
//! 0000000000 65535 f \n\
//! 0000000009 00000 n \n\
//! 0000000058 00000 n \n\
//! trailer\n<< /Size 3 /Root 1 0 R >>\nstartxref\n110\n%%EOF\n";
//!
//! let doc = CosDocument::open(&bytes[..])?;
//! assert_eq!(doc.ladder_level(), LadderLevel::Trust);
//! assert!(doc.warnings().is_empty());
//!
//! let root = doc.resolve_key(doc.trailer(), Name::ROOT);
//! let pages = doc.resolve_key(root.as_dict().expect("a catalog"), Name::PAGES);
//! assert_eq!(pages.as_dict().and_then(|d| d.get_int(Name::COUNT)), Some(0));
//! # Ok(())
//! # }
//! ```

#![forbid(unsafe_code)]
#![deny(missing_docs)]

pub mod accountant;
pub mod appearance;
pub mod articles;
pub mod bmp_embed;
pub mod build;
pub mod calc;
pub mod collection;
pub mod decrypt;
pub(crate) mod dedup;
pub mod dest;
pub mod doc;
pub mod edit;
pub mod embedded;
pub mod extensions;
pub mod filespec;
pub mod fill;
pub mod flight;
pub mod font;
pub mod form;
pub mod gif_embed;
mod host_security;
pub mod jbig2_embed;
pub mod jpeg_embed;
pub mod jpx_embed;
pub mod jxr_embed;
pub mod layers;
pub mod lexer;
pub mod limits;
pub mod linearize;
pub mod name;
pub mod object;
pub mod outline;
pub mod pages;
pub mod parse;
pub mod picture_file;
pub mod png_embed;
pub mod pubsec;
pub mod raster_embed;
pub mod resolve;
pub mod script;
pub mod security;
pub mod settings;
pub mod sign;
pub mod source;
pub mod templates;
pub mod text_string;
pub mod tiff_embed;
pub mod transition;
pub mod trees;
pub mod validate;
pub mod viewer;
pub mod warn;
pub mod webp_embed;
pub mod work;
pub mod write;
pub mod xref;

// The three-tier stream API lives on `CosDocument`, and the scanner, the slot
// store and the object-stream cache are implementation of the ladder rather
// than surface for callers.
mod build_text;
mod compare;
mod copy;
mod ends;
mod headers;
mod kids;
mod objstm;
mod on_page;
mod operators;
mod page_content;
mod pieces;
mod repair;
mod replies;
mod revisions;
mod sort;
mod store;
mod streams;
mod stretches;

pub use accountant::{Accountant, Admitted, Entries, Ledger, NoEntries};
pub use appearance::synthesize as synthesize_appearance;
pub use articles::{article_threads, ArticleThread, Bead};
pub use bmp_embed::bmp_image;
#[doc(hidden)]
pub use build::page_unit;
pub use build::{
    is_language_tag, is_standard_namespace, is_standard_structure_type, jpeg_complemented,
    jpeg_precision, jpeg_shape, subset_tag, ArchivalLevel, ArchivalPart, ArchivalProfile,
    ArchivalRefusal, BlendMode, CalculatorOp, CieSpace, CjkFont, CjkFontError, ColourGlyph,
    CompressedImage, DeviceNAttributes, DeviceSpace, DocumentBuilder, DotGain, EmbeddedWhole,
    ExtGState, FileRelationship, Fill, FormXObject, Function, Glyph, GlyphReading, ImageColorSpace,
    ImageData, ImageFilter, ImagePages, ImagePagesError, ImagePagesProblem, Jbig2Image, LayerId,
    LayoutWritingMode, LineCap, LineJoin, ListAttributes, ListNumbering, MaskKind, MixingHints,
    NamespaceId, NewAssociatedFile, NewOutputIntent, NewSpectralData, OutlineEntry, PageBuilder,
    Path, PathStyle, PayloadEncryption, PieceText, PlacedGlyph, PrintField, PrintRole,
    ProfileReference, Shading, ShadingPattern, SoftMask, Solidity, StateMask, StatedGlyphs,
    StreamedBuilder, Stroke, SubsetRefusal, TableAttributes, TableScope, Tag, Target, TextPiece,
    TilingPattern, TilingType, TransparencyGroup, MATHML_NAMESPACE, PDF_1_7_NAMESPACE,
    PDF_2_0_NAMESPACE, QUARTER_ARC, STANDARD_STRUCTURE_TYPES,
};
pub use build_text::{ContentTextError, ContentTextProblem};
// `calc::keystroke` and `calc::validate` are deliberately *not* re-exported
// here: this root already has a `validate`, which is the strict structural
// validator, and a second meaning of that word at the same path would be
// worse than the clash it causes. Both are reached as
// `DocumentEditor::keystroke` / `::validate`, which is the surface a caller
// wants anyway, or module-qualified as `calc::validate`.
pub use calc::{
    formatted_value, formatted_value_under, recalculate, recalculate_under, CalcError,
    DisplayString, EventVerdict, Keystroke, Recalculation,
};
pub use decrypt::{CryptFilterParams, Decryptor, EncryptParams, IdentityDecryptor};
pub use dest::{links, Action, DestKind, Destination, Link, Resolver, UnwritableAction};
pub use doc::{CosDocument, CosError, FullOpen, LadderLevel, OpenError, Reopened};
pub use edit::{actions_at, ActionError, ActionPlace, DocumentEvent, PageEvent};
pub use edit::{
    annot, AddFieldError, AddFieldRejection, ChoiceOption, DocumentEditor, EditCheckpoint,
    FieldEvent, FillError, FillRejection, FlagChange, NewField, NewFieldKind, RadioButton,
    SkippedWidget, WidgetDefect,
};
pub use edit::{AssociateError, FileHolder};
#[doc(hidden)]
pub use edit::{
    Dressing, Given, LaidTemplate, MadePage, MadePages, MadeTemplate, TemplateSource, Unlaid,
};
pub use edit::{Journal, JournalEntry, JournalError, OpenAttempt, OpenOperation};
pub use edit::{SpawnError, SpawnedPage, ToUnicodeAdded, ToUnicodeError};

pub use edit::{
    LayerUsage, PageElement, PageForm, PageLayout, PrintElement, StampPlacement, NEUTRAL_OPERATORS,
};
// Document operations on the editor: page labels, embedded files and
// metadata, each read back by the readers in `outline` and `embedded`; flattening and
// sanitising.
pub use edit::{
    ArticleError, AttachError, DeletedObject, Detached, EmbeddedFile, EntryHolder, FlattenPolicy,
    FlattenUsage, Flattened, InternaliseError, KeptAnnotation, MetadataSync, PageLabelError,
    PageLabelRange, PathStep, PortfolioError, Removal, RemovedEntry, Sanitise, SanitiseReport,
    SaveRefusal, WhyKept,
};
// What the redaction asks of the structure tree.
#[doc(hidden)]
pub use edit::{DrawnItem, Holders, Unsaid};
// The object graph on the editor: by path, compared, and copied from one
// document to another.
#[doc(hidden)]
pub use compare::HeldTo;
pub use compare::{Difference, DifferenceKind};
pub use edit::{GraftMap, ObjectPath, ObjectPathError};
pub use embedded::{
    embedded_file_data, embedded_file_info, encrypted_payload, EmbeddedFileData, EmbeddedFileInfo,
    EncryptedPayload, FileChecksum,
};
pub use extensions::{extensions, DeveloperExtension};
pub use fill::{text_appearance, TextLayout};
pub use flight::{fill_open, Filled, Flights, OpenFill};
// The pool's one knob, so a caller of this crate alone can ask the writer for
// threads (`WriteOptions::parallelism`).
pub use font::{CharacterCollection, DecodedCode, EmbeddedProgram, Font, FontKind, ProgramKey};
#[doc(hidden)]
pub use form::FieldGroup;
pub use form::{
    acro_form, calculation_order, catalog_scripts, catalog_scripts_within, document_scripts,
    document_scripts_within, field_value, fields, fields_within, script_summary, DocumentScript,
    Field, FieldKind, FieldScripts, FieldValue, Script, ScriptBudget, ScriptSummary,
};
pub use gif_embed::{gif_image, gif_later_images};
pub use host_security::{
    EncryptedItem, EncryptedKind, EncryptionDictionary, EncryptionEntry, EncryptionEntryValue,
    HandlerFault, HostKey, SecurityHandler, Unlocked,
};
pub use jbig2_embed::{jbig2_image, Jbig2ImageData, Jbig2ImageError, Jbig2PageData};
pub use jpeg_embed::{jpeg_image, JpegImageData, JpegRoute};
pub use jpx_embed::{jpx_image, JpxImageData, JpxImageError, JpxRoute};
pub use jxr_embed::{jxr_image, JxrImageData};
pub use layers::{
    LayerBase, LayerEntry, LayerExpression, LayerMembership, LayerPolicy, NewLayerConfiguration,
};
pub use lexer::{Keyword, Lexer, Token, TokenKind};
pub use name::{Name, NameTable, NAMES};
pub use object::{Dict, ObjRef, Object, PdfString, StreamObj};
pub use on_page::marks_a_view;
pub use outline::{
    attachments, metadata, outline, page_labels, xmp_metadata, xmp_metadata_counted, Attachment,
    LabelStyle, Metadata, OutlineItem, OutlineStyle, Trapped,
};
pub use pages::{Page, PageBoundary, Rect};
pub use parse::{parse_indirect_at, parse_object_at, ParsedIndirect, ParsedObject};
pub use picture_file::{Picture, PictureError, PictureFile, PictureFormat};
pub use png_embed::{png_image, PngImageData, PngRoute};
pub use pubsec::{PubSecError, PublicKeyEncryption, Recipient, SealError};
pub use raster_embed::RasterImageData;
pub use repair::RepairError;
pub use replies::{answers, Answer, Listed, Replies};
pub use resolve::{first_numbers, first_numbers_at, Cached, Counting, DecodedStreams, Resolve};
pub use revisions::{ObjectChange, ObjectChangeKind, RevisionChanges, RevisionError};
#[cfg(feature = "scripts")]
pub use script::{Budget, Event, Host, Outcome, ScriptScope};
pub use script::{ScriptError, ScriptPolicy, Trigger};
pub use security::{
    AuthError, AuthLevel, Authenticated, EncryptionCipher, EncryptionReport, FileKeyError,
    OpenedBy, PasswordEncoding, StandardDecryptor,
};
pub use settings::{MarkInfo, PageArrangement, PageMode};
pub use sign::{digest_spans, Certification, DigestAlgorithm, FieldLock};
#[cfg(feature = "signing")]
pub use sign::{
    SignError, SignRefused, SignatureAppearance, SignatureImage, SignatureLine, SignaturePlace,
    Signer, SigningRequest, SigningTarget, TimestampRequest, Timestamper, ValidationData,
};
pub use source::{ByteSource, CountingSource, ShreddedSource, SliceSource, SourceMiss, CHUNK_SIZE};
#[doc(hidden)]
pub use source::{Misses, ReadSince};
#[doc(hidden)]
pub use stretches::{packed, stretches, Stretch, StretchOf};
pub use templates::PageTemplate;
pub use text_string::{decode_text_string, encode_text_string, parse_date, Date};
pub use tiff_embed::{
    tiff_image, tiff_image_directory, tiff_pages, tiff_pages_within, TiffImageData, TiffRoute,
};
/// The host's randomness, which a public-key encrypted save draws its seed,
/// its content key and every recipient's padding from.
pub use tinker_pdf_crypto::EntropySource;
/// How hard [`StreamCoding::Brotli`] works for a smaller stream.
pub use tinker_pdf_filters::BrotliLevel;
/// How hard [`StreamCoding::Flate`] does ([`WriteOptions::effort`]).
pub use tinker_pdf_filters::DeflateLevel;
pub use tinker_pdf_pool::Parallelism;
pub use transition::{
    PageTransition, TransitionDirection, TransitionLines, TransitionMotion, TransitionStyle,
};
pub use trees::{
    name_tree, name_tree_lookup, name_tree_of, number_tree, number_tree_lookup,
    number_tree_lookup_of, number_tree_of, write_name_tree, write_number_tree, TreeWriteError,
};
#[doc(hidden)]
pub use validate::grammar;
pub use validate::{
    category_counts, kind_counts, tier_counts, validate, Defect, DefectCategory, DefectKind, Tier,
};
#[doc(hidden)]
pub use validate::{validate_counted, xref_sections, SectionKind, XrefSection};
pub use viewer::{
    viewer_preferences, Duplex, EnforcedPreference, NonFullScreenPageMode, PrintScaling,
    ReadingDirection, ViewerPreferences,
};
pub use warn::{CalculatorToken, MultipleMasterInstance, Warning, WarningKind, WarningSink};
pub use webp_embed::{webp_image, webp_later_images};
pub use work::{Counter, Stats, Work};
#[doc(hidden)]
pub use write::{Coder, KeptFilters};
pub use write::{
    Encryption, EncryptionWeakness, FileIdentifier, LegacyCipher, LegacyEncryption,
    LegacyPasswordError, ObjectSet, ObjectSyntax, SinkRefusal, StreamCoding, StreamData,
    StreamRoles, WriteMode, WriteOptions, Written,
};
pub use xref::{Revision, XrefEntry, XrefTable};

// The validate-on-save helper's cos reading names this crate, and a test module
// under `src` cannot otherwise name the crate it is in; in this crate's own
// unit-test build the name is the crate itself, and nowhere else
// (`docs/design/validate-on-save.md`).
#[cfg(test)]
extern crate self as tinker_pdf_cos;

// The cos reading itself, compiled once for this crate's own test modules,
// each of which holds what it writes through `crate::written_support`.
#[cfg(test)]
#[path = "../tests/written_support/mod.rs"]
mod written_support;

// What a save leaves of pages taken out of a document, for this crate's own
// test modules that take one out.
#[cfg(test)]
#[path = "../tests/removed_support/mod.rs"]
mod removed_support;
