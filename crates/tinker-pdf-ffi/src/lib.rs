//! C ABI over the `tinker-pdf` facade.
//!
//! Handle-based and thread-safe, because the core is: a `tpdf_document` boxes
//! a `Document`, which is `Send + Sync` and cheap to clone, so handles may be
//! used from any thread and freed independently.
//!
//! **Ownership, stated once.** The engine allocates and the matching
//! `tpdf_*_free` releases; nothing crosses this boundary as a caller-freed
//! buffer. Functions returning a pointer into a handle's storage borrow it,
//! and that borrow is valid only until the handle is freed.
//!
//! Nothing here contains logic. Every function is a projection of a facade
//! call (ruling 11); if a binding needs behaviour, the facade grows it first.
//! The one other crate projected is the one ruling 11 names,
//! `tinker-pdf-sysfonts`, the host's system-font provider, through
//! [`tpdf_document_use_system_fonts`].
//!
//! Feature documentation: `docs/features/bindings.md`.

#![warn(missing_docs)]

/// Reads a C enum the caller handed over, which crosses as a `c_int`.
///
/// A Rust `#[repr(C)] enum` holding a number it does not declare is undefined
/// behaviour the moment the value exists -- before any `match` could refuse
/// it -- and a hand-written binding in a memory-safe language passes whatever
/// integer its caller gave it. So no enum a caller supplies crosses as the
/// enum type: every one is a `c_int`, as a parameter or a struct field, read
/// through the `checked` this generates, and a number the enum does not
/// declare is [`TpdfStatus::BadArgument`] naming the argument, exactly as a
/// null pointer or bad UTF-8 is. The enums stay in the header, through
/// `cbindgen.toml`'s `[export] include`, as the names of their numbers.
/// Enums only the engine writes -- out pointers, struct fields it fills --
/// keep their own type, because every value written is one the enum declares.
macro_rules! raw_enum {
    ($name:ident { $($variant:ident),+ $(,)? }) => {
        // A variant added to the enum and not to this list stops the build
        // here, rather than becoming a number `checked` refuses.
        const _: fn($name) = |value| match value {
            $($name::$variant => ()),+
        };

        impl $name {
            /// Every variant, in declaration order.
            #[allow(dead_code)]
            pub(crate) const ALL: &'static [$name] = &[$($name::$variant),+];

            /// The variant numbered `raw`, or `None` for a number this enum
            /// does not declare.
            pub(crate) fn from_raw(raw: ::std::ffi::c_int) -> Option<Self> {
                Self::ALL
                    .iter()
                    .copied()
                    .find(|variant| *variant as ::std::ffi::c_int == raw)
            }

            /// The variant numbered `raw`, or [`TpdfStatus::BadArgument`]
            /// with a message naming `what` and the number.
            pub(crate) fn checked(
                raw: ::std::ffi::c_int,
                what: &str,
            ) -> Result<Self, $crate::TpdfStatus> {
                Self::from_raw(raw).ok_or_else(|| {
                    $crate::set_error(&format!(
                        "{what} is {raw}, which is not a {}",
                        stringify!($name)
                    ));
                    $crate::TpdfStatus::BadArgument
                })
            }
        }
    };
}

mod commands;
mod crossing;
mod docops;
mod forms;
mod graphics;
mod objects;
mod projected;
#[cfg(test)]
mod raw_enum_tests;
mod read;
mod tagging;
mod values;
pub use commands::*;
pub use crossing::tpdf_host_let_go;
pub use docops::*;
pub use forms::*;
pub use graphics::*;
pub use projected::*;
pub use read::*;
pub use tagging::*;
pub use values::*;

use std::cell::RefCell;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::ptr;
use std::sync::Arc;

use tinker_pdf::{
    AuthLevel, Bitmap, CalcError, Chain, CmsState, Coverage, DestKind, Document, DocumentBuilder,
    DocumentDigest, DocumentEditor, EditCheckpoint, Encryption, EventVerdict, FillError, ImageData,
    Keystroke, OutlineEntry, PageBuilder, PixelFormat, Recalculation, RenderOptions, ScriptPolicy,
    Signature, SignatureCheck, SimpleFontProvider, SkippedWidget, Target, TrustAnchors, Verdict,
    Weakness, WidgetDefect, WriteMode, WriteOptions,
};
use tinker_pdf_sysfonts::SystemFontProvider;

/// How a call went.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TpdfStatus {
    /// The call succeeded.
    Ok = 0,
    /// A pointer argument was null, or a length was nonsense.
    BadArgument = 1,
    /// The bytes are not a PDF.
    NotAPdf = 2,
    /// The document is encrypted and no password has been accepted.
    NeedsPassword = 3,
    /// The password did not match.
    WrongPassword = 4,
    /// The page index is past the end of the document.
    NoSuchPage = 5,
    /// The document is not encrypted, so there is nothing to authenticate.
    NotEncrypted = 6,
    /// The security handler is one this engine does not implement.
    UnsupportedHandler = 7,
    /// The signature index is past the last signature the document has.
    ///
    /// Appended at 8 rather than inserted: 0-7 are ABI a caller compares
    /// literals against, and a test pins every one of them.
    NoSuchSignature = 8,

    // ---- the write surface (gap 32), appended at 9 -------------------------
    //
    // Same rule as 8, and it is the only rule this enum has: **append**.
    // A released binding compiled against 0-8 must keep working, so nothing
    // above is renumbered and nothing is inserted between.
    /// 12.7.3.2: no field carries that fully qualified name.
    ///
    /// Also the answer when a field *index* is past the last field, which is
    /// the same sentence about a different way of asking.
    NoSuchField = 9,
    /// The field will not take that value: it is read-only (12.7.4.1 Table
    /// 227), the value is longer than `/MaxLen`, or a non-editable list does
    /// not offer it.
    ///
    /// Refusing beats truncating, which hides a data error inside a file that
    /// then looks correctly filled.
    ValueRefused = 10,
    /// The field's own object is not a dictionary, so there is nowhere to put
    /// `/V`. A damaged file rather than a rejected value.
    FieldUnreadable = 11,
    /// The handle was consumed by an earlier call, which
    /// [`tpdf_last_error_message`] names.
    ///
    /// `DocumentBuilder::finish` and `push_page` consume in Rust, and a
    /// consuming call across an ABI is a double-free factory. So the handle
    /// boxes an `Option` and the consuming call takes it; the handle stays
    /// live, `tpdf_*_free` stays required and safe, and asking it to work
    /// twice is this rather than undefined behaviour.
    SpentHandle = 12,
    /// The editor refused the edit, and the facade's own answer is a `bool`,
    /// so the reason does not cross.
    ///
    /// This is the [`TpdfCoverage`] decision applied to the write side. The
    /// operations behind it -- `delete_page`, `move_page`, `rotate_page`,
    /// `insert_page`, `set_crop_box`, `set_checkbox`, `select_radio`,
    /// `append_content` -- return `bool` or `Option` on the facade and name
    /// no reason. An index that does not exist and a page object that is not
    /// a dictionary are the same `false` there, and it is not this crate's
    /// place to invent a distinction the facade does not make (ruling 11):
    /// a C ABI that split them would be guessing, and a caller would believe
    /// the guess.
    ///
    /// What does cross is provenance, through [`tpdf_last_error_message`],
    /// which names the call and the argument it refused (ruling 10). And a
    /// caller that wants to tell "past the end" apart itself has
    /// [`tpdf_editor_page_count`] and [`tpdf_editor_field_count`] to do it
    /// with, before the call rather than after.
    EditRefused = 13,

    // ---- the streaming surface, appended at 14 ------------------------------
    /// A [`TpdfSourceVtable::read`] refused a range the engine needed, and
    /// the open could not proceed without it.
    ///
    /// Not a failure of the document. The host is expected to fetch the bytes
    /// [`tpdf_last_error_message`] names and call again — which is why this is
    /// distinct from [`TpdfStatus::NotAPdf`], where calling again would be
    /// pointless.
    SourceMiss = 14,

    // ---- the script policy, appended at 15 ---------------------------------
    /// A form script would not run, or the policy would not let it.
    ///
    /// One status for both, deliberately: from a caller's side the answer is
    /// the same, which is that **nothing was written** and the document is
    /// exactly as it was. Which script and why crosses through
    /// [`tpdf_last_error_message`], which is where a `CalcError`'s own
    /// sentence lands (ruling 10) — a status code cannot carry a field name,
    /// and inventing seven codes for seven refusals would be this crate
    /// growing a vocabulary the facade does not have (ruling 11).
    ScriptRefused = 15,

    // ---- the read surface, appended at 16 -----------------------------------
    /// A stream the document names could not be read: an attachment whose
    /// embedded file is not a stream, or whose filters refused it.
    ///
    /// Distinct from `Ok` with a null result, which is the document naming no
    /// stream at all — "there is nothing here" and "there is something here
    /// that could not be read" are different answers, and the engine's reason,
    /// with the object it was reading, is in [`tpdf_last_error_message`].
    StreamUnreadable = 16,

    // ---- the forms surface, appended at 17 ----------------------------------
    /// Form data this reader would not read in the format asked for, or that
    /// format cannot carry: not an FDF, no `/FDF` dictionary, an encrypted
    /// FDF, XML that is not well formed or not XFDF, a value XML 1.0 cannot
    /// hold, or more than `form_data::MAX_FORM_DATA_BYTES`.
    ///
    /// One status for all of them, as `ScriptRefused` is one: from a caller's
    /// side the answer is the same -- nothing was read, or nothing written --
    /// and the reader's own sentence, naming the field where it can, is in
    /// [`tpdf_last_error_message`]. Distinct from `NotAPdf` because an FDF is
    /// not a PDF and was never claimed to be one.
    FormDataRefused = 17,

    // ---- the facade's errors, a status an arm, appended at 18 ---------------
    // <projected statuses>
    /// `CalcError::Script`: A script would not run. Names the field whose action it was
    /// (12.7.3.2's fully qualified name) and what went wrong.
    CalcErrorScript = 18,
    /// `CalcError::Rejected`: The computed values were refused by the fill layer, which named the
    /// first field to refuse and why.
    CalcErrorRejected = 19,
    /// `CalcError::TooManyFields`: More fields carry a calculate action than
    /// `crate::limits::MAX_CALC_FIELDS`. Refused rather than truncated, for the
    /// same reason a failing script refuses the pass.
    CalcErrorTooManyFields = 20,
    /// `CalcError::NoSuchField`: `formatted_value` was asked about a field the form does not have.
    CalcErrorNoSuchField = 21,
    /// `CalcError::Invalid`: A field's own `/AA /V` validate action refused the value the pass
    /// computed for it (12.6.4.16 table 196).
    CalcErrorInvalid = 22,
    /// `CalcError::DocumentScript`: A document-level script (7.7.4) would not read as a name table of
    /// function definitions. Names the tree key it came under and why.
    CalcErrorDocumentScript = 23,
    /// `CalcError::Refused`: The `ScriptPolicy` this pass ran under does not allow that trigger
    /// class, and there was a script of that class to run. A build without the
    /// feature `scripts` has nothing to run one with, and refuses each so.
    CalcErrorRefused = 24,
    /// `DocumentError::PasswordRequired`: The document is encrypted and no password has been accepted yet.
    DocumentErrorPasswordRequired = 25,
    /// `DocumentError::UnsupportedEncryption`: The document is encrypted with a handler this build does not implement,
    /// and no handler of the host's answered for it
    /// (`OpenOptions::security_handler`).
    DocumentErrorUnsupportedEncryption = 26,
    /// `AuthError::NotEncrypted`: The document is not encrypted, so there is nothing to authenticate.
    AuthErrorNotEncrypted = 27,
    /// `AuthError::UnsupportedHandler`: `/Filter` names a handler this engine does not implement — a vendor's
    /// own, for which no host's handler answered as the document was opened
    /// (`crate::SecurityHandler`), or `/Adobe.PubSec` reached through the
    /// *password* door.
    AuthErrorUnsupportedHandler = 28,
    /// `AuthError::WrongPassword`: Neither the user nor the owner password matched.
    AuthErrorWrongPassword = 29,
    /// `CosError::NotAStream`: The object is not a stream (7.3.8) — including when it does not exist,
    /// since a missing object reads as null (7.3.10).
    CosErrorNotAStream = 30,
    /// `CosError::Filter`: `/DecodeParms` could not describe any stream, or the chain named a
    /// codec that is gated behind a capability.
    CosErrorFilter = 31,
    /// `CosOpenError::NoObjects`: Not one indirect object could be located, even after a full rescan.
    /// This is not a PDF by any reader's definition.
    CosOpenErrorNoObjects = 32,
    /// `CosOpenError::SourceUnavailable`: The source could not supply the bytes an open must have.
    CosOpenErrorSourceUnavailable = 33,
    /// `ObjectPathError::Malformed`: The text is no path: what stands at byte `at` is neither a step nor a
    /// place to start.
    ObjectPathErrorMalformed = 34,
    /// `ObjectPathError::Missing`: Nothing stands at `at`: its dictionary has no such key, or gives it a
    /// null value, which is having none (7.3.7); its array ends before it; or
    /// there is no such object.
    ObjectPathErrorMissing = 35,
    /// `ObjectPathError::NothingInside`: The path goes on past `at`, and what stands there holds nothing the
    /// next step can name: a number, a string or a name; a null in an array;
    /// or an array, where the step is a key.
    ObjectPathErrorNothingInside = 36,
    /// `ObjectPathError::WriterOwned`: `at` is the trailer itself or an entry of it that the writer works out
    /// for every save (`/Size`, `/Prev`, `/ID`, `/Encrypt` and the
    /// cross-reference stream's own), which a caller's value could only
    /// contradict (`DocumentEditor::set_trailer_entry`).
    ObjectPathErrorWriterOwned = 37,
    /// `ObjectPathError::StreamInside`: The value given holds a stream, which is an object of its own (7.3.8.1)
    /// and stands in another only by reference: `DocumentEditor::put_stream`
    /// writes one.
    ObjectPathErrorStreamInside = 38,
    /// `ObjectPathError::Unreadable`: The entry is in the dictionary of the stream `object`, whose data
    /// cannot be read and so cannot be written with it.
    ObjectPathErrorUnreadable = 39,
    /// `OpenError::NotAPdf`: Nothing in the bytes resembles a PDF: not one indirect object could be
    /// found, even after a full rescan.
    OpenErrorNotAPdf = 40,
    /// `OpenError::Empty`: The bytes are empty.
    OpenErrorEmpty = 41,
    /// `OpenError::UnsupportedArchive`: The bytes are a container this build recognises and cannot open as a
    /// document.
    OpenErrorUnsupportedArchive = 42,
    /// `OpenError::SourceUnavailable`: A `ByteSource` could not supply the bytes an open must have.
    OpenErrorSourceUnavailable = 43,
    /// `OpenError::NeedsRepair`: The document is one that is read otherwise than it is written, and
    /// `OpenOptions::refuse_repair` asks for one that is not: the first thing
    /// that had to be repaired, and where it is.
    OpenErrorNeedsRepair = 44,
    /// `RevisionError::NoSuchRevision`: The file has no revision of that number: they are numbered from 1 to
    /// `CosDocument::revision_count`.
    RevisionErrorNoSuchRevision = 45,
    /// `RevisionError::SourceUnavailable`: A streamed document's source could not supply the bytes it takes: the
    /// range is named, to be fetched before the call is made again.
    RevisionErrorSourceUnavailable = 46,
    /// `RevisionError::NoObjects`: The revision's bytes hold not one indirect object, so there is no
    /// document to open.
    RevisionErrorNoObjects = 47,
    /// `RevisionError::Locked`: The document is encrypted and no password has opened it, or a revision
    /// states another encryption than the document's, which its password did
    /// not open: what its strings and streams say cannot be compared.
    RevisionErrorLocked = 48,
    /// `ScriptError::TooLong`: Source past `crate::limits::MAX_SCRIPT_LEN`, or a `/JS` the field model
    /// already reported as `crate::form::Script::Oversize`.
    ScriptErrorTooLong = 49,
    /// `ScriptError::BadToken`: A character the subset's grammar has no token for.
    ScriptErrorBadToken = 50,
    /// `ScriptError::TooManyTokens`: More tokens than `limits::MAX_SCRIPT_TOKENS`.
    ScriptErrorTooManyTokens = 51,
    /// `ScriptError::Syntax`: Syntax the subset does not accept, including every construct it
    /// deliberately excludes.
    ScriptErrorSyntax = 52,
    /// `ScriptError::TooDeep`: Nesting past `limits::MAX_SCRIPT_DEPTH`.
    ScriptErrorTooDeep = 53,
    /// `ScriptError::OutOfSteps`: The step budget ran out. The script does not terminate cheaply, which
    /// for a document-supplied script is the same as not terminating.
    ScriptErrorOutOfSteps = 54,
    /// `ScriptError::UnknownName`: A name the subset does not define.
    ScriptErrorUnknownName = 55,
    /// `ScriptError::UnknownMember`: A member the subset does not define on that value.
    ScriptErrorUnknownMember = 56,
    /// `ScriptError::NotCallable`: A call to something that is not a function.
    ScriptErrorNotCallable = 57,
    /// `ScriptError::BadArgument`: An argument of the wrong shape, or a missing one.
    ScriptErrorBadArgument = 58,
    /// `ScriptError::NoSuchField`: A field name that is not in the form (12.7.3.2).
    ScriptErrorNoSuchField = 59,
    /// `ScriptError::FieldRefused`: The host refused the write — read-only, over `/MaxLen`, or not an
    /// option the field offers.
    ScriptErrorFieldRefused = 60,
    /// `ScriptError::NotAssignable`: Assignment to something that is not a place a value can go.
    ScriptErrorNotAssignable = 61,
    /// `ScriptError::NotStorable`: A value that is not a finite number where one is required, or a value
    /// with no sensible text form to store.
    ScriptErrorNotStorable = 62,
    /// `ScriptError::StringTooLong`: A string past `crate::limits::MAX_SCRIPT_STRING`.
    ScriptErrorStringTooLong = 63,
    /// `ScriptError::ArrayTooLong`: An array past `crate::limits::MAX_SCRIPT_ARRAY`.
    ScriptErrorArrayTooLong = 64,
    /// `ScriptError::TooManyVars`: More variables than `crate::limits::MAX_SCRIPT_VARS`.
    ScriptErrorTooManyVars = 65,
    /// `ScriptError::NotADefinition`: Something at document scope that is not a function definition
    /// (7.7.4).
    ScriptErrorNotADefinition = 66,
    /// `ScriptError::Recursion`: A function that calls itself, directly or through another.
    ScriptErrorRecursion = 67,
    /// `ScriptError::TooManyFunctions`: More document-level functions than `crate::limits::MAX_SCRIPT_FUNCTIONS`.
    ScriptErrorTooManyFunctions = 68,
    /// `TreeWriteError::DuplicateName`: Two entries carry this name. 7.9.6 maps each key to one value, and a
    /// reader given two finds whichever its search happens to reach first, so
    /// which one the caller meant is a decision for the caller, not a policy
    /// to hide here.
    TreeWriteErrorDuplicateName = 69,
    /// `TreeWriteError::DuplicateNumber`: Two entries carry this number (7.9.7), for the same reason.
    TreeWriteErrorDuplicateNumber = 70,
    /// `TreeWriteError::TooManyEntries`: More entries than `limits::MAX_TREE_ENTRIES`, past which this
    /// repository's own reader stops and warns. Writing a tree that reads back
    /// truncated would be a file that looks complete and is not.
    TreeWriteErrorTooManyEntries = 71,
    /// `TreeWriteError::ReadShort`: The document's own tree, whose entries the new one was to hold as well,
    /// is longer or deeper than this repository's reader walks. What it does
    /// not read would be gone from the new tree.
    TreeWriteErrorReadShort = 72,
    /// `ContentTextError`: Why a content text makes no pages, and where in it
    /// (`crate::DocumentBuilder::add_content_text`).
    ContentTextError = 73,
    /// `DestinationError::Profile`: `Profile::parse` refuses the bytes, for its reason.
    DestinationErrorProfile = 74,
    /// `DestinationError::NoOutputDirection`: Nothing takes the connection space to the device: no `B2A*` table or
    /// `B2D*` tag, and no matrix or curve that inverts.
    DestinationErrorNoOutputDirection = 75,
    /// `DestinationError::DataSpace`: A data space other than `GRAY`, `RGB ` and `CMYK`, by its signature:
    /// no layout holds its components.
    DestinationErrorDataSpace = 76,
    /// `DestinationError::Class`: A device link, an abstract or a named-colour profile, by its class,
    /// which has no device side to render to.
    DestinationErrorClass = 77,
    /// `ImagePagesError`: Why `DocumentBuilder::add_image_pages` added no page.
    ImagePagesError = 78,
    /// `PictureError::UnknownFormat`: Its first bytes are those of no format there is a reader for.
    PictureErrorUnknownFormat = 79,
    /// `PictureError::NoPicture`: The file has no picture of that number.
    PictureErrorNoPicture = 80,
    /// `PictureError::Damaged`: The file ends before the picture does, or some of the picture does not
    /// read.
    PictureErrorDamaged = 81,
    /// `PictureError::Refused`: The picture does not read, or is of a kind that no document holds.
    PictureErrorRefused = 82,
    /// `PngReadError::Refused`: The decoder refused the file, and this is its own reason: a signature
    /// that is not PNG's, a header Table 11.1 does not permit, a critical
    /// chunk with a bad CRC or one this build does not know, no image data,
    /// or a raster past the sample budget.
    PngReadErrorRefused = 83,
    /// `PngReadError::Incomplete`: The raster ended before the height its header declares, so the rows
    /// that never arrived would be zeroes rather than pixels.
    PngReadErrorIncomplete = 84,
    /// `ProofError::Profile`: `Profile::parse` refuses the bytes, for its reason.
    ProofErrorProfile = 85,
    /// `ProofError::NoOutputDirection`: Nothing takes the connection space to the device: no `B2A*` table or
    /// `B2D*` tag, and no matrix or curve that inverts — an input profile
    /// carrying `A2B*` tables alone, or a matrix with no inverse.
    ProofErrorNoOutputDirection = 86,
    /// `ProofError::NoInputDirection`: Nothing takes the device to the display: no `A2B*` table of the data
    /// space's channels, and no matrix/TRC or grey model.
    ProofErrorNoInputDirection = 87,
    /// `ProofError::DataSpace`: A data space other than `GRAY`, `RGB ` and `CMYK`, by its signature:
    /// no canvas holds its components.
    ProofErrorDataSpace = 88,
    /// `ProofError::Class`: A device link, an abstract or a named-colour profile, by its class,
    /// which has no device side to proof.
    ProofErrorClass = 89,
    /// `TooManySpots`: A plates canvas asked for with more spot channels than
    /// `MAX_SPOT_PLATES`: refused by name rather than clamped, because which
    /// spots to keep is the caller's plan and not this crate's to choose.
    TooManySpots = 90,
    /// `FontMetricsError::NotAFont`: No reader of this engine takes the bytes as a font program.
    FontMetricsErrorNotAFont = 91,
    /// `FontMetricsError::NoSuchFace`: A collection has no face of the index asked for.
    FontMetricsErrorNoSuchFace = 92,
    /// `FontMetricsError::Container`: A WOFF or WOFF 2.0 container that does not decode within its limit.
    FontMetricsErrorContainer = 93,
    /// `FontMetricsError::NotEmbedded`: The document embeds no program for the font.
    FontMetricsErrorNotEmbedded = 94,
    /// `FontMetricsError::Undecodable`: The document's program stream does not decode.
    FontMetricsErrorUndecodable = 95,
    /// `ToUnicodeError::NotAFont`: The object is no font a content stream selects (9.5): it is no
    /// dictionary, or its `/Subtype` is not that of a simple font or of a
    /// Type 0 font. A composite font's descendant is one of these.
    ToUnicodeErrorNotAFont = 96,
    /// `ToUnicodeError::EncodingUnread`: The font is a composite one whose `/Encoding` is no CMap this build
    /// reads (9.7.5), so that which codes a string of it shows is not known,
    /// and neither is what a CMap over them would say.
    ToUnicodeErrorEncodingUnread = 97,
    /// `ToUnicodeError::TooLarge`: What the font would state is more than a `/ToUnicode` is written with:
    /// more than 65 536 codes, or a million UTF-16 units of text; or finding
    /// out what it states already is too dear.
    ToUnicodeErrorTooLarge = 98,
    /// `ocr::ImportError::NotRecognised`: The file is none of hOCR, ALTO and PAGE XML.
    OcrImportErrorNotRecognised = 99,
    /// `ocr::ImportError::Markup`: Markup the reader refuses, with the reader's own refusal: an ALTO or
    /// PAGE XML file that is not well-formed, an hOCR file past the HTML
    /// parser's caps, or a document type declaration with an internal subset
    /// in a file that holds no hOCR page.
    OcrImportErrorMarkup = 100,
    /// `ocr::ImportError::PageWithoutExtent`: A page with no extent — an `ocr_page` with no `bbox`, an ALTO `Page`
    /// with no `WIDTH` or `HEIGHT`, a PAGE XML `Page` with no `imageWidth` or
    /// `imageHeight`, or one whose extent has no area — named by its position
    /// in the file: no layer can place a page it cannot measure.
    OcrImportErrorPageWithoutExtent = 101,
    /// `ocr::ImportError::UnknownUnit`: An ALTO `MeasurementUnit` other than `pixel`, `mm10` and `inch1200`.
    OcrImportErrorUnknownUnit = 102,
    /// `ocr::LayerError::NoSuchPage`: The document the editor edits has no such page.
    LayerErrorNoSuchPage = 103,
    /// `ocr::LayerError::NoArea`: The imported page's extent, the rectangle named, or the page's crop
    /// box has no area, or is not finite: nothing can be mapped onto it.
    LayerErrorNoArea = 104,
    /// `ocr::LayerError::TooManyCharacters`: The page's words hold more distinct characters than
    /// `MAX_LAYER_CHARACTERS`.
    LayerErrorTooManyCharacters = 105,
    /// `ArchiveRefusal::NotAZip`: A container this build does not read: a RAR of version 4, or a 7z that is
    /// packed by a method there is no decoder for. Bytes that are opened as one
    /// container and are another's, or none's, are refused so too.
    ArchiveRefusalNotAZip = 106,
    /// `ArchiveRefusal::Damaged`: The central directory could not be located and no local header was
    /// found either.
    ArchiveRefusalDamaged = 107,
    /// `ArchiveRefusal::Encrypted`: Every entry that could have been a page is encrypted, so there is
    /// nothing to page. Neither ZipCrypto nor the AES extensions are in scope.
    ArchiveRefusalEncrypted = 108,
    /// `ArchiveRefusal::MultiDisk`: Spanned or multi-disk. The fragment that happens to be here is not the
    /// archive.
    ArchiveRefusalMultiDisk = 109,
    /// `ArchiveRefusal::Zip64OutOfBounds`: A Zip64 field declares a size or offset the archive cannot contain.
    ArchiveRefusalZip64OutOfBounds = 110,
    /// `ArchiveRefusal::NoImages`: A valid archive holding not one image entry.
    ArchiveRefusalNoImages = 111,
    /// `ArchiveRefusal::TooLarge`: A bound was spent: `MAX_CBZ_PAGES`, `MAX_SYNTHESISED_PDF`,
    /// `crate::xps::MAX_XPS_PARTS`, `crate::xps::MAX_XPS_PAGES`, or one of
    /// the archive reader's own.
    ArchiveRefusalTooLarge = 112,
    /// `ArchiveRefusal::UnreadablePackage`: An OPC package that claims to be an XPS and whose own structure will not
    /// read.
    ArchiveRefusalUnreadablePackage = 113,
    /// `ArchiveRefusal::Interleaved`: An interleaved package whose pieces (OPC 7.2.4's `…/[0].piece` items)
    /// do not assemble into a part: a piece number missing or repeated, no
    /// `.last` piece or one that is not the highest, a number with a leading
    /// zero, or a part stored both whole and in pieces.
    ArchiveRefusalInterleaved = 114,
    /// `ArchiveRefusal::InvalidPartName`: A package holding an item that is not a part name (OPC 6.2.2.2) and is
    /// not the content-types item.
    ArchiveRefusalInvalidPartName = 115,
    /// `ArchiveRefusal::AmbiguousPartNames`: A package holding two part names equal under OPC 6.2.2.3's ASCII case
    /// folding, or one name derivable from another — `/a` beside `/A`, or
    /// `/segment1` beside `/segment1/segment2`.
    ArchiveRefusalAmbiguousPartNames = 116,
    /// `ArchiveRefusal::NoFixedPages`: An XPS whose fixed payload names no page: a `FixedDocumentSequence` that
    /// will not read or names no document, or a document set that names no
    /// `PageContent` between them.
    ArchiveRefusalNoFixedPages = 117,
    /// `ArchiveRefusal::UnreadableContainer`: An OCF container whose own `META-INF` will not read.
    ArchiveRefusalUnreadableContainer = 118,
    /// `ArchiveRefusal::RootfileMissing`: A container naming a package document the book does not hold.
    ArchiveRefusalRootfileMissing = 119,
    /// `ArchiveRefusal::EncryptedResources`: A book that has no page to read because it is encrypted rather than
    /// obfuscated: its package document is, or content documents of its spine are and
    /// no other can be read.
    ArchiveRefusalEncryptedResources = 120,
    /// `ArchiveRefusal::UnpaginatedBook`: An EPUB: recognised, read as far as its container goes, and not laid out.
    ArchiveRefusalUnpaginatedBook = 121,
    /// `ArchiveRefusal::UnreadablePackageDocument`: A book whose package document will not read.
    ArchiveRefusalUnreadablePackageDocument = 122,
    /// `ArchiveRefusal::UnsupportedPackageVersion`: A package document declaring a version this build does not read.
    ArchiveRefusalUnsupportedPackageVersion = 123,
    /// `ArchiveRefusal::EmptySpine`: A package document whose spine holds no `itemref`.
    ArchiveRefusalEmptySpine = 124,
    /// `ComicInfoDefect::TooLarge`: Past `MAX_COMIC_INFO_BYTES`, so the parse was never attempted.
    ComicInfoDefectTooLarge = 125,
    /// `ComicInfoDefect::EntryRefused`: The container would not hand the entry's bytes over: encrypted, a
    /// checksum failure, a compression method not read here, a tar entry that
    /// is not a file.
    ComicInfoDefectEntryRefused = 126,
    /// `ComicInfoDefect::Unreadable`: Markup that is not well formed, an encoding that will not decode, a
    /// document type declaration, or one of `tinker-pdf-xml`'s four caps.
    ComicInfoDefectUnreadable = 127,
    /// `ComicInfoDefect::NotComicInfo`: Well-formed markup whose root element is not `ComicInfo`.
    ComicInfoDefectNotComicInfo = 128,
    /// `XmlError::NotUtf8`: The bytes are not UTF-8, and nothing said they were anything else.
    XmlErrorNotUtf8 = 129,
    /// `XmlError::NotUtf16`: A byte order mark said UTF-16 and the units are not valid UTF-16: an odd
    /// length, or a lone surrogate.
    XmlErrorNotUtf16 = 130,
    /// `XmlError::UnsupportedEncoding`: An encoding this crate does not decode, named in the declaration or by a
    /// UTF-32 byte order mark. UTF-8 and UTF-16 are the two XML requires.
    XmlErrorUnsupportedEncoding = 131,
    /// `XmlError::UnsupportedVersion`: `version` in the XML declaration is not `1.0`. XML 1.1 has a different
    /// `Char` production and different line-end rules; refusing it by name is
    /// honest where reading it as 1.0 would be a guess.
    XmlErrorUnsupportedVersion = 132,
    /// `XmlError::IllegalCharacter`: A character §2.2's `Char` production does not admit — a NUL, a C0
    /// control other than tab, newline and carriage return, `U+FFFE` or
    /// `U+FFFF`.
    XmlErrorIllegalCharacter = 133,
    /// `XmlError::Unterminated`: A construct began and the input ended before it did.
    XmlErrorUnterminated = 134,
    /// `XmlError::DoctypeUnsupported`: **`<!DOCTYPE`.** Refused before one byte past it is read, per ECMA-388
    /// 9.3.2 [M2.71]. This is the variant billion laughs, the quadratic-blowup
    /// variant, an external entity and an internal-subset parameter entity are
    /// each refused as — none of them reaches a cap, because none of them
    /// reaches the grammar that would expand it.
    XmlErrorDoctypeUnsupported = 135,
    /// `XmlError::InternalSubset`: **`[`.** A document type declaration's internal subset, under
    /// `Doctype::SkipExternalId`, refused at the bracket with nothing inside
    /// it read.
    XmlErrorInternalSubset = 136,
    /// `XmlError::MalformedDoctype`: A document type declaration under `Doctype::SkipExternalId` whose
    /// shape is not `'<!DOCTYPE' S Name (S ExternalID)? S? '>'` — an external
    /// identifier keyword that is not exactly `PUBLIC` or `SYSTEM`, a `PUBLIC`
    /// with one literal rather than two, an unquoted literal, or anything but
    /// `>` where the declaration should end.
    XmlErrorMalformedDoctype = 137,
    /// `XmlError::MisplacedDoctype`: A document type declaration where §2.8's prolog has no room for one:
    /// inside the root element, after it, or a second one before it. Under
    /// `Doctype::SkipExternalId` only — `Doctype::Refuse` answers
    /// `Error::DoctypeUnsupported` in all four places, since it never asks
    /// where the declaration is.
    XmlErrorMisplacedDoctype = 138,
    /// `XmlError::MarkupDeclaration`: `<!ENTITY`, `<!ELEMENT`, `<!ATTLIST` or `<!NOTATION` outside a document
    /// type declaration, which is the only place any of them may appear.
    XmlErrorMarkupDeclaration = 139,
    /// `XmlError::MalformedDeclaration`: The XML declaration is not `<?xml version="1.0" …?>`: a pseudo-attribute
    /// out of order, one that is not one of the three, or a missing `?>` — or
    /// an `encoding` that is not an `EncName` (XML 1.0 [81]: a letter, then
    /// letters, digits, `.`, `_` and `-`), such as ` utf-8` with white space
    /// in it, or the Encoding Standard's `866`.
    XmlErrorMalformedDeclaration = 140,
    /// `XmlError::ReservedTarget`: A processing instruction whose target is `xml` in any case, which XML
    /// reserves.
    XmlErrorReservedTarget = 141,
    /// `XmlError::MalformedName`: Not a `Name` (§2.3), or a qualified name with an empty half or two
    /// colons.
    XmlErrorMalformedName = 142,
    /// `XmlError::MalformedTag`: A tag whose syntax is not `<name (S attribute)* S? ('/')? >` — most
    /// often two attributes with no whitespace between them.
    XmlErrorMalformedTag = 143,
    /// `XmlError::ExpectedEquals`: An attribute name with no `=` after it.
    XmlErrorExpectedEquals = 144,
    /// `XmlError::UnquotedAttributeValue`: An attribute value that does not begin with `"` or `'`.
    XmlErrorUnquotedAttributeValue = 145,
    /// `XmlError::LessThanInAttributeValue`: A literal `<` inside an attribute value, which §3.1 forbids. Usually the
    /// real fault is a start tag whose `>` is missing.
    XmlErrorLessThanInAttributeValue = 146,
    /// `XmlError::MismatchedEndTag`: `</b>` where `</a>` was owed, or an end tag with nothing open.
    XmlErrorMismatchedEndTag = 147,
    /// `XmlError::DuplicateAttribute`: Two attributes on one element with the same name — either the same
    /// qualified name, or two different prefixes bound to the same namespace
    /// (Namespaces §5.3, which is the half a raw-name comparison misses).
    XmlErrorDuplicateAttribute = 148,
    /// `XmlError::UndeclaredPrefix`: A prefix used and never bound in scope, or one bound and then undeclared
    /// by an enclosing element's `xmlns:p=""`.
    XmlErrorUndeclaredPrefix = 149,
    /// `XmlError::ReservedNamespace`: A declaration Namespaces reserves: `xmlns:xmlns`, `xmlns:xml` bound to
    /// anything but the XML namespace, any other prefix bound to the XML or
    /// xmlns namespace, or `xmlns` used as a prefix in a name.
    XmlErrorReservedNamespace = 150,
    /// `XmlError::UnknownEntity`: A reference to an entity nothing declared: not one of the five
    /// predefined ones, and — in a document whose declaration names an XHTML
    /// 1.x DTD (`XHTML_PUBLIC_IDENTIFIERS`) — not one of the 253 that DTD
    /// declares either. Refused rather than guessed at, by a name that says
    /// the entity was never declared rather than that the markup is broken.
    XmlErrorUnknownEntity = 151,
    /// `XmlError::BadCharacterReference`: A numeric character reference naming a surrogate, a value past
    /// `U+10FFFF`, or a scalar §2.2 does not admit.
    XmlErrorBadCharacterReference = 152,
    /// `XmlError::TextBeforeRoot`: Character data before the root element, which the prolog has no room
    /// for.
    XmlErrorTextBeforeRoot = 153,
    /// `XmlError::ContentAfterRoot`: Anything but whitespace, a comment or a processing instruction after the
    /// root element's end tag — a second root, most often.
    XmlErrorContentAfterRoot = 154,
    /// `XmlError::NoRootElement`: The input held a prolog and no element.
    XmlErrorNoRootElement = 155,
    /// `XmlError::DepthCap`: `Limits::max_depth`. Per part, and not the total.
    XmlErrorDepthCap = 156,
    /// `XmlError::AttributeCap`: `Limits::max_attributes`. Per element, and not the total.
    XmlErrorAttributeCap = 157,
    /// `XmlError::NameCap`: `Limits::max_name_len`. Per name, and not the total.
    XmlErrorNameCap = 158,
    /// `XmlError::TokenCap`: `Limits::max_tokens`. **The total**, which a per-item cap is not.
    XmlErrorTokenCap = 159,
    /// `XmlError::FormattingCap`: `limits::MAX_HTML_ACTIVE_FORMATTING`: HTML's list of active
    /// formatting elements, which only `html`'s tree builder keeps.
    XmlErrorFormattingCap = 160,
    /// `XmlError::CloneCap`: `limits::MAX_HTML_CLONE_BYTES`: the attribute bytes `html`'s tree
    /// builder copies onto clones of formatting elements. A total, per parse.
    XmlErrorCloneCap = 161,
    /// `cbz::RarEntryError::NoSuchEntry`: No entry with that index. A caller's bug rather than a file's.
    RarEntryErrorNoSuchEntry = 162,
    /// `cbz::RarEntryError::NotAFile`: A directory, or a service record. Neither holds file data.
    RarEntryErrorNotAFile = 163,
    /// `cbz::RarEntryError::Compressed`: An entry compressed with RAR 5 methods 1 to 5.
    RarEntryErrorCompressed = 164,
    /// `cbz::RarEntryError::Solid`: An entry whose dictionary is the entry before it.
    RarEntryErrorSolid = 165,
    /// `cbz::RarEntryError::Encrypted`: An entry whose data is enciphered.
    RarEntryErrorEncrypted = 166,
    /// `cbz::RarEntryError::Truncated`: The archive ends before the entry's declared size.
    RarEntryErrorTruncated = 167,
    /// `cbz::RarEntryError::CrcMismatch`: The recorded CRC-32 does not match the bytes.
    RarEntryErrorCrcMismatch = 168,
    /// `cbz::RarError::NotARar`: No RAR signature at offset zero.
    RarErrorNotARar = 169,
    /// `cbz::RarError::Rar4`: The RAR 4 signature, which this build recognises and does not read.
    RarErrorRar4 = 170,
    /// `cbz::RarError::MultiVolume`: One volume of a multi-volume set.
    RarErrorMultiVolume = 171,
    /// `cbz::RarError::Encrypted`: An encrypted archive: the headers themselves are enciphered, so there
    /// is nothing to walk.
    RarErrorEncrypted = 172,
    /// `cbz::RarError::FirstHeaderCorrupt`: The first header does not checksum, so there is no chain to follow.
    RarErrorFirstHeaderCorrupt = 173,
    /// `cbz::RarError::TooManyEntries`: Past `Limits::max_entries`.
    RarErrorTooManyEntries = 174,
    /// `cbz::SevenZipEntryError::NoSuchEntry`: No entry with that index. A caller's bug rather than a file's.
    SevenZipEntryErrorNoSuchEntry = 175,
    /// `cbz::SevenZipEntryError::NotAFile`: A directory, or an "anti-file" (a deletion marker in an incremental
    /// archive). Neither holds bytes.
    SevenZipEntryErrorNotAFile = 176,
    /// `cbz::SevenZipEntryError::FolderFailed`: The folder this entry lives in would not decompress.
    SevenZipEntryErrorFolderFailed = 177,
    /// `cbz::SevenZipEntryError::Bzip2Failed`: The folder's bzip2 stream would not decode — the same sentence as
    /// `EntryError::FolderFailed` for coder `040202`, carrying bzip2's own
    /// reason, which includes its block and stream CRCs failing.
    SevenZipEntryErrorBzip2Failed = 178,
    /// `cbz::SevenZipEntryError::PpmdFailed`: The folder's PPMd stream would not decode, carrying the model's
    /// reason — properties outside 7-Zip's ranges, an arena past the cap, or
    /// a stream the model cannot follow.
    SevenZipEntryErrorPpmdFailed = 179,
    /// `cbz::SevenZipEntryError::Bcj2Failed`: The folder's BCJ2 streams are not ones BCJ2's encoder wrote: its
    /// decision stream does not start as a range-coded stream (its first byte
    /// is not zero, or its initial code is `FFFFFFFF`), or the header declares
    /// the streams other coders decode for it longer than its output could
    /// have read — main, call and jump past the output and three bytes
    /// between them, or the decisions past the output and five. The second is
    /// refused before any of those streams is decoded. (One of BCJ2's streams
    /// running out before its output is `EntryError::Truncated`.)
    SevenZipEntryErrorBcj2Failed = 180,
    /// `cbz::SevenZipEntryError::CrcMismatch`: The folder decompressed and this entry's CRC-32 does not match what the
    /// archive recorded.
    SevenZipEntryErrorCrcMismatch = 181,
    /// `cbz::SevenZipEntryError::Truncated`: The folder decompressed to fewer bytes than the substream table says
    /// this entry occupies.
    SevenZipEntryErrorTruncated = 182,
    /// `cbz::SevenZipEntryError::UnsupportedCoder`: The archive's coder is one this build does not implement, discovered at
    /// read rather than at open because another folder was readable.
    SevenZipEntryErrorUnsupportedCoder = 183,
    /// `cbz::SevenZipEntryError::TooLarge`: The folder's output is past `Limits::max_unpacked`.
    SevenZipEntryErrorTooLarge = 184,
    /// `cbz::SevenZipError::NotA7z`: No `7z\xBC\xAF\x27\x1C` at offset zero, or a file too short to hold a
    /// signature header.
    SevenZipErrorNotA7z = 185,
    /// `cbz::SevenZipError::StartHeaderCorrupt`: The start header's own CRC-32 does not match, so the offset and length
    /// of the real header cannot be trusted to point anywhere.
    SevenZipErrorStartHeaderCorrupt = 186,
    /// `cbz::SevenZipError::HeaderOutOfRange`: The header is past `Limits::max_unpacked`, or points outside the file.
    SevenZipErrorHeaderOutOfRange = 187,
    /// `cbz::SevenZipError::BadHeader`: The header decompressed but is not the grammar — a property id out of
    /// place, a count that does not match, a `NUMBER` that runs off the end.
    SevenZipErrorBadHeader = 188,
    /// `cbz::SevenZipError::HeaderCrcMismatch`: The header's own CRC-32 does not match.
    SevenZipErrorHeaderCrcMismatch = 189,
    /// `cbz::SevenZipError::TooManyEntries`: Past `Limits::max_entries`, `Limits::max_folders` or
    /// `Limits::max_coders`.
    SevenZipErrorTooManyEntries = 190,
    /// `cbz::SevenZipError::UnsupportedCoder`: A coder this build does not implement, by its 7z method id.
    SevenZipErrorUnsupportedCoder = 191,
    /// `cbz::SevenZipError::Encrypted`: AES-256 (`06F10701`). A named non-goal, shared with `tinker-pdf-zip`.
    SevenZipErrorEncrypted = 192,
    /// `cbz::SevenZipError::NotAChain`: A folder whose coder graph is not a tree this build can walk: a coder
    /// with more than one output, an in-stream fed twice or by nothing, a
    /// bind pair naming a stream that does not exist, a cycle, or a coder this
    /// build reads declaring stream counts that are not its own (BCJ2 has four
    /// inputs, every other coder one).
    SevenZipErrorNotAChain = 193,
    /// `cbz::SevenZipError::HeaderNotDecodable`: The header decompressed to something, and it was not a header.
    SevenZipErrorHeaderNotDecodable = 194,
    /// `cbz::TarEntryError::NoSuchEntry`: No entry with that index. A caller's bug rather than a file's.
    TarEntryErrorNoSuchEntry = 195,
    /// `cbz::TarEntryError::Sparse`: A sparse file (GNU type `S`, or PAX `GNU.sparse.*`).
    TarEntryErrorSparse = 196,
    /// `cbz::TarEntryError::MultiVolume`: A multi-volume continuation (GNU type `M`). The fragment that happens
    /// to be here is not the file.
    TarEntryErrorMultiVolume = 197,
    /// `cbz::TarEntryError::NotAFile`: An entry that holds no file data: a directory, a link, a device node,
    /// or a type flag this build does not know.
    TarEntryErrorNotAFile = 198,
    /// `cbz::TarEntryError::Truncated`: The archive ends before the entry's declared size.
    TarEntryErrorTruncated = 199,
    /// `cbz::TarError::NotATar`: The first header carries no `ustar` magic, or the file is shorter than
    /// one header block.
    TarErrorNotATar = 200,
    /// `cbz::TarError::TooManyEntries`: Past `Limits::max_entries`.
    TarErrorTooManyEntries = 201,
    /// `cbz::ZipEntryError::NoSuchEntry`: No entry with that index. A caller's bug rather than a file's.
    ZipEntryErrorNoSuchEntry = 202,
    /// `cbz::ZipEntryError::Encrypted`: General-purpose bit 0. ZipCrypto and the AES extensions are non-goals.
    ZipEntryErrorEncrypted = 203,
    /// `cbz::ZipEntryError::UnsupportedMethod`: A compression method other than stored or deflated, named — or method
    /// 14, 12 or 93 through `Archive::read`, which carries no decoder for
    /// any of them, and 12 or 93 through `Archive::read_with`, whose
    /// decoder is LZMA's alone.
    ZipEntryErrorUnsupportedMethod = 204,
    /// `cbz::ZipEntryError::LzmaHeader`: A method-14 entry whose APPNOTE 5.8.8 header is not one an LZMA
    /// decoder can start from: shorter than its nine bytes, a properties size
    /// other than five, or a `lc`/`lp`/`pb` byte outside the range the format
    /// can encode (or, from the decoder, one whose `lc + lp` is past 4).
    ZipEntryErrorLzmaHeader = 205,
    /// `cbz::ZipEntryError::NoChecksum`: The archive recorded no CRC for this entry that could be found, so
    /// there is nothing to check the bytes against and they are not handed
    /// back unchecked.
    ZipEntryErrorNoChecksum = 206,
    /// `cbz::ZipEntryError::LocalHeaderLost`: The local file header the directory pointed at is not there.
    ZipEntryErrorLocalHeaderLost = 207,
    /// `cbz::ZipEntryError::Truncated`: The entry's data runs past the end of the archive, or its deflate
    /// stream ended in the middle of a block.
    ZipEntryErrorTruncated = 208,
    /// `cbz::ZipEntryError::Corrupt`: The deflate stream was structurally invalid.
    ZipEntryErrorCorrupt = 209,
    /// `cbz::ZipEntryError::UnsupportedFeature`: A method-12 or method-93 stream asking for a feature of its own format
    /// that the decoder handed to `Archive::read_coded` refuses by name —
    /// see `MethodFeature`.
    ZipEntryErrorUnsupportedFeature = 210,
    /// `cbz::ZipEntryError::OversizedStream`: The stream had more to give than the entry's declared uncompressed
    /// size. The declaration is what bounded the decode, so the excess is
    /// evidence the declaration was a lie rather than a size to allocate for.
    ZipEntryErrorOversizedStream = 211,
    /// `cbz::ZipEntryError::SizeMismatch`: What came out is not the length that was declared.
    ZipEntryErrorSizeMismatch = 212,
    /// `cbz::ZipEntryError::ChecksumMismatch`: The CRC-32 of the data is not the one the archive recorded. **The
    /// entry is refused, not warned about**: this is the only check that is ever
    /// made of bytes that are passed through untouched.
    ZipEntryErrorChecksumMismatch = 213,
    /// `cbz::ZipEntryError::EntryTooLarge`: The entry's declared size is at or past `Limits::max_entry_bytes`, so
    /// it was refused before anything was inflated. Per-entry, and not the
    /// archive's total.
    ZipEntryErrorEntryTooLarge = 214,
    /// `cbz::ZipEntryError::ArchiveBudgetSpent`: `Limits::max_inflated_total` is spent. The archive's total, which a
    /// per-entry cap is not.
    ZipEntryErrorArchiveBudgetSpent = 215,
    /// `cbz::ZipError::NotAZip`: Not a ZIP at all: no end-of-central-directory record and no local file
    /// header anywhere in the bytes.
    ZipErrorNotAZip = 216,
    /// `cbz::ZipError::Damaged`: ZIP structure is present and nothing could be recovered from it.
    ZipErrorDamaged = 217,
    /// `cbz::ZipError::MultiDisk`: Spanned or multi-disk. A disk number other than zero refuses the
    /// archive rather than reading the fragment that happens to be here.
    ZipErrorMultiDisk = 218,
    /// `cbz::ZipError::Zip64OutOfBounds`: A Zip64 locator or record declares a size or offset the archive cannot
    /// contain, or one this platform's `usize` cannot hold.
    ZipErrorZip64OutOfBounds = 219,
    /// `cbz::ZipError::TooManyEntries`: More entries than `Limits::max_entries`. The archive is refused
    /// rather than truncated to the cap: a truncated entry list is a document
    /// with pages missing from the end and nothing saying so.
    ZipErrorTooManyEntries = 220,
    /// `epub::obfuscation::KeyDefect::NoIdentifier`: The package document has no unique identifier, so §4.4.3's key has no
    /// input at all.
    KeyDefectNoIdentifier = 221,
    /// `epub::obfuscation::KeyDefect::IdentifierIsNotAUuid`: The unique identifier is not a UUID, which Adobe's algorithm requires
    /// and OCF's does not.
    KeyDefectIdentifierIsNotAUuid = 222,
    /// `epub::ocf::PathDefect::Empty`: Nothing, or nothing left after resolution.
    PathDefectEmpty = 223,
    /// `epub::ocf::PathDefect::TooLong`: Past `MAX_OCF_PATH_LEN`.
    PathDefectTooLong = 224,
    /// `epub::ocf::PathDefect::Absolute`: A leading `/`. §4.2.3's paths are relative to the container root and a
    /// container has no absolute one.
    PathDefectAbsolute = 225,
    /// `epub::ocf::PathDefect::Scheme`: The first segment carries a `:`, which is how a scheme is spelled — an
    /// `http:` or a `data:` reference names something outside the container,
    /// and this engine performs no I/O of any kind.
    PathDefectScheme = 226,
    /// `epub::ocf::PathDefect::ClimbsOut`: A `..` that climbs above the container root.
    PathDefectClimbsOut = 227,
    /// `epub::ocf::PathDefect::EmptySegment`: An empty segment: `a//b`, or a trailing `/` naming a directory.
    PathDefectEmptySegment = 228,
    /// `epub::ocf::PathDefect::RestrictedCharacter`: One of §4.2.3's forbidden characters: `" * : < > ? \ |`, a C0 or C1
    /// control, `DEL`, a `.` as a name's last character, or a `/` that arrived
    /// by percent-escape and would otherwise become a separator after the fact.
    PathDefectRestrictedCharacter = 229,
    /// `epub::package::FallbackDefect::NoFallback`: The item is not a content document and names no `fallback`.
    FallbackDefectNoFallback = 230,
    /// `epub::package::FallbackDefect::Unresolved`: A `fallback` names an `id` the manifest does not hold.
    FallbackDefectUnresolved = 231,
    /// `epub::package::FallbackDefect::Cyclic`: The chain revisits an item it has already been through.
    FallbackDefectCyclic = 232,
    /// `epub::package::FallbackDefect::TooDeep`: The chain is longer than `MAX_EPUB_FALLBACK_DEPTH`.
    FallbackDefectTooDeep = 233,
    /// `xps::opc::PackageDefect::Missing`: No part of that name — or the name was truncated by the archive reader,
    /// which makes it a different name from the one the package holds.
    XpsOpcPackageDefectMissing = 234,
    /// `xps::opc::PackageDefect::Entry`: The archive refused the entry: encrypted, a checksum failure, a
    /// truncation, a method OPC 7.3.6 forbids anyway.
    XpsOpcPackageDefectEntry = 235,
    /// `xps::opc::PackageDefect::Unreadable`: The bytes are not the markup this part must hold.
    XpsOpcPackageDefectUnreadable = 236,
    /// `xps::opc::PackageProblem::Interleaved`: Pieces (7.2.4) that do not assemble into a part: a piece number missing
    /// or repeated, no `.last` piece or one that is not the highest, a number
    /// with a leading zero, a piece name that is not one, or a part stored
    /// both whole and in pieces. Refused rather than half-assembled, since the
    /// package does not determine the part's bytes. An interleaved package
    /// whose pieces **do** assemble is read — see the module's header.
    PackageProblemInterleaved = 237,
    /// `xps::opc::PackageProblem::InvalidPartName`: An item that is not a part name and is not the content-types item.
    PackageProblemInvalidPartName = 238,
    /// `xps::opc::PackageProblem::AmbiguousPartNames`: 6.2.2.3: two names equal under ASCII case folding, or one derivable from
    /// another. Refused rather than resolved to whichever came first, because
    /// "whichever came first" is directory order.
    PackageProblemAmbiguousPartNames = 239,
    /// `xps::opc::PackageProblem::TooManyParts`: More parts than the cap allows.
    PackageProblemTooManyParts = 240,
    /// `ArticleError::NoCatalog`: The document has no catalog to list them.
    ArticleErrorNoCatalog = 241,
    /// `ArticleError::NoBeads`: A thread with no bead, and Table 160 has each name its first.
    ArticleErrorNoBeads = 242,
    /// `ArticleError::NoSuchPage`: A bead on a page that the document does not have.
    ArticleErrorNoSuchPage = 243,
    /// `ArticleError::NoArea`: A bead whose rectangle has no area, or a side that is no number.
    ArticleErrorNoArea = 244,
    /// `AttachError::NoCatalog`: The trailer has no `/Root` naming a catalog.
    AttachErrorNoCatalog = 245,
    /// `AttachError::NameTaken`: A file is already filed under this name. Two entries under one key is
    /// a tree a reader resolves by whichever it reaches first, so which file
    /// the caller meant is theirs to decide.
    AttachErrorNameTaken = 246,
    /// `AttachError::NotAttached`: No file is filed under this name.
    AttachErrorNotAttached = 247,
    /// `AttachError::NameShared`: The document has more than one file filed under this name, and which of them is
    /// meant is not to be told by it.
    AttachErrorNameShared = 248,
    /// `AttachError::Unreadable`: What is filed under this name has no bytes to read: the specification of a file that
    /// is not in the document, or a stream that is missing or that this build cannot
    /// decode.
    AttachErrorUnreadable = 249,
    /// `AttachError::MimeType`: The MIME type is empty or carries a byte a name should not: a space,
    /// a control character or anything outside ASCII.
    AttachErrorMimeType = 250,
    /// `AttachError::Date`: A date with a field out of range (7.9.4): a year outside 0 to 9999, a
    /// month outside 1 to 12, and so on.
    AttachErrorDate = 251,
    /// `AttachError::Tree`: The tree writer refused the entries: more than a reader walks, or a tree
    /// in the document that goes on past what is read of it.
    AttachErrorTree = 252,
    /// `CompareError::Unreadable`: One of them cannot be read: it is encrypted, and no password has opened
    /// it or no handler of this build does.
    CompareErrorUnreadable = 253,
    /// `JournalError::NotKept`: The editor keeps no journal (`DocumentEditor::keep_journal`).
    JournalErrorNotKept = 254,
    /// `JournalError::Unfinished`: An operation has begun and not ended.
    JournalErrorUnfinished = 255,
    /// `JournalError::OtherBytes`: The journal is not one of these bytes. To write: they are neither what the editor's
    /// document was opened from nor an update of it. To read: they are not the ones the
    /// journal was written for.
    JournalErrorOtherBytes = 256,
    /// `JournalError::WouldDecrypt`: It would write what came out of an encrypted document in the clear, beside a
    /// document that is not encrypted, or was not opened with its password.
    JournalErrorWouldDecrypt = 257,
    /// `JournalError::Locked`: It is encrypted, and the document has not been opened with its password; or it was
    /// written of a document that had not been, and this one is.
    JournalErrorLocked = 258,
    /// `JournalError::NotAJournal`: It is no journal.
    JournalErrorNotAJournal = 259,
    /// `JournalError::Version`: It is one of another version, this one.
    JournalErrorVersion = 260,
    /// `JournalError::Damaged`: It is not whole, or not as it was written.
    JournalErrorDamaged = 261,
    /// `JournalError::TooLarge`: It holds more than is read of one: an object larger than one of a document may be,
    /// or more objects than `limits::MAX_JOURNAL_STRUCTURE` lets it come to.
    JournalErrorTooLarge = 262,
    /// `JournalError::SourceUnavailable`: The bytes of the document, which is streamed, cannot all be had from its source.
    JournalErrorSourceUnavailable = 263,
    /// `MergeRefusal`: Which document was not put in, and why. None was.
    MergeRefusal = 264,
    /// `RepairError::Locked`: It is encrypted and no password has opened it: what its object streams hold
    /// cannot be found.
    RepairErrorLocked = 265,
    /// `RepairError::NoObjects`: Not one object is found in it.
    RepairErrorNoObjects = 266,
    /// `RepairError::SourceUnavailable`: The bytes of a streamed document cannot all be fetched.
    RepairErrorSourceUnavailable = 267,
    /// `SampleRefusal::NotAnImage`: The reference reaches no stream of `/Subtype /Image`.
    SampleRefusalNotAnImage = 268,
    /// `SampleRefusal::Geometry`: The dictionary states no positive 32-bit `/Width` and `/Height`, none
    /// of the five depths 8.9.5.1 allows for an image no codec coded, or a
    /// side past the 65 536 a fax and a JBIG2 image are read to; or, for a
    /// page's thumbnail, more pixels than a page is rendered in.
    SampleRefusalGeometry = 269,
    /// `SampleRefusal::External`: The stream's bytes are in another file (7.3.8.2), which a save takes in
    /// where it is asked to (`crate::write::SaveOptions::external`).
    SampleRefusalExternal = 270,
    /// `SampleRefusal::Filter`: The stream goes through a filter that gives no samples here: `Crypt`,
    /// a name this build does not know, an image codec another filter
    /// follows, or one past the most that are read of a stream's.
    SampleRefusalFilter = 271,
    /// `SampleRefusal::Codec`: The image codec's own decoder refused the stream.
    SampleRefusalCodec = 272,
    /// `SampleRefusal::Samples`: The filters failed, or gave fewer samples than the geometry asks for.
    SampleRefusalSamples = 273,
    /// `SampleRefusal::ColorSpace`: No colour space the samples can be read in: a `/ColorSpace` whose
    /// components cannot be counted, or none at all where the samples do not
    /// say what they are.
    SampleRefusalColorSpace = 274,
    /// `SampleRefusal::Components`: The `/ColorSpace` has another number of components than the codec's
    /// samples.
    SampleRefusalComponents = 275,
    /// `SampleRefusal::Stencil`: A stencil mask (8.9.6.2) stored as a JPEG, which has no one bit a
    /// pixel, or as a JPEG 2000 image, which is read for its colour alone.
    SampleRefusalStencil = 276,
    /// `SampleRefusal::CodestreamColour`: A JPEG 2000 image with no `/ColorSpace` over it, whose own colour
    /// specification (7.4.9) is one no device space is.
    SampleRefusalCodestreamColour = 277,
    /// `SourceMiss`: A range a source could not supply.
    SourceMissError = 278,
    /// `SpawnError::NoSuchTemplate`: The document has no template of this name.
    SpawnErrorNoSuchTemplate = 279,
    /// `SpawnError::PastTheEnd`: The page would stand past the end of the document.
    SpawnErrorPastTheEnd = 280,
    /// `SpawnError::NameTaken`: The page's fields would be under one that is a field to fill in, which can have
    /// none under it (12.7.3.2).
    SpawnErrorNameTaken = 281,
    /// `annotate::AnnotateError::NoPage`: The document has no such page.
    AnnotateErrorNoPage = 282,
    /// `annotate::AnnotateError::NoAnnotation`: What is to be changed is no annotation: a reference to nothing, or to something
    /// without a `/Subtype`, which 12.5.2 requires of one.
    AnnotateErrorNoAnnotation = 283,
    /// `annotate::AnnotateError::Incomplete`: What was given was itself read incompletely (`Annotation::incomplete`), so
    /// writing it would leave out what the reader did.
    AnnotateErrorIncomplete = 284,
    /// `annotate::AnnotateError::Payload`: `Annotation::payload` is not that of `Annotation::kind`: the entries of
    /// another subtype.
    AnnotateErrorPayload = 285,
    /// `annotate::AnnotateError::Invalid`: An entry's value is one its table does not allow.
    AnnotateErrorInvalid = 286,
    /// `bookmarks::ImportError`: Why a text is no outline (`import`).
    BookmarksImportError = 287,
    /// `geo::GeoError::NoMap`: The viewport has no map: no measure, or one of another kind.
    GeoErrorNoMap = 288,
    /// `geo::GeoError::Scene`: The map is a scene's, whose positions are points of its own space.
    GeoErrorScene = 289,
    /// `geo::GeoError::NoArea`: The box has no area, or a corner that is not finite.
    GeoErrorNoArea = 290,
    /// `geo::GeoError::Unregistered`: The places the map states do not say where it lies: fewer than three
    /// positions have one, or those that have are all on one line, or the
    /// map's own projection does not hold them.
    GeoErrorUnregistered = 291,
    /// `geo::GeoError::NoSystem`: The map does not say which coordinate system it is in.
    GeoErrorNoSystem = 292,
    /// `geo::GeoError::Code`: The map states its coordinate system by this code of the EPSG registry
    /// alone, and no copy of the registry is carried.
    GeoErrorCode = 293,
    /// `geo::GeoError::Definition`: The text that defines the map's coordinate system is not understood:
    /// what stopped it, in words.
    GeoErrorDefinition = 294,
    /// `geo::GeoError::Geographic`: The map is in a geographic system, which has no eastings and northings.
    GeoErrorGeographic = 295,
    /// `geo::GeoError::OffTheMap`: The point shows no place, or the place is shown at no point: it is past
    /// a pole, or where the map's projection holds nothing.
    GeoErrorOffTheMap = 296,
    /// `geo::GeoError::NoTransformation`: The definition does not say how its datum lies about WGS 84.
    GeoErrorNoTransformation = 297,
    /// `geometry::GeometryError::NoPage`: A page was named that the document does not have.
    GeometryErrorNoPage = 298,
    /// `geometry::GeometryError::Setting`: A setting, which this names, is no number, or not one a page can be
    /// changed by.
    GeometryErrorSetting = 299,
    /// `geometry::GeometryError::NoRoom`: The box would have no room on a page, or nothing would be left of one.
    GeometryErrorNoRoom = 300,
    /// `geometry::GeometryError::Unreadable`: The document as the editor has it could not be read.
    GeometryErrorUnreadable = 301,
    /// `geometry::GeometryError::Page`: What a page is could not be written.
    GeometryErrorPage = 302,
    /// `impose::ImposeError::NoPage`: The document has no page at a place that was given.
    ImposeErrorNoPage = 303,
    /// `impose::ImposeError::Empty`: A page shows nothing: its crop box has no area.
    ImposeErrorEmpty = 304,
    /// `impose::ImposeError::Setting`: A setting, which this names, is no number, or not one a sheet can be
    /// laid out or drawn with.
    ImposeErrorSetting = 305,
    /// `impose::ImposeError::NoRoom`: What stays blank of a sheet leaves no room for a page.
    ImposeErrorNoRoom = 306,
    /// `impose::ImposeError::TooMany`: There would be more sheets than a document can have pages.
    ImposeErrorTooMany = 307,
    /// `impose::ImposeError::NoSheets`: There are no sheets to draw.
    ImposeErrorNoSheets = 308,
    /// `impose::ImposeError::Unreadable`: The new document could not be read, or something of the pages has not arrived
    /// (`OpenError::SourceUnavailable`).
    ImposeErrorUnreadable = 309,
    /// `measure::CaptionError::NotADimension`: The annotation is no dimension (`Annotation::is_dimension`).
    CaptionErrorNotADimension = 310,
    /// `measure::CaptionError::Unmeasured`: Nothing says what it measures.
    CaptionErrorUnmeasured = 311,
    /// `measure::CaptionError::Annotate`: The annotation cannot be written with it.
    CaptionErrorAnnotate = 312,
    /// `measure::MeasureError::NoPage`: The document has no such page.
    MeasureErrorNoPage = 313,
    /// `measure::MeasureError::NoViewport`: `Page::viewports` lists no viewport at that place.
    MeasureErrorNoViewport = 314,
    /// `measure::MeasureError::NoObject`: The reference names neither a dictionary nor a stream, or a stream
    /// whose data cannot be read.
    MeasureErrorNoObject = 315,
    /// `measure::MeasureError::Incomplete`: What was given was itself read incompletely (`Viewport::incomplete`,
    /// `Measured::incomplete`), so writing it would take away what the
    /// reader left out. A caller that means to does so by clearing the flag.
    MeasureErrorIncomplete = 316,
    /// `measure::MeasureError::Invalid`: An entry's value is one its table does not allow.
    MeasureErrorInvalid = 317,
    /// `measure::Unmeasured::NoMeasure`: Nothing says what a length there stands for: no viewport holds the first point,
    /// or the one that does has no measure.
    UnmeasuredNoMeasure = 318,
    /// `measure::Unmeasured::NotAScaleDrawing`: The measure is not a scale drawing's but of this `/Subtype`: `GEO` for a map.
    UnmeasuredNotAScaleDrawing = 319,
    /// `measure::Unmeasured::NoFormats`: The measure has no number formats at this entry of Table 262, `D` for a
    /// distance, or has something there that converts nothing.
    UnmeasuredNoFormats = 320,
    /// `measure::Unmeasured::AxesDiffer`: The measure's axes have factors of their own and no `/CYX`, so nothing says what
    /// a length along one is in the other's unit: time against temperature, say.
    UnmeasuredAxesDiffer = 321,
    /// `measure::Unmeasured::NothingThere`: There is nothing of the kind to measure: an annotation of another subtype than
    /// `Line`, `PolyLine`, `Polygon`, `Square` and `Circle`, or one of those without its
    /// points; the area of a line; too few points.
    UnmeasuredNothingThere = 322,
    /// `measure::Unmeasured::NoNumber`: It is no number: the slope of a line along `y`, or more than a number can say.
    UnmeasuredNoNumber = 323,
    /// `measure::Unmeasured::TooLong`: What would write it is longer than any text of a measurement.
    UnmeasuredTooLong = 324,
    /// `measure::Unmeasured::Incomplete`: The measure, or what is measured, was read incompletely
    /// (`Viewport::incomplete`, `Annotation::incomplete`).
    UnmeasuredIncomplete = 325,
    /// `overlay::OverlayError::Pages`: A list of the `PageMap` says no pages its document has.
    OverlayErrorPages = 326,
    /// `overlay::OverlayError::Setting`: A setting is no number a page can be laid with, or outside what it may
    /// be: which one.
    OverlayErrorSetting = 327,
    /// `overlay::OverlayError::Refused`: The document claims to be PDF/A, and what was to be laid on it is not
    /// allowed in one: each reason.
    OverlayErrorRefused = 328,
    /// `overlay::OverlayError::Unreadable`: The document as the editor has it could not be read, or something of either that a
    /// page is laid with has not arrived (`OpenError::SourceUnavailable`).
    OverlayErrorUnreadable = 329,
    /// `overlay::OverlayError::Page`: A page could not be drawn on, or one that was to be laid not be read.
    OverlayErrorPage = 330,
    /// `page_objects::EditError::OtherDocument`: The page was read from an editor of another document.
    EditErrorOtherDocument = 331,
    /// `page_objects::EditError::PageGone`: The editor no longer has the page.
    EditErrorPageGone = 332,
    /// `page_objects::EditError::Stale`: The page's content has changed since it was read, or that of a form it or
    /// what is to be drawn on it draws: read it again.
    EditErrorStale = 333,
    /// `page_objects::EditError::TooLarge`: The edits would write more into one stream than the 64 MiB one splice
    /// may (`tinker_pdf_content::splice::MAX_REPLACED_BYTES`), or as much into
    /// copies of forms, one for each thing the placements of a form come to but
    /// the first: a list for each few of them writes less at once.
    EditErrorTooLarge = 334,
    /// `page_objects::EditError::NoSuchObject`: The page draws no such object.
    EditErrorNoSuchObject = 335,
    /// `page_objects::EditError::NoSuchParagraph`: The page has no such paragraph.
    EditErrorNoSuchParagraph = 336,
    /// `page_objects::EditError::NotOneParagraph`: A text is to name the one paragraph of the page that holds it
    /// (`WhichParagraph::Holding`), and none does or more than one.
    EditErrorNotOneParagraph = 337,
    /// `page_objects::EditError::Overflow`: There is no room for the text in the paragraph's own box, nor in the area given
    /// for more of it (`ParagraphEdit::area`).
    EditErrorOverflow = 338,
    /// `page_objects::EditError::Removed`: An edit names an object an edit before it in the list removed, or one
    /// drawn by a form that was.
    EditErrorRemoved = 339,
    /// `page_objects::EditError::AnotherStream`: An object is to be moved to a place in another stream than it is drawn by,
    /// out of its form or into one: a copy drawn there and the object removed do
    /// that.
    EditErrorAnotherStream = 340,
    /// `page_objects::EditError::Entangled`: The object cannot be taken apart from what is drawn around it, its
    /// content written as 8.2 does not admit: another object's operators stand
    /// inside its path, or what follows takes from it the point its own path
    /// begins at, or a clip it left waiting. Of a form, what is drawn inside it
    /// cannot be changed there: it is drawn inside a path, or it or a form it is
    /// drawn with draws itself again (8.10.1), which a copy would not.
    EditErrorEntangled = 341,
    /// `page_objects::EditError::ClippingText`: The run cannot be drawn so but in a text object of its own, and the one
    /// it stands in clips by all its outlines together (9.3.6), so that ending
    /// it for the run would clip what follows by less.
    EditErrorClippingText = 342,
    /// `page_objects::EditError::SplitsSequence`: The run cannot be drawn so but in a text object of its own, and it stands
    /// in a marked-content sequence opened inside the one it is in, which 14.6.1
    /// has end before the text object does.
    EditErrorSplitsSequence = 343,
    /// `page_objects::EditError::Singular`: The object is drawn under a matrix that cannot be undone, or is asked to
    /// be drawn under one that draws nothing.
    EditErrorSingular = 344,
    /// `page_objects::EditError::NotText`: The object shows no text, which an edit of a run's text or font asks it
    /// to.
    EditErrorNotText = 345,
    /// `page_objects::EditError::NoCode`: The font has no code that stands for a character of the text.
    EditErrorNoCode = 346,
    /// `page_objects::EditError::NoGlyph`: The font's own program has no glyph for a character of the text: its
    /// face never had one, or a subset left it out.
    EditErrorNoGlyph = 347,
    /// `page_objects::EditError::NoText`: The run shows a glyph nothing says the text of, so that what it says
    /// cannot be shown in another font.
    EditErrorNoText = 348,
    /// `page_objects::EditError::PartlyRead`: The run is written with more operands than the interpreter reads of one
    /// operator, so that all it shows is not known to show again.
    EditErrorPartlyRead = 349,
    /// `page_objects::EditError::BadNumber`: A number asked for is not one its operator admits: one that is not
    /// finite, or a dash below zero or of nothing but zeros.
    EditErrorBadNumber = 350,
    /// `page_objects::EditError::BadColor`: A colour asked for gives its space another number of components than the
    /// space has.
    EditErrorBadColor = 351,
    /// `page_objects::EditError::NoSuchResource`: An edit names a resource the object's stream does not have.
    EditErrorNoSuchResource = 352,
    /// `page_objects::EditError::NoSuchLayer`: What an object is to be put in is no layer of the document: neither a group that it lists
    /// as one nor what several of them decide about (8.11.2).
    EditErrorNoSuchLayer = 353,
    /// `page_objects::EditError::TooDeep`: The object is drawn where as many graphics states are saved as the
    /// interpreter holds, 64, so that no `q` can be opened round it; or what is to
    /// be drawn there draws forms one inside another past the depth it goes to
    /// (`tinker_pdf_content::MAX_FORM_DEPTH`).
    EditErrorTooDeep = 354,
    /// `page_objects::EditError::Clipped`: The place is under a clip that what is to be drawn there is not, and no
    /// operator draws outside it (8.5.4): one that is no shape of three or four
    /// straight sides holding the page, or all that the object paints.
    EditErrorClipped = 355,
    /// `page_objects::EditError::CutByClip`: What the run shows of a paragraph is to stand where a clip the run is drawn
    /// under would cut it, and no operator draws outside of one (8.5.4).
    EditErrorCutByClip = 356,
    /// `page_objects::EditError::Hidden`: The place is inside a hidden layer (8.11) that what is to be drawn there
    /// is not in, and would never show.
    EditErrorHidden = 357,
    /// `page_objects::EditError::SharedSequence`: The object shares a marked-content sequence with others that do not go
    /// with it, and the sequence says which one it is or what it all stands for
    /// — an `/MCID` (14.7.4.2), an `/ActualText`, an `/Alt` or an `/E` — so that
    /// it can be neither written twice nor parted.
    EditErrorSharedSequence = 358,
    /// `page_objects::EditError::NotWhole`: The operators to be drawn do not read as whole objects: an operator
    /// stands where 8.2 does not admit it or has other operands than Annex A
    /// gives it, something is opened and not closed, or closed and not opened,
    /// or nothing is drawn.
    EditErrorNotWhole = 359,
    /// `page_objects::EditError::TiedToPlace`: The object was drawn by something the place does not have and no operator
    /// gives it there.
    EditErrorTiedToPlace = 360,
    /// `page_objects::ReadError::NoSuchPage`: The document has no such page.
    ReadErrorNoSuchPage = 361,
    /// `page_objects::ReadError::Unreadable`: The editor's document could not be read back with its edits.
    ReadErrorUnreadable = 362,
    /// `page_ranges::PageRangeError`: Why a list of pages could not be read, or is not one for a document.
    PageRangeError = 363,
    /// `page_ranges::UnevenSides`: Sides that are not the two of one stack: there is neither a back to every
    /// front nor one to every front but the last.
    UnevenSides = 364,
    /// `portfolio::PortfolioError::NoCatalog`: The trailer has no `/Root` naming a catalog.
    PortfolioErrorNoCatalog = 365,
    /// `portfolio::PortfolioError::File`: The file that is asked for is not one of the document's, or its files cannot be
    /// written anew.
    PortfolioErrorFile = 366,
    /// `portfolio::PortfolioError::FieldKey`: A field has no key, or one that another has or that the document needs for itself
    /// (`Type`).
    PortfolioErrorFieldKey = 367,
    /// `portfolio::PortfolioError::NoSuchField`: What is sorted by, or listed of a file or a folder, is under a field that the
    /// portfolio does not have.
    PortfolioErrorNoSuchField = 368,
    /// `portfolio::PortfolioError::WrongKind`: What is listed under the field of this key is not of its kind: a text, a date or a
    /// finite number where it lists that, and nothing where it lists what is known of the
    /// file itself.
    PortfolioErrorWrongKind = 369,
    /// `portfolio::PortfolioError::NoNavigator`: The files are to be shown by a navigator of the document's own, and it has none.
    PortfolioErrorNoNavigator = 370,
    /// `portfolio::PortfolioError::NoSuchFolder`: No folder has this number.
    PortfolioErrorNoSuchFolder = 371,
    /// `portfolio::PortfolioError::FolderNumber`: Two folders have this number.
    PortfolioErrorFolderNumber = 372,
    /// `portfolio::PortfolioError::FolderName`: A folder's name is none that a file can have: nothing, more than 255 characters, a
    /// control character or one of `/ \ : * ? " < > |` in it, or a full stop at its end.
    PortfolioErrorFolderName = 373,
    /// `portfolio::PortfolioError::FolderTwice`: Two folders that are in one folder have this name, whether its letters are capitals
    /// or not.
    PortfolioErrorFolderTwice = 374,
    /// `portfolio::PortfolioError::FolderInUse`: The folder of this number is not among those the portfolio is to have, and this file
    /// is in it.
    PortfolioErrorFolderInUse = 375,
    /// `portfolio::PortfolioError::TooManyFolders`: More folders than are read of a document, or one that is further down than is read.
    PortfolioErrorTooManyFolders = 376,
    /// `portfolio::PortfolioError::Date`: A date with a part out of range (7.9.4).
    PortfolioErrorDate = 377,
    /// `split::SplitError::Setting`: No document can be split by the setting named.
    SplitErrorSetting = 378,
    /// `split::SplitError::NoItems`: The document has no outline, or none of its items goes to a page.
    SplitErrorNoItems = 379,
    /// `split::SplitError::Empty`: The piece has no pages.
    SplitErrorEmpty = 380,
    /// `split::SplitError::NoPage`: The document has no such page.
    SplitErrorNoPage = 381,
    /// `three_d::ArtworkError::NoStream`: The annotation names no stream.
    ArtworkErrorNoStream = 382,
    /// `three_d::ArtworkError::Unreadable`: The stream's data cannot be read.
    ArtworkErrorUnreadable = 383,
    /// `three_d::ArtworkError::Format`: It is in a format that is not read here.
    ArtworkErrorFormat = 384,
    /// `three_d::ArtworkError::Scene`: Its bytes are not what they should be.
    ArtworkErrorScene = 385,
    /// `three_d::scene::Refused::CutOff`: Its data breaks off.
    RefusedCutOff = 386,
    /// `three_d::scene::Refused::Broken`: Its data contradicts itself or points outside its own lists.
    RefusedBroken = 387,
    /// `three_d::scene::Refused::TooLarge`: It holds more than its `Budget` has left, which is
    /// `MAX_DECODED_BYTES` at the most.
    RefusedTooLarge = 388,
    /// `three_d::scene::Refused::TooLong`: It takes more steps than its `Budget` has left, which
    /// is `MAX_DECODE_STEPS` at the most, or a
    /// picture more samples, which is
    /// `MAX_DRAWN_SAMPLES`.
    RefusedTooLong = 389,
    /// `three_d::scene::Refused::Elsewhere`: It is in another file, which is not opened.
    RefusedElsewhere = 390,
    /// `three_d::scene::Refused::Undecoded`: It is in a format that nothing here decodes. See
    /// `Scene::with_decoder`.
    RefusedUndecoded = 391,
    /// `three_d::scene::SceneError::NoHeader`: They do not begin with the header of a U3D file (ECMA-363 9.4.1).
    SceneErrorNoHeader = 392,
    /// `thumbnails::ThumbnailError::NoSuchPage`: A page was asked for that the document does not have.
    ThumbnailErrorNoSuchPage = 393,
    /// `thumbnails::ThumbnailError::Unreadable`: The document as it is edited does not open.
    ThumbnailErrorUnreadable = 394,
    /// `AddFieldError::NameMalformed`: The name is empty, or one of its partial names is — a leading,
    /// trailing or doubled period (12.7.3.2).
    AddFieldErrorNameMalformed = 395,
    /// `AddFieldError::NameTaken`: A field of that fully qualified name exists already, or a group of
    /// them; two fields answering to one name are one field a filler cannot
    /// address.
    AddFieldErrorNameTaken = 396,
    /// `AddFieldError::AncestorIsTerminal`: A field on the way down the name is a terminal field, which has
    /// widgets rather than kids (12.7.3.1).
    AddFieldErrorAncestorIsTerminal = 397,
    /// `AddFieldError::NoSuchPage`: There is no page at that index.
    AddFieldErrorNoSuchPage = 398,
    /// `AddFieldError::RectUnusable`: A rectangle with no area, or with a coordinate that is not a number:
    /// 12.5.2 Table 164 requires a real box to draw in.
    AddFieldErrorRectUnusable = 399,
    /// `AddFieldError::ExportUnusable`: A button's export value is empty, is `Off`, repeats another button's,
    /// or cannot be a name (7.3.5: no NUL byte, and Annex C's 127 bytes).
    AddFieldErrorExportUnusable = 400,
    /// `AddFieldError::NoButtons`: A radio group with no buttons.
    AddFieldErrorNoButtons = 401,
    /// `AddFieldError::ValueRefused`: An initial value the field would refuse from a user: longer than
    /// `/MaxLen`, not among a list's options, or not one of the radio
    /// group's export values.
    AddFieldErrorValueRefused = 402,
    /// `AddFieldError::SelectionUnusable`: An option that is to start selected or be shown first and that a list box
    /// does not have, or several to start selected in one that takes one.
    AddFieldErrorSelectionUnusable = 403,
    /// `AddFieldError::FlagsContradictKind`: Flags that contradict the kind: one of the four bits the kind decides,
    /// Edit on a list box, or Comb on a text field that has no greatest length or
    /// is multiline, a password or a file's name (12.7.4.3 Table 228).
    AddFieldErrorFlagsContradictKind = 404,
    /// `AddFieldError::FontSizeUnusable`: A font size that is negative or not a number.
    AddFieldErrorFontSizeUnusable = 405,
    /// `AddFieldError::ColourUnusable`: A colour that is not one, three or four numbers from zero to one.
    AddFieldErrorColourUnusable = 406,
    /// `AddFieldError::BorderUnusable`: A border with a width that is negative or not a number, or with dashes
    /// that are none, or negative, or all of no length (8.4.3.6).
    AddFieldErrorBorderUnusable = 407,
    /// `AddFieldError::RotationUnusable`: A look that is turned by what is not 0, 90, 180 or 270 degrees
    /// (12.5.6.19 Table 189).
    AddFieldErrorRotationUnusable = 408,
    /// `AddFieldError::IconUnusable`: A push button's icon that is no form XObject with a box of some size,
    /// and no image XObject.
    AddFieldErrorIconUnusable = 409,
    /// `AddFieldError::NoCatalog`: The document has no catalog to hang a form on.
    AddFieldErrorNoCatalog = 410,
    /// `AddFieldRejection`: Which of several fields was refused, and why (`DocumentEditor::add_fields`).
    AddFieldRejection = 411,
    /// `AppendError::NotThisDocument`: The editor edits another document than the one handed in: an
    /// update's offsets count from its own document's start, and its trailer
    /// chains to that document's last section, so read after another
    /// document's bytes it names nothing that is there. "The same" is the
    /// same object layer — `Document::editor`, or a `DocumentEditor` over
    /// `Document::cos`'s own handle — and not equal bytes opened again.
    AppendErrorNotThisDocument = 412,
    /// `AppendError::Reopen`: The document and its update did not reopen: only a reopen that opens
    /// the whole document again can fail, as `crate::Document::open` fails,
    /// and a streamed document whose bytes cannot all be fetched for it is
    /// `crate::OpenError::SourceUnavailable`, naming the range.
    AppendErrorReopen = 413,
    /// `CjkFontError::Name`: The font's name is empty.
    CjkFontErrorName = 414,
    /// `CjkFontError::Collection`: The registry and ordering are of no collection a predefined CMap of
    /// Unicode codes is over: Adobe's GB1, CNS1, Japan1 and Korea1 (9.7.5.2
    /// Table 118).
    CjkFontErrorCollection = 415,
    /// `CjkFontError::Supplement`: No supplement is given, or one the collection does not have.
    CjkFontErrorSupplement = 416,
    /// `CjkFontError::NoTables`: This build carries no CMap tables (the font crate's `cmap-predefined`
    /// feature is off), so it cannot tell which glyph a character has.
    CjkFontErrorNoTables = 417,
    /// `FillError::NoSuchField`: No field carries that fully qualified name (12.7.3.2).
    FillErrorNoSuchField = 418,
    /// `FillError::ValueRefused`: The field will not take this value: it is read-only (Table 227), the
    /// value is longer than `/MaxLen`, or a non-editable list does not offer
    /// it. Refusing beats truncating, which hides a data error inside a file
    /// that then looks correctly filled.
    FillErrorValueRefused = 419,
    /// `FillError::FieldUnreadable`: The field's own object is not a dictionary, so there is nowhere to put
    /// `/V`.
    FillErrorFieldUnreadable = 420,
    /// `FillRejection`: Which field refused, and why (ruling 10: a warning names its object).
    FillRejection = 421,
    /// `HtmlBoxError::Setting`: A setting is no number a box can be laid out or drawn with, is outside what it
    /// may be, or, for `layer`, is no layer of the document's: which one.
    HtmlBoxErrorSetting = 422,
    /// `HtmlBoxError::Html`: The markup or its stylesheet was refused.
    HtmlBoxErrorHtml = 423,
    /// `HtmlBoxError::Refused`: The document claims to be PDF/A, and what was to be put on its pages is not
    /// allowed in one: each reason.
    HtmlBoxErrorRefused = 424,
    /// `HtmlBoxError::Claim`: The document claims to keep to a standard that does not allow this on its
    /// pages: a link that the document's structure says nothing of.
    HtmlBoxErrorClaim = 425,
    /// `HtmlBoxError::Unreadable`: The document as the editor has it could not be read.
    HtmlBoxErrorUnreadable = 426,
    /// `HtmlBoxError::Page`: A page is not there, or could not be drawn on.
    HtmlBoxErrorPage = 427,
    /// `HtmlError::StyleRefused`: The cascade refused the document: one of `tinker-pdf-css`'s caps —
    /// elements, rules, declarations, selector matches, a sheet's length — was
    /// spent, by the markup and its own sheets or by the stylesheet the caller
    /// handed over, which is never dropped silently.
    HtmlErrorStyleRefused = 428,
    /// `HtmlError::LayoutRefused`: Layout or fragmentation refused it: one of `tinker-pdf-layout`'s caps
    /// was spent.
    HtmlErrorLayoutRefused = 429,
    /// `HtmlTreeError::NoSuchNode`: The tree has no such node: it is another tree's.
    HtmlTreeErrorNoSuchNode = 430,
    /// `HtmlTreeError::NotAnElement`: Only an element has an attribute, or something in it, and the node is a text.
    HtmlTreeErrorNotAnElement = 431,
    /// `HtmlTreeError::InsideItself`: An element is not put inside itself, or inside something that is in it.
    HtmlTreeErrorInsideItself = 432,
    /// `HtmlTreeError::NoParent`: Nothing can be put beside a node that is in no element: the document element,
    /// or one that is in no place.
    HtmlTreeErrorNoParent = 433,
    /// `HtmlTreeError::Name`: No markup can spell the name of the element, or of the attribute.
    HtmlTreeErrorName = 434,
    /// `HtmlTreeError::Selector`: The selector is not one of CSS's, or is of a kind that is not read here.
    HtmlTreeErrorSelector = 435,
    /// `HtmlTreeError::TooManyMatches`: Trying the selector on every element takes more than
    /// `tinker_pdf_css::limits::MAX_SELECTOR_MATCHES` comparisons.
    HtmlTreeErrorTooManyMatches = 436,
    /// `PageLabelError::NoCatalog`: The trailer has no `/Root` naming a catalog to hang the tree on.
    PageLabelErrorNoCatalog = 437,
    /// `PageLabelError::NoFirstPage`: No range starts at page 0. 12.4.2: "the tree shall include a value for
    /// page index 0", because a page before the first range has no label and
    /// a reader shows it as nothing at all.
    PageLabelErrorNoFirstPage = 438,
    /// `PageLabelError::PastLastPage`: A range starts at a page the document does not have.
    PageLabelErrorPastLastPage = 439,
    /// `PageLabelError::StartBelowOne`: A range numbers from 0 (Table 159: `/St` shall be at least 1).
    PageLabelErrorStartBelowOne = 440,
    /// `PageLabelError::Tree`: The tree writer refused the ranges: two starting at one page, or more
    /// than a reader walks.
    PageLabelErrorTree = 441,
    /// `SaveRefusal::WouldDecrypt`: The save would write an encrypted document's plaintext — or what was
    /// copied in from one — with no encryption, without being asked to
    /// decrypt.
    SaveRefusalWouldDecrypt = 442,
    /// `SaveRefusal::OwnerAuthorityNeeded`: The save would replace or remove the encryption of a document opened
    /// with the user's authority, from whom the owner withholds permissions:
    /// `permissions` is what the user holds, and `SaveRefusal::withheld`
    /// names the rest.
    SaveRefusalOwnerAuthorityNeeded = 443,
    /// `SaveRefusal::NotEncrypted`: `DocumentEditor::check_decrypt` on a document that is not
    /// encrypted.
    SaveRefusalNotEncrypted = 444,
    /// `content_filter::FilterError::NoSuchPage`: The document has no such page.
    ContentFilterFilterErrorNoSuchPage = 445,
    /// `content_filter::FilterError::NoSuchStream`: The document has no stream there that decodes.
    ContentFilterFilterErrorNoSuchStream = 446,
    /// `content_filter::FilterError::Unreadable`: The editor's document could not be read back with its edits, which a
    /// filter that asks for the graphics state needs.
    ContentFilterFilterErrorUnreadable = 447,
    /// `content_filter::FilterError::TooLarge`: The filter writes more than 64 MiB beyond what it takes the place of
    /// (`tinker_pdf_content::splice::MAX_REPLACED_BYTES`), or more than
    /// `MAX_DRAWN_BYTES` with what the `Pass` wrote before. Or a rewriting of the whole
    /// document would have more than that to copy before it begins, or more than as much
    /// again for what stays as it was to draw what it drew.
    ContentFilterFilterErrorTooLarge = 448,
    /// `content_filter::FilterError::TooMany`: The filter changes one stream in more places than are told apart
    /// (`tinker_pdf_content::filter::MAX_PLACES`).
    ContentFilterFilterErrorTooMany = 449,
    /// `content_filter::FilterError::NoArea`: What is to be kept of the pages, or taken out of them, has no area.
    ContentFilterFilterErrorNoArea = 450,
    /// `form_actions::SubmitError::NoUrl`: The action does not say where to.
    SubmitErrorNoUrl = 451,
    /// `form_actions::SubmitError::FileUnread`: A field is for a file, and the contents of the one it names are not to be had of
    /// `Sender::read`.
    SubmitErrorFileUnread = 452,
    /// `form_actions::SubmitError::Data`: The data cannot be written in the format that is asked for, there are more of them than
    /// `MAX_FORM_DATA_BYTES`, or no password has opened the document that has them.
    SubmitErrorData = 453,
    /// `form_actions::SubmitError::DocumentUnread`: The document goes along, and its bytes are not all to be had.
    SubmitErrorDocumentUnread = 454,
    /// `form_actions::SubmitError::Save`: The document goes along, and may not be written.
    SubmitErrorSave = 455,
    /// `form_actions::SubmitError::Flag`: What the flag at this position asks for (Table 237, counted from 1) is not to be told of
    /// the document: 11, the markup annotations that the user made, where it has any and
    /// `Sender::user` does not say who that is.
    SubmitErrorFlag = 456,
    /// `form_batch::ExportError::NotRepresentable`: What the field of this name has, or the name itself, has a character that XML has none
    /// for: a control character other than a tab and the ends of a line. The other formats
    /// have it.
    ExportErrorNotRepresentable = 457,
    /// `form_batch::ExportError::TooLarge`: They are more than 2^28 bytes of text.
    ExportErrorTooLarge = 458,
    /// `form_batch::ImportError`: Why a text could not be read (`FormTable::from_csv`, `FormTable::from_json`,
    /// `fields_from_json`, `import`).
    FormBatchImportError = 459,
    /// `form_batch::JoinError::NoCopies`: There are none, and a document of nothing is no document.
    JoinErrorNoCopies = 460,
    /// `form_batch::JoinError::Refused`: One could not be put in.
    JoinErrorRefused = 461,
    /// `form_batch::JoinError::Unreadable`: One is no document once it is saved.
    JoinErrorUnreadable = 462,
    /// `form_data::FdfRejection::Field`: A field does not take its value, or there is no such field.
    FdfRejectionField = 463,
    /// `form_data::FdfRejection::Page`: A page of the file cannot be made as it has it.
    FdfRejectionPage = 464,
    /// `form_data::FdfRejection::Scripts`: The scripts of the file cannot be added to those of the document.
    FdfRejectionScripts = 465,
    /// `form_data::FdfRejection::Annotations`: The annotations of the file cannot be put beside those of the document, and why, as
    /// `import_annotations` has it.
    FdfRejectionAnnotations = 466,
    /// `form_data::FormDataError::NotFdf`: The bytes do not parse as a PDF-syntax file at all.
    FormDataErrorNotFdf = 467,
    /// `form_data::FormDataError::NoFdfDictionary`: The file parses, but its root has no `/FDF` dictionary (12.7.7.3.1).
    FormDataErrorNoFdfDictionary = 468,
    /// `form_data::FormDataError::Encrypted`: The FDF is encrypted and does not open without its password
    /// (`FdfFile::read_with_password`, `read_fdf_annotations_with_password`).
    FormDataErrorEncrypted = 469,
    /// `form_data::FormDataError::WrongPassword`: The FDF is encrypted, and this is not its password.
    /// `FdfData::read_with_password` says which damage to a file looks the same.
    FormDataErrorWrongPassword = 470,
    /// `form_data::FormDataError::UnsupportedEncryption`: The FDF is encrypted, and not in a way that a password of it opens here: for the
    /// holders of certificates, by a handler of its own, or by a revision of the encryption of
    /// forms data that is not known (12.7.7.3.1 Table 244).
    FormDataErrorUnsupportedEncryption = 471,
    /// `form_data::FormDataError::Xml`: The XML is not well formed, or refused under the reader's bounds.
    FormDataErrorXml = 472,
    /// `form_data::FormDataError::NotXfdf`: Well-formed XML whose root is not `<xfdf>`.
    FormDataErrorNotXfdf = 473,
    /// `form_data::FormDataError::NotRepresentable`: A name or value XML 1.0 cannot carry — a control character other than
    /// tab, line feed and carriage return — so no XFDF can hold it. The field
    /// is named.
    FormDataErrorNotRepresentable = 474,
    /// `form_data::FormDataError::TooLarge`: Reading the file would hand back more than `MAX_FORM_DATA_BYTES` of
    /// names, values and warnings. Refused whole, because part of a form's
    /// data imports as a different form. So is what is said of annotations that
    /// comes to more, in a file or in a document.
    FormDataErrorTooLarge = 475,
    /// `form_data::FormDataError::Locked`: The document that annotations are taken out of, or put into, or whose
    /// form is to be submitted, is encrypted and no password has opened it.
    FormDataErrorLocked = 476,
    /// `form_data::FormDataError::Unreadable`: Bytes of the document that annotations are taken out of, or put into, have
    /// not arrived or cannot be read.
    FormDataErrorUnreadable = 477,
    /// `form_data::FormDataError::NoSuchRevision`: The document that annotations are taken out of has no revision of the
    /// number that they are to be new since.
    FormDataErrorNoSuchRevision = 478,
    /// `layout_api::LayoutError::Style`: A `Style` declares what CSS has no such thing as: a property it does not have,
    /// or a value that the property does not take.
    LayoutErrorStyle = 479,
    /// `layout_api::LayoutError::Html`: The cascade or the layout refused it at one of its caps.
    LayoutErrorHtml = 480,
    /// `layout_api::LayoutError::Box`: The box it was to be laid out in is none that anything can be.
    LayoutErrorBox = 481,
    /// `layout_api::LayoutError::Table`: A table that is written as its rows come cannot be (`Layout::stream_table`).
    LayoutErrorTable = 482,
    /// `layout_api::LayoutError::Sink`: What the document goes to as it is made took no more of it
    /// (`DocumentBuilder::sink_error`).
    LayoutErrorSink = 483,
    /// `media::SoundError::External`: It is in a file of its own (`Sound::file`), which says itself how its samples are
    /// written.
    SoundErrorExternal = 484,
    /// `media::SoundError::Internal`: It is in the document, and no other file has it.
    SoundErrorInternal = 485,
    /// `media::SoundError::Compressed`: Its samples are compressed by something that no table has: its name.
    SoundErrorCompressed = 486,
    /// `media::SoundError::Encoding`: Its samples are written in no way that a table has: its name.
    SoundErrorEncoding = 487,
    /// `media::SoundError::Bits`: No sample has so many bits as it says that its samples have: from 1 to 32 are read.
    SoundErrorBits = 488,
    /// `media::SoundError::Channels`: No sound has so many channels, or no WAVE file has.
    SoundErrorChannels = 489,
    /// `media::SoundError::Rate`: It does not say how many samples there are to a second, or it says what no WAVE file does.
    SoundErrorRate = 490,
    /// `media::SoundError::Unreadable`: Its stream does not decode.
    SoundErrorUnreadable = 491,
    /// `media::SoundError::TooLong`: The WAVE file would be longer than the longest stream that is decoded
    /// (`limits::MAX_DECODED_STREAM`).
    SoundErrorTooLong = 492,
    /// `media::SoundError::File`: The file it is in is not to be had.
    SoundErrorFile = 493,
    /// `pagination::PaginationError::Token`: A token in one of the texts stands for nothing.
    PaginationErrorToken = 494,
    /// `pagination::PaginationError::NoNumber`: None of the texts of a Bates numbering has the token `{bates}`.
    PaginationErrorNoNumber = 495,
    /// `pagination::PaginationError::Style`: The style's size or its leading is none text can be set with, or a
    /// document cannot embed one of its fonts.
    PaginationErrorStyle = 496,
    /// `pagination::PaginationError::Refused`: The document claims to be PDF/A, and what was to be drawn is not
    /// allowed in one: what the builder refused.
    PaginationErrorRefused = 497,
    /// `pagination::PaginationError::Unreadable`: The document as the editor has it could not be read.
    PaginationErrorUnreadable = 498,
    /// `pagination::PaginationError::Page`: A page could not be drawn on.
    PaginationErrorPage = 499,
    /// `pagination::TokenError`: A token that stands for nothing.
    TokenError = 500,
    /// `review::MigrateError::Compare`: The two versions cannot be compared.
    MigrateErrorCompare = 501,
    /// `review::MigrateError::Unreadable`: The new version as the editor has it cannot be read, or something of either has not
    /// arrived (`OpenError::SourceUnavailable`).
    MigrateErrorUnreadable = 502,
    /// `review::SummaryError::NoComments`: The document has no comment, or none that is asked for.
    SummaryErrorNoComments = 503,
    /// `review::SummaryError::NoSuchPlace`: The document has no such place: it is past its last page.
    SummaryErrorNoSuchPlace = 504,
    /// `review::SummaryError::NoRoom`: The margins, or the size of the pages or of the text, leave no room for a line of a
    /// comment.
    SummaryErrorNoRoom = 505,
    /// `review::SummaryError::Refused`: The document claims to be PDF/A, and what was to be drawn is not allowed in one:
    /// what the builder refused.
    SummaryErrorRefused = 506,
    /// `review::SummaryError::Unreadable`: The document as the editor has it could not be read.
    SummaryErrorUnreadable = 507,
    /// `review::SummaryError::Labels`: The document's page labels could not be written.
    SummaryErrorLabels = 508,
    /// `rich_text::RichTextError::Empty`: There is nothing in it.
    RichTextErrorEmpty = 509,
    /// `rich_text::RichTextError::TooLarge`: Its elements or their styles are more than are read of one text.
    RichTextErrorTooLarge = 510,
    /// `toc::TocError::NoOutline`: The document has no outline, or one with no title in it.
    TocErrorNoOutline = 511,
    /// `toc::TocError::NoSuchPlace`: The document has no such place: it is past its last page.
    TocErrorNoSuchPlace = 512,
    /// `toc::TocError::NoRoom`: The margins, or the size of the pages or of the text, leave no room for
    /// a line of an entry.
    TocErrorNoRoom = 513,
    /// `toc::TocError::Refused`: The document claims to be PDF/A, and what was to be drawn is not
    /// allowed in one: what the builder refused.
    TocErrorRefused = 514,
    /// `toc::TocError::Unreadable`: The document as the editor has it could not be read.
    TocErrorUnreadable = 515,
    /// `toc::TocError::Labels`: The document's page labels could not be written.
    TocErrorLabels = 516,
    /// `typeset::TextFontError::NotAFont`: No reader of this engine takes the bytes as a font program.
    TextFontErrorNotAFont = 517,
    /// `typeset::TextFontError::NoSuchFace`: A collection has no face of the index asked for.
    TextFontErrorNoSuchFace = 518,
    /// `typeset::TextFontError::Container`: A WOFF or WOFF 2.0 container that does not decode within its limit.
    TextFontErrorContainer = 519,
    /// `typeset::TextFontError::NotOpenType`: A bare CFF or a Type 1 program, which carries no `cmap` to find a
    /// character's glyph in and no layout tables to shape a run by.
    TextFontErrorNotOpenType = 520,
    /// `typeset::TextFontError::NoOutlines`: A face with no `glyf`, `CFF ` or `CFF2` outlines, as one of bitmaps
    /// alone: a document has no way to embed it.
    TextFontErrorNoOutlines = 521,
    /// `typeset::TextFontError::Instance`: The face does not have the instance asked for, or its variation
    /// tables do not give one.
    TextFontErrorInstance = 522,
    /// `watermark::WatermarkError::Setting`: A setting is no number a watermark can be drawn with, or outside what
    /// it may be: which one.
    WatermarkErrorSetting = 523,
    /// `watermark::WatermarkError::Source`: There is nothing to draw: a text without a letter, a size nothing can be
    /// set at, an image that is not what it says it is, or a record that no
    /// longer has what it showed.
    WatermarkErrorSource = 524,
    /// `watermark::WatermarkError::Refused`: The document claims to be PDF/A, and what was to be drawn is not
    /// allowed in one: what the builder refuses.
    WatermarkErrorRefused = 525,
    /// `watermark::WatermarkError::Claim`: The document claims to keep to a standard that does not allow a
    /// watermark by this `Carrier`, or on this `Occasion`.
    WatermarkErrorClaim = 526,
    /// `watermark::WatermarkError::Unreadable`: The document as the editor has it could not be read, or something of the artwork
    /// has not arrived (`OpenError::SourceUnavailable`).
    WatermarkErrorUnreadable = 527,
    /// `watermark::WatermarkError::Page`: A page could not be drawn on.
    WatermarkErrorPage = 528,
    /// `write::InternaliseError::NotExternal`: The object is no stream whose bytes are in another file.
    InternaliseErrorNotExternal = 529,
    /// `write::InternaliseError::Encrypted`: Its `/FFilter` has a `/Crypt` filter other than `/Identity` (7.4.10): the
    /// file is ciphertext under one of the document's crypt filters, which what is
    /// written here need not be.
    InternaliseErrorEncrypted = 530,
    /// `ArchivalRefusal::UnembeddedFont`: A font with no embedded program: the standard 14, or a named-encoding
    /// font over one.
    ArchivalRefusalUnembeddedFont = 531,
    /// `ArchivalRefusal::Transparency`: Transparency in a part 1 document, which forbids it outright.
    ArchivalRefusalTransparency = 532,
    /// `ArchivalRefusal::DeviceColour`: A device colour space the destination profile does not admit.
    ArchivalRefusalDeviceColour = 533,
    /// `ArchivalRefusal::InfoEntry`: An `/Info` entry part 4 does not admit.
    ArchivalRefusalInfoEntry = 534,
    /// `ArchivalRefusal::LevelNotInPart`: A conformance level the part does not define.
    ArchivalRefusalLevelNotInPart = 535,
    /// `ArchivalRefusal::LevelMissing`: A part 1-to-3 profile with no conformance level.
    ArchivalRefusalLevelMissing = 536,
    /// `ArchivalRefusal::UntaggedPage`: Level A with a page that tagged nothing.
    ArchivalRefusalUntaggedPage = 537,
    /// `ArchivalRefusal::LanguageMissing`: Level A with no natural language.
    ArchivalRefusalLanguageMissing = 538,
    /// `ArchivalRefusal::DestinationProfileMissing`: A profile with no destination profile bytes.
    ArchivalRefusalDestinationProfileMissing = 539,
    /// `ArchivalRefusal::OptionalContent`: Optional content in a part 1 document, which forbids it outright: the
    /// catalog of such a file may not carry `/OCProperties`.
    ArchivalRefusalOptionalContent = 540,
    /// `ArchivalRefusal::LayerConfigurationName`: A way of showing the document's layers that is to have the name of
    /// another (`DocumentBuilder::add_layer_configuration`), under parts 2
    /// to 4: ISO 19005-2 6.9 requires each to have one that no other has.
    ArchivalRefusalLayerConfigurationName = 541,
    /// `ArchivalRefusal::LayerOrder`: An order of the document's layers that leaves one of them out
    /// (`DocumentBuilder::set_layer_order`), under parts 2 to 4: ISO
    /// 19005-2 6.9 requires one that is there to name every layer.
    ArchivalRefusalLayerOrder = 542,
    /// `ArchivalRefusal::UndescribedColorant`: A `/DeviceN` naming a spot colour its `/Colorants` does not describe,
    /// under parts 2 to 4: ISO 19005-2 6.2.4.4 requires an entry for every
    /// spot colour a `/DeviceN` uses.
    ArchivalRefusalUndescribedColorant = 543,
    /// `ArchivalRefusal::InconsistentSeparation`: A `/Separation` for a colorant an earlier one already names, with a
    /// different alternate or tint transform, under parts 2 to 4: ISO
    /// 19005-2 6.2.4.4 requires every `/Separation` array of one name in a
    /// file to agree on both.
    ArchivalRefusalInconsistentSeparation = 544,
    /// `ArchivalRefusal::AssociatedFile`: An associated file (ISO 32000-2 14.13) under a part that admits no
    /// embedded file this writer can vouch for. Part 1 forbids embedded files
    /// outright; part 2, and part 4 without level F, require the embedded
    /// file itself to conform (veraPDF's published rules 6.8-5 and 6.9-3),
    /// which nothing here can check of a caller's bytes; and part 4 level F
    /// requires an `/EmbeddedFiles` name tree (6.9-5) this writer does not
    /// keep. Part 3 admits them, and they are written.
    ArchivalRefusalAssociatedFile = 545,
    /// `ArchivalRefusal::SampleDepth`: An image of more than eight bits a sample in a part 1 document: its
    /// `/BitsPerComponent` may be 1, 2, 4 or 8 (ISO 19005-1 6.2.4), PDF 1.4
    /// having no other.
    ArchivalRefusalSampleDepth = 546,
    /// `ArchivalRefusal::ImageColour`: A JPEG 2000 image whose colours its own file alone can state, where the part
    /// does not take the file: one that has to go in by its samples, which the file
    /// says are luminance and colour differences (sYCC), say, and one of another
    /// number of colours than one, three or four (ISO 19005-2 6.2.8.3).
    ArchivalRefusalImageColour = 547,
    /// `ImageFileRefusal::NoSuchImage`: There is no image at this position of `Page::images`'s list.
    ImageFileRefusalNoSuchImage = 548,
    /// `ImageFileRefusal::Undecoded`: The listing could not decode the image: `PageImage::refused`'s
    /// reason.
    ImageFileRefusalUndecoded = 549,
    /// `ImageFileRefusal::Fax`: A fax whose `/DecodeParms` a TIFF's directory cannot state: why.
    ImageFileRefusalFax = 550,
    /// `ImageFileRefusal::Jbig2`: A JBIG2 stream and its globals that no file in Annex D's organisation
    /// frames: why.
    ImageFileRefusalJbig2 = 551,
    /// `ImageFileRefusal::Space`: An image no codec coded in a space a PNG cannot carry unconverted —
    /// `DeviceCMYK`, `Lab`, an `ICCBased` space of neither one nor three
    /// components, `Separation`, `DeviceN`, an `/Indexed` space over one of
    /// them, or one the listing could not read: the family's name.
    ImageFileRefusalSpace = 552,
    /// `ImageFileRefusal::Png`: An image no codec coded whose samples no PNG describes: the encoder's
    /// reason, such as samples fewer than the geometry asks for, which the
    /// listing keeps as the stream gave them.
    ImageFileRefusalPng = 553,
    /// `IndexError::Unreadable`: It cannot be read, for the reason a document search names: no
    /// password has opened it, or its encryption is a handler this build does
    /// not implement.
    IndexErrorUnreadable = 554,
    /// `IndexError::TooManyWords`: It holds more than `MAX_DOCUMENT_WORDS` words.
    IndexErrorTooManyWords = 555,
    /// `PatternError`: Why a pattern is refused, and where.
    PatternError = 556,
    /// `QueryError::NotOneWord`: A string the query holds folds to no word or to more than one: the
    /// string as the query gives it.
    QueryErrorNotOneWord = 557,
    /// `QueryError::OverCap`: A number the query states is past its cap: a `Near`'s `within` past
    /// `MAX_PROXIMITY`, or a `Fuzzy` term's distance past
    /// `MAX_EDIT_DISTANCE`.
    QueryErrorOverCap = 558,
    /// `QueryError::Empty`: An `And`, an `Or` or a `Phrase` holds nothing.
    QueryErrorEmpty = 559,
    /// `RenderPartError::NoSuchXObject`: The page's `/Resources` have no `/XObject` of this name.
    RenderPartErrorNoSuchXObject = 560,
    /// `RenderPartError::NotAForm`: The XObject is not a form: an image, a PostScript XObject, or a stream
    /// with no `/Subtype` (8.8, Table 87).
    RenderPartErrorNotAForm = 561,
    /// `RenderPartError::UnreadableForm`: A form whose stream could not be read.
    RenderPartErrorUnreadableForm = 562,
    /// `RenderPartError::NoSuchAnnotation`: There is no entry at this index of `/Annots`.
    RenderPartErrorNoSuchAnnotation = 563,
    /// `RenderPartError::AnnotationNotDrawn`: The annotation exists and has nothing to draw.
    RenderPartErrorAnnotationNotDrawn = 564,
    /// `SinkRefusal::Update`: `WriteMode::Incremental`: an update follows the file it is of.
    SinkRefusalUpdate = 565,
    /// `SinkRefusal::Linearized`: `WriteOptions::linearize`: the first page, and where every other one is, stand
    /// before the rest of the file.
    SinkRefusalLinearized = 566,
    /// `SinkRefusal::ObjectStreams`: `WriteOptions::object_streams`: every object that is no stream would be held until
    /// the last is there to pack it with.
    SinkRefusalObjectStreams = 567,
    /// `SinkRefusal::GarbageCollection`: `WriteOptions::garbage_collect`: the last object may refer to the first.
    SinkRefusalGarbageCollection = 568,
    /// `SinkRefusal::Deduplication`: `WriteOptions::deduplicate_streams`: what refers to a stream is written before one
    /// like it comes.
    SinkRefusalDeduplication = 569,
    /// `SinkRefusal::Roles`: `WriteOptions::roles`: what refers to a stream says what it is for.
    SinkRefusalRoles = 570,
    /// `SinkRefusal::Brotli`: `StreamCoding::Brotli`: a file with a stream of it says so in its header, which is
    /// written before any stream is coded.
    SinkRefusalBrotli = 571,
    /// `SinkRefusal::UndoneFilters`: `WriteOptions::undo_filters`: what is built has the filters it is given.
    SinkRefusalUndoneFilters = 572,
    /// `SinkRefusal::VerbatimMetadata`: `WriteOptions::verbatim_metadata`: what is built came from no file.
    SinkRefusalVerbatimMetadata = 573,
    /// `SinkRefusal::Streamed`: Another sink has the document already
    /// (`crate::DocumentBuilder::stream_to`).
    SinkRefusalStreamed = 574,
    /// `barcode::BarcodeError::Character`: A character its field cannot hold there, `position` characters in.
    BarcodeErrorCharacter = 575,
    /// `barcode::BarcodeError::Length`: A field of a length it does not take.
    BarcodeErrorLength = 576,
    /// `barcode::BarcodeError::TooLong`: A field that comes to more bars than the format has for it.
    BarcodeErrorTooLong = 577,
    /// `barcode::BarcodeError::Code`: Words the error-correction code refused.
    BarcodeErrorCode = 578,
    /// `redact::FlattenError::NoSuchPage`: A page was asked for that the document does not have.
    FlattenErrorNoSuchPage = 579,
    /// `redact::FlattenError::NoResolution`: The resolution is no number above zero.
    FlattenErrorNoResolution = 580,
    /// `redact::FlattenError::Unreadable`: The document as it is edited does not open, or something of the pages, or of what the
    /// document says of them, has not arrived (`OpenError::SourceUnavailable`).
    FlattenErrorUnreadable = 581,
    /// `subset::ExtendError::NoProgram`: The object is no font dictionary whose descriptor — its descendant's,
    /// for a composite font — embeds a program.
    ExtendErrorNoProgram = 582,
    /// `subset::ExtendError::Unreadable`: The program's stream does not decode.
    ExtendErrorUnreadable = 583,
    /// `subset::ExtendError::Refused`: `tinker_pdf_font::extend_subset` refused, by name: most often the
    /// face is not the one the subset was cut from.
    ExtendErrorRefused = 584,
    /// `OpenError::Gzip`: The bytes are a gzip file (RFC 1952) that does not read, or that wraps more
    /// than one open takes out of it. What a whole one wraps is opened as any other
    /// bytes are, and refused by that one's error.
    OpenErrorGzip = 585,
    /// `ArchivalRefusal::Encrypted`: A save that is to encrypt the file, which no part has
    /// (`tinker_pdf::write::save_archival`). The builder encrypts nothing.
    ArchivalRefusalEncrypted = 586,
    /// `ArchivalRefusal::LaterVersion`: A document that is there already and says that it is of a later version of PDF
    /// than a file of the part may be of: of 2.0, under parts 1 to 3. What the version
    /// brought is in it still, and saying an earlier one would not take it out.
    ArchivalRefusalLaterVersion = 587,
    /// `ArchivalRefusal::UnreadableMetadata`: A document that is there already, whose metadata cannot be read, so that what it
    /// says cannot be kept beside what the file says under the profile.
    ArchivalRefusalUnreadableMetadata = 588,
    /// `write::NotArchival`: Why `save_archival` wrote no file: every reason there is, those of the standard's each with
    /// its clause.
    NotArchival = 589,
    /// `ArchiveRefusal::NotAMail`: Bytes opened as a mail that are none: what they begin with is no field of a
    /// message's header (RFC 5322 2.2), a name and a colon.
    ArchiveRefusalNotAMail = 590,
    /// `FileKeyError::NotEncrypted`: The document is not encrypted, so there is nothing to open.
    FileKeyErrorNotEncrypted = 591,
    /// `FileKeyError::UnsupportedAlgorithm`: `/V` names no algorithm that ISO 32000 describes, so there is no saying
    /// what the key is for.
    FileKeyErrorUnsupportedAlgorithm = 592,
    /// `FileKeyError::WrongLength`: The key is not as long as the document's.
    FileKeyErrorWrongLength = 593,
    /// `FileKeyError::WrongKey`: It is not the document's file key: `/U`, or from revision 5 on
    /// `/Perms`, does not decrypt under it to what every document has there.
    FileKeyErrorWrongKey = 594,
    /// `LegacyPasswordError::User`: The user password has one.
    LegacyPasswordErrorUser = 595,
    /// `LegacyPasswordError::Owner`: The owner password has one.
    LegacyPasswordErrorOwner = 596,
    /// `SinkRefusal::LegacyEncryption`: `WriteOptions::legacy_encryption`: before revision 6 the key is made of the file's
    /// identifier too, and that of every object.
    SinkRefusalLegacyEncryption = 597,
    /// `mobi::MobiError::Truncated`: The bytes end inside the header of a database or its list of records.
    MobiErrorTruncated = 598,
    /// `mobi::MobiError::RecordOutOfPlace`: A record, by its number, that begins before the one in front of it ends, inside
    /// the list of the records, or past the end of the file.
    MobiErrorRecordOutOfPlace = 599,
    /// `mobi::MobiError::NotABook`: The database is none of a book's: its type and its creator are neither
    /// `BOOK` and `MOBI` nor those of a PalmDOC, `TEXt` and `REAd` or `TlDc`.
    MobiErrorNotABook = 600,
    /// `mobi::MobiError::NoSuchRecord`: There is no such record in the database, or, asked for one of the text, none in
    /// that.
    MobiErrorNoSuchRecord = 601,
    /// `mobi::MobiError::HeaderCut`: The first record ends inside a header that is in it, or the header says that it
    /// is shorter than what says so.
    MobiErrorHeaderCut = 602,
    /// `mobi::MobiError::TooFewRecords`: The first record says that there are more records of text than there are records.
    MobiErrorTooFewRecords = 603,
    /// `mobi::MobiError::UnknownCompression`: The text is compressed in a way that none of the format's numbers, which this is,
    /// stands for.
    MobiErrorUnknownCompression = 604,
    /// `mobi::MobiError::HuffmanCompressed`: The text is compressed by *HUFF/CDIC*, which is not read here.
    MobiErrorHuffmanCompressed = 605,
    /// `mobi::MobiError::Encrypted`: The text is encrypted, by the scheme of this number.
    MobiErrorEncrypted = 606,
    /// `mobi::MobiError::UnknownEncoding`: The header names an encoding, by this number, that is neither windows-1252
    /// (1252) nor UTF-8 (65001).
    MobiErrorUnknownEncoding = 607,
    /// `mobi::MobiError::MetadataMalformed`: The header says that it has records of metadata and they do not stand behind it,
    /// or one of them is not in them whole.
    MobiErrorMetadataMalformed = 608,
    /// `mobi::MobiError::TitleOutOfPlace`: The name of the book is not inside the first record.
    MobiErrorTitleOutOfPlace = 609,
    /// `mobi::MobiError::TrailerMalformed`: What stands behind the text in one of its records, by its number, is longer than
    /// the record is.
    MobiErrorTrailerMalformed = 610,
    /// `mobi::MobiError::TextMalformed`: A compressed record of the text, by its number, ends inside a pair or a run of
    /// literals, or copies from before its beginning.
    MobiErrorTextMalformed = 611,
    /// `ofd::OfdError::Archive`: The bytes are no archive that opens, for this reason.
    OfdErrorArchive = 612,
    /// `ofd::OfdError::NotAnOfd`: The archive has no `OFD.xml` at its root (6.2).
    OfdErrorNotAnOfd = 613,
    /// `ofd::OfdError::NoSuchFile`: The package has no file of this path.
    OfdErrorNoSuchFile = 614,
    /// `ofd::OfdError::Unreadable`: The file of this path does not come out of the archive: it is encrypted, or
    /// compressed by another method than Deflate, the only one the draft has (6.1), or
    /// damaged, or past what one archive may inflate to in all, in which a file counts each
    /// time that it is read.
    OfdErrorUnreadable = 615,
    /// `ofd::OfdError::Malformed`: The file of this path is no well-formed XML, or more of it than is read.
    OfdErrorMalformed = 616,
    /// `ofd::OfdError::WrongRoot`: The root of a file is not the element of the draft's that it has to be.
    OfdErrorWrongRoot = 617,
    /// `OpenError::SecurityHandler`: What `OpenOptions::security_handler` answered for the document cannot
    /// be used, and which way: a fault of the host's, not of the file's.
    OpenErrorSecurityHandler = 618,
    /// `wrapper::WrapError::CoverEncrypted`: The cover is encrypted itself, and would open to nobody the wrapper is
    /// for.
    WrapErrorCoverEncrypted = 619,
    /// `wrapper::WrapError::NotEncrypted`: What was to be carried is not an encrypted PDF: it does not open as one,
    /// or it opens to anybody.
    WrapErrorNotEncrypted = 620,
    /// `wrapper::WrapError::Name`: `/Subtype` or `/Version` cannot be a name: it is empty, or has a NUL.
    WrapErrorName = 621,
    /// `wrapper::WrapError::File`: The file could not be attached.
    WrapErrorFile = 622,
    /// `wrapper::WrapError::Portfolio`: The document's collection could not be written.
    WrapErrorPortfolio = 623,
    /// `HandlerFault::KeyLength`: The key is of a length that its cipher does not take.
    HandlerFaultKeyLength = 624,
    /// `HandlerFault::PrivateCipher`: The cipher is `EncryptionCipher::Private`, which is no cipher a key can
    /// be given for: the host has it, and decrypts by `Unlocked::PerObject`.
    HandlerFaultPrivateCipher = 625,
    /// `print_marks::PrintMarksError::Setting`: A setting, which this names, is no number a mark can be drawn by.
    PrintMarksErrorSetting = 626,
    /// `print_marks::PrintMarksError::Token`: A token in the information stands for nothing.
    PrintMarksErrorToken = 627,
    /// `print_marks::PrintMarksError::Style`: The size of the information's style or its leading is none text can be set
    /// with, or a document cannot embed one of its fonts.
    PrintMarksErrorStyle = 628,
    /// `print_marks::PrintMarksError::Refused`: The document claims to be PDF/A, and a mark is not allowed in one: colour bars
    /// where nothing says what its inks look like.
    PrintMarksErrorRefused = 629,
    /// `print_marks::PrintMarksError::Unreadable`: The document as the editor has it could not be read.
    PrintMarksErrorUnreadable = 630,
    /// `print_marks::PrintMarksError::Page`: A page could not be changed.
    PrintMarksErrorPage = 631,
    /// `PwgError::Type`: The standard has no such type of samples (Table 12).
    PwgErrorType = 632,
    /// `PwgError::Picture`: The page has no pixels, or fewer than it says, or lines longer than a
    /// header can say.
    PwgErrorPicture = 633,
    /// `PwgError::Samples`: The page's samples aren't of the type its header has, and aren't made
    /// into it: a bitmap of eight bits for one of sixteen, a destination's
    /// values for a space they aren't values of, plates of other colorants.
    PwgErrorSamples = 634,
    /// `PwgError::Resolution`: A resolution of nothing.
    PwgErrorResolution = 635,
    /// `PwgError::PageSize`: The size that is stated, in points or by a media name, isn't the
    /// bitmap's at its resolution, which is `bitmap`.
    PwgErrorPageSize = 636,
    /// `PwgError::LeadingEdge`: The edge that is stated isn't the one the bitmap's rows lie along.
    PwgErrorLeadingEdge = 637,
    /// `PwgError::ImageBox`: The image box that is stated has nothing in it, or isn't inside the
    /// bitmap.
    PwgErrorImageBox = 638,
    /// `PwgError::AlternatePrimary`: A colour to print in place of black, for a page of several colours.
    PwgErrorAlternatePrimary = 639,
    /// `PwgError::Text`: A text longer than 63 characters, or with one that isn't ASCII's or is
    /// NUL: which field.
    PwgErrorText = 640,
    /// `PwgError::MediaPosition`: A tray or a roll of a number the standard has no value for.
    PwgErrorMediaPosition = 641,
    /// `PwgError::VendorData`: More vendor data than a header has room for: how many octets.
    PwgErrorVendorData = 642,
    /// `PwgError::Pages`: The stream has another number of pages than its headers say.
    PwgErrorPages = 643,
    /// `signature::ClearSignatureError::NoSuchField`: The document has no field of this name.
    ClearSignatureErrorNoSuchField = 644,
    /// `signature::ClearSignatureError::NotASignatureField`: The field of this name is no signature field.
    ClearSignatureErrorNotASignatureField = 645,
    /// `signature::ClearSignatureError::NotSigned`: The signature field of this name has no signature.
    ClearSignatureErrorNotSigned = 646,
    /// `signature::ClearSignatureError::IsCertification`: The signature is the document's certification (12.8.2.2), at this level: `clear` does
    /// not take that away, and `clear_certification` does.
    ClearSignatureErrorIsCertification = 647,
    /// `signature::ClearSignatureError::IsNoCertification`: The signature in the field of this name certifies nothing, so `clear_certification`
    /// leaves it to `clear`.
    ClearSignatureErrorIsNoCertification = 648,
    /// `signature::ClearSignatureError::Certified`: Another signature certifies the document and permits no change (12.8.2.2).
    ClearSignatureErrorCertified = 649,
    /// `signature::ClearSignatureError::Locked`: Another signature locks the field (12.8.2.4), or has a lock that is not read whole
    /// since the document's signatures say too much (`super::CoverageDefect::Unread`).
    ClearSignatureErrorLocked = 650,
    /// `form_actions::ActionError::NoCatalog`: The document has no catalog to say it in.
    ActionErrorNoCatalog = 651,
    /// `form_actions::ActionError::NoSuchPage`: It has no page at this place.
    ActionErrorNoSuchPage = 652,
    /// `form_actions::ActionError::NoSuchField`: It has no field of this name.
    ActionErrorNoSuchField = 653,
    /// `form_actions::ActionError::NotThere`: The object is no annotation, or one of a type that has no action of the kind.
    ActionErrorNotThere = 654,
    /// `form_actions::ActionError::LinkToNothing`: The link would do nothing (12.5.6.5): one that is to do nothing is taken out.
    ActionErrorLinkToNothing = 655,
    /// `form_actions::ActionError::OfAField`: An annotation has no action for this: it is done to a field.
    ActionErrorOfAField = 656,
    /// `form_actions::ActionError::NotAScript`: What is done to the document, and what a field is formatted, changed, validated and
    /// calculated by, can be a script alone (Tables 196 and 197), and this is the type of an
    /// action that is none.
    ActionErrorNotAScript = 657,
    /// `form_actions::ActionError::Unwritable`: An action says less than its type asks for, or what no reader would find.
    ActionErrorUnwritable = 658,
    /// `form_actions::ActionError::Scripts`: The scripts of the document cannot be written again as a tree (7.9.6): there would be more
    /// than are read, or not all that there are can be, and those would be lost.
    ActionErrorScripts = 659,
    /// `json_form::JsonFormError::Unreadable`: It cannot be read: its strings and its streams would be said to be what they are not.
    JsonFormErrorUnreadable = 660,
    /// `json_form::JsonFormError::TooLarge`: It would have more than `MAX_JSON_MULTIPLE` bytes for each byte of the file.
    JsonFormErrorTooLarge = 661,
    /// `xmp::XmpError::NoNamespace`: The name is in no namespace (6.2).
    XmpErrorNoNamespace = 662,
    /// `xmp::XmpError::BadName`: The name is none that XML has: it is empty, or has a character such as a space or a
    /// colon that no name has.
    XmpErrorBadName = 663,
    /// `xmp::XmpError::ReservedName`: The name is one of RDF's or of XML's own, of which XMP has `rdf:type` and no other
    /// (6.2). The language of a value is `XmpValue::language`.
    XmpErrorReservedName = 664,
    /// `xmp::XmpError::Repeated`: Two fields of a structure, or two qualifiers of a value, have one name.
    XmpErrorRepeated = 665,
    /// `xmp::XmpError::BadCharacter`: A text has a character that XML does not have, not by a reference either: a control
    /// character but for the tab and the two that end a line, or U+FFFE or U+FFFF.
    XmpErrorBadCharacter = 666,
    /// `xmp::XmpError::BadLanguage`: The language of a value is no language tag.
    XmpErrorBadLanguage = 667,
    /// `xmp::XmpError::TooDeep`: The values stand deeper in one another than are read of a packet, of which there are
    /// sixty at the most.
    XmpErrorTooDeep = 668,
    /// `AssociateError::Version`: The document declares this version. Associated files came with 2.0, and before it with
    /// PDF/A-3, which a document says that it is in its metadata.
    AssociateErrorVersion = 669,
    /// `AssociateError::NoSuchHolder`: The document has no such page, no structure tree, or no such object; or the object is none
    /// that has files.
    AssociateErrorNoSuchHolder = 670,
    /// `AssociateError::Unwritable`: `NewAssociatedFile::is_writable` refuses the file.
    AssociateErrorUnwritable = 671,
    /// `AssociateError::TooMany`: The holder would have more files than are read of one.
    AssociateErrorTooMany = 672,
    /// `AssociateError::NoSuchFile`: The holder has no file at this place.
    AssociateErrorNoSuchFile = 673,
    /// `AccessibleHtmlError::NotTagged`: It has no structure tree: nothing says what its text is, so there is nothing to
    /// write. `Document::export` infers what it can of such a document.
    AccessibleHtmlErrorNotTagged = 674,
    /// `structure_edit::StructureEditError::NoStructure`: The document has no structure tree, or one whose root is no object of its own, which no
    /// element could name (14.7.2).
    StructureEditErrorNoStructure = 675,
    /// `structure_edit::StructureEditError::NotInTree`: This is no element of the tree: it is nothing of the kind, or what it says that it is
    /// in does not have it, which `crate::structure::repair` mends.
    StructureEditErrorNotInTree = 676,
    /// `structure_edit::StructureEditError::Cycle`: The element would be in itself.
    StructureEditErrorCycle = 677,
    /// `structure_edit::StructureEditError::TooDeep`: Elements would be deeper in one another than are read.
    StructureEditErrorTooDeep = 678,
    /// `structure_edit::StructureEditError::TooMany`: An element would have more kids than are read of one, or has more in it than is read.
    StructureEditErrorTooMany = 679,
    /// `structure_edit::StructureEditError::NoNamespace`: The document has no namespace of this URI.
    StructureEditErrorNoNamespace = 680,
    /// `structure_edit::StructureEditError::NoRole`: Nothing says what an element of this type is: it is none that the standard has, and the
    /// document maps it to none.
    StructureEditErrorNoRole = 681,
    /// `structure_edit::StructureEditError::NotAdmitted`: The tree would have an element where its type does not belong, or without one that it
    /// belongs with: what `crate::Document::validate_pdfua` would find.
    StructureEditErrorNotAdmitted = 682,
    /// `structure_edit::StructureEditError::ContentNotAdmitted`: Content would be in the root of the tree, or in an element of this standard type, which
    /// has elements in it and nothing else.
    StructureEditErrorContentNotAdmitted = 683,
    /// `structure_edit::StructureEditError::HasContent`: Something in the element is content.
    StructureEditErrorHasContent = 684,
    /// `OutputError::UnknownFormat`: No format is called so (`OutputFormat::all`).
    OutputErrorUnknownFormat = 685,
    /// `OutputError::NoSuchPage`: The document has no such page.
    OutputErrorNoSuchPage = 686,
    /// `OutputError::NotAPicture`: The page is no picture that the format has.
    OutputErrorNotAPicture = 687,
    /// `OutputError::PageAgain`: The page was written before, and each page of the file is told from the others by
    /// its number in the document.
    OutputErrorPageAgain = 688,
    /// `OutputError::NoPages`: No page was written, and a file of the format has one.
    OutputErrorNoPages = 689,
    /// `OutputError::NotTheWhole`: The format is of a whole document, and other pages were written than all that there
    /// are, in their order.
    OutputErrorNotTheWhole = 690,
    /// `OutputError::AccessibleHtml`: The document has no semantic HTML.
    OutputErrorAccessibleHtml = 691,
    /// `OutputError::NotArchival`: The document is not the PDF/A that was asked for.
    OutputErrorNotArchival = 692,
    /// `OutputError::Pwg`: A stream of PWG Raster has no such page.
    OutputErrorPwg = 693,
    /// `OutputError::Resolutions`: A page is drawn in square pixels, and `OutputOptions::pwg` says that they are not.
    OutputErrorResolutions = 694,
    /// `OpenError::Limit`: One of `OpenOptions::limits` is past the most that it may be: which one, what was
    /// asked and what may be. Nothing was read.
    OpenErrorLimit = 695,
    /// `OpenError::NotInThisBuild`: The bytes are of a format that this build was made without what opens it:
    /// a build with this part of the engine opens them, or says what is wrong with
    /// them.
    OpenErrorNotInThisBuild = 696,
    // </projected statuses>
}

/// A document's bytes, as ranges the host answers (7.5.6, Annex F).
///
/// The C projection of `tinker_pdf::ByteSource`. Function pointers rather
/// than a callback struct with data, because a vtable is what every host
/// language already knows how to build: Python fills it from `ctypes`, C#
/// from `Marshal.GetFunctionPointerForDelegate`, C from three functions.
///
/// # Safety
///
/// The engine calls these from whatever thread is rendering, and may call
/// `read` from several at once — `ByteSource` is `Send + Sync` and this type
/// is how that promise is inherited. **A host whose callbacks are not
/// thread-safe must serialise them itself.** Nothing here can check it, and
/// the failure would be a data race rather than an error code.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct TpdfSourceVtable {
    /// The document's total length in bytes.
    ///
    /// Fixed for the life of the source. Every offset in a PDF is measured
    /// against the end of the file, so a length that moved would move the
    /// document under the reader — and the engine caches nothing to protect
    /// itself from that.
    pub len: Option<extern "C" fn(ctx: *mut c_void) -> u64>,

    /// Writes up to `capacity` bytes from `offset` into `out`, and returns how
    /// many it wrote — or a **negative** value to say the range is not here.
    ///
    /// Fewer bytes than asked for is normal and the engine loops, exactly as
    /// it would over a POSIX read. Zero for a non-empty range inside `len` is
    /// the one answer that is neither: it would make that loop spin forever,
    /// so the engine treats it as a miss rather than trusting it.
    ///
    /// A negative return is not an error in the document. It says "fetch these
    /// bytes and ask again", which is the whole point of the seam, and it
    /// reaches the caller as [`TpdfStatus::SourceMiss`] with the range named
    /// in [`tpdf_last_error_message`].
    pub read:
        Option<extern "C" fn(ctx: *mut c_void, offset: u64, out: *mut u8, capacity: u64) -> i64>,

    /// Called once when the engine is finished with the source. May be null.
    pub free: Option<extern "C" fn(ctx: *mut c_void)>,
}

/// A [`TpdfSourceVtable`] and its context, as a `ByteSource`.
///
/// `Send + Sync` is asserted rather than derived, and the vtable's own
/// documentation is where the host is told what it is promising. There is no
/// way to check it from here.
struct CallbackSource {
    vtable: TpdfSourceVtable,
    ctx: *mut c_void,
    /// Cached at construction. `len` is documented as fixed, and calling it
    /// per read would make a host that got that wrong fail in a way that
    /// looks like corruption instead of like the mistake it is.
    len: u64,
}

// SAFETY: the host promises thread-safe callbacks; see `TpdfSourceVtable`.
unsafe impl Send for CallbackSource {}
unsafe impl Sync for CallbackSource {}

impl Drop for CallbackSource {
    fn drop(&mut self) {
        if let Some(free) = self.vtable.free {
            free(self.ctx);
        }
    }
}

impl tinker_pdf::ByteSource for CallbackSource {
    fn len(&self) -> u64 {
        self.len
    }

    fn read(&self, range: std::ops::Range<u64>) -> Result<Arc<[u8]>, tinker_pdf::SourceMiss> {
        let Some(read) = self.vtable.read else {
            return Err(tinker_pdf::SourceMiss::at(range));
        };
        // Clamped here rather than trusted to the host: end of file is a fact
        // about the document, and a host that answered past it would be
        // handing the reader bytes that are not in the file.
        let start = range.start.min(self.len);
        let end = range.end.min(self.len);
        if start >= end {
            return Ok(Arc::from(&[][..]));
        }

        let capacity = end - start;
        let Ok(capacity_usize) = usize::try_from(capacity) else {
            return Err(tinker_pdf::SourceMiss::at(range));
        };
        let mut buffer = vec![0u8; capacity_usize];
        let written = read(self.ctx, start, buffer.as_mut_ptr(), capacity);
        if written < 0 {
            return Err(tinker_pdf::SourceMiss::at(range));
        }
        let written = u64::try_from(written).unwrap_or(0);
        // A host that claims to have written more than it was given room for
        // has already overrun the buffer; there is nothing to do about that
        // here except refuse to compound it by reading the claim.
        if written == 0 || written > capacity {
            return Err(tinker_pdf::SourceMiss::at(range));
        }
        buffer.truncate(written as usize);
        Ok(Arc::from(buffer))
    }
}

/// How far a password got.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TpdfAuthLevel {
    /// Unencrypted, or no password accepted yet.
    None = 0,
    /// The user password matched.
    User = 1,
    /// The owner password matched; restrictions are lifted.
    Owner = 2,
}

/// How a bitmap stores its pixels.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TpdfPixelFormat {
    /// One byte of grey.
    Gray8 = 0,
    /// Grey and alpha.
    GrayA8 = 1,
    /// Red, green, blue.
    Rgb8 = 2,
    /// Red, green, blue, alpha.
    Rgba8 = 3,
}

raw_enum!(TpdfPixelFormat {
    Gray8,
    GrayA8,
    Rgb8,
    Rgba8
});

impl From<TpdfPixelFormat> for PixelFormat {
    fn from(value: TpdfPixelFormat) -> Self {
        match value {
            TpdfPixelFormat::Gray8 => PixelFormat::Gray8,
            TpdfPixelFormat::GrayA8 => PixelFormat::GrayA8,
            TpdfPixelFormat::Rgb8 => PixelFormat::Rgb8,
            TpdfPixelFormat::Rgba8 => PixelFormat::Rgba8,
        }
    }
}

/// What a signature's `/ByteRange` covers, checked against the file.
///
/// The facade's `Coverage` carries a revision index on one arm and a named
/// defect on another. Neither crosses: a C enum has no payload, and inventing
/// a struct to carry one would be this crate deciding how a defect is spelled
/// when the facade already spells it (ruling 11). The three-way answer is what
/// crosses, and it is the distinction a caller acts on — a signature over the
/// document, a signature over an earlier revision of it, or a `/ByteRange`
/// that did not hold up.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TpdfCoverage {
    /// Every byte of the file except the one gap holding `/Contents`.
    WholeFile = 0,
    /// Every byte up to the end of an earlier revision, with later
    /// incremental updates outside it. Which revision does not cross.
    Revision = 1,
    /// Anything else. The reason does not cross.
    Suspicious = 2,
}

impl TpdfCoverage {
    /// The C spelling of a facade coverage.
    fn of(coverage: &Coverage) -> TpdfCoverage {
        match coverage {
            Coverage::WholeFile => TpdfCoverage::WholeFile,
            Coverage::Revision { .. } => TpdfCoverage::Revision,
            Coverage::Suspicious(_) => TpdfCoverage::Suspicious,
        }
    }
}

/// Whether the CMS blob could be read.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TpdfCmsState {
    /// It parsed. How many `SignerInfo`s it holds does not cross; the verdict
    /// describes the first, exactly as the facade's does.
    Read = 0,
    /// `/Contents` held no bytes to parse.
    Absent = 1,
    /// Bytes were there and would not parse. The parser's own reason does not
    /// cross.
    Unreadable = 2,
}

impl TpdfCmsState {
    /// The C spelling of a facade CMS state.
    fn of(state: &CmsState) -> TpdfCmsState {
        match state {
            CmsState::Read { .. } => TpdfCmsState::Read,
            CmsState::Absent => TpdfCmsState::Absent,
            CmsState::Unreadable(_) => TpdfCmsState::Unreadable,
        }
    }
}

/// Whether the document still hashes to what the signature was made over.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TpdfDocumentDigest {
    /// The covered bytes digest to what the CMS says they did.
    Matches = 0,
    /// They do not. Either the bytes changed or the signature was never over
    /// them.
    Differs = 1,
    /// Not checked. **This is not a failure.** The facade names a reason for
    /// every one of these and the reason does not cross; a caller that folds
    /// this into `Differs` has confused "we did not look" with "we looked and
    /// it was wrong", which is the shape of every convincing forgery.
    NotChecked = 2,
}

impl TpdfDocumentDigest {
    /// The C spelling of a facade digest answer.
    fn of(digest: &DocumentDigest) -> TpdfDocumentDigest {
        match digest {
            DocumentDigest::Matches => TpdfDocumentDigest::Matches,
            DocumentDigest::Differs => TpdfDocumentDigest::Differs,
            DocumentDigest::NotChecked(_) => TpdfDocumentDigest::NotChecked,
        }
    }
}

/// Whether the signature verifies against the signer's own public key.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TpdfSignatureCheck {
    /// It verifies.
    Verified = 0,
    /// The arithmetic ran and the signature is not the one that key would
    /// have made.
    Failed = 1,
    /// Not checked, and — as with [`TpdfDocumentDigest::NotChecked`] — not a
    /// failure. The reason does not cross.
    NotChecked = 2,
}

impl TpdfSignatureCheck {
    /// The C spelling of a facade signature check.
    fn of(check: &SignatureCheck) -> TpdfSignatureCheck {
        match check {
            SignatureCheck::Verified => TpdfSignatureCheck::Verified,
            SignatureCheck::Failed => TpdfSignatureCheck::Failed,
            SignatureCheck::NotChecked(_) => TpdfSignatureCheck::NotChecked,
        }
    }
}

/// How far the certificate chain reached.
///
/// The subjects each arm names — the anchor, the self-signed certificate, the
/// missing issuer, the broken link — do not cross. They are strings about
/// certificates rather than answers about the document, and projecting six
/// arms' worth of payload would be six more accessors for one enum.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TpdfChain {
    /// A path was built to an anchor the caller supplied and every link's
    /// signature verified.
    AnchoredTo = 0,
    /// The path ends at a self-signed certificate that is not an anchor.
    SelfSigned = 1,
    /// No issuer for some certificate was found, so the path stops.
    Incomplete = 2,
    /// A link's signature did not verify, so the path is not a path.
    Broken = 3,
    /// No anchors were supplied, so no path was attempted. Distinct from
    /// `Incomplete`: the caller declined to say what it trusts.
    NoAnchors = 4,
    /// The signer's certificate was not in the blob, so there was nothing to
    /// start from.
    NoSignerCertificate = 5,
    /// The path was not walked, or not to its end. Why does not cross.
    NotChecked = 6,
}

impl TpdfChain {
    /// The C spelling of a facade chain result.
    fn of(chain: &Chain) -> TpdfChain {
        match chain {
            Chain::AnchoredTo { .. } => TpdfChain::AnchoredTo,
            Chain::SelfSigned { .. } => TpdfChain::SelfSigned,
            Chain::Incomplete { .. } => TpdfChain::Incomplete,
            Chain::Broken { .. } => TpdfChain::Broken,
            Chain::NoAnchors => TpdfChain::NoAnchors,
            Chain::NoSignerCertificate => TpdfChain::NoSignerCertificate,
            Chain::NotChecked(_) => TpdfChain::NotChecked,
        }
    }
}

/// Something the verdict accepted that a caller should be told about.
///
/// The payloads — how many bits the short key had, whose validity window the
/// instant fell outside — do not cross, for the same reason the chain's
/// subjects do not.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TpdfWeakness {
    /// The document digest is SHA-1, which is not collision-resistant.
    Sha1Digest = 0,
    /// The signature algorithm is SHA-1 with RSA.
    Sha1Signature = 1,
    /// The signer's RSA modulus is under 2 048 bits. How far under does not
    /// cross.
    ShortRsaKey = 2,
    /// The signature covers an earlier revision, so later ones are outside it.
    CoversOnlyARevision = 3,
    /// The `/ByteRange` did not hold up.
    CoverageSuspicious = 4,
    /// A certificate's validity window does not contain the instant the caller
    /// asked about. Whose certificate does not cross.
    OutsideValidity = 5,
    /// The signer's DSA key is short: a prime under 2 048 bits, or a subgroup
    /// under 224. How far under does not cross.
    ShortDsaKey = 6,
}

impl TpdfWeakness {
    /// The C spelling of a facade weakness.
    fn of(weakness: &Weakness) -> TpdfWeakness {
        match weakness {
            Weakness::Sha1Digest => TpdfWeakness::Sha1Digest,
            Weakness::Sha1Signature => TpdfWeakness::Sha1Signature,
            Weakness::ShortRsaKey { .. } => TpdfWeakness::ShortRsaKey,
            Weakness::CoversOnlyARevision => TpdfWeakness::CoversOnlyARevision,
            Weakness::CoverageSuspicious => TpdfWeakness::CoverageSuspicious,
            Weakness::OutsideValidity { .. } => TpdfWeakness::OutsideValidity,
            Weakness::ShortDsaKey { .. } => TpdfWeakness::ShortDsaKey,
        }
    }
}

/// An open document. Opaque to callers.
pub struct TpdfDocument {
    inner: Document,
}

/// A rendered page. Opaque to callers.
pub struct TpdfBitmap {
    inner: Bitmap,
}

/// Every signature a document carries, read. Opaque to callers.
///
/// The reading is owned rather than borrowed, so this outlives the
/// `TpdfDocument` it came from and is freed independently -- the same
/// arrangement `TpdfBitmap` has, and for the same reason.
pub struct TpdfSignatures {
    inner: Vec<Signature>,
}

/// Certificates the caller trusts, as DER. Opaque to callers.
pub struct TpdfTrustAnchors {
    inner: TrustAnchors,
}

/// One verdict per signature, in the order the signatures came in. Opaque to
/// callers.
pub struct TpdfVerdicts {
    inner: Vec<Verdict>,
}

thread_local! {
    /// The last error message, per thread so concurrent calls cannot
    /// overwrite each other's.
    static LAST_ERROR: RefCell<Option<CString>> = const { RefCell::new(None) };
}

fn set_error(message: &str) {
    crossing::forget_error();
    // What quotes a document may have a null byte of its.
    let text = CString::new(message.replace('\0', " ")).unwrap_or_default();
    LAST_ERROR.with(|slot| *slot.borrow_mut() = Some(text));
}

/// The last error message on this thread, or null.
///
/// The pointer is valid until the next call that sets an error on this
/// thread. Copy it if it must outlive that.
///
/// # Safety
///
/// The returned pointer must not be freed by the caller and must not be used
/// after another fallible call on the same thread.
#[no_mangle]
pub unsafe extern "C" fn tpdf_last_error_message() -> *const c_char {
    LAST_ERROR.with(|slot| match slot.borrow().as_ref() {
        Some(text) => text.as_ptr(),
        None => ptr::null(),
    })
}

/// The engine's version, as a static null-terminated string.
///
/// # Safety
///
/// The returned pointer is static and must not be freed.
#[no_mangle]
pub unsafe extern "C" fn tpdf_version() -> *const c_char {
    // The crate version with a null appended at compile time.
    concat!(env!("CARGO_PKG_VERSION"), "\0").as_ptr().cast()
}

/// Opens a document from bytes.
///
/// The bytes are copied once, into the buffer the document keeps, so the
/// caller may free theirs immediately.
///
/// # Safety
///
/// `bytes` must point to at least `len` readable bytes, and `out` must be a
/// valid pointer to write a handle to.
#[no_mangle]
pub unsafe extern "C" fn tpdf_document_open(
    bytes: *const u8,
    len: usize,
    out: *mut *mut TpdfDocument,
) -> TpdfStatus {
    if bytes.is_null() || out.is_null() {
        set_error("null pointer");
        return TpdfStatus::BadArgument;
    }

    // The facade builds its buffer from the borrowed slice, which is the one
    // copy: no `Vec` of it is made first.
    let data = unsafe { std::slice::from_raw_parts(bytes, len) };
    match Document::open(data) {
        Ok(inner) => {
            let handle = Box::new(TpdfDocument { inner });
            unsafe { *out = Box::into_raw(handle) };
            TpdfStatus::Ok
        }
        Err(e) => {
            set_error(&e.to_string());
            TpdfStatus::NotAPdf
        }
    }
}

/// Opens a document whose bytes the host supplies in ranges (Annex F).
///
/// The projection of `Document::open_streaming`. The engine reads a head
/// window and the tail, follows the cross-reference chain, and stops — a
/// linearized document renders its first page without the bytes past `/E`
/// ever being asked for.
///
/// `vtable.read` returning negative anywhere the open needed bytes gives
/// [`TpdfStatus::SourceMiss`], with the range named in
/// [`tpdf_last_error_message`]. That is a "fetch and retry", not a broken
/// document, and it is a different status from [`TpdfStatus::NotAPdf`] for
/// exactly that reason: calling again is the right move for one and pointless
/// for the other.
///
/// `vtable.free` is called when the document is freed, or immediately if the
/// open fails — so a host allocating its context can always pair it with
/// `free` and never leak, whichever way this returns.
///
/// # Safety
///
/// `out` must be a valid pointer to write a handle to. `ctx` is passed back
/// to the callbacks untouched and may be null if they do not need it. The
/// callbacks must be thread-safe; see [`TpdfSourceVtable`].
#[no_mangle]
pub unsafe extern "C" fn tpdf_document_open_streaming(
    vtable: TpdfSourceVtable,
    ctx: *mut c_void,
    out: *mut *mut TpdfDocument,
) -> TpdfStatus {
    if out.is_null() {
        set_error("null pointer");
        return TpdfStatus::BadArgument;
    }
    let source = match callback_source(vtable, ctx) {
        Ok(source) => source,
        Err(status) => return status,
    };
    match Document::open_streaming(source) {
        Ok(inner) => {
            let handle = Box::new(TpdfDocument { inner });
            unsafe { *out = Box::into_raw(handle) };
            TpdfStatus::Ok
        }
        Err(error) => {
            set_error(&error.to_string());
            // A range the host did not have is not the same answer as bytes
            // that are not a PDF, and flattening them would send a host
            // looking for a corrupt file when it should be fetching. Matched
            // on the variant rather than sniffed out of the message: an error
            // string is for people, and a status a caller branches on must
            // not depend on its wording.
            match error {
                tinker_pdf::OpenError::SourceUnavailable(_) => TpdfStatus::SourceMiss,
                _ => TpdfStatus::NotAPdf,
            }
        }
    }
}

/// A source of the host's callbacks, which has `ctx` from here on.
fn callback_source(
    vtable: TpdfSourceVtable,
    ctx: *mut c_void,
) -> Result<Arc<CallbackSource>, TpdfStatus> {
    let wants = match (vtable.len, vtable.read) {
        (Some(len_of), Some(_)) => {
            let len = len_of(ctx);
            return Ok(Arc::new(CallbackSource { vtable, ctx, len }));
        }
        (None, _) => "len",
        (_, None) => "read",
    };
    set_error(&format!("the source vtable has no `{wants}`"));
    // Freed here rather than leaked: the host handed over ownership of `ctx`
    // with the call, and a refusal that kept it would be a leak the host
    // cannot see and cannot reach.
    if let Some(free) = vtable.free {
        free(ctx);
    }
    Err(TpdfStatus::BadArgument)
}

/// A source of the host's own, for every call that takes a `TpdfByteSource`:
/// one that counts what is asked of it (`tpdf_counting_source_new`), for one.
///
/// `vtable.free` is called when the last document and the last source over it
/// are freed, or at once if this refuses.
///
/// # Safety
///
/// As [`tpdf_document_open_streaming`].
#[no_mangle]
pub unsafe extern "C" fn tpdf_byte_source_new(
    vtable: TpdfSourceVtable,
    ctx: *mut c_void,
    out: *mut *mut projected::TpdfByteSource,
) -> TpdfStatus {
    if out.is_null() {
        set_error("null pointer");
        return TpdfStatus::BadArgument;
    }
    let source = match callback_source(vtable, ctx) {
        Ok(source) => source as Arc<dyn tinker_pdf::ByteSource>,
        Err(status) => return status,
    };
    unsafe { crossing::hand_object(out, Some(source)) };
    TpdfStatus::Ok
}

/// Whether this document's bytes come from a [`TpdfSourceVtable`].
///
/// # Safety
///
/// `doc` must have come from one of the open calls.
#[no_mangle]
pub unsafe extern "C" fn tpdf_document_is_streamed(doc: *const TpdfDocument) -> c_int {
    let Some(doc) = (unsafe { doc.as_ref() }) else {
        return 0;
    };
    c_int::from(doc.inner.is_streamed())
}

/// Whether this document answers as an open of the same bytes from a buffer
/// would (`CosDocument::answers_as_buffered`): 1 for a document opened from
/// bytes and, for a streamed one, only when it did not open on Annex F's
/// head-only path, has warned nothing and its completed validation is
/// `Trust`; 0 otherwise, and for a null handle.
///
/// The question a host that owns a file asks to open it by the rule `tpdf`
/// follows (`docs/design/streaming-open.md`, *One rule for every path open*):
/// straight after [`tpdf_document_open_streaming`], before anything else is
/// read, keep the streamed document when this answers 1, and otherwise open
/// the file's bytes with [`tpdf_document_open`]. A yes or no, since the C ABI
/// has no ladder. Asking reads the validation's windows through the source
/// and keeps none of them; a window the source could not supply answers 0.
///
/// # Safety
///
/// `doc` must be a live handle or null.
#[no_mangle]
pub unsafe extern "C" fn tpdf_document_answers_as_buffered(doc: *const TpdfDocument) -> c_int {
    let Some(doc) = (unsafe { doc.as_ref() }) else {
        return 0;
    };
    c_int::from(doc.inner.cos().answers_as_buffered())
}

/// Frees a document handle. Null is accepted and does nothing.
///
/// # Safety
///
/// `doc` must have come from [`tpdf_document_open`] and must not be used
/// afterwards.
#[no_mangle]
pub unsafe extern "C" fn tpdf_document_free(doc: *mut TpdfDocument) {
    if !doc.is_null() {
        drop(unsafe { Box::from_raw(doc) });
    }
}

/// The number of pages, or zero if the handle is null.
///
/// # Safety
///
/// `doc` must be a live handle or null.
#[no_mangle]
pub unsafe extern "C" fn tpdf_document_page_count(doc: *const TpdfDocument) -> u32 {
    match unsafe { doc.as_ref() } {
        Some(doc) => doc.inner.page_count(),
        None => 0,
    }
}

/// Whether the document is encrypted.
///
/// # Safety
///
/// `doc` must be a live handle or null.
#[no_mangle]
pub unsafe extern "C" fn tpdf_document_is_encrypted(doc: *const TpdfDocument) -> c_int {
    match unsafe { doc.as_ref() } {
        Some(doc) => c_int::from(doc.inner.is_encrypted()),
        None => 0,
    }
}

/// Tries a password, reporting which one matched.
///
/// # Safety
///
/// `doc` must be a live handle, `password` a null-terminated string, and
/// `out_level` a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn tpdf_document_authenticate(
    doc: *mut TpdfDocument,
    password: *const c_char,
    out_level: *mut TpdfAuthLevel,
) -> TpdfStatus {
    let (Some(doc), false) = (unsafe { doc.as_mut() }, password.is_null()) else {
        set_error("null pointer");
        return TpdfStatus::BadArgument;
    };

    let Ok(password) = unsafe { CStr::from_ptr(password) }.to_str() else {
        set_error("password is not valid UTF-8");
        return TpdfStatus::BadArgument;
    };

    match doc.inner.authenticate(password) {
        Ok(level) => {
            if let Some(slot) = unsafe { out_level.as_mut() } {
                *slot = match level {
                    AuthLevel::None => TpdfAuthLevel::None,
                    AuthLevel::User => TpdfAuthLevel::User,
                    AuthLevel::Owner => TpdfAuthLevel::Owner,
                };
            }
            TpdfStatus::Ok
        }
        Err(tinker_pdf::AuthError::NotEncrypted) => {
            set_error("the document is not encrypted");
            TpdfStatus::NotEncrypted
        }
        Err(tinker_pdf::AuthError::UnsupportedHandler) => {
            set_error("unsupported security handler");
            TpdfStatus::UnsupportedHandler
        }
        Err(tinker_pdf::AuthError::WrongPassword) => {
            set_error("wrong password");
            TpdfStatus::WrongPassword
        }
    }
}

/// Whether the document permits printing, respecting the authentication
/// level. Note that PDF permissions are advisory.
///
/// # Safety
///
/// `doc` must be a live handle or null.
#[no_mangle]
pub unsafe extern "C" fn tpdf_document_may_print(doc: *const TpdfDocument) -> c_int {
    match unsafe { doc.as_ref() } {
        Some(doc) => c_int::from(doc.inner.permissions().print()),
        None => 0,
    }
}

/// A page's size in points.
///
/// # Safety
///
/// `doc` must be a live handle and the out pointers valid.
#[no_mangle]
pub unsafe extern "C" fn tpdf_page_size(
    doc: *const TpdfDocument,
    index: u32,
    out_width: *mut f64,
    out_height: *mut f64,
) -> TpdfStatus {
    let Some(doc) = (unsafe { doc.as_ref() }) else {
        set_error("null document");
        return TpdfStatus::BadArgument;
    };
    let Some(page) = doc.inner.page(index) else {
        set_error("no such page");
        return TpdfStatus::NoSuchPage;
    };

    let (w, h) = page.size();
    if let Some(slot) = unsafe { out_width.as_mut() } {
        *slot = w;
    }
    if let Some(slot) = unsafe { out_height.as_mut() } {
        *slot = h;
    }
    TpdfStatus::Ok
}

/// Extracts a page's text as a null-terminated UTF-8 string.
///
/// The caller frees the result with [`tpdf_string_free`].
///
/// # Safety
///
/// `doc` must be a live handle and `out` a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn tpdf_page_text(
    doc: *const TpdfDocument,
    index: u32,
    out: *mut *mut c_char,
) -> TpdfStatus {
    let (Some(doc), false) = (unsafe { doc.as_ref() }, out.is_null()) else {
        set_error("null pointer");
        return TpdfStatus::BadArgument;
    };
    let Some(page) = doc.inner.page(index) else {
        set_error("no such page");
        return TpdfStatus::NoSuchPage;
    };

    // A page's text may contain a null byte only if the document put one
    // there; replacing it keeps the C string well formed.
    let text = page.text().plain_text().replace('\0', " ");
    unsafe { *out = text_for_host(&text) };
    TpdfStatus::Ok
}

/// How many bytes stand before a text this library hands over: its length,
/// which a null byte inside it would hide.
const BEFORE_TEXT: usize = size_of::<usize>();

/// `text` as a host gets it: its bytes and a null byte after them, which
/// [`tpdf_string_free`] frees whatever is in it.
fn text_for_host(text: &str) -> *mut c_char {
    let mut own = Vec::with_capacity(BEFORE_TEXT + text.len() + 1);
    own.extend_from_slice(&text.len().to_ne_bytes());
    own.extend_from_slice(text.as_bytes());
    own.push(0);
    let own = Box::into_raw(own.into_boxed_slice()).cast::<u8>();
    // SAFETY: the allocation is longer than what stands before the text.
    unsafe { own.add(BEFORE_TEXT) }.cast()
}

/// Frees a string returned by this library. Null is accepted.
///
/// # Safety
///
/// `text` must have come from a function in this library that says so.
#[no_mangle]
pub unsafe extern "C" fn tpdf_string_free(text: *mut c_char) {
    if text.is_null() {
        return;
    }
    // SAFETY: `text_for_host` made it, whose length stands before it, and it is
    // freed as the one allocation it is.
    unsafe {
        let own = text.cast::<u8>().sub(BEFORE_TEXT);
        let len = own.cast::<usize>().read_unaligned();
        let whole = ptr::slice_from_raw_parts_mut(own, BEFORE_TEXT + len + 1);
        drop(Box::from_raw(whole));
    }
}

/// Supplies a font for documents that embed none.
///
/// Without one, such a document extracts its text perfectly and draws none of
/// it — the standard-14 metrics are built in, the outlines are not. The engine
/// bundles no faces and reads no font directories, so a host that wants text
/// drawn says where to find it.
///
/// The bytes are a TrueType or bare CFF program and are **copied**, so the
/// caller may free them on return. Passing the same document twice replaces
/// the previous face.
///
/// Weight and slope are chosen from the four faces given; a null pointer for
/// any of them falls back to `regular`, which is why that one is required.
///
/// # Safety
///
/// `doc` must be a live handle. Each non-null `*_data` pointer must be valid
/// for its stated length.
#[no_mangle]
pub unsafe extern "C" fn tpdf_document_set_fonts(
    doc: *mut TpdfDocument,
    regular_data: *const u8,
    regular_len: usize,
    bold_data: *const u8,
    bold_len: usize,
    italic_data: *const u8,
    italic_len: usize,
    bold_italic_data: *const u8,
    bold_italic_len: usize,
) -> TpdfStatus {
    let Some(doc) = (unsafe { doc.as_mut() }) else {
        set_error("null document");
        return TpdfStatus::BadArgument;
    };

    // Safety: each pointer is checked for null and paired with its own length,
    // which the contract above makes the caller's responsibility.
    let face = |data: *const u8, len: usize| -> Option<Vec<u8>> {
        if data.is_null() || len == 0 {
            return None;
        }
        Some(unsafe { std::slice::from_raw_parts(data, len) }.to_vec())
    };

    let Some(regular) = face(regular_data, regular_len) else {
        set_error("a regular face is required");
        return TpdfStatus::BadArgument;
    };

    let mut provider = SimpleFontProvider::new(regular);
    if let Some(bytes) = face(bold_data, bold_len) {
        provider = provider.with_bold(bytes);
    }
    if let Some(bytes) = face(italic_data, italic_len) {
        provider = provider.with_italic(bytes);
    }
    if let Some(bytes) = face(bold_italic_data, bold_italic_len) {
        provider = provider.with_bold_italic(bytes);
    }

    // `with_fonts` consumes and returns the document, and a Document is cheap
    // to clone — the bytes and the object store are shared — so replacing the
    // handle's contents costs an Arc bump rather than a reparse.
    doc.inner = doc.inner.clone().with_fonts(std::sync::Arc::new(provider));
    TpdfStatus::Ok
}

/// Draws a document's unembedded fonts with the faces the host has
/// installed: `tinker-pdf-sysfonts`' provider over `roots`, the font
/// directories or font files to read, or, given none, over the running
/// system's font directories (ruling 11, H-24;
/// `docs/design/system-fonts.md`).
///
/// Each root crosses as the ABI passes a string by length: `roots[i]` points
/// at its UTF-8 bytes, which need no terminating NUL, and `root_lens[i]` is
/// their length. With a `root_count` of 0 neither array is read, and either
/// may be null. A root that is null or not UTF-8 is
/// [`TpdfStatus::BadArgument`], naming it, and the document keeps the
/// provider it had.
///
/// Nothing is read here. The provider searches its roots at the first page
/// that asks for a face and describes every face it finds once; which face
/// answers a font, which directories are read, how far the search goes and
/// what it passes over are the crate's, and this call decides none of them.
/// Like [`tpdf_document_set_fonts`], it replaces whatever provider the
/// document had, and a build that bundles faces still asks them after it.
///
/// # Safety
///
/// `doc` must be a live handle. With a `root_count` above 0, `roots` and
/// `root_lens` must each be valid for `root_count` elements, and each
/// non-null `roots[i]` for `root_lens[i]` bytes.
#[no_mangle]
pub unsafe extern "C" fn tpdf_document_use_system_fonts(
    doc: *mut TpdfDocument,
    roots: *const *const u8,
    root_lens: *const usize,
    root_count: usize,
) -> TpdfStatus {
    let Some(doc) = (unsafe { doc.as_mut() }) else {
        set_error("null document");
        return TpdfStatus::BadArgument;
    };
    if root_count != 0 && (roots.is_null() || root_lens.is_null()) {
        set_error("null roots or root lengths array");
        return TpdfStatus::BadArgument;
    }

    let mut paths = Vec::new();
    for index in 0..root_count {
        let what = format!("root {index}");
        // Safety: both arrays hold `root_count` elements, by the contract
        // above.
        let (data, len) = unsafe { (*roots.add(index), *root_lens.add(index)) };
        let bytes = match unsafe { required_bytes(data, len, &what) } {
            Ok(bytes) => bytes,
            Err(status) => return status,
        };
        let Ok(root) = std::str::from_utf8(bytes) else {
            set_error(&format!("{what} is not valid UTF-8"));
            return TpdfStatus::BadArgument;
        };
        paths.push(std::path::PathBuf::from(root));
    }

    let provider = SystemFontProvider::new(paths);
    doc.inner = doc.inner.clone().with_fonts(Arc::new(provider));
    TpdfStatus::Ok
}

/// Renders a page.
///
/// `format` is a [`TpdfPixelFormat`]; any other number is
/// [`TpdfStatus::BadArgument`]. The caller frees the result with
/// [`tpdf_bitmap_free`].
///
/// # Safety
///
/// `doc` must be a live handle and `out` a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn tpdf_page_render(
    doc: *const TpdfDocument,
    index: u32,
    scale: f64,
    format: c_int,
    out: *mut *mut TpdfBitmap,
) -> TpdfStatus {
    let (Some(doc), false) = (unsafe { doc.as_ref() }, out.is_null()) else {
        set_error("null pointer");
        return TpdfStatus::BadArgument;
    };
    let format = match TpdfPixelFormat::checked(format, "pixel format") {
        Ok(format) => format,
        Err(status) => return status,
    };
    let Some(page) = doc.inner.page(index) else {
        set_error("no such page");
        return TpdfStatus::NoSuchPage;
    };

    let bitmap = page.render(&RenderOptions {
        scale,
        format: format.into(),
        ..RenderOptions::default()
    });
    unsafe { *out = Box::into_raw(Box::new(TpdfBitmap { inner: bitmap })) };
    TpdfStatus::Ok
}

/// A bitmap's width in pixels.
///
/// # Safety
///
/// `bitmap` must be a live handle or null.
#[no_mangle]
pub unsafe extern "C" fn tpdf_bitmap_width(bitmap: *const TpdfBitmap) -> u32 {
    unsafe { bitmap.as_ref() }.map_or(0, |b| b.inner.width)
}

/// A bitmap's height in pixels.
///
/// # Safety
///
/// `bitmap` must be a live handle or null.
#[no_mangle]
pub unsafe extern "C" fn tpdf_bitmap_height(bitmap: *const TpdfBitmap) -> u32 {
    unsafe { bitmap.as_ref() }.map_or(0, |b| b.inner.height)
}

/// A bitmap's bytes per row.
///
/// # Safety
///
/// `bitmap` must be a live handle or null.
#[no_mangle]
pub unsafe extern "C" fn tpdf_bitmap_stride(bitmap: *const TpdfBitmap) -> usize {
    unsafe { bitmap.as_ref() }.map_or(0, |b| b.inner.stride)
}

/// A borrowed pointer to a bitmap's pixels, with its length.
///
/// The pointer is valid until the bitmap is freed. It is **not** the caller's
/// to release.
///
/// # Safety
///
/// `bitmap` must be a live handle; `out_len` may be null.
#[no_mangle]
pub unsafe extern "C" fn tpdf_bitmap_data(
    bitmap: *const TpdfBitmap,
    out_len: *mut usize,
) -> *const u8 {
    let Some(bitmap) = (unsafe { bitmap.as_ref() }) else {
        return ptr::null();
    };
    if let Some(slot) = unsafe { out_len.as_mut() } {
        *slot = bitmap.inner.data.len();
    }
    bitmap.inner.data.as_ptr()
}

/// Frees a bitmap. Null is accepted.
///
/// # Safety
///
/// `bitmap` must have come from [`tpdf_page_render`] and must not be used
/// afterwards, nor must any pointer [`tpdf_bitmap_data`] returned for it.
#[no_mangle]
pub unsafe extern "C" fn tpdf_bitmap_free(bitmap: *mut TpdfBitmap) {
    if !bitmap.is_null() {
        drop(unsafe { Box::from_raw(bitmap) });
    }
}

/// What the strict structural validator found. Opaque to callers.
///
/// Owned rather than borrowed, so this outlives the [`TpdfDocument`] it came
/// from -- the [`TpdfBitmap`] and [`TpdfSignatures`] arrangement.
pub struct TpdfDefects {
    inner: Vec<tinker_pdf::Defect>,
}

/// Runs the strict structural validator over a document (ruling 13).
///
/// **This is the check that keeps four byte-identical outputs from being
/// identically wrong.** The write-parity suite compares four surfaces' bytes
/// to each other; agreement alone would be satisfied by four copies of a
/// broken file, so every saved artefact is re-opened and put through this. It
/// is first-party by ruling 13, which is precisely why it can be relied on
/// here rather than being an external step that might be skipped.
///
/// An empty result is a clean document. The caller frees the handle with
/// [`tpdf_defects_free`].
///
/// # Safety
///
/// `doc` must be a live handle and `out` a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn tpdf_document_validate(
    doc: *const TpdfDocument,
    out: *mut *mut TpdfDefects,
) -> TpdfStatus {
    let (Some(doc), false) = (unsafe { doc.as_ref() }, out.is_null()) else {
        set_error("null pointer");
        return TpdfStatus::BadArgument;
    };
    let handle = Box::new(TpdfDefects {
        inner: doc.inner.validate(),
    });
    unsafe { *out = Box::into_raw(handle) };
    TpdfStatus::Ok
}

/// How many defects were found. Zero is a clean document, and is the answer
/// for a null handle too -- but a caller that never called
/// [`tpdf_document_validate`] has not validated anything, which is why the
/// call returns a status of its own.
///
/// # Safety
///
/// `defects` must be a live handle or null.
#[no_mangle]
pub unsafe extern "C" fn tpdf_defects_count(defects: *const TpdfDefects) -> u32 {
    match unsafe { defects.as_ref() } {
        Some(defects) => count(defects.inner.len()),
        None => 0,
    }
}

/// One defect's rule name, such as `binary-comment-missing`.
///
/// The stable slug rather than the prose, because it is what a caller compares
/// and greps. The caller frees it with [`tpdf_string_free`].
///
/// # Safety
///
/// `defects` must be a live handle and `out` a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn tpdf_defect_rule(
    defects: *const TpdfDefects,
    index: u32,
    out: *mut *mut c_char,
) -> TpdfStatus {
    let Some(defects) = (unsafe { defects.as_ref() }) else {
        set_error("null defects");
        return TpdfStatus::BadArgument;
    };
    let Some(defect) = defects.inner.get(index as usize) else {
        set_error("no such defect");
        return TpdfStatus::BadArgument;
    };
    unsafe { hand_over_string(out, Some(defect.kind.as_str())) }
}

/// One defect rendered as a sentence, the facade's own wording.
///
/// The caller frees it with [`tpdf_string_free`].
///
/// # Safety
///
/// `defects` must be a live handle and `out` a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn tpdf_defect_message(
    defects: *const TpdfDefects,
    index: u32,
    out: *mut *mut c_char,
) -> TpdfStatus {
    let Some(defects) = (unsafe { defects.as_ref() }) else {
        set_error("null defects");
        return TpdfStatus::BadArgument;
    };
    let Some(defect) = defects.inner.get(index as usize) else {
        set_error("no such defect");
        return TpdfStatus::BadArgument;
    };
    unsafe { hand_over_string(out, Some(&defect.to_string())) }
}

/// Frees a validation result. Null is accepted and does nothing.
///
/// # Safety
///
/// `defects` must have come from [`tpdf_document_validate`] and must not be
/// used afterwards.
#[no_mangle]
pub unsafe extern "C" fn tpdf_defects_free(defects: *mut TpdfDefects) {
    if !defects.is_null() {
        drop(unsafe { Box::from_raw(defects) });
    }
}

// ---- signatures, read (12.8) ----------------------------------------------
//
// Reading only. The signing side is not here and is not coming here: a
// `Signer` is a host callback, and a callback across this boundary is an
// explicit non-goal of `docs/design/bindings-write.md`, which owns it.

/// Hands an optional string to C, or refuses it.
///
/// Absent is a real answer across this whole surface — a signature dictionary
/// with no `/Reason` is not an error — so absent writes a null pointer and
/// returns [`TpdfStatus::Ok`]. That is why a wrong *index* is
/// [`TpdfStatus::NoSuchSignature`] rather than a null: collapsing the two
/// would leave a caller unable to tell "the document does not say" from "you
/// asked about a signature that is not there".
unsafe fn hand_over_string(out: *mut *mut c_char, value: Option<&str>) -> TpdfStatus {
    if out.is_null() {
        set_error("null pointer");
        return TpdfStatus::BadArgument;
    }
    let Some(value) = value else {
        unsafe { *out = ptr::null_mut() };
        return TpdfStatus::Ok;
    };
    // A string in a signature dictionary may contain a null byte only if the
    // document put one there; replacing it keeps the C string well formed,
    // the same way `tpdf_page_text` does.
    unsafe { *out = text_for_host(&value.replace('\0', " ")) };
    TpdfStatus::Ok
}

/// A count as C sees it, saturating rather than wrapping.
///
/// A `usize` that does not fit a `u32` cannot arise from any document this
/// engine can hold in memory; saturating is what keeps the impossible case
/// from being a silent wrap, and there is no panic on either path.
fn count(len: usize) -> u32 {
    u32::try_from(len).unwrap_or(u32::MAX)
}

/// One signature, or the refusal that says which argument was wrong.
unsafe fn signature_at<'a>(
    signatures: *const TpdfSignatures,
    index: u32,
) -> Result<&'a Signature, TpdfStatus> {
    let Some(signatures) = (unsafe { signatures.as_ref() }) else {
        set_error("null signatures handle");
        return Err(TpdfStatus::BadArgument);
    };
    match signatures.inner.get(index as usize) {
        Some(signature) => Ok(signature),
        None => {
            set_error("no such signature");
            Err(TpdfStatus::NoSuchSignature)
        }
    }
}

/// One verdict, or the refusal that says which argument was wrong.
unsafe fn verdict_at<'a>(
    verdicts: *const TpdfVerdicts,
    index: u32,
) -> Result<&'a Verdict, TpdfStatus> {
    let Some(verdicts) = (unsafe { verdicts.as_ref() }) else {
        set_error("null verdicts handle");
        return Err(TpdfStatus::BadArgument);
    };
    match verdicts.inner.get(index as usize) {
        Some(verdict) => Ok(verdict),
        None => {
            set_error("no such signature");
            Err(TpdfStatus::NoSuchSignature)
        }
    }
}

/// The document's digital signatures (12.8), in the facade's order.
///
/// Nothing here is verified; that is [`tpdf_document_verify_signatures`]. Each
/// entry says what the file claims and what checking that claim against the
/// file established.
///
/// The handle owns its own copy, so it outlives the document it came from and
/// is freed independently with [`tpdf_signatures_free`].
///
/// # Safety
///
/// `doc` must be a live handle and `out` a valid pointer to write a handle to.
#[no_mangle]
pub unsafe extern "C" fn tpdf_document_signatures(
    doc: *const TpdfDocument,
    out: *mut *mut TpdfSignatures,
) -> TpdfStatus {
    let (Some(doc), false) = (unsafe { doc.as_ref() }, out.is_null()) else {
        set_error("null pointer");
        return TpdfStatus::BadArgument;
    };
    let handle = Box::new(TpdfSignatures {
        inner: doc.inner.signatures(),
    });
    unsafe { *out = Box::into_raw(handle) };
    TpdfStatus::Ok
}

/// How many signatures the handle holds, or zero if it is null.
///
/// This is the range every `index` below is checked against.
///
/// # Safety
///
/// `signatures` must be a live handle or null.
#[no_mangle]
pub unsafe extern "C" fn tpdf_signatures_count(signatures: *const TpdfSignatures) -> u32 {
    unsafe { signatures.as_ref() }.map_or(0, |s| count(s.inner.len()))
}

/// Frees a signatures handle. Null is accepted and does nothing.
///
/// # Safety
///
/// `signatures` must have come from [`tpdf_document_signatures`] and must not
/// be used afterwards. Strings it handed out are unaffected: each is the
/// caller's until [`tpdf_string_free`].
#[no_mangle]
pub unsafe extern "C" fn tpdf_signatures_free(signatures: *mut TpdfSignatures) {
    if !signatures.is_null() {
        drop(unsafe { Box::from_raw(signatures) });
    }
}

/// The fully qualified name of the field holding the signature (12.7.3.2).
///
/// Null on `Ok` when the signature was reached through the catalog's `/Perms`
/// rather than through a field, which is what a usage-rights signature
/// usually is. The caller frees a non-null result with [`tpdf_string_free`].
///
/// # Safety
///
/// `signatures` must be a live handle or null, and `out` a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn tpdf_signature_field_name(
    signatures: *const TpdfSignatures,
    index: u32,
    out: *mut *mut c_char,
) -> TpdfStatus {
    match unsafe { signature_at(signatures, index) } {
        Ok(signature) => unsafe { hand_over_string(out, signature.field.as_deref()) },
        Err(status) => status,
    }
}

/// `/SubFilter` exactly as the document wrote it, recognised or not.
///
/// As written rather than as recognised, because a scheme this build cannot
/// verify is still a scheme the document names, and rendering it through the
/// recognised set would turn an unknown into a silence. Null on `Ok` when the
/// dictionary has no `/SubFilter`. Freed with [`tpdf_string_free`].
///
/// # Safety
///
/// `signatures` must be a live handle or null, and `out` a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn tpdf_signature_sub_filter(
    signatures: *const TpdfSignatures,
    index: u32,
    out: *mut *mut c_char,
) -> TpdfStatus {
    match unsafe { signature_at(signatures, index) } {
        Ok(signature) => unsafe { hand_over_string(out, signature.sub_filter_name.as_deref()) },
        Err(status) => status,
    }
}

/// `/Reason`. Null on `Ok` when the dictionary has none. Freed with
/// [`tpdf_string_free`].
///
/// # Safety
///
/// `signatures` must be a live handle or null, and `out` a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn tpdf_signature_reason(
    signatures: *const TpdfSignatures,
    index: u32,
    out: *mut *mut c_char,
) -> TpdfStatus {
    match unsafe { signature_at(signatures, index) } {
        Ok(signature) => unsafe { hand_over_string(out, signature.reason.as_deref()) },
        Err(status) => status,
    }
}

/// `/Location`. Null on `Ok` when the dictionary has none. Freed with
/// [`tpdf_string_free`].
///
/// # Safety
///
/// `signatures` must be a live handle or null, and `out` a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn tpdf_signature_location(
    signatures: *const TpdfSignatures,
    index: u32,
    out: *mut *mut c_char,
) -> TpdfStatus {
    match unsafe { signature_at(signatures, index) } {
        Ok(signature) => unsafe { hand_over_string(out, signature.location.as_deref()) },
        Err(status) => status,
    }
}

/// `/Name`, the signer's own claim about who they are — not the certificate's.
///
/// Null on `Ok` when the dictionary has none. Freed with
/// [`tpdf_string_free`]. The certificate's answer to the same question is
/// [`tpdf_verdict_signer_subject`].
///
/// # Safety
///
/// `signatures` must be a live handle or null, and `out` a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn tpdf_signature_name(
    signatures: *const TpdfSignatures,
    index: u32,
    out: *mut *mut c_char,
) -> TpdfStatus {
    match unsafe { signature_at(signatures, index) } {
        Ok(signature) => unsafe { hand_over_string(out, signature.name.as_deref()) },
        Err(status) => status,
    }
}

/// What the signature's `/ByteRange` covers, checked against the file.
///
/// An out-parameter rather than a return value because a `TpdfCoverage` has no
/// spare arm to spend on "you asked wrongly", and adding one would put a
/// non-answer among three answers.
///
/// # Safety
///
/// `signatures` must be a live handle or null, and `out` a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn tpdf_signature_coverage(
    signatures: *const TpdfSignatures,
    index: u32,
    out: *mut TpdfCoverage,
) -> TpdfStatus {
    let signature = match unsafe { signature_at(signatures, index) } {
        Ok(signature) => signature,
        Err(status) => return status,
    };
    let Some(slot) = (unsafe { out.as_mut() }) else {
        set_error("null pointer");
        return TpdfStatus::BadArgument;
    };
    *slot = TpdfCoverage::of(&signature.coverage);
    TpdfStatus::Ok
}

/// Whether the signature covers every byte of the file it was read from.
///
/// Zero for a null handle and for an index past the end, which is the same
/// answer a caller gets for a signature that covers only a revision — read
/// [`tpdf_signatures_count`] first if the difference matters.
///
/// # Safety
///
/// `signatures` must be a live handle or null.
#[no_mangle]
pub unsafe extern "C" fn tpdf_signature_covers_whole_file(
    signatures: *const TpdfSignatures,
    index: u32,
) -> c_int {
    match unsafe { signature_at(signatures, index) } {
        Ok(signature) => c_int::from(signature.covers_whole_file()),
        Err(_) => 0,
    }
}

/// Whether this is a usage-rights signature (12.8.4).
///
/// One of these grants a reader capabilities and makes **no claim about the
/// document's content**. A host that reports it as "this document is signed"
/// is reporting something the file does not say.
///
/// # Safety
///
/// `signatures` must be a live handle or null.
#[no_mangle]
pub unsafe extern "C" fn tpdf_signature_is_usage_rights(
    signatures: *const TpdfSignatures,
    index: u32,
) -> c_int {
    match unsafe { signature_at(signatures, index) } {
        Ok(signature) => c_int::from(signature.is_usage_rights()),
        Err(_) => 0,
    }
}

/// The `/DocMDP` certification level (12.8.2.2): 1, 2 or 3, or **0 for none**.
///
/// Zero is also what a null handle and an index past the end return, and it
/// is the honest value for both: an ordinary approval signature certifies
/// nothing, and so does a signature that is not there. Zero is additionally
/// what a `/P` value 12.8.2.2 does not define reads as, because the facade
/// reports that as no certification rather than rounding it to the strictest.
///
/// # Safety
///
/// `signatures` must be a live handle or null.
#[no_mangle]
pub unsafe extern "C" fn tpdf_signature_certification_level(
    signatures: *const TpdfSignatures,
    index: u32,
) -> u32 {
    match unsafe { signature_at(signatures, index) } {
        Ok(signature) => signature
            .certification
            .map_or(0, |certification| u32::from(certification.level())),
        Err(_) => 0,
    }
}

/// How many spans `/ByteRange` names.
///
/// Zero when `/ByteRange` was missing or unreadable, which is also what a null
/// handle returns. 12.8.1 fixes the count at two spans for a well-formed
/// signature; anything else is why [`tpdf_signature_coverage`] exists.
///
/// # Safety
///
/// `signatures` must be a live handle or null.
#[no_mangle]
pub unsafe extern "C" fn tpdf_signature_span_count(
    signatures: *const TpdfSignatures,
    index: u32,
) -> u32 {
    match unsafe { signature_at(signatures, index) } {
        Ok(signature) => count(signature.spans.len()),
        Err(_) => 0,
    }
}

/// One span's start and length, as offsets into the file.
///
/// A span past the end of [`tpdf_signature_span_count`] is
/// [`TpdfStatus::BadArgument`] rather than `NoSuchSignature`: the signature is
/// there, the span index is not.
///
/// # Safety
///
/// `signatures` must be a live handle or null; the out pointers may each be
/// null, in which case that half of the answer is dropped.
#[no_mangle]
pub unsafe extern "C" fn tpdf_signature_span(
    signatures: *const TpdfSignatures,
    index: u32,
    span: u32,
    out_start: *mut u64,
    out_length: *mut u64,
) -> TpdfStatus {
    let signature = match unsafe { signature_at(signatures, index) } {
        Ok(signature) => signature,
        Err(status) => return status,
    };
    let Some(span) = signature.spans.get(span as usize) else {
        set_error("no such span");
        return TpdfStatus::BadArgument;
    };
    if let Some(slot) = unsafe { out_start.as_mut() } {
        *slot = span.start;
    }
    if let Some(slot) = unsafe { out_length.as_mut() } {
        *slot = span.end.saturating_sub(span.start);
    }
    TpdfStatus::Ok
}

// ---- trust anchors and verdicts --------------------------------------------

/// An empty set of trust anchors, or null if the allocation could not be made.
///
/// A handle rather than an array of pointers and lengths, for two reasons.
/// This file is handle-based throughout, and `TrustAnchors` is a facade type,
/// so a handle is a projection of something that exists rather than a shape
/// invented here. And [`tpdf_trust_anchors_add`] **refuses bytes that are not
/// a certificate**, per anchor, at the moment they are offered — a single call
/// taking an array could only report that as one aggregate failure, which
/// would leave the caller unable to say which of its certificates was the bad
/// one.
///
/// Empty is the honest default and the only one: an anchor set the engine
/// filled in would be the engine deciding what the caller trusts. A
/// verification run with no anchors reports [`TpdfChain::NoAnchors`].
///
/// # Safety
///
/// The result must be released with [`tpdf_trust_anchors_free`].
#[no_mangle]
pub unsafe extern "C" fn tpdf_trust_anchors_new() -> *mut TpdfTrustAnchors {
    Box::into_raw(Box::new(TpdfTrustAnchors {
        inner: TrustAnchors::new(),
    }))
}

/// Adds one DER certificate the caller trusts.
///
/// The bytes are copied, so the caller may free theirs immediately. Bytes that
/// do not parse as a certificate are [`TpdfStatus::BadArgument`] with the
/// parser's reason in [`tpdf_last_error_message`], and **are not kept** —
/// silently ignoring them would leave a caller believing it had supplied an
/// anchor it had not.
///
/// # Safety
///
/// `anchors` must be a live handle and `der` must point to at least `len`
/// readable bytes.
#[no_mangle]
pub unsafe extern "C" fn tpdf_trust_anchors_add(
    anchors: *mut TpdfTrustAnchors,
    der: *const u8,
    len: usize,
) -> TpdfStatus {
    let (Some(anchors), false) = (unsafe { anchors.as_mut() }, der.is_null()) else {
        set_error("null pointer");
        return TpdfStatus::BadArgument;
    };
    let bytes = unsafe { std::slice::from_raw_parts(der, len) }.to_vec();
    match anchors.inner.add(bytes) {
        Ok(()) => TpdfStatus::Ok,
        Err(reason) => {
            set_error(&reason);
            TpdfStatus::BadArgument
        }
    }
}

/// How many anchors the handle holds, or zero if it is null.
///
/// # Safety
///
/// `anchors` must be a live handle or null.
#[no_mangle]
pub unsafe extern "C" fn tpdf_trust_anchors_count(anchors: *const TpdfTrustAnchors) -> u32 {
    unsafe { anchors.as_ref() }.map_or(0, |a| count(a.inner.len()))
}

/// Frees a trust anchor handle. Null is accepted and does nothing.
///
/// # Safety
///
/// `anchors` must have come from [`tpdf_trust_anchors_new`] and must not be
/// used afterwards.
#[no_mangle]
pub unsafe extern "C" fn tpdf_trust_anchors_free(anchors: *mut TpdfTrustAnchors) {
    if !anchors.is_null() {
        drop(unsafe { Box::from_raw(anchors) });
    }
}

/// What every signature in the document turns out to prove (12.8).
///
/// One verdict per signature, in the order [`tpdf_document_signatures`]
/// returns them, so index *i* of one names the same signature as index *i* of
/// the other.
///
/// `anchors` is required and **null is refused**, not read as "no anchors":
/// an empty [`tpdf_trust_anchors_new`] handle is how a caller says it trusts
/// nothing, and reading a null pointer as that would be this crate supplying a
/// default the facade does not have (ruling 11).
///
/// `at` is the instant to judge certificate validity at, in seconds since the
/// Unix epoch, and it is read **only** when `judge_validity` is non-zero. The
/// facade takes an `Option<i64>` there and `Option` has no C spelling, so the
/// flag carries the `None`. With the flag clear, validity windows are reported
/// and nothing is judged — which is the facade's own default, because ruling 4
/// bans a clock from this engine and "expired" is a claim about now.
///
/// Two things the facade has here do not cross. A verdict repeats the
/// signature's coverage and this does not project it twice —
/// [`tpdf_signature_coverage`] at the same index is the same answer. And
/// `Verdict::is_trusted` is not here: it is a convenience the facade itself
/// calls deliberately conservative, it discards every distinction the fields
/// make, and one `int` saying `1` is exactly the shape this surface exists to
/// refuse.
///
/// The caller frees the result with [`tpdf_verdicts_free`].
///
/// # Safety
///
/// `doc` and `anchors` must be live handles and `out` a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn tpdf_document_verify_signatures(
    doc: *const TpdfDocument,
    anchors: *const TpdfTrustAnchors,
    judge_validity: c_int,
    at: i64,
    out: *mut *mut TpdfVerdicts,
) -> TpdfStatus {
    let (Some(doc), Some(anchors), false) = (
        unsafe { doc.as_ref() },
        unsafe { anchors.as_ref() },
        out.is_null(),
    ) else {
        set_error("null pointer");
        return TpdfStatus::BadArgument;
    };
    let at = (judge_validity != 0).then_some(at);
    let handle = Box::new(TpdfVerdicts {
        inner: doc.inner.verify_signatures(&anchors.inner, at),
    });
    unsafe { *out = Box::into_raw(handle) };
    TpdfStatus::Ok
}

/// How many verdicts the handle holds, or zero if it is null.
///
/// # Safety
///
/// `verdicts` must be a live handle or null.
#[no_mangle]
pub unsafe extern "C" fn tpdf_verdicts_count(verdicts: *const TpdfVerdicts) -> u32 {
    unsafe { verdicts.as_ref() }.map_or(0, |v| count(v.inner.len()))
}

/// Frees a verdicts handle. Null is accepted and does nothing.
///
/// # Safety
///
/// `verdicts` must have come from [`tpdf_document_verify_signatures`] and must
/// not be used afterwards.
#[no_mangle]
pub unsafe extern "C" fn tpdf_verdicts_free(verdicts: *mut TpdfVerdicts) {
    if !verdicts.is_null() {
        drop(unsafe { Box::from_raw(verdicts) });
    }
}

/// Whether the CMS blob could be read.
///
/// # Safety
///
/// `verdicts` must be a live handle or null, and `out` a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn tpdf_verdict_cms_state(
    verdicts: *const TpdfVerdicts,
    index: u32,
    out: *mut TpdfCmsState,
) -> TpdfStatus {
    let verdict = match unsafe { verdict_at(verdicts, index) } {
        Ok(verdict) => verdict,
        Err(status) => return status,
    };
    let Some(slot) = (unsafe { out.as_mut() }) else {
        set_error("null pointer");
        return TpdfStatus::BadArgument;
    };
    *slot = TpdfCmsState::of(&verdict.cms);
    TpdfStatus::Ok
}

/// Whether the covered bytes still hash to what was signed.
///
/// # Safety
///
/// `verdicts` must be a live handle or null, and `out` a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn tpdf_verdict_document_digest(
    verdicts: *const TpdfVerdicts,
    index: u32,
    out: *mut TpdfDocumentDigest,
) -> TpdfStatus {
    let verdict = match unsafe { verdict_at(verdicts, index) } {
        Ok(verdict) => verdict,
        Err(status) => return status,
    };
    let Some(slot) = (unsafe { out.as_mut() }) else {
        set_error("null pointer");
        return TpdfStatus::BadArgument;
    };
    *slot = TpdfDocumentDigest::of(&verdict.document_digest);
    TpdfStatus::Ok
}

/// Whether the signature verifies against the signer's own key.
///
/// # Safety
///
/// `verdicts` must be a live handle or null, and `out` a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn tpdf_verdict_signature_check(
    verdicts: *const TpdfVerdicts,
    index: u32,
    out: *mut TpdfSignatureCheck,
) -> TpdfStatus {
    let verdict = match unsafe { verdict_at(verdicts, index) } {
        Ok(verdict) => verdict,
        Err(status) => return status,
    };
    let Some(slot) = (unsafe { out.as_mut() }) else {
        set_error("null pointer");
        return TpdfStatus::BadArgument;
    };
    *slot = TpdfSignatureCheck::of(&verdict.signature);
    TpdfStatus::Ok
}

/// How far the certificate chain reached.
///
/// # Safety
///
/// `verdicts` must be a live handle or null, and `out` a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn tpdf_verdict_chain(
    verdicts: *const TpdfVerdicts,
    index: u32,
    out: *mut TpdfChain,
) -> TpdfStatus {
    let verdict = match unsafe { verdict_at(verdicts, index) } {
        Ok(verdict) => verdict,
        Err(status) => return status,
    };
    let Some(slot) = (unsafe { out.as_mut() }) else {
        set_error("null pointer");
        return TpdfStatus::BadArgument;
    };
    *slot = TpdfChain::of(&verdict.chain);
    TpdfStatus::Ok
}

/// The signer's certificate subject, rendered per RFC 4514.
///
/// Null on `Ok` when the verdict names no signer — the certificate was not in
/// the blob, or there was no readable CMS at all. Freed with
/// [`tpdf_string_free`]. This is what the *certificate* says; `/Name`
/// ([`tpdf_signature_name`]) is what the signer typed.
///
/// # Safety
///
/// `verdicts` must be a live handle or null, and `out` a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn tpdf_verdict_signer_subject(
    verdicts: *const TpdfVerdicts,
    index: u32,
    out: *mut *mut c_char,
) -> TpdfStatus {
    match unsafe { verdict_at(verdicts, index) } {
        Ok(verdict) => unsafe {
            hand_over_string(out, verdict.signer.as_ref().map(|s| s.subject.as_str()))
        },
        Err(status) => status,
    }
}

/// The signer's certificate issuer, rendered per RFC 4514.
///
/// Null on `Ok` when the verdict names no signer. Freed with
/// [`tpdf_string_free`].
///
/// # Safety
///
/// `verdicts` must be a live handle or null, and `out` a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn tpdf_verdict_signer_issuer(
    verdicts: *const TpdfVerdicts,
    index: u32,
    out: *mut *mut c_char,
) -> TpdfStatus {
    match unsafe { verdict_at(verdicts, index) } {
        Ok(verdict) => unsafe {
            hand_over_string(out, verdict.signer.as_ref().map(|s| s.issuer.as_str()))
        },
        Err(status) => status,
    }
}

/// The signer certificate's `notBefore` and `notAfter`, as seconds since the
/// Unix epoch.
///
/// Returns 1 when a signer was named and the window was written, and 0 for a
/// null handle, an index past the end, or a verdict with no signer — so this
/// doubles as "is there a signer certificate at all". It is a window, not a
/// judgement: whether the instant a caller cares about falls inside it is the
/// caller's to decide, unless it asked
/// [`tpdf_document_verify_signatures`] to judge, in which case a miss is
/// [`TpdfWeakness::OutsideValidity`].
///
/// # Safety
///
/// `verdicts` must be a live handle or null; either out pointer may be null,
/// in which case that half of the window is dropped.
#[no_mangle]
pub unsafe extern "C" fn tpdf_verdict_signer_validity(
    verdicts: *const TpdfVerdicts,
    index: u32,
    out_not_before: *mut i64,
    out_not_after: *mut i64,
) -> c_int {
    let Ok(verdict) = (unsafe { verdict_at(verdicts, index) }) else {
        return 0;
    };
    let Some(signer) = verdict.signer.as_ref() else {
        return 0;
    };
    if let Some(slot) = unsafe { out_not_before.as_mut() } {
        *slot = signer.validity.0;
    }
    if let Some(slot) = unsafe { out_not_after.as_mut() } {
        *slot = signer.validity.1;
    }
    1
}

/// How many weaknesses the verdict names, or zero if the handle is null or the
/// index is past the end.
///
/// # Safety
///
/// `verdicts` must be a live handle or null.
#[no_mangle]
pub unsafe extern "C" fn tpdf_verdict_weakness_count(
    verdicts: *const TpdfVerdicts,
    index: u32,
) -> u32 {
    match unsafe { verdict_at(verdicts, index) } {
        Ok(verdict) => count(verdict.weaknesses.len()),
        Err(_) => 0,
    }
}

/// One weakness by position.
///
/// A `weakness` past [`tpdf_verdict_weakness_count`] is
/// [`TpdfStatus::BadArgument`] rather than `NoSuchSignature`: the verdict is
/// there, the weakness index is not.
///
/// # Safety
///
/// `verdicts` must be a live handle or null, and `out` a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn tpdf_verdict_weakness(
    verdicts: *const TpdfVerdicts,
    index: u32,
    weakness: u32,
    out: *mut TpdfWeakness,
) -> TpdfStatus {
    let verdict = match unsafe { verdict_at(verdicts, index) } {
        Ok(verdict) => verdict,
        Err(status) => return status,
    };
    let Some(found) = verdict.weaknesses.get(weakness as usize) else {
        set_error("no such weakness");
        return TpdfStatus::BadArgument;
    };
    let Some(slot) = (unsafe { out.as_mut() }) else {
        set_error("null pointer");
        return TpdfStatus::BadArgument;
    };
    *slot = TpdfWeakness::of(found);
    TpdfStatus::Ok
}

// ---- writing: the editor (gap 32 milestone 2) -----------------------------
//
// `docs/design/bindings-write.md`. The distance between the read surface above
// and this one was never capability -- `DocumentEditor` and `DocumentBuilder`
// have been on the facade since gap 26 -- but *shape*: their transactional and
// page-building APIs take closures, and a closure does not cross this
// boundary. Ruling 11 says the facade grows the closure-free equivalents
// first, so it did (`checkpoint`/`restore`, `begin_page`/`push_page`), and
// everything below is a mechanical wrapping of a Rust API that already exists.
//
// **Threading.** A `TpdfDocument` may be used from any thread because a
// `Document` is `Send + Sync` and every read borrows. An editor and a builder
// are *mutable state*: the calls below take `&mut`, so two threads calling
// into one handle at once is the same data race it would be in Rust, and the
// C ABI cannot stop it. One handle per thread, or the caller's own lock.
// Handles remain freeable from any thread.

/// An editor over an open document. Opaque to callers.
///
/// Independent of the [`TpdfDocument`] it came from: `Document::editor()`
/// clones the shared `Arc<CosDocument>`, so freeing the document first is
/// legal and the .NET `SafeHandle`s need no parent-child keep-alive. That is a
/// property of the facade rather than a promise this crate keeps, which is why
/// there is a test called
/// `an_editor_outlives_the_document_it_came_from`.
pub struct TpdfEditor {
    inner: Consumable<DocumentEditor>,
}

/// The editor a handle holds, for a call that reads it: null is refused, and
/// one that a call has used up, by its name.
unsafe fn read_by<'a>(editor: *const TpdfEditor) -> Result<&'a DocumentEditor, TpdfStatus> {
    match unsafe { editor.as_ref() } {
        Some(editor) => editor.inner.borrow("editor"),
        None => {
            set_error("null editor");
            Err(TpdfStatus::BadArgument)
        }
    }
}

/// The same, for a call that changes it.
unsafe fn edited<'a>(editor: *mut TpdfEditor) -> Result<&'a mut DocumentEditor, TpdfStatus> {
    match unsafe { editor.as_mut() } {
        Some(editor) => editor.inner.borrow_mut("editor"),
        None => {
            set_error("null editor");
            Err(TpdfStatus::BadArgument)
        }
    }
}

/// An editor's state, taken as a value. Opaque to callers.
///
/// The closure-free half of `DocumentEditor::transaction`. There is no "open"
/// state here to leave dangling: taking one changes nothing, freeing one
/// commits nothing because nothing was pending, and restoring is idempotent.
pub struct TpdfCheckpoint {
    inner: EditCheckpoint,
}

/// Bytes the engine produced. Opaque to callers.
///
/// [`tpdf_buffer_data`] borrows until [`tpdf_buffer_free`], exactly the
/// [`TpdfBitmap`] arrangement and for the same reason: the engine allocates
/// and the matching free releases.
pub struct TpdfBuffer {
    inner: Vec<u8>,
}

/// Widgets a fill wrote a value for and could not draw. Opaque to callers.
///
/// **The fourth outcome, and it must not flatten into failure.** A field that
/// appears on two pages has two widgets; ruling 2 degrades rather than failing,
/// so the value is written and the widgets that can be drawn are drawn. What
/// ruling 2 does not licence is silence, and ruling 10 says the degradation
/// names its object -- so [`tpdf_editor_fill_field`] returns
/// [`TpdfStatus::Ok`] *and* a report the caller iterates. An empty report is
/// the ordinary case and is not an error; a non-empty one is a document that
/// looks filled and is not wholly drawn.
pub struct TpdfFillReport {
    inner: Vec<SkippedWidget>,
}

/// What is wrong with a widget an appearance could not be written for.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TpdfWidgetDefect {
    /// 12.5.2 Table 164: `/Rect` is required for every annotation and this one
    /// has none, or none that is a usable rectangle. There is no box to lay
    /// the value out in and nowhere on the page to draw it.
    RectMissing = 0,
}

impl TpdfWidgetDefect {
    /// The C spelling of a facade widget defect.
    fn of(defect: WidgetDefect) -> TpdfWidgetDefect {
        match defect {
            WidgetDefect::RectMissing => TpdfWidgetDefect::RectMissing,
        }
    }
}

/// Which shape of output a save produces (7.5.6).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TpdfWriteMode {
    /// Emit every object afresh, each under the number it has.
    Rewrite = 0,
    /// Append changed objects to the original bytes, so the original survives
    /// as a prefix and a signature over it still covers what it covered
    /// (12.8.1).
    Incremental = 1,
}

raw_enum!(TpdfWriteMode {
    Rewrite,
    Incremental
});

impl From<TpdfWriteMode> for WriteMode {
    fn from(value: TpdfWriteMode) -> Self {
        match value {
            TpdfWriteMode::Rewrite => WriteMode::Rewrite,
            TpdfWriteMode::Incremental => WriteMode::Incremental,
        }
    }
}

/// How to encrypt on save, as C sees `Encryption`.
///
/// **No entropy default, ever.** `entropy` is 48 caller-supplied bytes -- the
/// 32-byte file key and two 8-byte salts -- because this engine has no opinion
/// about where randomness comes from and `wasm32-unknown-unknown` has no
/// source of it at all. A binding that invented one would violate ruling 11
/// and hide the single input that makes encrypted output non-reproducible.
/// Passing predictable bytes produces a predictably weak document, which is
/// the caller's decision and an honest one.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct TpdfEncryption {
    /// The password a reader needs to open the document, as a null-terminated
    /// UTF-8 string. Null or empty means none.
    pub user_password: *const c_char,
    /// The password that lifts the document's restrictions. Null or empty
    /// means none, and then the user password is the owner's too — the
    /// facade's rule (`Encryption::owner_password`), because an owner
    /// password written as the empty string would open the file with every
    /// permission for anybody who tries the empty password, as every reader
    /// does first.
    pub owner_password: *const c_char,
    /// The permission bits, as `/P` stores them.
    pub permissions: i32,
    /// Exactly [`TPDF_ENTROPY_LEN`] bytes of randomness.
    pub entropy: *const u8,
    /// How many bytes `entropy` points at. Anything but
    /// [`TPDF_ENTROPY_LEN`] is [`TpdfStatus::BadArgument`]: a short buffer
    /// read to 48 would encrypt with whatever followed it in the caller's
    /// address space, which is the worst possible way to be "random".
    pub entropy_len: usize,
}

/// The number of entropy bytes an encrypted save requires: 32 for the file key
/// and 8 for each of the two salts.
pub const TPDF_ENTROPY_LEN: usize = 48;

/// Options for writing, as C sees `WriteOptions`.
///
/// The `bool`s and the version pair are widened to integers so the layout has
/// no packing surprises for a hand-written P/Invoke. An option of the
/// facade's that this struct does not carry yet crosses at its default. Fill
/// it with [`tpdf_write_options_init`] and change what you mean, rather than
/// zeroing it: a zeroed struct is a *rewrite* at version 0.0, which is not the
/// facade's default and not a version any reader knows.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct TpdfWriteOptions {
    /// Rewrite or incremental: a [`TpdfWriteMode`]. Any other number is
    /// [`TpdfStatus::BadArgument`].
    pub mode: c_int,
    /// Lay the file out for the first page to arrive first (Annex F). A
    /// request rather than a guarantee: it is quietly dropped for an
    /// incremental update and for a document with no catalog or no pages,
    /// because a file that claims `/Linearized` and is not is worse than an
    /// ordinary one.
    pub linearize: c_int,
    /// The major PDF version to declare in the header, on a rewrite.
    pub version_major: u32,
    /// The minor version. Above 255 either is [`TpdfStatus::BadArgument`];
    /// the facade holds them in a byte each.
    pub version_minor: u32,
    /// Pack eligible objects into object streams (7.5.7).
    pub object_streams: c_int,
    /// Compress content streams the caller has not already encoded.
    pub compress: c_int,
    /// Drop objects nothing reaches from the trailer, on a rewrite.
    pub garbage_collect: c_int,
    /// Encryption, or null for none. Borrowed for the duration of the call
    /// only; the passwords and entropy are copied out of it before it returns.
    pub encryption: *const TpdfEncryption,
}

/// Fills a [`TpdfWriteOptions`] with the facade's own defaults.
///
/// `WriteOptions::default()`, projected -- rewrite, not linearized, version
/// 1.7, no object streams, compressed, no encryption, no garbage collection.
/// A C caller should not have to know those, and a C caller who guesses them
/// wrong writes a different file than a Rust caller with the same intent,
/// which is the whole failure the write-parity suite exists to catch.
///
/// # Safety
///
/// `out` must be a valid pointer to a `TpdfWriteOptions` to write.
#[no_mangle]
pub unsafe extern "C" fn tpdf_write_options_init(out: *mut TpdfWriteOptions) -> TpdfStatus {
    let Some(slot) = (unsafe { out.as_mut() }) else {
        set_error("null pointer");
        return TpdfStatus::BadArgument;
    };
    let defaults = WriteOptions::default();
    *slot = TpdfWriteOptions {
        mode: match defaults.mode {
            WriteMode::Rewrite => TpdfWriteMode::Rewrite,
            WriteMode::Incremental => TpdfWriteMode::Incremental,
        } as c_int,
        linearize: c_int::from(defaults.linearize),
        version_major: u32::from(defaults.version.0),
        version_minor: u32::from(defaults.version.1),
        object_streams: c_int::from(defaults.object_streams),
        compress: c_int::from(defaults.compress),
        garbage_collect: c_int::from(defaults.garbage_collect),
        encryption: ptr::null(),
    };
    TpdfStatus::Ok
}

/// A C string as an owned `String`, or a refusal.
///
/// Null and non-UTF-8 are both [`TpdfStatus::BadArgument`], because the facade
/// takes `&str` and there is no lossy answer that is not a guess about what
/// the caller meant.
unsafe fn required_str(value: *const c_char, what: &str) -> Result<String, TpdfStatus> {
    if value.is_null() {
        set_error(&format!("{what} is null"));
        return Err(TpdfStatus::BadArgument);
    }
    match unsafe { CStr::from_ptr(value) }.to_str() {
        Ok(text) => Ok(text.to_string()),
        Err(_) => {
            set_error(&format!("{what} is not valid UTF-8"));
            Err(TpdfStatus::BadArgument)
        }
    }
}

/// The same, for a pointer that is allowed to be absent.
unsafe fn optional_str(value: *const c_char, what: &str) -> Result<String, TpdfStatus> {
    if value.is_null() {
        return Ok(String::new());
    }
    unsafe { required_str(value, what) }
}

/// The facade's `WriteOptions` from the C struct, or a refusal.
unsafe fn write_options(options: *const TpdfWriteOptions) -> Result<WriteOptions, TpdfStatus> {
    let Some(options) = (unsafe { options.as_ref() }) else {
        set_error("null write options");
        return Err(TpdfStatus::BadArgument);
    };
    let mode = TpdfWriteMode::checked(options.mode, "write mode")?;

    let (Ok(major), Ok(minor)) = (
        u8::try_from(options.version_major),
        u8::try_from(options.version_minor),
    ) else {
        set_error("a PDF version component does not fit in a byte");
        return Err(TpdfStatus::BadArgument);
    };

    let encryption = match unsafe { options.encryption.as_ref() } {
        None => None,
        Some(encryption) => {
            if encryption.entropy.is_null() || encryption.entropy_len != TPDF_ENTROPY_LEN {
                set_error(&format!(
                    "encryption needs exactly {TPDF_ENTROPY_LEN} bytes of caller-supplied entropy"
                ));
                return Err(TpdfStatus::BadArgument);
            }
            // Safety: the length was just checked against the one value this
            // field is allowed to hold, and the pointer against null.
            let bytes = unsafe { std::slice::from_raw_parts(encryption.entropy, TPDF_ENTROPY_LEN) };
            let mut entropy = [0u8; TPDF_ENTROPY_LEN];
            entropy.copy_from_slice(bytes);
            Some(Encryption {
                user_password: unsafe { optional_str(encryption.user_password, "user password") }?,
                owner_password: unsafe {
                    optional_str(encryption.owner_password, "owner password")
                }?,
                permissions: encryption.permissions,
                entropy,
            })
        }
    };

    Ok(WriteOptions {
        mode: mode.into(),
        linearize: options.linearize != 0,
        version: (major, minor),
        object_streams: options.object_streams != 0,
        compress: options.compress != 0,
        garbage_collect: options.garbage_collect != 0,
        encryption,
        // The rest are not projected yet: `TpdfWriteOptions` is a C struct
        // whose layout the header and every binding pin, and a field added
        // there is a layout change owed to the bindings row (SU-12) rather
        // than made in passing. The facade's defaults are what cross until
        // then.
        ..WriteOptions::default()
    })
}

/// The status a `FillError` crosses as.
fn fill_status(error: FillError) -> TpdfStatus {
    match error {
        FillError::NoSuchField => TpdfStatus::NoSuchField,
        FillError::ValueRefused => TpdfStatus::ValueRefused,
        FillError::FieldUnreadable => TpdfStatus::FieldUnreadable,
    }
}

/// A refused edit, with the provenance ruling 10 asks for.
///
/// The facade said `false` or `None` and named no reason; what this can still
/// say is which call refused and what it was given, which is the difference
/// between a debuggable failure and a number.
fn refused(call: &str, detail: &str) -> TpdfStatus {
    set_error(&format!("{call} refused: {detail}"));
    TpdfStatus::EditRefused
}

/// Opens an editor over a document.
///
/// The editor is independent of `doc`: freeing the document first is legal,
/// because the editor holds its own reference to the shared object store.
/// Edits are held in the editor until [`tpdf_editor_save`] and never touch
/// the document handle.
///
/// The caller frees the result with [`tpdf_editor_free`].
///
/// # Safety
///
/// `doc` must be a live handle and `out` a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn tpdf_document_editor(
    doc: *const TpdfDocument,
    out: *mut *mut TpdfEditor,
) -> TpdfStatus {
    let (Some(doc), false) = (unsafe { doc.as_ref() }, out.is_null()) else {
        set_error("null pointer");
        return TpdfStatus::BadArgument;
    };
    let handle = Box::new(TpdfEditor {
        inner: Consumable::new(doc.inner.editor()),
    });
    unsafe { *out = Box::into_raw(handle) };
    TpdfStatus::Ok
}

/// Frees an editor. Null is accepted and does nothing.
///
/// Pending edits are discarded, because an editor holds them and nothing else
/// does. Nothing is written to any document.
///
/// # Safety
///
/// `editor` must have come from [`tpdf_document_editor`] and must not be used
/// afterwards.
#[no_mangle]
pub unsafe extern "C" fn tpdf_editor_free(editor: *mut TpdfEditor) {
    if !editor.is_null() {
        drop(unsafe { Box::from_raw(editor) });
    }
}

/// Whether anything has been changed, or zero if the handle is null.
///
/// # Safety
///
/// `editor` must be a live handle or null.
#[no_mangle]
pub unsafe extern "C" fn tpdf_editor_is_dirty(editor: *const TpdfEditor) -> c_int {
    match unsafe { editor.as_ref() }.and_then(|editor| editor.inner.inner.as_ref()) {
        Some(editor) => c_int::from(editor.is_dirty()),
        None => 0,
    }
}

/// How many pages the document has *as this editor sees it*, or zero if the
/// handle is null.
///
/// Not the same as [`tpdf_document_page_count`] once a page has been inserted
/// or deleted here, which is exactly why it exists: a caller checking an index
/// before an edit must check it against the edit's own view.
///
/// # Safety
///
/// `editor` must be a live handle or null.
#[no_mangle]
pub unsafe extern "C" fn tpdf_editor_page_count(editor: *const TpdfEditor) -> u32 {
    match unsafe { editor.as_ref() }.and_then(|editor| editor.inner.inner.as_ref()) {
        Some(editor) => count(editor.page_refs().len()),
        None => 0,
    }
}

/// Removes a page.
///
/// # Safety
///
/// `editor` must be a live handle.
#[no_mangle]
pub unsafe extern "C" fn tpdf_editor_delete_page(
    editor: *mut TpdfEditor,
    index: u32,
) -> TpdfStatus {
    let editor = match unsafe { edited(editor) } {
        Ok(editor) => editor,
        Err(status) => return status,
    };
    if editor.delete_page(index) {
        TpdfStatus::Ok
    } else {
        refused("delete_page", &format!("index {index}"))
    }
}

/// Moves a page to a new position.
///
/// # Safety
///
/// `editor` must be a live handle.
#[no_mangle]
pub unsafe extern "C" fn tpdf_editor_move_page(
    editor: *mut TpdfEditor,
    from: u32,
    to: u32,
) -> TpdfStatus {
    let editor = match unsafe { edited(editor) } {
        Ok(editor) => editor,
        Err(status) => return status,
    };
    if editor.move_page(from, to) {
        TpdfStatus::Ok
    } else {
        refused("move_page", &format!("from {from} to {to}"))
    }
}

/// Rotates a page by a quarter-turn multiple, relative to its current
/// rotation. Any other turn is [`TpdfStatus::EditRefused`], as the facade
/// refuses it, and changes nothing.
///
/// # Safety
///
/// `editor` must be a live handle.
#[no_mangle]
pub unsafe extern "C" fn tpdf_editor_rotate_page(
    editor: *mut TpdfEditor,
    index: u32,
    degrees: i64,
) -> TpdfStatus {
    let editor = match unsafe { edited(editor) } {
        Ok(editor) => editor,
        Err(status) => return status,
    };
    if editor.rotate_page(index, degrees) {
        TpdfStatus::Ok
    } else {
        refused("rotate_page", &format!("index {index}, {degrees} degrees"))
    }
}

/// Inserts a blank page of the given size at `index`, which may equal the page
/// count to append.
///
/// # Safety
///
/// `editor` must be a live handle.
#[no_mangle]
pub unsafe extern "C" fn tpdf_editor_insert_page(
    editor: *mut TpdfEditor,
    index: u32,
    width: f64,
    height: f64,
) -> TpdfStatus {
    let editor = match unsafe { edited(editor) } {
        Ok(editor) => editor,
        Err(status) => return status,
    };
    if editor.insert_page(index, width, height).is_some() {
        TpdfStatus::Ok
    } else {
        refused(
            "insert_page",
            &format!("index {index}, {width} by {height}"),
        )
    }
}

/// Sets a page's `/CropBox` (14.11.2), in the page's own user space.
///
/// # Safety
///
/// `editor` must be a live handle.
#[no_mangle]
pub unsafe extern "C" fn tpdf_editor_set_crop_box(
    editor: *mut TpdfEditor,
    index: u32,
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
) -> TpdfStatus {
    let editor = match unsafe { edited(editor) } {
        Ok(editor) => editor,
        Err(status) => return status,
    };
    if editor.set_crop_box(index, x0, y0, x1, y1) {
        TpdfStatus::Ok
    } else {
        refused(
            "set_crop_box",
            &format!("index {index}, [{x0} {y0} {x1} {y1}]"),
        )
    }
}

/// Appends operators to a page's content stream.
///
/// # Safety
///
/// `editor` must be a live handle and `operators` must point to at least
/// `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn tpdf_editor_append_content(
    editor: *mut TpdfEditor,
    page: u32,
    operators: *const u8,
    len: usize,
) -> TpdfStatus {
    if editor.is_null() || operators.is_null() {
        set_error("null pointer");
        return TpdfStatus::BadArgument;
    }
    let editor = match unsafe { edited(editor) } {
        Ok(editor) => editor,
        Err(status) => return status,
    };
    let operators = unsafe { std::slice::from_raw_parts(operators, len) };
    if editor.append_content(page, operators) {
        TpdfStatus::Ok
    } else {
        refused("append_content", &format!("page {page}"))
    }
}

/// How many form fields the document has, or zero if the handle is null.
///
/// # Safety
///
/// `editor` must be a live handle or null.
#[no_mangle]
pub unsafe extern "C" fn tpdf_editor_field_count(editor: *const TpdfEditor) -> u32 {
    match unsafe { editor.as_ref() }.and_then(|editor| editor.inner.inner.as_ref()) {
        Some(editor) => count(editor.fields().len()),
        None => 0,
    }
}

/// A field's fully qualified name (12.7.3.2), as a null-terminated UTF-8
/// string the caller frees with [`tpdf_string_free`].
///
/// # Safety
///
/// `editor` must be a live handle and `out` a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn tpdf_editor_field_name(
    editor: *const TpdfEditor,
    index: u32,
    out: *mut *mut c_char,
) -> TpdfStatus {
    let editor = match unsafe { read_by(editor) } {
        Ok(editor) => editor,
        Err(status) => return status,
    };
    let fields = editor.fields();
    let Some(field) = fields.get(index as usize) else {
        set_error("no such field");
        return TpdfStatus::NoSuchField;
    };
    unsafe { hand_over_string(out, Some(&field.name)) }
}

/// A field's current value as text, as a null-terminated UTF-8 string the
/// caller frees with [`tpdf_string_free`].
///
/// A field with no value yields an empty string rather than null: "the field
/// is empty" is an answer, and the absent answer on this surface is reserved
/// for things a document genuinely does not say.
///
/// # Safety
///
/// `editor` must be a live handle and `out` a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn tpdf_editor_field_value(
    editor: *const TpdfEditor,
    index: u32,
    out: *mut *mut c_char,
) -> TpdfStatus {
    let editor = match unsafe { read_by(editor) } {
        Ok(editor) => editor,
        Err(status) => return status,
    };
    let fields = editor.fields();
    let Some(field) = fields.get(index as usize) else {
        set_error("no such field");
        return TpdfStatus::NoSuchField;
    };
    let text = field.value.as_text();
    unsafe { hand_over_string(out, Some(&text)) }
}

/// Fills a text or choice field, reporting the widgets it could not draw.
///
/// Three outcomes and not two:
///
/// - a non-`Ok` status -- **nothing was written at all**, and the status says
///   why ([`TpdfStatus::NoSuchField`], [`TpdfStatus::ValueRefused`],
///   [`TpdfStatus::FieldUnreadable`]);
/// - `Ok` with a report of zero entries -- `/V` was written and every widget's
///   appearance was regenerated;
/// - `Ok` with a report of some entries -- `/V` was written, and those widgets
///   were left showing whatever they were showing before, because 12.5.2's
///   required `/Rect` is missing from them.
///
/// The third is the one a `bool` cannot express and the one this exists for.
/// A caller that wants all-or-nothing checks the count is zero and restores a
/// checkpoint if it is not, which is what
/// `DocumentEditor::set_field_value` does in Rust.
///
/// `out_report` is always written on `Ok`, never null on `Ok`, and is freed
/// with [`tpdf_fill_report_free`]. A caller that does not want it may pass
/// null for `out_report`, in which case the report is dropped -- but a caller
/// who does that has chosen not to know, which is the silence ruling 10 is
/// against.
///
/// # Safety
///
/// `editor` must be a live handle, `name` and `value` null-terminated UTF-8,
/// and `out_report` a valid pointer or null.
#[no_mangle]
pub unsafe extern "C" fn tpdf_editor_fill_field(
    editor: *mut TpdfEditor,
    name: *const c_char,
    value: *const c_char,
    out_report: *mut *mut TpdfFillReport,
) -> TpdfStatus {
    let editor = match unsafe { edited(editor) } {
        Ok(editor) => editor,
        Err(status) => return status,
    };
    let name = match unsafe { required_str(name, "field name") } {
        Ok(name) => name,
        Err(status) => return status,
    };
    let value = match unsafe { required_str(value, "field value") } {
        Ok(value) => value,
        Err(status) => return status,
    };

    match editor.fill_field(&name, &value) {
        Ok(skipped) => {
            if let Some(slot) = unsafe { out_report.as_mut() } {
                *slot = Box::into_raw(Box::new(TpdfFillReport { inner: skipped }));
            }
            TpdfStatus::Ok
        }
        Err(error) => {
            set_error(&format!("{name}: {error}"));
            fill_status(error)
        }
    }
}

/// Ticks or clears a checkbox by its fully qualified name.
///
/// # Safety
///
/// `editor` must be a live handle and `name` null-terminated UTF-8.
#[no_mangle]
pub unsafe extern "C" fn tpdf_editor_set_checkbox(
    editor: *mut TpdfEditor,
    name: *const c_char,
    on: c_int,
) -> TpdfStatus {
    let editor = match unsafe { edited(editor) } {
        Ok(editor) => editor,
        Err(status) => return status,
    };
    let name = match unsafe { required_str(name, "field name") } {
        Ok(name) => name,
        Err(status) => return status,
    };
    if editor.set_checkbox(&name, on != 0) {
        TpdfStatus::Ok
    } else {
        refused("set_checkbox", &format!("field {name:?}"))
    }
}

/// Selects one option of a radio group (12.7.4.2).
///
/// # Safety
///
/// `editor` must be a live handle, and `name` and `option` null-terminated
/// UTF-8.
#[no_mangle]
pub unsafe extern "C" fn tpdf_editor_select_radio(
    editor: *mut TpdfEditor,
    name: *const c_char,
    option: *const c_char,
) -> TpdfStatus {
    let editor = match unsafe { edited(editor) } {
        Ok(editor) => editor,
        Err(status) => return status,
    };
    let name = match unsafe { required_str(name, "field name") } {
        Ok(name) => name,
        Err(status) => return status,
    };
    let option = match unsafe { required_str(option, "option") } {
        Ok(option) => option,
        Err(status) => return status,
    };
    if editor.select_radio(&name, &option) {
        TpdfStatus::Ok
    } else {
        refused(
            "select_radio",
            &format!("field {name:?}, option {option:?}"),
        )
    }
}

/// Takes this editor's state as a value, for [`tpdf_editor_restore`] to put
/// back.
///
/// The closure-free half of `DocumentEditor::transaction`, which is
/// checkpoint -> body -> restore on failure. Taking one changes nothing about
/// the editor, and holding one across any number of further edits is fine: it
/// is a copy, not a borrow, and the copy is of the *edits* rather than of the
/// document.
///
/// The caller frees the result with [`tpdf_checkpoint_free`]. Freeing one
/// commits nothing, because nothing was pending.
///
/// # Safety
///
/// `editor` must be a live handle and `out` a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn tpdf_editor_checkpoint(
    editor: *const TpdfEditor,
    out: *mut *mut TpdfCheckpoint,
) -> TpdfStatus {
    if editor.is_null() || out.is_null() {
        set_error("null pointer");
        return TpdfStatus::BadArgument;
    }
    let editor = match unsafe { read_by(editor) } {
        Ok(editor) => editor,
        Err(status) => return status,
    };
    let handle = Box::new(TpdfCheckpoint {
        inner: editor.checkpoint(),
    });
    unsafe { *out = Box::into_raw(handle) };
    TpdfStatus::Ok
}

/// Puts an editor back to what a checkpoint recorded.
///
/// Restores objects written, objects deleted, the page order and the
/// object-number counter -- the same four a rolled-back
/// `DocumentEditor::transaction` restores, because it is the same function.
///
/// **Idempotent**, which is what makes it safe here: a host language's
/// `finally` may run after its own `catch` has already restored, and
/// restoring twice is restoring once.
///
/// The checkpoint is borrowed, not consumed, so one checkpoint can undo
/// several attempts and the handle stays the caller's to free.
///
/// # Safety
///
/// `editor` and `checkpoint` must be live handles.
#[no_mangle]
pub unsafe extern "C" fn tpdf_editor_restore(
    editor: *mut TpdfEditor,
    checkpoint: *const TpdfCheckpoint,
) -> TpdfStatus {
    let Some(checkpoint) = (unsafe { checkpoint.as_ref() }).filter(|_| !editor.is_null()) else {
        set_error("null pointer");
        return TpdfStatus::BadArgument;
    };
    let editor = match unsafe { edited(editor) } {
        Ok(editor) => editor,
        Err(status) => return status,
    };
    editor.restore(&checkpoint.inner);
    TpdfStatus::Ok
}

/// Frees a checkpoint. Null is accepted and does nothing.
///
/// # Safety
///
/// `checkpoint` must have come from [`tpdf_editor_checkpoint`] and must not be
/// used afterwards.
#[no_mangle]
pub unsafe extern "C" fn tpdf_checkpoint_free(checkpoint: *mut TpdfCheckpoint) {
    if !checkpoint.is_null() {
        drop(unsafe { Box::from_raw(checkpoint) });
    }
}

/// Saves the edited document.
///
/// The caller frees the result with [`tpdf_buffer_free`].
///
/// An incremental save (7.5.6) appends to the original bytes, so the original
/// survives as a prefix and the property signatures depend on (12.8.1) holds.
/// A rewrite emits everything afresh.
///
/// # Safety
///
/// `editor` must be a live handle, `options` a valid pointer, and `out` a
/// valid pointer.
#[no_mangle]
pub unsafe extern "C" fn tpdf_editor_save(
    editor: *const TpdfEditor,
    options: *const TpdfWriteOptions,
    out: *mut *mut TpdfBuffer,
) -> TpdfStatus {
    if editor.is_null() || out.is_null() {
        set_error("null pointer");
        return TpdfStatus::BadArgument;
    }
    let editor = match unsafe { read_by(editor) } {
        Ok(editor) => editor,
        Err(status) => return status,
    };
    let options = match unsafe { write_options(options) } {
        Ok(options) => options,
        Err(status) => return status,
    };
    let bytes = editor.save(&options);
    unsafe { *out = Box::into_raw(Box::new(TpdfBuffer { inner: bytes })) };
    TpdfStatus::Ok
}

/// A borrowed pointer to a buffer's bytes, with its length.
///
/// The pointer is valid until the buffer is freed. It is **not** the caller's
/// to release, and this is the [`tpdf_bitmap_data`] arrangement exactly.
///
/// # Safety
///
/// `buffer` must be a live handle or null; `out_len` may be null.
#[no_mangle]
pub unsafe extern "C" fn tpdf_buffer_data(
    buffer: *const TpdfBuffer,
    out_len: *mut usize,
) -> *const u8 {
    let Some(buffer) = (unsafe { buffer.as_ref() }) else {
        if let Some(slot) = unsafe { out_len.as_mut() } {
            *slot = 0;
        }
        return ptr::null();
    };
    if let Some(slot) = unsafe { out_len.as_mut() } {
        *slot = buffer.inner.len();
    }
    buffer.inner.as_ptr()
}

/// A buffer's length in bytes, or zero if the handle is null.
///
/// # Safety
///
/// `buffer` must be a live handle or null.
#[no_mangle]
pub unsafe extern "C" fn tpdf_buffer_len(buffer: *const TpdfBuffer) -> usize {
    unsafe { buffer.as_ref() }.map_or(0, |b| b.inner.len())
}

/// Frees a buffer. Null is accepted and does nothing.
///
/// # Safety
///
/// `buffer` must have come from a function that says so, and neither it nor
/// any pointer [`tpdf_buffer_data`] returned for it may be used afterwards.
#[no_mangle]
pub unsafe extern "C" fn tpdf_buffer_free(buffer: *mut TpdfBuffer) {
    if !buffer.is_null() {
        drop(unsafe { Box::from_raw(buffer) });
    }
}

/// How many widgets a fill could not draw. Zero is the ordinary answer and is
/// not an error.
///
/// # Safety
///
/// `report` must be a live handle or null.
#[no_mangle]
pub unsafe extern "C" fn tpdf_fill_report_count(report: *const TpdfFillReport) -> u32 {
    match unsafe { report.as_ref() } {
        Some(report) => count(report.inner.len()),
        None => 0,
    }
}

/// One entry rendered as text, naming the widget and the defect.
///
/// `"7 0 R: no usable /Rect (12.5.2)"` and the like -- the facade's own
/// `Display`, so the C ABI and Rust say the same sentence about the same
/// document. The caller frees it with [`tpdf_string_free`].
///
/// # Safety
///
/// `report` must be a live handle and `out` a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn tpdf_fill_report_message(
    report: *const TpdfFillReport,
    index: u32,
    out: *mut *mut c_char,
) -> TpdfStatus {
    let Some(report) = (unsafe { report.as_ref() }) else {
        set_error("null fill report");
        return TpdfStatus::BadArgument;
    };
    let Some(entry) = report.inner.get(index as usize) else {
        set_error("no such fill report entry");
        return TpdfStatus::BadArgument;
    };
    unsafe { hand_over_string(out, Some(&entry.to_string())) }
}

/// One entry's widget, as an object number and generation.
///
/// The `ObjRef` ruling 10 requires a warning to carry, in the two integers it
/// is made of -- so a caller can go and look at the object rather than parse a
/// sentence about it.
///
/// # Safety
///
/// `report` must be a live handle; the out pointers may be null.
#[no_mangle]
pub unsafe extern "C" fn tpdf_fill_report_widget(
    report: *const TpdfFillReport,
    index: u32,
    out_number: *mut u32,
    out_generation: *mut u16,
) -> TpdfStatus {
    let Some(report) = (unsafe { report.as_ref() }) else {
        set_error("null fill report");
        return TpdfStatus::BadArgument;
    };
    let Some(entry) = report.inner.get(index as usize) else {
        set_error("no such fill report entry");
        return TpdfStatus::BadArgument;
    };
    if let Some(slot) = unsafe { out_number.as_mut() } {
        *slot = entry.widget.num;
    }
    if let Some(slot) = unsafe { out_generation.as_mut() } {
        *slot = entry.widget.gen;
    }
    TpdfStatus::Ok
}

/// One entry's defect.
///
/// # Safety
///
/// `report` must be a live handle and `out` a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn tpdf_fill_report_defect(
    report: *const TpdfFillReport,
    index: u32,
    out: *mut TpdfWidgetDefect,
) -> TpdfStatus {
    let Some(report) = (unsafe { report.as_ref() }) else {
        set_error("null fill report");
        return TpdfStatus::BadArgument;
    };
    let Some(entry) = report.inner.get(index as usize) else {
        set_error("no such fill report entry");
        return TpdfStatus::BadArgument;
    };
    let Some(slot) = (unsafe { out.as_mut() }) else {
        set_error("null pointer");
        return TpdfStatus::BadArgument;
    };
    *slot = TpdfWidgetDefect::of(entry.reason);
    TpdfStatus::Ok
}

/// Frees a fill report. Null is accepted and does nothing.
///
/// # Safety
///
/// `report` must have come from [`tpdf_editor_fill_field`] and must not be
/// used afterwards.
#[no_mangle]
pub unsafe extern "C" fn tpdf_fill_report_free(report: *mut TpdfFillReport) {
    if !report.is_null() {
        drop(unsafe { Box::from_raw(report) });
    }
}

// ---- writing: the builder (gap 32 milestone 3) ----------------------------
//
// **Consuming calls are a double-free factory**, and this is the whole design
// problem of this section. `DocumentBuilder::finish(self)` and
// `push_page(page)` consume in Rust; a C caller has a pointer, and a pointer
// that has been "consumed" is one the caller will still pass to free, and may
// still pass to another call.
//
// So a consumable handle boxes an `Option`. The consuming call `take()`s the
// value and records which call took it. The handle stays live and stays the
// caller's to free -- so free remains symmetric with allocation and remains
// null-tolerant, exactly as it is everywhere else on this boundary -- and a
// second call on a spent handle is `TpdfStatus::SpentHandle` with a message
// naming the call that spent it, rather than undefined behaviour.

/// A handle that a call may consume.
///
/// Written once rather than three times, because the failure this prevents is
/// the same failure in each: a `take()` without a record of who took it gives
/// a caller "spent" with no way to find out where.
struct Consumable<T> {
    inner: Option<T>,
    /// The call that took the value, for the error message. Empty until then.
    spent_by: &'static str,
}

/// Refuses `what`, a handle that `by` has consumed.
fn spent(what: &str, by: &str) -> TpdfStatus {
    set_error(&format!("{what}: this handle was consumed by {by}"));
    TpdfStatus::SpentHandle
}

impl<T> Consumable<T> {
    fn new(value: T) -> Consumable<T> {
        Consumable {
            inner: Some(value),
            spent_by: "",
        }
    }

    /// The value, still in place, or a refusal naming who took it.
    fn borrow(&self, what: &str) -> Result<&T, TpdfStatus> {
        let spent = || spent(what, self.spent_by);
        self.inner.as_ref().ok_or_else(spent)
    }

    /// The same, to be changed.
    fn borrow_mut(&mut self, what: &str) -> Result<&mut T, TpdfStatus> {
        let by = self.spent_by;
        self.inner.as_mut().ok_or_else(|| spent(what, by))
    }

    /// The value, taken. A second take is refused rather than repeated.
    fn take(&mut self, by: &'static str) -> Result<T, TpdfStatus> {
        match self.inner.take() {
            Some(value) => {
                self.spent_by = by;
                Ok(value)
            }
            None => {
                set_error(&format!(
                    "{by}: this handle was already consumed by {}",
                    self.spent_by
                ));
                Err(TpdfStatus::SpentHandle)
            }
        }
    }
}

/// A document being assembled. Opaque to callers.
///
/// Spent by [`tpdf_builder_finish`], which is the only call that consumes it.
pub struct TpdfBuilder {
    inner: Consumable<DocumentBuilder>,
}

/// A page being drawn, owned by the caller until it is pushed. Opaque.
///
/// Spent by [`tpdf_builder_push_page`]. A page begun and never pushed is
/// simply freed and the document is what it would have been -- there is no
/// half-added page and no counter to unwind, which is the property that makes
/// abandoning a handle safe.
pub struct TpdfPageBuilder {
    inner: Consumable<PageBuilder>,
}

/// One outline entry under construction. Opaque.
///
/// Spent by [`tpdf_outline_entry_add_child`] or [`tpdf_builder_set_outline`],
/// each of which takes it into the tree it is joining.
pub struct TpdfOutlineEntry {
    inner: Consumable<OutlineEntry>,
}

/// How a destination positions the page it names (12.3.2.2 Table 151).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TpdfDestKind {
    /// `/XYZ left top zoom`.
    Xyz = 0,
    /// `/Fit`: fit the whole page.
    Fit = 1,
    /// `/FitH top`: fit the width.
    FitH = 2,
    /// `/FitV left`: fit the height.
    FitV = 3,
    /// `/FitR left bottom right top`: fit a rectangle.
    FitR = 4,
    /// `/FitB`: fit the bounding box of the page's contents.
    FitB = 5,
    /// `/FitBH top`: fit the bounding box's width.
    FitBH = 6,
    /// `/FitBV left`: fit the bounding box's height.
    FitBV = 7,
}

raw_enum!(TpdfDestKind {
    Xyz,
    Fit,
    FitH,
    FitV,
    FitR,
    FitB,
    FitBH,
    FitBV
});

/// A destination, as C sees `DestKind`.
///
/// All eight arms cross, rather than a convenient subset, because 12.3.2.2
/// gives them different meanings and a binding that could only write `/Fit`
/// would make every other one unreachable from three languages.
///
/// **A component that is NaN is `null`** -- 12.3.2.2's "retain the current
/// value" -- which is how `Option<f64>` crosses without a parallel presence
/// mask to fall out of step with the values it describes. It is unambiguous
/// because the writer refuses a non-finite number anywhere else: there is no
/// legitimate destination in which NaN means a coordinate. Fields the named
/// kind does not use are ignored, so a caller may leave them at anything.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct TpdfDestination {
    /// Which of the eight: a [`TpdfDestKind`]. Any other number is
    /// [`TpdfStatus::BadArgument`] where a destination is taken.
    pub kind: c_int,
    /// `/XYZ`'s and `/FitV`'s and `/FitBV`'s left edge.
    pub left: f64,
    /// `/FitR`'s bottom edge.
    pub bottom: f64,
    /// `/FitR`'s right edge.
    pub right: f64,
    /// `/XYZ`'s, `/FitH`'s, `/FitBH`'s and `/FitR`'s top edge.
    pub top: f64,
    /// `/XYZ`'s magnification.
    pub zoom: f64,
}

/// `Some` unless the value is NaN, which is this ABI's spelling of `null`.
fn optional_number(value: f64) -> Option<f64> {
    if value.is_nan() {
        None
    } else {
        Some(value)
    }
}

impl TpdfDestination {
    /// The facade's own destination, or a refusal of a `kind` that is not a
    /// [`TpdfDestKind`].
    fn to_facade(self) -> Result<DestKind, TpdfStatus> {
        Ok(
            match TpdfDestKind::checked(self.kind, "destination kind")? {
                TpdfDestKind::Xyz => DestKind::Xyz {
                    left: optional_number(self.left),
                    top: optional_number(self.top),
                    zoom: optional_number(self.zoom),
                },
                TpdfDestKind::Fit => DestKind::Fit,
                TpdfDestKind::FitH => DestKind::FitH {
                    top: optional_number(self.top),
                },
                TpdfDestKind::FitV => DestKind::FitV {
                    left: optional_number(self.left),
                },
                TpdfDestKind::FitR => DestKind::FitR {
                    left: self.left,
                    bottom: self.bottom,
                    right: self.right,
                    top: self.top,
                },
                TpdfDestKind::FitB => DestKind::FitB,
                TpdfDestKind::FitBH => DestKind::FitBH {
                    top: optional_number(self.top),
                },
                TpdfDestKind::FitBV => DestKind::FitBV {
                    left: optional_number(self.left),
                },
            },
        )
    }
}

/// Fills a [`TpdfDestination`] with `/Fit`, which is the one that needs no
/// numbers.
///
/// Here for the reason [`tpdf_write_options_init`] is: a caller who zeroes the
/// struct instead gets `/XYZ 0 0 0`, which is a *different* destination that
/// happens to look like a default.
///
/// # Safety
///
/// `out` must be a valid pointer to a `TpdfDestination` to write.
#[no_mangle]
pub unsafe extern "C" fn tpdf_destination_init_fit(out: *mut TpdfDestination) -> TpdfStatus {
    let Some(slot) = (unsafe { out.as_mut() }) else {
        set_error("null pointer");
        return TpdfStatus::BadArgument;
    };
    *slot = TpdfDestination {
        kind: TpdfDestKind::Fit as c_int,
        left: f64::NAN,
        bottom: f64::NAN,
        right: f64::NAN,
        top: f64::NAN,
        zoom: f64::NAN,
    };
    TpdfStatus::Ok
}

/// Where a link or an outline entry goes.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TpdfTargetKind {
    /// A page in this document, positioned as `view` says.
    Page = 0,
    /// A URI, written as the `/URI` action of 12.6.4.7, or an IRI, written as
    /// the URI RFC 3987 maps it to; one with a character no IRI has is refused.
    Uri = 1,
}

raw_enum!(TpdfTargetKind { Page, Uri });

/// A target, as C sees `Target`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct TpdfTarget {
    /// Which of the two: a [`TpdfTargetKind`]. Any other number is
    /// [`TpdfStatus::BadArgument`].
    pub kind: c_int,
    /// The zero-based page index, for [`TpdfTargetKind::Page`].
    pub page_index: u32,
    /// How that page is positioned, for [`TpdfTargetKind::Page`].
    pub view: TpdfDestination,
    /// The URI as a null-terminated UTF-8 string, for
    /// [`TpdfTargetKind::Uri`].
    pub uri: *const c_char,
}

impl TpdfTarget {
    /// The facade's own target, or a refusal.
    ///
    /// # Safety
    ///
    /// `self.uri` must be a null-terminated string when `kind` is `Uri`.
    unsafe fn to_facade(self) -> Result<Target, TpdfStatus> {
        match TpdfTargetKind::checked(self.kind, "target kind")? {
            TpdfTargetKind::Page => Ok(Target::Page {
                index: self.page_index,
                view: self.view.to_facade()?,
            }),
            TpdfTargetKind::Uri => Ok(Target::Uri(unsafe { required_str(self.uri, "uri") }?)),
        }
    }
}

/// Which of `ImageData`'s arms a [`TpdfImage`] carries.
///
/// `ImageData::Compressed` does **not** cross, and that is a decision rather
/// than an omission: it carries a `CompressedImage` with a nested colour space
/// that itself holds a palette slice and a filter with its own parameters, so
/// projecting it is a sub-surface rather than a struct. It exists because a
/// CBZ synthesises every page at open and must not decode each one
/// (`docs/features/*`, gap 29); that is an engine-internal path with no host
/// on the other end. A host with already-compressed bytes has
/// [`TpdfImageKind::Jpeg`], which is the same idea for the one codec hosts
/// actually hold bytes in.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TpdfImageKind {
    /// JPEG bytes, placed **as they are** and never re-encoded, because
    /// recompression is generational quality loss the caller cannot undo.
    /// `width` and `height` are read from the bytes and the struct's are
    /// ignored.
    Jpeg = 0,
    /// Eight-bit RGB, three bytes per pixel, row-major from the top.
    Rgb8 = 1,
    /// Eight-bit greyscale, one byte per pixel.
    Gray8 = 2,
}

raw_enum!(TpdfImageKind { Jpeg, Rgb8, Gray8 });

/// An image to register, as C sees `ImageData`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct TpdfImage {
    /// Which arm: a [`TpdfImageKind`]. Any other number is
    /// [`TpdfStatus::BadArgument`].
    pub kind: c_int,
    /// Width in pixels; ignored for [`TpdfImageKind::Jpeg`].
    pub width: u32,
    /// Height in pixels; ignored for [`TpdfImageKind::Jpeg`].
    pub height: u32,
    /// The bytes, borrowed for the duration of the call and copied into the
    /// document before it returns.
    pub data: *const u8,
    /// How many bytes `data` points at.
    pub data_len: usize,
}

/// A borrowed byte slice from C, or a refusal.
///
/// # Safety
///
/// `data` must point to at least `len` readable bytes that outlive the
/// returned slice's use, which at every call site here is the current call.
unsafe fn required_bytes<'a>(
    data: *const u8,
    len: usize,
    what: &str,
) -> Result<&'a [u8], TpdfStatus> {
    if data.is_null() {
        set_error(&format!("{what} is null"));
        return Err(TpdfStatus::BadArgument);
    }
    Ok(unsafe { std::slice::from_raw_parts(data, len) })
}

/// Starts a document.
///
/// The caller frees the result with [`tpdf_builder_free`], whether or not it
/// was finished.
///
/// # Safety
///
/// `out` must be a valid pointer to write a handle to.
#[no_mangle]
pub unsafe extern "C" fn tpdf_builder_new(out: *mut *mut TpdfBuilder) -> TpdfStatus {
    if out.is_null() {
        set_error("null pointer");
        return TpdfStatus::BadArgument;
    }
    let handle = Box::new(TpdfBuilder {
        inner: Consumable::new(DocumentBuilder::new()),
    });
    unsafe { *out = Box::into_raw(handle) };
    TpdfStatus::Ok
}

/// Frees a builder. Null is accepted and does nothing.
///
/// Required whether or not [`tpdf_builder_finish`] was called: finishing takes
/// the *document* out of the handle and leaves the handle, which is what makes
/// free symmetric with allocation here as everywhere else.
///
/// # Safety
///
/// `builder` must have come from [`tpdf_builder_new`] and must not be used
/// afterwards.
#[no_mangle]
pub unsafe extern "C" fn tpdf_builder_free(builder: *mut TpdfBuilder) {
    if !builder.is_null() {
        drop(unsafe { Box::from_raw(builder) });
    }
}

/// The builder behind a handle, or a refusal.
///
/// # Safety
///
/// `builder` must be a live handle or null.
unsafe fn builder_mut<'a>(
    builder: *mut TpdfBuilder,
    what: &str,
) -> Result<&'a mut DocumentBuilder, TpdfStatus> {
    let Some(handle) = (unsafe { builder.as_mut() }) else {
        set_error("null builder");
        return Err(TpdfStatus::BadArgument);
    };
    handle.inner.borrow_mut(what)
}

/// The page behind a handle, or a refusal.
///
/// # Safety
///
/// `page` must be a live handle or null.
unsafe fn page_mut<'a>(
    page: *mut TpdfPageBuilder,
    what: &str,
) -> Result<&'a mut PageBuilder, TpdfStatus> {
    let Some(handle) = (unsafe { page.as_mut() }) else {
        set_error("null page builder");
        return Err(TpdfStatus::BadArgument);
    };
    handle.inner.borrow_mut(what)
}

/// Registers one of the standard 14 fonts under a resource name (9.6.2.2).
///
/// # Safety
///
/// `builder` must be a live handle, and each pointer must be valid for its
/// stated length.
#[no_mangle]
pub unsafe extern "C" fn tpdf_builder_add_base_font(
    builder: *mut TpdfBuilder,
    resource: *const u8,
    resource_len: usize,
    base_font: *const u8,
    base_font_len: usize,
) -> TpdfStatus {
    let builder = match unsafe { builder_mut(builder, "add_base_font") } {
        Ok(builder) => builder,
        Err(status) => return status,
    };
    let (Ok(resource), Ok(base_font)) = (
        unsafe { required_bytes(resource, resource_len, "resource name") },
        unsafe { required_bytes(base_font, base_font_len, "base font name") },
    ) else {
        return TpdfStatus::BadArgument;
    };
    builder.add_base_font(resource, base_font);
    TpdfStatus::Ok
}

/// Embeds a TrueType or CFF font program under a resource name.
///
/// # Safety
///
/// `builder` must be a live handle, and each pointer must be valid for its
/// stated length.
#[no_mangle]
pub unsafe extern "C" fn tpdf_builder_add_embedded_font(
    builder: *mut TpdfBuilder,
    resource: *const u8,
    resource_len: usize,
    base_font: *const u8,
    base_font_len: usize,
    program: *const u8,
    program_len: usize,
) -> TpdfStatus {
    let builder = match unsafe { builder_mut(builder, "add_embedded_font") } {
        Ok(builder) => builder,
        Err(status) => return status,
    };
    let (Ok(resource), Ok(base_font), Ok(program)) = (
        unsafe { required_bytes(resource, resource_len, "resource name") },
        unsafe { required_bytes(base_font, base_font_len, "base font name") },
        unsafe { required_bytes(program, program_len, "font program") },
    ) else {
        return TpdfStatus::BadArgument;
    };
    if builder.add_embedded_font(resource, base_font, program) {
        TpdfStatus::Ok
    } else {
        refused("add_embedded_font", "the font program was not usable")
    }
}

/// Whether embedded fonts are subsetted to the glyphs actually drawn.
///
/// # Safety
///
/// `builder` must be a live handle.
#[no_mangle]
pub unsafe extern "C" fn tpdf_builder_set_subset_fonts(
    builder: *mut TpdfBuilder,
    subset: c_int,
) -> TpdfStatus {
    let builder = match unsafe { builder_mut(builder, "set_subset_fonts") } {
        Ok(builder) => builder,
        Err(status) => return status,
    };
    builder.set_subset_fonts(subset != 0);
    TpdfStatus::Ok
}

/// Registers an image under a resource name, for a page to draw.
///
/// # Safety
///
/// `builder` must be a live handle, `image` a valid pointer, and the image's
/// `data` valid for `data_len` bytes.
#[no_mangle]
pub unsafe extern "C" fn tpdf_builder_add_image(
    builder: *mut TpdfBuilder,
    resource: *const u8,
    resource_len: usize,
    image: *const TpdfImage,
) -> TpdfStatus {
    let builder = match unsafe { builder_mut(builder, "add_image") } {
        Ok(builder) => builder,
        Err(status) => return status,
    };
    let Ok(resource) = (unsafe { required_bytes(resource, resource_len, "resource name") }) else {
        return TpdfStatus::BadArgument;
    };
    let Some(image) = (unsafe { image.as_ref() }) else {
        set_error("null image");
        return TpdfStatus::BadArgument;
    };
    let kind = match TpdfImageKind::checked(image.kind, "image kind") {
        Ok(kind) => kind,
        Err(status) => return status,
    };
    let Ok(data) = (unsafe { required_bytes(image.data, image.data_len, "image data") }) else {
        return TpdfStatus::BadArgument;
    };

    let described = match kind {
        TpdfImageKind::Jpeg => ImageData::Jpeg(data),
        TpdfImageKind::Rgb8 => ImageData::Rgb8 {
            width: image.width,
            height: image.height,
            data,
        },
        TpdfImageKind::Gray8 => ImageData::Gray8 {
            width: image.width,
            height: image.height,
            data,
        },
    };
    if builder.add_image(resource, &described) {
        TpdfStatus::Ok
    } else {
        refused(
            "add_image",
            &format!(
                "{:?}, {} by {}, {} bytes",
                kind,
                image.width,
                image.height,
                data.len()
            ),
        )
    }
}

/// Sets an `/Info` field, such as `Title` or `Author`.
///
/// # Safety
///
/// `builder` must be a live handle, `key` valid for `key_len` bytes, and
/// `value` a null-terminated UTF-8 string.
#[no_mangle]
pub unsafe extern "C" fn tpdf_builder_set_info(
    builder: *mut TpdfBuilder,
    key: *const u8,
    key_len: usize,
    value: *const c_char,
) -> TpdfStatus {
    let builder = match unsafe { builder_mut(builder, "set_info") } {
        Ok(builder) => builder,
        Err(status) => return status,
    };
    let Ok(key) = (unsafe { required_bytes(key, key_len, "info key") }) else {
        return TpdfStatus::BadArgument;
    };
    let value = match unsafe { required_str(value, "info value") } {
        Ok(value) => value,
        Err(status) => return status,
    };
    builder.set_info(key, &value);
    TpdfStatus::Ok
}

// ---------------------------------------------------------------------------
// Form scripts: the policy, the pass, and the two events
// ---------------------------------------------------------------------------

/// `/AA /C` -- recalculate a field when another changes.
pub const TPDF_SCRIPT_CALCULATE: u32 = 1;
/// `/AA /F` -- produce what a viewer displays, without touching `/V`.
pub const TPDF_SCRIPT_FORMAT: u32 = 1 << 1;
/// `/AA /K` -- a keystroke, a paste, or the commit at the end of one.
pub const TPDF_SCRIPT_KEYSTROKE: u32 = 1 << 2;
/// `/AA /V` -- validate a value the user committed.
pub const TPDF_SCRIPT_VALIDATE: u32 = 1 << 3;
/// `/Names /JavaScript` (7.7.4) -- the helpers a form's field scripts call.
pub const TPDF_SCRIPT_DOCUMENT: u32 = 1 << 4;
/// The catalog's `/AA` (12.6.3 table 200).
///
/// Declarable and inert: **nothing in this build runs a catalog action**,
/// because every one of `WC`, `WS`, `DS`, `WP` and `DP` names an event a
/// reader has no notion of. The bit exists so a host can deny it and so this
/// projection stays 1:1 with `ScriptPolicy`, not because setting it does
/// anything.
pub const TPDF_SCRIPT_CATALOG: u32 = 1 << 5;
/// What `ScriptPolicy::default()` is: the two triggers that were already
/// running before the policy type existed.
pub const TPDF_SCRIPT_DEFAULT: u32 = TPDF_SCRIPT_CALCULATE | TPDF_SCRIPT_FORMAT;

/// A [`ScriptPolicy`] as a C caller can carry one.
///
/// A bitmask rather than a struct of six `int`s, because a struct would be
/// ABI a later trigger class could not be added to without breaking it, and
/// the append rule this crate's status enum follows would then have nowhere
/// to append. Bits nothing defines are ignored rather than refused: a host
/// compiled against a later header that sets a bit this build has never heard
/// of gets this build's answer, which is the one it can give.
fn policy_of(bits: u32) -> ScriptPolicy {
    ScriptPolicy::from_bits(bits)
}

/// A `CalcError`, as far as a status code can carry one.
///
/// Everything else it says goes to [`tpdf_last_error_message`], which is
/// where the field name lives.
fn calc_status(error: &CalcError) -> TpdfStatus {
    match error {
        CalcError::NoSuchField => TpdfStatus::NoSuchField,
        _ => TpdfStatus::ScriptRefused,
    }
}

/// What one recalculation pass did.
///
/// A handle rather than four out-parameters, because `Recalculation` has four
/// lists and a C signature that took them all would be unreadable and
/// unextendable. Freed with [`tpdf_recalculation_free`].
pub struct TpdfRecalculation {
    inner: Recalculation,
}

/// Runs the form's `/AA /C` calculate actions under `policy` and applies what
/// they produced (12.7.2 table 218).
///
/// **All or nothing.** A non-`Ok` status means nothing was written and the
/// editor is exactly as it was; [`tpdf_last_error_message`] names the field
/// and why. Running nine scripts and skipping the tenth would give a document
/// whose totals disagree with its inputs, which is the outcome this whole
/// surface exists to prevent.
///
/// `policy` is a bitmask of the `TPDF_SCRIPT_*` constants;
/// [`TPDF_SCRIPT_DEFAULT`] is what a Rust caller gets from
/// `ScriptPolicy::default()`.
///
/// `out_report` may be null, in which case the report is dropped -- but a
/// caller that does that has chosen not to know which validations did not run
/// (see [`tpdf_recalculation_refused_count`]), which is the silence ruling 10
/// is against.
///
/// # Safety
///
/// `editor` must be a live handle and `out_report` a valid pointer or null.
#[no_mangle]
pub unsafe extern "C" fn tpdf_editor_recalculate(
    editor: *mut TpdfEditor,
    policy: u32,
    out_report: *mut *mut TpdfRecalculation,
) -> TpdfStatus {
    let editor = match unsafe { edited(editor) } {
        Ok(editor) => editor,
        Err(status) => return status,
    };
    match editor.recalculate_under(policy_of(policy)) {
        Ok(pass) => {
            if let Some(slot) = unsafe { out_report.as_mut() } {
                *slot = Box::into_raw(Box::new(TpdfRecalculation { inner: pass }));
            }
            TpdfStatus::Ok
        }
        Err(error) => {
            set_error(&format!("{error}"));
            calc_status(&error)
        }
    }
}

/// Releases a recalculation report.
///
/// # Safety
///
/// `report` must have come from [`tpdf_editor_recalculate`] and must not be
/// used afterwards. Null is a no-op.
#[no_mangle]
pub unsafe extern "C" fn tpdf_recalculation_free(report: *mut TpdfRecalculation) {
    if report.is_null() {
        return;
    }
    drop(unsafe { Box::from_raw(report) });
}

/// How many fields the pass gave a new `/V`.
///
/// # Safety
///
/// `report` must be a live handle.
#[no_mangle]
pub unsafe extern "C" fn tpdf_recalculation_changed_count(report: *const TpdfRecalculation) -> u32 {
    let Some(report) = (unsafe { report.as_ref() }) else {
        set_error("null report");
        return 0;
    };
    count(report.inner.changed.len())
}

/// The fully qualified name of the `index`th changed field (12.7.3.2), as a
/// string the caller frees with [`tpdf_string_free`].
///
/// # Safety
///
/// `report` must be a live handle and `out` a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn tpdf_recalculation_changed_name(
    report: *const TpdfRecalculation,
    index: u32,
    out: *mut *mut c_char,
) -> TpdfStatus {
    let Some(report) = (unsafe { report.as_ref() }) else {
        set_error("null report");
        return TpdfStatus::BadArgument;
    };
    let Some((name, _)) = report.inner.changed.get(index as usize) else {
        set_error("no such changed field");
        return TpdfStatus::NoSuchField;
    };
    unsafe { hand_over_string(out, Some(name)) }
}

/// The value the pass computed for the `index`th changed field.
///
/// # Safety
///
/// `report` must be a live handle and `out` a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn tpdf_recalculation_changed_value(
    report: *const TpdfRecalculation,
    index: u32,
    out: *mut *mut c_char,
) -> TpdfStatus {
    let Some(report) = (unsafe { report.as_ref() }) else {
        set_error("null report");
        return TpdfStatus::BadArgument;
    };
    let Some((_, value)) = report.inner.changed.get(index as usize) else {
        set_error("no such changed field");
        return TpdfStatus::NoSuchField;
    };
    unsafe { hand_over_string(out, Some(value)) }
}

/// How many widgets the pass could not draw, because 12.5.2 table 164's
/// required `/Rect` is missing from them.
///
/// The value was still written; the widget was left showing what it was
/// showing. Ruling 2 degrades and ruling 10 forbids that being silent, which
/// is what this count is for.
///
/// # Safety
///
/// `report` must be a live handle.
#[no_mangle]
pub unsafe extern "C" fn tpdf_recalculation_skipped_count(report: *const TpdfRecalculation) -> u32 {
    let Some(report) = (unsafe { report.as_ref() }) else {
        set_error("null report");
        return 0;
    };
    count(report.inner.skipped.len())
}

/// How many fields a later script wrote *after* their own calculation had
/// already run in this pass.
///
/// The one case where one pass and a full fixed-point disagree, reported
/// rather than iterated on.
///
/// # Safety
///
/// `report` must be a live handle.
#[no_mangle]
pub unsafe extern "C" fn tpdf_recalculation_cascades_cut_count(
    report: *const TpdfRecalculation,
) -> u32 {
    let Some(report) = (unsafe { report.as_ref() }) else {
        set_error("null report");
        return 0;
    };
    count(report.inner.cascades_cut.len())
}

/// The name of the `index`th cut cascade.
///
/// # Safety
///
/// `report` must be a live handle and `out` a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn tpdf_recalculation_cascades_cut_name(
    report: *const TpdfRecalculation,
    index: u32,
    out: *mut *mut c_char,
) -> TpdfStatus {
    let Some(report) = (unsafe { report.as_ref() }) else {
        set_error("null report");
        return TpdfStatus::BadArgument;
    };
    let Some(name) = report.inner.cascades_cut.get(index as usize) else {
        set_error("no such cut cascade");
        return TpdfStatus::NoSuchField;
    };
    unsafe { hand_over_string(out, Some(name)) }
}

/// How many fields were written **without** their own `/AA /V` validate
/// action being consulted, because the policy denied
/// [`TPDF_SCRIPT_VALIDATE`].
///
/// A count that is not zero says the numbers now in the document were never
/// checked by the form's own validation. Ruling 10 applied to a check rather
/// than a repair: a pass that silently skipped one would read exactly like a
/// pass over a form that has none.
///
/// # Safety
///
/// `report` must be a live handle.
#[no_mangle]
pub unsafe extern "C" fn tpdf_recalculation_refused_count(report: *const TpdfRecalculation) -> u32 {
    let Some(report) = (unsafe { report.as_ref() }) else {
        set_error("null report");
        return 0;
    };
    count(report.inner.refused.len())
}

/// The name of the `index`th field whose validation did not run.
///
/// # Safety
///
/// `report` must be a live handle and `out` a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn tpdf_recalculation_refused_name(
    report: *const TpdfRecalculation,
    index: u32,
    out: *mut *mut c_char,
) -> TpdfStatus {
    let Some(report) = (unsafe { report.as_ref() }) else {
        set_error("null report");
        return TpdfStatus::BadArgument;
    };
    let Some(name) = report.inner.refused.get(index as usize) else {
        set_error("no such refused validation");
        return TpdfStatus::NoSuchField;
    };
    unsafe { hand_over_string(out, Some(name)) }
}

/// The text a field's `/AA /F` format action would display (12.7.3.3).
///
/// **This is not the field's value and must not be written back as one.** A
/// `/V` of "GBP 1,234.00" is a form whose export is unusable, which is why in
/// Rust this comes back as a `DisplayString` no write door will accept. A C
/// ABI has no such type, so the rule crosses as this sentence and as the fact
/// that the string is handed over separately from
/// [`tpdf_editor_field_value`] rather than instead of it.
///
/// `*out` is null when the field carries no format action, which is most
/// fields. Freed with [`tpdf_string_free`].
///
/// # Safety
///
/// `editor` must be a live handle, `name` null-terminated UTF-8, and `out` a
/// valid pointer.
#[no_mangle]
pub unsafe extern "C" fn tpdf_editor_formatted_value(
    editor: *const TpdfEditor,
    name: *const c_char,
    policy: u32,
    out: *mut *mut c_char,
) -> TpdfStatus {
    let editor = match unsafe { read_by(editor) } {
        Ok(editor) => editor,
        Err(status) => return status,
    };
    let name = match unsafe { required_str(name, "field name") } {
        Ok(name) => name,
        Err(status) => return status,
    };
    match editor.formatted_value(&name, policy_of(policy)) {
        Ok(shown) => unsafe { hand_over_string(out, shown.as_ref().map(|s| s.text())) },
        Err(error) => {
            set_error(&format!("{error}"));
            calc_status(&error)
        }
    }
}

/// Offers a keystroke to a field's `/AA /K` action (12.6.4.16 table 196).
///
/// It takes an event because it has to: what is being typed, where, and
/// whether this is the commit are facts a host has and a document reader does
/// not. Nothing is written either way.
///
/// `out_accepted` receives 1 when the action accepted and 0 when it set
/// `event.rc = false`. **A refusal is the form working, not an error**: the
/// status is `Ok` in both cases, and a non-`Ok` status means the script could
/// not run at all.
///
/// `out_change` receives `event.change` as the action left it, which for the
/// commonest keystroke scripts is the text the field should insert -- a
/// keystroke action rewriting what is being typed is how every upper-casing
/// field in the wild works. It is null when the action refused. Both
/// out-parameters may be null.
///
/// # Safety
///
/// `editor` must be a live handle, `name` and `change` null-terminated UTF-8,
/// and the out-parameters valid pointers or null.
#[no_mangle]
pub unsafe extern "C" fn tpdf_editor_keystroke(
    editor: *const TpdfEditor,
    name: *const c_char,
    change: *const c_char,
    sel_start: i64,
    sel_end: i64,
    will_commit: c_int,
    policy: u32,
    out_accepted: *mut c_int,
    out_change: *mut *mut c_char,
) -> TpdfStatus {
    let editor = match unsafe { read_by(editor) } {
        Ok(editor) => editor,
        Err(status) => return status,
    };
    let name = match unsafe { required_str(name, "field name") } {
        Ok(name) => name,
        Err(status) => return status,
    };
    let change = match unsafe { required_str(change, "keystroke change") } {
        Ok(change) => change,
        Err(status) => return status,
    };
    let event = Keystroke {
        change,
        selection: (sel_start, sel_end),
        will_commit: will_commit != 0,
    };
    match editor.keystroke(&name, &event, policy_of(policy)) {
        Ok(verdict) => unsafe { hand_over_verdict(&verdict, out_accepted, out_change) },
        Err(error) => {
            set_error(&format!("{error}"));
            calc_status(&error)
        }
    }
}

/// Offers a committed value to a field's `/AA /V` validate action
/// (12.6.4.16 table 196).
///
/// Nothing is written: this answers whether the form would take the value,
/// and applying it is still [`tpdf_editor_fill_field`]'s job. As with
/// [`tpdf_editor_keystroke`], a refusal is `Ok` with `*out_accepted` zero.
///
/// # Safety
///
/// `editor` must be a live handle, `name` and `value` null-terminated UTF-8,
/// and the out-parameters valid pointers or null.
#[no_mangle]
pub unsafe extern "C" fn tpdf_editor_validate(
    editor: *const TpdfEditor,
    name: *const c_char,
    value: *const c_char,
    policy: u32,
    out_accepted: *mut c_int,
    out_value: *mut *mut c_char,
) -> TpdfStatus {
    let editor = match unsafe { read_by(editor) } {
        Ok(editor) => editor,
        Err(status) => return status,
    };
    let name = match unsafe { required_str(name, "field name") } {
        Ok(name) => name,
        Err(status) => return status,
    };
    let value = match unsafe { required_str(value, "field value") } {
        Ok(value) => value,
        Err(status) => return status,
    };
    match editor.validate(&name, &value, policy_of(policy)) {
        Ok(verdict) => unsafe { hand_over_verdict(&verdict, out_accepted, out_value) },
        Err(error) => {
            set_error(&format!("{error}"));
            calc_status(&error)
        }
    }
}

/// Splits an [`EventVerdict`] into the two out-parameters a C caller reads.
///
/// # Safety
///
/// Both out-parameters must be valid pointers or null.
unsafe fn hand_over_verdict(
    verdict: &EventVerdict,
    out_accepted: *mut c_int,
    out_text: *mut *mut c_char,
) -> TpdfStatus {
    if let Some(slot) = unsafe { out_accepted.as_mut() } {
        *slot = c_int::from(verdict.is_accepted());
    }
    if out_text.is_null() {
        return TpdfStatus::Ok;
    }
    unsafe { hand_over_string(out_text, verdict.text()) }
}

/// Starts a page, owned by the caller until [`tpdf_builder_push_page`] takes
/// it.
///
/// **The resource snapshot happens here.** A font or image registered on the
/// builder after this call is invisible to this page -- the same timing the
/// closure form imposes, because `add_page` calls this. A caller that wants a
/// late resource on a page must begin that page after registering it.
///
/// The caller frees the result with [`tpdf_page_builder_free`], whether or not
/// it was pushed.
///
/// # Safety
///
/// `builder` must be a live handle and `out` a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn tpdf_builder_begin_page(
    builder: *mut TpdfBuilder,
    width: f64,
    height: f64,
    out: *mut *mut TpdfPageBuilder,
) -> TpdfStatus {
    if out.is_null() {
        set_error("null pointer");
        return TpdfStatus::BadArgument;
    }
    let builder = match unsafe { builder_mut(builder, "begin_page") } {
        Ok(builder) => builder,
        Err(status) => return status,
    };
    let handle = Box::new(TpdfPageBuilder {
        inner: Consumable::new(builder.begin_page(width, height)),
    });
    unsafe { *out = Box::into_raw(handle) };
    TpdfStatus::Ok
}

/// Adds a page the caller has finished drawing.
///
/// **Consumes the page**: the drawing is taken out of the handle and into the
/// document. The handle stays live and stays the caller's to free, and a
/// second push of the same page is [`TpdfStatus::SpentHandle`] rather than a
/// second page or a double free.
///
/// Pages arrive in the order they are pushed, which is the order they are
/// numbered.
///
/// # Safety
///
/// `builder` and `page` must be live handles.
#[no_mangle]
pub unsafe extern "C" fn tpdf_builder_push_page(
    builder: *mut TpdfBuilder,
    page: *mut TpdfPageBuilder,
) -> TpdfStatus {
    let Some(page_handle) = (unsafe { page.as_mut() }) else {
        set_error("null page builder");
        return TpdfStatus::BadArgument;
    };
    // The builder is checked before the page is taken, so a push into a spent
    // builder does not swallow the page on the way to refusing.
    if let Err(status) = unsafe { builder_mut(builder, "push_page") } {
        return status;
    }
    let drawn = match page_handle.inner.take("tpdf_builder_push_page") {
        Ok(drawn) => drawn,
        Err(status) => return status,
    };
    let builder = match unsafe { builder_mut(builder, "push_page") } {
        Ok(builder) => builder,
        Err(status) => return status,
    };
    builder.push_page(drawn);
    TpdfStatus::Ok
}

/// Frees a page builder. Null is accepted and does nothing.
///
/// A page begun and never pushed is simply dropped and the document is what it
/// would have been.
///
/// # Safety
///
/// `page` must have come from [`tpdf_builder_begin_page`] and must not be used
/// afterwards.
#[no_mangle]
pub unsafe extern "C" fn tpdf_page_builder_free(page: *mut TpdfPageBuilder) {
    if !page.is_null() {
        drop(unsafe { Box::from_raw(page) });
    }
}

/// Draws text with a registered font.
///
/// # Safety
///
/// `page` must be a live handle, `font` valid for `font_len` bytes, and `text`
/// a null-terminated UTF-8 string.
#[no_mangle]
pub unsafe extern "C" fn tpdf_page_builder_text(
    page: *mut TpdfPageBuilder,
    font: *const u8,
    font_len: usize,
    size: f64,
    x: f64,
    y: f64,
    text: *const c_char,
) -> TpdfStatus {
    let page = match unsafe { page_mut(page, "text") } {
        Ok(page) => page,
        Err(status) => return status,
    };
    let Ok(font) = (unsafe { required_bytes(font, font_len, "font resource name") }) else {
        return TpdfStatus::BadArgument;
    };
    let text = match unsafe { required_str(text, "text") } {
        Ok(text) => text,
        Err(status) => return status,
    };
    page.text(font, size, x, y, &text);
    TpdfStatus::Ok
}

/// Fills a rectangle in device grey, from black (0) to white (1).
///
/// # Safety
///
/// `page` must be a live handle.
#[no_mangle]
pub unsafe extern "C" fn tpdf_page_builder_fill_rect(
    page: *mut TpdfPageBuilder,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    grey: f64,
) -> TpdfStatus {
    let page = match unsafe { page_mut(page, "fill_rect") } {
        Ok(page) => page,
        Err(status) => return status,
    };
    page.fill_rect(x, y, w, h, grey);
    TpdfStatus::Ok
}

/// Draws a registered image into the given rectangle.
///
/// # Safety
///
/// `page` must be a live handle and `resource` valid for `resource_len` bytes.
#[no_mangle]
pub unsafe extern "C" fn tpdf_page_builder_image(
    page: *mut TpdfPageBuilder,
    resource: *const u8,
    resource_len: usize,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
) -> TpdfStatus {
    let page = match unsafe { page_mut(page, "image") } {
        Ok(page) => page,
        Err(status) => return status,
    };
    let Ok(resource) = (unsafe { required_bytes(resource, resource_len, "resource name") }) else {
        return TpdfStatus::BadArgument;
    };
    page.image(resource, x, y, w, h);
    TpdfStatus::Ok
}

/// Sets the non-stroking colour, as red, green and blue from zero to one.
///
/// # Safety
///
/// `page` must be a live handle.
#[no_mangle]
pub unsafe extern "C" fn tpdf_page_builder_set_fill_rgb(
    page: *mut TpdfPageBuilder,
    r: f64,
    g: f64,
    b: f64,
) -> TpdfStatus {
    let page = match unsafe { page_mut(page, "set_fill_rgb") } {
        Ok(page) => page,
        Err(status) => return status,
    };
    page.set_fill_rgb(r, g, b);
    TpdfStatus::Ok
}

/// Sets the **stroking** colour. `RG`, not `rg`: the two are different
/// parameters of the graphics state.
///
/// # Safety
///
/// `page` must be a live handle.
#[no_mangle]
pub unsafe extern "C" fn tpdf_page_builder_set_stroke_rgb(
    page: *mut TpdfPageBuilder,
    r: f64,
    g: f64,
    b: f64,
) -> TpdfStatus {
    let page = match unsafe { page_mut(page, "set_stroke_rgb") } {
        Ok(page) => page,
        Err(status) => return status,
    };
    page.set_stroke_rgb(r, g, b);
    TpdfStatus::Ok
}

/// Sets `/CropBox` for this page, as `[x0 y0 x1 y1]` in points (7.7.3.3).
///
/// # Safety
///
/// `page` must be a live handle.
#[no_mangle]
pub unsafe extern "C" fn tpdf_page_builder_set_crop_box(
    page: *mut TpdfPageBuilder,
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
) -> TpdfStatus {
    let page = match unsafe { page_mut(page, "set_crop_box") } {
        Ok(page) => page,
        Err(status) => return status,
    };
    page.set_crop_box(x0, y0, x1, y1);
    TpdfStatus::Ok
}

/// Appends content-stream operators verbatim.
///
/// # Safety
///
/// `page` must be a live handle and `operators` valid for `len` bytes.
#[no_mangle]
pub unsafe extern "C" fn tpdf_page_builder_raw(
    page: *mut TpdfPageBuilder,
    operators: *const u8,
    len: usize,
) -> TpdfStatus {
    let page = match unsafe { page_mut(page, "raw") } {
        Ok(page) => page,
        Err(status) => return status,
    };
    let Ok(operators) = (unsafe { required_bytes(operators, len, "operators") }) else {
        return TpdfStatus::BadArgument;
    };
    page.raw(operators);
    TpdfStatus::Ok
}

/// Adds a link annotation over a rectangle (12.5.6.5).
///
/// # Safety
///
/// `page` must be a live handle and `target` a valid pointer whose `uri` is a
/// null-terminated string when its kind says so.
#[no_mangle]
pub unsafe extern "C" fn tpdf_page_builder_link(
    page: *mut TpdfPageBuilder,
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    target: *const TpdfTarget,
) -> TpdfStatus {
    let page = match unsafe { page_mut(page, "link") } {
        Ok(page) => page,
        Err(status) => return status,
    };
    let Some(target) = (unsafe { target.as_ref() }) else {
        set_error("null target");
        return TpdfStatus::BadArgument;
    };
    let facade = match unsafe { target.to_facade() } {
        Ok(target) => target,
        Err(status) => return status,
    };
    if page.link(x0, y0, x1, y1, &facade) {
        TpdfStatus::Ok
    } else {
        refused("link", &format!("[{x0} {y0} {x1} {y1}]"))
    }
}

/// Starts an outline entry with a title and no destination (12.3.3).
///
/// An entry without a destination is a real shape rather than a degraded one:
/// a part title above three chapters often points nowhere itself.
///
/// The caller frees it with [`tpdf_outline_entry_free`], whether or not it was
/// added to anything.
///
/// # Safety
///
/// `title` must be a null-terminated UTF-8 string and `out` a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn tpdf_outline_entry_new(
    title: *const c_char,
    out: *mut *mut TpdfOutlineEntry,
) -> TpdfStatus {
    if out.is_null() {
        set_error("null pointer");
        return TpdfStatus::BadArgument;
    }
    let title = match unsafe { required_str(title, "outline title") } {
        Ok(title) => title,
        Err(status) => return status,
    };
    let handle = Box::new(TpdfOutlineEntry {
        inner: Consumable::new(OutlineEntry {
            title,
            target: None,
            open: false,
            children: Vec::new(),
            ..OutlineEntry::default()
        }),
    });
    unsafe { *out = Box::into_raw(handle) };
    TpdfStatus::Ok
}

/// The entry behind a handle, or a refusal.
///
/// # Safety
///
/// `entry` must be a live handle or null.
unsafe fn entry_mut<'a>(
    entry: *mut TpdfOutlineEntry,
    what: &str,
) -> Result<&'a mut OutlineEntry, TpdfStatus> {
    let Some(handle) = (unsafe { entry.as_mut() }) else {
        set_error("null outline entry");
        return Err(TpdfStatus::BadArgument);
    };
    handle.inner.borrow_mut(what)
}

/// Points an outline entry somewhere.
///
/// # Safety
///
/// `entry` must be a live handle and `target` a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn tpdf_outline_entry_set_target(
    entry: *mut TpdfOutlineEntry,
    target: *const TpdfTarget,
) -> TpdfStatus {
    let entry = match unsafe { entry_mut(entry, "set_target") } {
        Ok(entry) => entry,
        Err(status) => return status,
    };
    let Some(target) = (unsafe { target.as_ref() }) else {
        set_error("null target");
        return TpdfStatus::BadArgument;
    };
    entry.target = Some(match unsafe { target.to_facade() } {
        Ok(target) => target,
        Err(status) => return status,
    });
    TpdfStatus::Ok
}

/// Whether the entry is shown expanded when the document is opened.
///
/// 12.3.3 spells this as the *sign* of `/Count` and only for an entry that has
/// descendants, so it is ignored for an entry with no children: one with
/// nothing beneath it is neither open nor closed.
///
/// # Safety
///
/// `entry` must be a live handle.
#[no_mangle]
pub unsafe extern "C" fn tpdf_outline_entry_set_open(
    entry: *mut TpdfOutlineEntry,
    open: c_int,
) -> TpdfStatus {
    let entry = match unsafe { entry_mut(entry, "set_open") } {
        Ok(entry) => entry,
        Err(status) => return status,
    };
    entry.open = open != 0;
    TpdfStatus::Ok
}

/// Nests one entry under another.
///
/// **Consumes `child`**: it moves into the parent's list, the child handle
/// stays live and stays the caller's to free, and adding it a second time is
/// [`TpdfStatus::SpentHandle`] rather than two copies of one entry.
///
/// # Safety
///
/// `parent` and `child` must be live handles, and must not be the same handle.
#[no_mangle]
pub unsafe extern "C" fn tpdf_outline_entry_add_child(
    parent: *mut TpdfOutlineEntry,
    child: *mut TpdfOutlineEntry,
) -> TpdfStatus {
    if parent.is_null() || child.is_null() {
        set_error("null outline entry");
        return TpdfStatus::BadArgument;
    }
    if std::ptr::eq(parent, child) {
        set_error("an outline entry cannot be its own child");
        return TpdfStatus::BadArgument;
    }
    // The parent is checked before the child is taken, so a failed add does
    // not swallow the child.
    if let Err(status) = unsafe { entry_mut(parent, "add_child") } {
        return status;
    }
    let Some(child_handle) = (unsafe { child.as_mut() }) else {
        set_error("null outline entry");
        return TpdfStatus::BadArgument;
    };
    let taken = match child_handle.inner.take("tpdf_outline_entry_add_child") {
        Ok(taken) => taken,
        Err(status) => return status,
    };
    let parent = match unsafe { entry_mut(parent, "add_child") } {
        Ok(parent) => parent,
        Err(status) => return status,
    };
    parent.children.push(taken);
    TpdfStatus::Ok
}

/// Frees an outline entry. Null is accepted and does nothing.
///
/// # Safety
///
/// `entry` must have come from [`tpdf_outline_entry_new`] and must not be used
/// afterwards.
#[no_mangle]
pub unsafe extern "C" fn tpdf_outline_entry_free(entry: *mut TpdfOutlineEntry) {
    if !entry.is_null() {
        drop(unsafe { Box::from_raw(entry) });
    }
}

/// Sets the document outline from an array of top-level entries (12.3.3).
///
/// **Consumes every entry in `entries`**, in order. Each handle stays live and
/// stays the caller's to free.
///
/// Refused as a whole when the tree is one this repository could not read back
/// -- deeper than the reader's own nesting limit, or wider than its sibling
/// limit -- because a writer whose output its own reader silently truncates is
/// not a writer. Entries taken before the refusal stay taken; the outline is
/// simply not set.
///
/// # Safety
///
/// `builder` must be a live handle and `entries` must point to `count` live
/// entry handles.
#[no_mangle]
pub unsafe extern "C" fn tpdf_builder_set_outline(
    builder: *mut TpdfBuilder,
    entries: *const *mut TpdfOutlineEntry,
    count: usize,
) -> TpdfStatus {
    if let Err(status) = unsafe { builder_mut(builder, "set_outline") } {
        return status;
    }
    if entries.is_null() && count != 0 {
        set_error("null outline entry array");
        return TpdfStatus::BadArgument;
    }

    let mut taken = Vec::with_capacity(count);
    for index in 0..count {
        let handle = unsafe { *entries.add(index) };
        let Some(handle) = (unsafe { handle.as_mut() }) else {
            set_error(&format!("outline entry {index} is null"));
            return TpdfStatus::BadArgument;
        };
        match handle.inner.take("tpdf_builder_set_outline") {
            Ok(entry) => taken.push(entry),
            Err(status) => return status,
        }
    }

    let builder = match unsafe { builder_mut(builder, "set_outline") } {
        Ok(builder) => builder,
        Err(status) => return status,
    };
    if builder.set_outline(taken) {
        TpdfStatus::Ok
    } else {
        refused(
            "set_outline",
            "the tree is deeper or wider than this engine's own reader walks",
        )
    }
}

/// Finishes the document and hands back its bytes.
///
/// **Consumes the builder**: the document is taken out of the handle, so a
/// second finish is [`TpdfStatus::SpentHandle`] rather than a second document
/// or a double free. The handle stays live and must still be freed with
/// [`tpdf_builder_free`].
///
/// The caller frees the result with [`tpdf_buffer_free`].
///
/// # Safety
///
/// `builder` must be a live handle and `out` a valid pointer.
#[no_mangle]
pub unsafe extern "C" fn tpdf_builder_finish(
    builder: *mut TpdfBuilder,
    out: *mut *mut TpdfBuffer,
) -> TpdfStatus {
    if out.is_null() {
        set_error("null pointer");
        return TpdfStatus::BadArgument;
    }
    let Some(handle) = (unsafe { builder.as_mut() }) else {
        set_error("null builder");
        return TpdfStatus::BadArgument;
    };
    let document = match handle.inner.take("tpdf_builder_finish") {
        Ok(document) => document,
        Err(status) => return status,
    };
    let bytes = document.finish();
    unsafe { *out = Box::into_raw(Box::new(TpdfBuffer { inner: bytes })) };
    TpdfStatus::Ok
}

// The validate-on-save helper's facade reading, compiled once for this crate's
// own test modules, each of which holds what it writes through
// `crate::written_support` (`docs/design/validate-on-save.md`). The C ABI
// reaches the facade and nothing under it, which is what the reading names.
#[cfg(test)]
#[path = "../../tinker-pdf/tests/written_support/mod.rs"]
mod written_support;

#[cfg(test)]
mod tests {

    /// A face whose every glyph from 32 up is a filled box, so "did anything
    /// draw" has an unambiguous answer.
    fn boxy_font() -> Vec<u8> {
        let mut glyph = Vec::new();
        glyph.extend_from_slice(&1i16.to_be_bytes());
        for value in [0i16, 0, 700, 700] {
            glyph.extend_from_slice(&value.to_be_bytes());
        }
        glyph.extend_from_slice(&3u16.to_be_bytes());
        glyph.extend_from_slice(&0u16.to_be_bytes());
        glyph.extend_from_slice(&[0x01, 0x01, 0x01, 0x01]);
        for dx in [0i16, 700, 0, -700] {
            glyph.extend_from_slice(&dx.to_be_bytes());
        }
        for dy in [0i16, 0, 700, 0] {
            glyph.extend_from_slice(&dy.to_be_bytes());
        }

        let mut head = vec![0u8; 54];
        head[18..20].copy_from_slice(&1000u16.to_be_bytes());
        head[50..52].copy_from_slice(&1i16.to_be_bytes());

        const FIRST: usize = 32;
        const LAST: usize = 255;
        let size = glyph.len() as u32;
        let mut glyf = Vec::new();
        for _ in FIRST..=LAST {
            glyf.extend_from_slice(&glyph);
        }
        let mut loca = Vec::new();
        for index in 0..=LAST + 1 {
            loca.extend_from_slice(&((index.saturating_sub(FIRST)) as u32 * size).to_be_bytes());
        }

        let tables: [(&[u8; 4], &[u8]); 3] = [(b"head", &head), (b"loca", &loca), (b"glyf", &glyf)];
        let mut out = Vec::new();
        out.extend_from_slice(&0x0001_0000u32.to_be_bytes());
        out.extend_from_slice(&(tables.len() as u16).to_be_bytes());
        out.extend_from_slice(&[0; 6]);
        let mut offset = 12 + tables.len() * 16;
        let mut body = Vec::new();
        for (tag, data) in tables {
            out.extend_from_slice(tag);
            out.extend_from_slice(&0u32.to_be_bytes());
            out.extend_from_slice(&(offset as u32).to_be_bytes());
            out.extend_from_slice(&(data.len() as u32).to_be_bytes());
            offset += data.len();
            body.extend_from_slice(data);
        }
        out.extend_from_slice(&body);
        out
    }

    /// A page of base-14 text with nothing embedded — the shape of most simple
    /// documents, and the one no binding could draw.
    fn text_document() -> Vec<u8> {
        // Written by hand rather than with the builder: ruling 11 keeps a
        // binding on the facade alone, and reaching into the COS crate for a
        // test fixture is still an edge. The DAG check caught exactly that.
        let content = b"BT /F0 24 Tf 10 20 Td (HELLO) Tj ET
";
        let mut bytes = Vec::new();
        bytes.extend_from_slice(
            b"%PDF-1.7
",
        );
        bytes.extend_from_slice(
            b"1 0 obj
<< /Type /Catalog /Pages 2 0 R >>
endobj
",
        );
        bytes.extend_from_slice(
            b"2 0 obj
<< /Type /Pages /Count 1 /Kids [3 0 R] >>
endobj
",
        );
        bytes.extend_from_slice(
            b"3 0 obj
<< /Type /Page /Parent 2 0 R /MediaBox [0 0 120 60]
              /Resources << /Font << /F0 4 0 R >> >> /Contents 5 0 R >>
endobj
",
        );
        bytes.extend_from_slice(
            b"4 0 obj
<< /Type /Font /Subtype /Type1 /BaseFont /Symbol >>
endobj
",
        );
        bytes.extend_from_slice(
            format!(
                "5 0 obj
<< /Length {} >>
stream
",
                content.len()
            )
            .as_bytes(),
        );
        bytes.extend_from_slice(content);
        bytes.extend_from_slice(
            b"endstream
endobj
",
        );
        bytes.extend_from_slice(
            b"trailer
<< /Size 6 /Root 1 0 R >>
%%EOF
",
        );
        bytes
    }

    fn inked(bitmap: &TpdfBitmap) -> usize {
        bitmap
            .inner
            .data
            .chunks_exact(bitmap.inner.components())
            .filter(|p| p[0] < 250)
            .count()
    }

    /// The font seam was Rust-only, so no binding could draw text for a
    /// document that embeds no fonts — which is most simple documents.
    #[test]
    fn a_supplied_face_reaches_the_c_abi() {
        let bytes = text_document();
        let mut doc: *mut TpdfDocument = std::ptr::null_mut();
        let status = unsafe { tpdf_document_open(bytes.as_ptr(), bytes.len(), &mut doc) };
        assert_eq!(status, TpdfStatus::Ok);

        let mut before: *mut TpdfBitmap = std::ptr::null_mut();
        let status =
            unsafe { tpdf_page_render(doc, 0, 1.0, TpdfPixelFormat::Rgb8 as c_int, &mut before) };
        assert_eq!(status, TpdfStatus::Ok);
        assert_eq!(
            inked(unsafe { &*before }),
            0,
            "without a face there is nothing to draw. `Symbol` rather than              `Helvetica`, so this holds in a `bundled-fonts` build too: the              bundled faces decline symbolic fonts by name, and a face the              caller hands over is still used"
        );

        let face = boxy_font();
        let status = unsafe {
            tpdf_document_set_fonts(
                doc,
                face.as_ptr(),
                face.len(),
                std::ptr::null(),
                0,
                std::ptr::null(),
                0,
                std::ptr::null(),
                0,
            )
        };
        assert_eq!(status, TpdfStatus::Ok);

        let mut after: *mut TpdfBitmap = std::ptr::null_mut();
        let status =
            unsafe { tpdf_page_render(doc, 0, 1.0, TpdfPixelFormat::Rgb8 as c_int, &mut after) };
        assert_eq!(status, TpdfStatus::Ok);
        assert!(inked(unsafe { &*after }) > 0, "and with one, text draws");

        unsafe {
            tpdf_bitmap_free(before);
            tpdf_bitmap_free(after);
            tpdf_document_free(doc);
        }
    }

    /// A regular face is the one that cannot be omitted, since the others fall
    /// back to it.
    #[test]
    fn setting_fonts_without_a_regular_face_is_refused() {
        let bytes = text_document();
        let mut doc: *mut TpdfDocument = std::ptr::null_mut();
        unsafe { tpdf_document_open(bytes.as_ptr(), bytes.len(), &mut doc) };

        let status = unsafe {
            tpdf_document_set_fonts(
                doc,
                std::ptr::null(),
                0,
                std::ptr::null(),
                0,
                std::ptr::null(),
                0,
                std::ptr::null(),
                0,
            )
        };
        assert_eq!(status, TpdfStatus::BadArgument);
        unsafe { tpdf_document_free(doc) };
    }

    #[test]
    fn setting_fonts_on_a_null_document_is_refused() {
        let face = boxy_font();
        let status = unsafe {
            tpdf_document_set_fonts(
                std::ptr::null_mut(),
                face.as_ptr(),
                face.len(),
                std::ptr::null(),
                0,
                std::ptr::null(),
                0,
                std::ptr::null(),
                0,
            )
        };
        assert_eq!(status, TpdfStatus::BadArgument);
    }
    use super::*;
    use crate::written_support::{authored, rewritten, Key, Locked};
    use std::path::PathBuf;
    use tinker_pdf::Trigger;

    fn fixture(name: &str) -> Vec<u8> {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../testdata")
            .join(name);
        std::fs::read(&path).unwrap_or_else(|e| panic!("reading {}: {e}", path.display()))
    }

    fn open(name: &str) -> *mut TpdfDocument {
        let bytes = fixture(name);
        let mut doc: *mut TpdfDocument = ptr::null_mut();
        let status = unsafe { tpdf_document_open(bytes.as_ptr(), bytes.len(), &mut doc) };
        assert_eq!(status, TpdfStatus::Ok);
        assert!(!doc.is_null());
        doc
    }

    #[test]
    fn a_document_opens_and_reports_its_pages() {
        let doc = open("simple-text.pdf");
        assert_eq!(unsafe { tpdf_document_page_count(doc) }, 3);
        assert_eq!(unsafe { tpdf_document_is_encrypted(doc) }, 0);
        unsafe { tpdf_document_free(doc) };
    }

    #[test]
    fn page_size_and_text_cross_the_boundary() {
        let doc = open("simple-text.pdf");

        let (mut w, mut h) = (0.0, 0.0);
        assert_eq!(
            unsafe { tpdf_page_size(doc, 0, &mut w, &mut h) },
            TpdfStatus::Ok
        );
        assert!((w - 595.0).abs() < 1.0 && (h - 842.0).abs() < 1.0);

        let mut text: *mut c_char = ptr::null_mut();
        assert_eq!(unsafe { tpdf_page_text(doc, 0, &mut text) }, TpdfStatus::Ok);
        let extracted = unsafe { CStr::from_ptr(text) }
            .to_string_lossy()
            .into_owned();
        assert!(extracted.contains("Tinker"), "got {extracted:?}");
        unsafe { tpdf_string_free(text) };

        unsafe { tpdf_document_free(doc) };
    }

    #[test]
    fn rendering_crosses_the_boundary_with_its_pixels() {
        let doc = open("simple-text.pdf");
        let mut bitmap: *mut TpdfBitmap = ptr::null_mut();
        assert_eq!(
            unsafe { tpdf_page_render(doc, 0, 1.0, TpdfPixelFormat::Rgb8 as c_int, &mut bitmap) },
            TpdfStatus::Ok
        );

        assert_eq!(unsafe { tpdf_bitmap_width(bitmap) }, 595);
        assert_eq!(unsafe { tpdf_bitmap_height(bitmap) }, 842);

        let mut len = 0usize;
        let data = unsafe { tpdf_bitmap_data(bitmap, &mut len) };
        assert!(!data.is_null());
        assert_eq!(len, 595 * 842 * 3);

        unsafe { tpdf_bitmap_free(bitmap) };
        unsafe { tpdf_document_free(doc) };
    }

    #[test]
    fn authentication_reports_which_password_matched() {
        let doc = open("encrypted-aes256.pdf");
        assert_eq!(unsafe { tpdf_document_is_encrypted(doc) }, 1);

        let mut level = TpdfAuthLevel::None;
        let wrong = CString::new("nope").unwrap_or_default();
        assert_eq!(
            unsafe { tpdf_document_authenticate(doc, wrong.as_ptr(), &mut level) },
            TpdfStatus::WrongPassword
        );

        let owner = CString::new("owner-secret").unwrap_or_default();
        assert_eq!(
            unsafe { tpdf_document_authenticate(doc, owner.as_ptr(), &mut level) },
            TpdfStatus::Ok
        );
        assert_eq!(level, TpdfAuthLevel::Owner);

        unsafe { tpdf_document_free(doc) };
    }

    #[test]
    fn null_and_nonsense_arguments_are_refused_rather_than_dereferenced() {
        let mut doc: *mut TpdfDocument = ptr::null_mut();
        assert_eq!(
            unsafe { tpdf_document_open(ptr::null(), 0, &mut doc) },
            TpdfStatus::BadArgument
        );

        let bytes = b"not a pdf";
        assert_eq!(
            unsafe { tpdf_document_open(bytes.as_ptr(), bytes.len(), &mut doc) },
            TpdfStatus::NotAPdf
        );
        assert!(!unsafe { tpdf_last_error_message() }.is_null());

        // Every accessor tolerates null.
        assert_eq!(unsafe { tpdf_document_page_count(ptr::null()) }, 0);
        assert_eq!(unsafe { tpdf_bitmap_width(ptr::null()) }, 0);
        assert!(unsafe { tpdf_bitmap_data(ptr::null(), ptr::null_mut()) }.is_null());
        // And freeing null is a no-op rather than a crash.
        unsafe { tpdf_document_free(ptr::null_mut()) };
        unsafe { tpdf_bitmap_free(ptr::null_mut()) };
        unsafe { tpdf_string_free(ptr::null_mut()) };
    }

    #[test]
    fn a_page_past_the_end_is_reported() {
        let doc = open("simple-text.pdf");
        let (mut w, mut h) = (0.0, 0.0);
        assert_eq!(
            unsafe { tpdf_page_size(doc, 99, &mut w, &mut h) },
            TpdfStatus::NoSuchPage
        );
        unsafe { tpdf_document_free(doc) };
    }

    #[test]
    fn the_version_string_is_readable() {
        let version = unsafe { CStr::from_ptr(tpdf_version()) };
        assert_eq!(version.to_string_lossy(), tinker_pdf::VERSION);
    }

    // ---- signatures, read (12.8) -------------------------------------------

    use tinker_pdf::{
        Certification, DigestAlgorithm, SignRefused, Signer, SigningRequest, SigningTarget,
        WriteMode, WriteOptions,
    };

    /// A signer that holds no key and returns a recognisable blob.
    ///
    /// The shape is `crates/tinker-pdf/tests/signing.rs`'s, and it is here for
    /// the same reason: a signed fixture built in the test runs without the
    /// fetched corpus, and what this crate has to prove is that the *reading*
    /// surface projects — not that anybody's cryptography works.
    struct StubSigner;

    impl Signer for StubSigner {
        fn digest_algorithm(&self) -> DigestAlgorithm {
            DigestAlgorithm::Sha256
        }

        fn sign(&self, digest: &[u8]) -> Result<Vec<u8>, SignRefused> {
            let mut blob = vec![0x30, 0x82];
            blob.extend_from_slice(digest);
            blob.resize(300, 0xAB);
            Ok(blob)
        }
    }

    fn incremental() -> WriteOptions {
        WriteOptions {
            mode: WriteMode::Incremental,
            ..WriteOptions::default()
        }
    }

    /// `testdata/simple-text.pdf` signed twice.
    ///
    /// Twice rather than once because the second signature is what makes the
    /// first cover only a revision, and that is the one shape that gives a
    /// verdict a weakness to carry — so `tpdf_signature_coverage`,
    /// `tpdf_verdict_weakness_count` and `tpdf_verdict_weakness` have
    /// something other than an empty answer to project.
    fn signed_twice() -> Vec<u8> {
        let signer = StubSigner;

        let mut first = SigningRequest::new(
            SigningTarget::NewInvisibleField {
                name: "Signature1".to_string(),
            },
            &signer,
        );
        first.reserve = 2048;
        first.reason = Some("Because the test says so".to_string());
        first.location = Some("Nowhere in particular".to_string());
        first.name = Some("A Signer".to_string());
        first.certification = Some(Certification::FormFillAndSigning);

        let once = Document::open(fixture("simple-text.pdf"))
            .expect("the fixture opens")
            .editor()
            .save_signed(&incremental(), &first)
            .expect("the first signature");
        rewritten(
            "simple-text.pdf, signed once",
            fixture("simple-text.pdf"),
            &once,
        );

        // No `/Location` on this one, so an absent string has a case too. And
        // no certification: 12.8.2.2 lets only the first signature certify.
        let mut second = SigningRequest::new(
            SigningTarget::NewInvisibleField {
                name: "Signature2".to_string(),
            },
            &signer,
        );
        second.reserve = 2048;
        second.name = Some("Another Signer".to_string());

        let twice = Document::open(once.clone())
            .expect("the once-signed file opens")
            .editor()
            .save_signed(&incremental(), &second)
            .expect("the second signature");
        rewritten("simple-text.pdf, signed twice", &once, &twice);
        twice
    }

    fn open_bytes(bytes: &[u8]) -> *mut TpdfDocument {
        let mut doc: *mut TpdfDocument = ptr::null_mut();
        let status = unsafe { tpdf_document_open(bytes.as_ptr(), bytes.len(), &mut doc) };
        assert_eq!(status, TpdfStatus::Ok);
        doc
    }

    /// **A page loop over the C ABI stays within A1**: the count a loop
    /// starts with builds the document's page index, so every page the loop
    /// then asks for by index is an entry copied out of it, not a walk. What
    /// follows the loop shows it: the count builds nothing again, and a
    /// lookup reads no node and copies one entry.
    #[test]
    fn a_page_loop_over_the_c_abi_stays_within_a1() {
        let mut builder = DocumentBuilder::new();
        for _ in 0..1_000 {
            builder.add_page(100.0, 100.0, |_| {});
        }
        let bytes = builder.finish();
        authored("a thousand blank pages", &bytes);
        let doc = open_bytes(&bytes);
        let pages = unsafe { tpdf_document_page_count(doc) };
        assert_eq!(pages, 1_000);
        for index in 0..pages {
            let (mut width, mut height) = (0.0, 0.0);
            let status = unsafe { tpdf_page_size(doc, index, &mut width, &mut height) };
            assert_eq!(status, TpdfStatus::Ok, "page {index}");
        }
        let inner = unsafe { &(*doc).inner };
        let (count, counting) = inner.page_count_counted();
        assert_eq!(
            (count, counting.page_walks, counting.page_nodes_visited),
            (1_000, 0, 0),
            "the loop's own count built the index"
        );
        for index in 0..pages {
            let (_, lookup) = inner.page_counted(index);
            assert_eq!(
                (
                    lookup.page_walks,
                    lookup.page_nodes_visited,
                    lookup.page_entries_copied
                ),
                (0, 0, 1),
                "page {index} is read out of the index"
            );
        }
        unsafe { tpdf_document_free(doc) };
    }

    fn signature_string(
        signatures: *const TpdfSignatures,
        index: u32,
        accessor: unsafe extern "C" fn(*const TpdfSignatures, u32, *mut *mut c_char) -> TpdfStatus,
    ) -> Option<String> {
        let mut text: *mut c_char = ptr::null_mut();
        assert_eq!(
            unsafe { accessor(signatures, index, &mut text) },
            TpdfStatus::Ok
        );
        if text.is_null() {
            return None;
        }
        let value = unsafe { CStr::from_ptr(text) }
            .to_string_lossy()
            .into_owned();
        unsafe { tpdf_string_free(text) };
        Some(value)
    }

    fn verdict_string(
        verdicts: *const TpdfVerdicts,
        index: u32,
        accessor: unsafe extern "C" fn(*const TpdfVerdicts, u32, *mut *mut c_char) -> TpdfStatus,
    ) -> Option<String> {
        let mut text: *mut c_char = ptr::null_mut();
        assert_eq!(
            unsafe { accessor(verdicts, index, &mut text) },
            TpdfStatus::Ok
        );
        if text.is_null() {
            return None;
        }
        let value = unsafe { CStr::from_ptr(text) }
            .to_string_lossy()
            .into_owned();
        unsafe { tpdf_string_free(text) };
        Some(value)
    }

    /// `TpdfStatus`'s numbers *are* the ABI — a C caller compares them against
    /// literals and the .NET binding against an `int` — so renumbering one
    /// silently changes what every existing caller believes. The original
    /// eight are pinned here one by one, and `NoSuchSignature` is at 8 because
    /// appending is the only way to add.
    #[test]
    fn the_status_codes_are_frozen_and_were_only_appended_to() {
        assert_eq!(TpdfStatus::Ok as i32, 0);
        assert_eq!(TpdfStatus::BadArgument as i32, 1);
        assert_eq!(TpdfStatus::NotAPdf as i32, 2);
        assert_eq!(TpdfStatus::NeedsPassword as i32, 3);
        assert_eq!(TpdfStatus::WrongPassword as i32, 4);
        assert_eq!(TpdfStatus::NoSuchPage as i32, 5);
        assert_eq!(TpdfStatus::NotEncrypted as i32, 6);
        assert_eq!(TpdfStatus::UnsupportedHandler as i32, 7);
        assert_eq!(TpdfStatus::NoSuchSignature as i32, 8);

        // The write surface's five, appended at 9 with gap 32. Once a binding
        // has shipped against these they are as frozen as the eight above; the
        // reason they are pinned the day they are added is that renumbering is
        // easiest, and least noticed, before anybody depends on them.
        assert_eq!(TpdfStatus::NoSuchField as i32, 9);
        assert_eq!(TpdfStatus::ValueRefused as i32, 10);
        assert_eq!(TpdfStatus::FieldUnreadable as i32, 11);
        assert_eq!(TpdfStatus::SpentHandle as i32, 12);
        assert_eq!(TpdfStatus::EditRefused as i32, 13);

        // Streaming's one, and the script policy's one, appended in turn.
        assert_eq!(TpdfStatus::SourceMiss as i32, 14);
        assert_eq!(TpdfStatus::ScriptRefused as i32, 15);

        // The read surface's one, and the forms surface's.
        assert_eq!(TpdfStatus::StreamUnreadable as i32, 16);
        assert_eq!(TpdfStatus::FormDataRefused as i32, 17);
    }

    /// A `TpdfStatus` crosses as an `int`, and the three hand-written bindings
    /// each transcribe these numbers. A variant this test does not name is one
    /// nobody promised to keep, which is why the count is pinned too: adding a
    /// variant without adding its line here is caught by the number, not by
    /// somebody remembering.
    #[test]
    fn every_status_the_abi_carries_is_pinned_by_number() {
        // Nothing in Rust enumerates a `#[repr(C)]` enum's variants, so this
        // is the list, written out. It is exactly the eighteen pinned above.
        const EVERY: &[(TpdfStatus, i32)] = &[
            (TpdfStatus::Ok, 0),
            (TpdfStatus::BadArgument, 1),
            (TpdfStatus::NotAPdf, 2),
            (TpdfStatus::NeedsPassword, 3),
            (TpdfStatus::WrongPassword, 4),
            (TpdfStatus::NoSuchPage, 5),
            (TpdfStatus::NotEncrypted, 6),
            (TpdfStatus::UnsupportedHandler, 7),
            (TpdfStatus::NoSuchSignature, 8),
            (TpdfStatus::NoSuchField, 9),
            (TpdfStatus::ValueRefused, 10),
            (TpdfStatus::FieldUnreadable, 11),
            (TpdfStatus::SpentHandle, 12),
            (TpdfStatus::EditRefused, 13),
            (TpdfStatus::SourceMiss, 14),
            (TpdfStatus::ScriptRefused, 15),
            (TpdfStatus::StreamUnreadable, 16),
            (TpdfStatus::FormDataRefused, 17),
        ];
        for (status, number) in EVERY {
            assert_eq!(*status as i32, *number, "{status:?}");
        }
        assert_eq!(EVERY.len(), 18, "append only, and say how many there are");
    }

    /// The write surface's other two enums, pinned for the reason
    /// `the_signature_enums_have_the_numbers_the_bindings_transcribe` pins
    /// its own: `bindings/dotnet/TinkerPdf.cs` writes these numbers out by
    /// hand, and a reordered variant would compile on both sides and mean
    /// something different on each.
    #[test]
    fn the_write_enums_have_the_numbers_the_bindings_transcribe() {
        assert_eq!(TpdfWriteMode::Rewrite as i32, 0);
        assert_eq!(TpdfWriteMode::Incremental as i32, 1);
        assert_eq!(TpdfWidgetDefect::RectMissing as i32, 0);
    }

    /// The command stream's four enums, pinned for the same reason:
    /// `bindings/dotnet/TinkerPdf.cs` and `bindings/ruby/lib/tinker_pdf.rb`
    /// write every arm's number out by hand and Java passes `ordinal()`, so
    /// an arm moved here would compile on every side and name another kind,
    /// tag, answer or usage on each. The kinds'
    /// and the tags' lists are counted against every arm their enums declare,
    /// so an arm added without a line here fails.
    #[test]
    fn the_command_stream_enums_have_the_numbers_the_bindings_transcribe() {
        const KINDS: &[(TpdfCommandKind, i32)] = &[
            (TpdfCommandKind::End, 0),
            (TpdfCommandKind::Function, 1),
            (TpdfCommandKind::Halftone, 2),
            (TpdfCommandKind::Stored, 3),
            (TpdfCommandKind::Colorants, 4),
            (TpdfCommandKind::Source, 5),
            (TpdfCommandKind::State, 6),
            (TpdfCommandKind::BeginText, 7),
            (TpdfCommandKind::GlyphRun, 8),
            (TpdfCommandKind::EndText, 9),
            (TpdfCommandKind::FillPath, 10),
            (TpdfCommandKind::StrokePath, 11),
            (TpdfCommandKind::ClipPath, 12),
            (TpdfCommandKind::SaveState, 13),
            (TpdfCommandKind::RestoreState, 14),
            (TpdfCommandKind::DrawImage, 15),
            (TpdfCommandKind::DrawShading, 16),
            (TpdfCommandKind::BeginMarkedContent, 17),
            (TpdfCommandKind::EndMarkedContent, 18),
            (TpdfCommandKind::BeginForm, 19),
            (TpdfCommandKind::EndForm, 20),
            (TpdfCommandKind::BeginGroup, 21),
            (TpdfCommandKind::EndGroup, 22),
            (TpdfCommandKind::BeginSoftMask, 23),
            (TpdfCommandKind::EndSoftMask, 24),
            (TpdfCommandKind::ClearSoftMask, 25),
            (TpdfCommandKind::GroupBudgetSpent, 26),
            (TpdfCommandKind::RecursionRefused, 27),
            (TpdfCommandKind::NestedBudgetSpent, 28),
            (TpdfCommandKind::Page, 29),
            (TpdfCommandKind::Annotation, 30),
            (TpdfCommandKind::MissingFont, 31),
            (TpdfCommandKind::RepairedSpace, 32),
            (TpdfCommandKind::Scope, 33),
            (TpdfCommandKind::Outline, 34),
            (TpdfCommandKind::FontIdentity, 35),
            (TpdfCommandKind::Profile, 36),
            (TpdfCommandKind::ColorSpace, 37),
            (TpdfCommandKind::Image, 38),
            (TpdfCommandKind::InlineImage, 39),
            (TpdfCommandKind::ImageDecode, 40),
            (TpdfCommandKind::ShadingDefinition, 41),
            (TpdfCommandKind::Shading, 42),
            (TpdfCommandKind::Pattern, 43),
            (TpdfCommandKind::Cell, 44),
            (TpdfCommandKind::DepthRefused, 45),
            (TpdfCommandKind::BeginType3Glyph, 46),
            (TpdfCommandKind::EndType3Glyph, 47),
        ];
        for (kind, number) in KINDS {
            assert_eq!(*kind as i32, *number, "{kind:?}");
        }
        assert_eq!(KINDS.len(), TpdfCommandKind::ALL.len(), "every kind");

        const TAGS: &[(TpdfCommandFieldTag, i32)] = &[
            (TpdfCommandFieldTag::Nothing, 0),
            (TpdfCommandFieldTag::Unsigned, 1),
            (TpdfCommandFieldTag::Signed, 2),
            (TpdfCommandFieldTag::Real, 3),
            (TpdfCommandFieldTag::Bytes, 4),
            (TpdfCommandFieldTag::Reals, 5),
            (TpdfCommandFieldTag::Naturals, 6),
            (TpdfCommandFieldTag::Strings, 7),
        ];
        for (tag, number) in TAGS {
            assert_eq!(*tag as i32, *number, "{tag:?}");
        }
        assert_eq!(TAGS.len(), TpdfCommandFieldTag::ALL.len(), "every tag");

        assert_eq!(TpdfImageAnswer::Absent as i32, 0);
        assert_eq!(TpdfImageAnswer::Image as i32, 1);
        assert_eq!(TpdfImageAnswer::Refused as i32, 2);

        assert_eq!(TpdfUsage::View as i32, 0);
        assert_eq!(TpdfUsage::Print as i32, 1);
        assert_eq!(TpdfUsage::Export as i32, 2);
    }

    /// The signature enums' numbers are transcribed by hand into
    /// `bindings/dotnet/TinkerPdf.cs`, so they are pinned on this side too:
    /// a reordered variant would compile everywhere and mean something else
    /// on the other side of the boundary.
    #[test]
    fn the_signature_enums_have_the_numbers_the_bindings_transcribe() {
        assert_eq!(TpdfCoverage::WholeFile as i32, 0);
        assert_eq!(TpdfCoverage::Revision as i32, 1);
        assert_eq!(TpdfCoverage::Suspicious as i32, 2);

        assert_eq!(TpdfCmsState::Read as i32, 0);
        assert_eq!(TpdfCmsState::Absent as i32, 1);
        assert_eq!(TpdfCmsState::Unreadable as i32, 2);

        assert_eq!(TpdfDocumentDigest::Matches as i32, 0);
        assert_eq!(TpdfDocumentDigest::Differs as i32, 1);
        assert_eq!(TpdfDocumentDigest::NotChecked as i32, 2);

        assert_eq!(TpdfSignatureCheck::Verified as i32, 0);
        assert_eq!(TpdfSignatureCheck::Failed as i32, 1);
        assert_eq!(TpdfSignatureCheck::NotChecked as i32, 2);

        assert_eq!(TpdfChain::AnchoredTo as i32, 0);
        assert_eq!(TpdfChain::SelfSigned as i32, 1);
        assert_eq!(TpdfChain::Incomplete as i32, 2);
        assert_eq!(TpdfChain::Broken as i32, 3);
        assert_eq!(TpdfChain::NoAnchors as i32, 4);
        assert_eq!(TpdfChain::NoSignerCertificate as i32, 5);
        assert_eq!(TpdfChain::NotChecked as i32, 6);

        assert_eq!(TpdfWeakness::Sha1Digest as i32, 0);
        assert_eq!(TpdfWeakness::Sha1Signature as i32, 1);
        assert_eq!(TpdfWeakness::ShortRsaKey as i32, 2);
        assert_eq!(TpdfWeakness::CoversOnlyARevision as i32, 3);
        assert_eq!(TpdfWeakness::CoverageSuspicious as i32, 4);
        assert_eq!(TpdfWeakness::OutsideValidity as i32, 5);
        assert_eq!(TpdfWeakness::ShortDsaKey as i32, 6);
    }

    /// Most documents have no signatures, and "none" must be an answer rather
    /// than a handle nobody can ask anything of.
    #[test]
    fn a_document_with_no_signatures_says_so_rather_than_failing() {
        let bytes = fixture("simple-text.pdf");
        let facade = Document::open(bytes.clone()).expect("the fixture opens");
        assert!(facade.signatures().is_empty(), "the fixture is unsigned");

        let doc = open_bytes(&bytes);
        let mut signatures: *mut TpdfSignatures = ptr::null_mut();
        assert_eq!(
            unsafe { tpdf_document_signatures(doc, &mut signatures) },
            TpdfStatus::Ok,
            "no signatures is not an error"
        );
        assert!(!signatures.is_null());
        assert_eq!(unsafe { tpdf_signatures_count(signatures) }, 0);

        let anchors = unsafe { tpdf_trust_anchors_new() };
        let mut verdicts: *mut TpdfVerdicts = ptr::null_mut();
        assert_eq!(
            unsafe { tpdf_document_verify_signatures(doc, anchors, 0, 0, &mut verdicts) },
            TpdfStatus::Ok
        );
        assert_eq!(unsafe { tpdf_verdicts_count(verdicts) }, 0);

        unsafe {
            tpdf_verdicts_free(verdicts);
            tpdf_trust_anchors_free(anchors);
            tpdf_signatures_free(signatures);
            tpdf_document_free(doc);
        }
    }

    /// Ruling 1: an index a caller made up is refused, never dereferenced and
    /// never a panic. Two signatures exist, so index 2 is the first one past
    /// the end.
    #[test]
    fn an_index_past_the_last_signature_is_refused() {
        let bytes = signed_twice();
        let doc = open_bytes(&bytes);
        let mut signatures: *mut TpdfSignatures = ptr::null_mut();
        unsafe { tpdf_document_signatures(doc, &mut signatures) };
        assert_eq!(unsafe { tpdf_signatures_count(signatures) }, 2);

        let mut text: *mut c_char = ptr::null_mut();
        assert_eq!(
            unsafe { tpdf_signature_reason(signatures, 2, &mut text) },
            TpdfStatus::NoSuchSignature
        );
        assert!(text.is_null(), "nothing was allocated to leak");

        let mut coverage = TpdfCoverage::WholeFile;
        assert_eq!(
            unsafe { tpdf_signature_coverage(signatures, 2, &mut coverage) },
            TpdfStatus::NoSuchSignature
        );
        assert_eq!(
            unsafe { tpdf_signature_span(signatures, 2, 0, ptr::null_mut(), ptr::null_mut()) },
            TpdfStatus::NoSuchSignature
        );
        assert_eq!(
            unsafe { tpdf_signature_covers_whole_file(signatures, 2) },
            0
        );
        assert_eq!(unsafe { tpdf_signature_is_usage_rights(signatures, 2) }, 0);
        assert_eq!(
            unsafe { tpdf_signature_certification_level(signatures, 2) },
            0
        );
        assert_eq!(unsafe { tpdf_signature_span_count(signatures, 2) }, 0);

        // A span index past the end of a signature that *is* there is a bad
        // argument, not a missing signature — the two are different mistakes.
        assert_eq!(
            unsafe { tpdf_signature_span(signatures, 0, 99, ptr::null_mut(), ptr::null_mut()) },
            TpdfStatus::BadArgument
        );

        let anchors = unsafe { tpdf_trust_anchors_new() };
        let mut verdicts: *mut TpdfVerdicts = ptr::null_mut();
        unsafe { tpdf_document_verify_signatures(doc, anchors, 0, 0, &mut verdicts) };
        let mut chain = TpdfChain::NoAnchors;
        assert_eq!(
            unsafe { tpdf_verdict_chain(verdicts, 2, &mut chain) },
            TpdfStatus::NoSuchSignature
        );
        assert_eq!(unsafe { tpdf_verdict_weakness_count(verdicts, 2) }, 0);
        assert_eq!(
            unsafe { tpdf_verdict_signer_validity(verdicts, 2, ptr::null_mut(), ptr::null_mut()) },
            0
        );
        let mut weakness = TpdfWeakness::Sha1Digest;
        assert_eq!(
            unsafe { tpdf_verdict_weakness(verdicts, 0, 99, &mut weakness) },
            TpdfStatus::BadArgument,
            "a weakness index past the end is a bad argument, not a missing verdict"
        );

        unsafe {
            tpdf_verdicts_free(verdicts);
            tpdf_trust_anchors_free(anchors);
            tpdf_signatures_free(signatures);
            tpdf_document_free(doc);
        }
    }

    /// Ruling 1 again, for the handles this milestone added: every one of them
    /// tolerates a null rather than dereferencing it, and freeing null is a
    /// no-op.
    #[test]
    fn null_handles_across_the_signature_surface_are_refused() {
        let bytes = fixture("simple-text.pdf");
        let doc = open_bytes(&bytes);

        let mut signatures: *mut TpdfSignatures = ptr::null_mut();
        assert_eq!(
            unsafe { tpdf_document_signatures(ptr::null(), &mut signatures) },
            TpdfStatus::BadArgument
        );
        assert_eq!(
            unsafe { tpdf_document_signatures(doc, ptr::null_mut()) },
            TpdfStatus::BadArgument
        );

        let mut text: *mut c_char = ptr::null_mut();
        assert_eq!(
            unsafe { tpdf_signature_field_name(ptr::null(), 0, &mut text) },
            TpdfStatus::BadArgument
        );
        let mut coverage = TpdfCoverage::WholeFile;
        assert_eq!(
            unsafe { tpdf_signature_coverage(ptr::null(), 0, &mut coverage) },
            TpdfStatus::BadArgument
        );
        assert_eq!(unsafe { tpdf_signatures_count(ptr::null()) }, 0);
        assert_eq!(
            unsafe { tpdf_signature_covers_whole_file(ptr::null(), 0) },
            0
        );
        assert_eq!(unsafe { tpdf_signature_is_usage_rights(ptr::null(), 0) }, 0);
        assert_eq!(
            unsafe { tpdf_signature_certification_level(ptr::null(), 0) },
            0
        );
        assert_eq!(unsafe { tpdf_signature_span_count(ptr::null(), 0) }, 0);

        assert_eq!(unsafe { tpdf_trust_anchors_count(ptr::null()) }, 0);
        let der = [0x30u8, 0x00];
        assert_eq!(
            unsafe { tpdf_trust_anchors_add(ptr::null_mut(), der.as_ptr(), der.len()) },
            TpdfStatus::BadArgument
        );

        // A null anchor set is refused rather than read as "no anchors": an
        // empty handle is how a caller says it trusts nothing, and inventing
        // that from a null pointer would be a default the facade has not got.
        let mut verdicts: *mut TpdfVerdicts = ptr::null_mut();
        assert_eq!(
            unsafe { tpdf_document_verify_signatures(doc, ptr::null(), 0, 0, &mut verdicts) },
            TpdfStatus::BadArgument
        );
        let anchors = unsafe { tpdf_trust_anchors_new() };
        assert_eq!(
            unsafe { tpdf_document_verify_signatures(ptr::null(), anchors, 0, 0, &mut verdicts) },
            TpdfStatus::BadArgument
        );
        assert_eq!(
            unsafe { tpdf_document_verify_signatures(doc, anchors, 0, 0, ptr::null_mut()) },
            TpdfStatus::BadArgument
        );

        assert_eq!(unsafe { tpdf_verdicts_count(ptr::null()) }, 0);
        let mut state = TpdfCmsState::Absent;
        assert_eq!(
            unsafe { tpdf_verdict_cms_state(ptr::null(), 0, &mut state) },
            TpdfStatus::BadArgument
        );
        assert_eq!(unsafe { tpdf_verdict_weakness_count(ptr::null(), 0) }, 0);
        assert_eq!(
            unsafe {
                tpdf_verdict_signer_validity(ptr::null(), 0, ptr::null_mut(), ptr::null_mut())
            },
            0
        );

        unsafe {
            tpdf_trust_anchors_free(anchors);
            tpdf_signatures_free(ptr::null_mut());
            tpdf_verdicts_free(ptr::null_mut());
            tpdf_trust_anchors_free(ptr::null_mut());
            tpdf_document_free(doc);
        }
    }

    /// Bytes that are not a certificate are refused where they are offered,
    /// which is the reason this surface takes anchors one at a time.
    #[test]
    fn an_anchor_that_is_not_a_certificate_is_refused_and_not_kept() {
        let anchors = unsafe { tpdf_trust_anchors_new() };
        let empty_sequence = [0x30u8, 0x00];
        assert_eq!(
            unsafe {
                tpdf_trust_anchors_add(anchors, empty_sequence.as_ptr(), empty_sequence.len())
            },
            TpdfStatus::BadArgument
        );
        assert!(!unsafe { tpdf_last_error_message() }.is_null());
        assert_eq!(
            unsafe { tpdf_trust_anchors_count(anchors) },
            0,
            "and it was not kept"
        );
        unsafe { tpdf_trust_anchors_free(anchors) };
    }

    /// Ruling 11, as an equality.
    ///
    /// Every answer the C ABI gives about a signed document is the answer the
    /// facade gives about the same bytes. A projection that agreed with itself
    /// and not with the facade would be a second implementation, and this is
    /// the assertion that says it is not one.
    #[test]
    fn a_signed_document_reads_the_same_through_the_abi_as_through_the_facade() {
        let bytes = signed_twice();
        let facade = Document::open(bytes.clone()).expect("the signed file reopens");
        let expected = facade.signatures();
        assert_eq!(expected.len(), 2, "two signatures were written");

        let doc = open_bytes(&bytes);
        let mut signatures: *mut TpdfSignatures = ptr::null_mut();
        assert_eq!(
            unsafe { tpdf_document_signatures(doc, &mut signatures) },
            TpdfStatus::Ok
        );
        assert_eq!(
            unsafe { tpdf_signatures_count(signatures) } as usize,
            expected.len()
        );

        for (position, signature) in expected.iter().enumerate() {
            let index = u32::try_from(position).expect("two signatures");

            assert_eq!(
                signature_string(signatures, index, tpdf_signature_field_name),
                signature.field,
                "field name at {index}"
            );
            assert_eq!(
                signature_string(signatures, index, tpdf_signature_sub_filter),
                signature.sub_filter_name,
                "sub-filter at {index}"
            );
            assert_eq!(
                signature_string(signatures, index, tpdf_signature_reason),
                signature.reason,
                "reason at {index}"
            );
            assert_eq!(
                signature_string(signatures, index, tpdf_signature_location),
                signature.location,
                "location at {index}"
            );
            assert_eq!(
                signature_string(signatures, index, tpdf_signature_name),
                signature.name,
                "name at {index}"
            );

            // Re-derived here rather than run through the crate's own
            // conversion, so the test compares two readings instead of one.
            let coverage = match &signature.coverage {
                Coverage::WholeFile => TpdfCoverage::WholeFile,
                Coverage::Revision { .. } => TpdfCoverage::Revision,
                Coverage::Suspicious(_) => TpdfCoverage::Suspicious,
            };
            let mut through_c = TpdfCoverage::Suspicious;
            assert_eq!(
                unsafe { tpdf_signature_coverage(signatures, index, &mut through_c) },
                TpdfStatus::Ok
            );
            assert_eq!(through_c, coverage, "coverage at {index}");

            assert_eq!(
                unsafe { tpdf_signature_covers_whole_file(signatures, index) } != 0,
                signature.covers_whole_file(),
                "covers-whole-file at {index}"
            );
            assert_eq!(
                unsafe { tpdf_signature_is_usage_rights(signatures, index) } != 0,
                signature.is_usage_rights(),
                "usage rights at {index}"
            );

            assert_eq!(
                unsafe { tpdf_signature_span_count(signatures, index) } as usize,
                signature.spans.len(),
                "span count at {index}"
            );
            for (place, span) in signature.spans.iter().enumerate() {
                let place = u32::try_from(place).expect("two spans");
                let (mut start, mut length) = (0u64, 0u64);
                assert_eq!(
                    unsafe {
                        tpdf_signature_span(signatures, index, place, &mut start, &mut length)
                    },
                    TpdfStatus::Ok
                );
                assert_eq!(start, span.start, "span {place} start at {index}");
                assert_eq!(
                    length,
                    span.end - span.start,
                    "span {place} length at {index}"
                );
            }
        }

        // The concrete facts the two requests asked for, so the equality above
        // is an equality between two right answers rather than two wrong ones.
        assert_eq!(
            signature_string(signatures, 0, tpdf_signature_field_name).as_deref(),
            Some("Signature1")
        );
        assert_eq!(
            signature_string(signatures, 0, tpdf_signature_reason).as_deref(),
            Some("Because the test says so")
        );
        assert_eq!(
            signature_string(signatures, 0, tpdf_signature_location).as_deref(),
            Some("Nowhere in particular")
        );
        assert_eq!(
            signature_string(signatures, 1, tpdf_signature_location),
            None,
            "the second request set no /Location, and absent is a null on Ok"
        );
        assert_eq!(
            unsafe { tpdf_signature_certification_level(signatures, 0) },
            2,
            "the first request certified at /P 2"
        );
        assert_eq!(
            expected[0].certification,
            Some(Certification::FormFillAndSigning)
        );
        assert_eq!(
            unsafe { tpdf_signature_certification_level(signatures, 1) },
            0,
            "and the second certified nothing"
        );

        // ---- the verdicts ------------------------------------------------
        let anchors = unsafe { tpdf_trust_anchors_new() };
        let mut verdicts: *mut TpdfVerdicts = ptr::null_mut();
        assert_eq!(
            unsafe { tpdf_document_verify_signatures(doc, anchors, 0, 0, &mut verdicts) },
            TpdfStatus::Ok
        );

        let expected_verdicts = facade.verify_signatures(&TrustAnchors::new(), None);
        assert_eq!(
            unsafe { tpdf_verdicts_count(verdicts) } as usize,
            expected_verdicts.len()
        );

        for (position, verdict) in expected_verdicts.iter().enumerate() {
            let index = u32::try_from(position).expect("two verdicts");

            let cms = match &verdict.cms {
                CmsState::Read { .. } => TpdfCmsState::Read,
                CmsState::Absent => TpdfCmsState::Absent,
                CmsState::Unreadable(_) => TpdfCmsState::Unreadable,
            };
            let mut through_c = TpdfCmsState::Absent;
            assert_eq!(
                unsafe { tpdf_verdict_cms_state(verdicts, index, &mut through_c) },
                TpdfStatus::Ok
            );
            assert_eq!(through_c, cms, "cms state at {index}");

            let digest = match &verdict.document_digest {
                DocumentDigest::Matches => TpdfDocumentDigest::Matches,
                DocumentDigest::Differs => TpdfDocumentDigest::Differs,
                DocumentDigest::NotChecked(_) => TpdfDocumentDigest::NotChecked,
            };
            let mut through_c = TpdfDocumentDigest::Matches;
            assert_eq!(
                unsafe { tpdf_verdict_document_digest(verdicts, index, &mut through_c) },
                TpdfStatus::Ok
            );
            assert_eq!(through_c, digest, "document digest at {index}");

            let check = match &verdict.signature {
                SignatureCheck::Verified => TpdfSignatureCheck::Verified,
                SignatureCheck::Failed => TpdfSignatureCheck::Failed,
                SignatureCheck::NotChecked(_) => TpdfSignatureCheck::NotChecked,
            };
            let mut through_c = TpdfSignatureCheck::Verified;
            assert_eq!(
                unsafe { tpdf_verdict_signature_check(verdicts, index, &mut through_c) },
                TpdfStatus::Ok
            );
            assert_eq!(through_c, check, "signature check at {index}");

            let chain = match &verdict.chain {
                Chain::AnchoredTo { .. } => TpdfChain::AnchoredTo,
                Chain::SelfSigned { .. } => TpdfChain::SelfSigned,
                Chain::Incomplete { .. } => TpdfChain::Incomplete,
                Chain::Broken { .. } => TpdfChain::Broken,
                Chain::NoAnchors => TpdfChain::NoAnchors,
                Chain::NoSignerCertificate => TpdfChain::NoSignerCertificate,
                Chain::NotChecked(_) => TpdfChain::NotChecked,
            };
            let mut through_c = TpdfChain::NoAnchors;
            assert_eq!(
                unsafe { tpdf_verdict_chain(verdicts, index, &mut through_c) },
                TpdfStatus::Ok
            );
            assert_eq!(through_c, chain, "chain at {index}");

            assert_eq!(
                verdict_string(verdicts, index, tpdf_verdict_signer_subject),
                verdict.signer.as_ref().map(|s| s.subject.clone()),
                "signer subject at {index}"
            );
            assert_eq!(
                verdict_string(verdicts, index, tpdf_verdict_signer_issuer),
                verdict.signer.as_ref().map(|s| s.issuer.clone()),
                "signer issuer at {index}"
            );

            let (mut not_before, mut not_after) = (0i64, 0i64);
            let described = unsafe {
                tpdf_verdict_signer_validity(verdicts, index, &mut not_before, &mut not_after)
            };
            assert_eq!(
                described != 0,
                verdict.signer.is_some(),
                "signer presence at {index}"
            );
            if let Some(signer) = verdict.signer.as_ref() {
                assert_eq!((not_before, not_after), signer.validity);
            }

            assert_eq!(
                unsafe { tpdf_verdict_weakness_count(verdicts, index) } as usize,
                verdict.weaknesses.len(),
                "weakness count at {index}"
            );
            for (place, weakness) in verdict.weaknesses.iter().enumerate() {
                let place = u32::try_from(place).expect("a short list");
                let expected_weakness = match weakness {
                    Weakness::Sha1Digest => TpdfWeakness::Sha1Digest,
                    Weakness::Sha1Signature => TpdfWeakness::Sha1Signature,
                    Weakness::ShortRsaKey { .. } => TpdfWeakness::ShortRsaKey,
                    Weakness::CoversOnlyARevision => TpdfWeakness::CoversOnlyARevision,
                    Weakness::CoverageSuspicious => TpdfWeakness::CoverageSuspicious,
                    Weakness::OutsideValidity { .. } => TpdfWeakness::OutsideValidity,
                    Weakness::ShortDsaKey { .. } => TpdfWeakness::ShortDsaKey,
                };
                let mut through_c = TpdfWeakness::Sha1Digest;
                assert_eq!(
                    unsafe { tpdf_verdict_weakness(verdicts, index, place, &mut through_c) },
                    TpdfStatus::Ok
                );
                assert_eq!(through_c, expected_weakness, "weakness {place} at {index}");
            }
        }

        // And the shape the second signing produced, named rather than left to
        // whatever the loop happened to compare: the first signature now
        // covers only the revision it was made over, and the verdict says so.
        let first = expected
            .iter()
            .position(|s| s.field.as_deref() == Some("Signature1"))
            .expect("Signature1 is there");
        let first = u32::try_from(first).expect("two signatures");
        let mut coverage = TpdfCoverage::WholeFile;
        unsafe { tpdf_signature_coverage(signatures, first, &mut coverage) };
        assert_eq!(coverage, TpdfCoverage::Revision);
        assert_eq!(
            unsafe { tpdf_signature_covers_whole_file(signatures, first) },
            0
        );
        assert_eq!(unsafe { tpdf_verdict_weakness_count(verdicts, first) }, 1);
        let mut weakness = TpdfWeakness::Sha1Digest;
        unsafe { tpdf_verdict_weakness(verdicts, first, 0, &mut weakness) };
        assert_eq!(weakness, TpdfWeakness::CoversOnlyARevision);

        // No anchors were supplied, and the honest answer to "whose key is it"
        // is that nobody said what to trust. It reads `NoSignerCertificate`
        // here rather than `NoAnchors` because the stub signer's blob is not
        // CMS, so the walk never had a certificate to start from — which is
        // the facade's answer too, and the loop above already asserted it.
        assert_eq!(unsafe { tpdf_trust_anchors_count(anchors) }, 0);

        unsafe {
            tpdf_verdicts_free(verdicts);
            tpdf_trust_anchors_free(anchors);
            tpdf_signatures_free(signatures);
            tpdf_document_free(doc);
        }
    }

    /// The instant is a separate argument from the flag that says whether to
    /// use it, because `Option<i64>` has no C spelling. With the flag clear
    /// the instant is not read at all, so a caller that passes rubbish there
    /// gets the same verdicts as one that passes zero.
    #[test]
    fn the_validity_instant_is_read_only_when_the_flag_says_to() {
        let bytes = signed_twice();
        let doc = open_bytes(&bytes);
        let anchors = unsafe { tpdf_trust_anchors_new() };

        let mut ignored: *mut TpdfVerdicts = ptr::null_mut();
        assert_eq!(
            unsafe { tpdf_document_verify_signatures(doc, anchors, 0, i64::MIN, &mut ignored) },
            TpdfStatus::Ok
        );
        let mut zeroed: *mut TpdfVerdicts = ptr::null_mut();
        assert_eq!(
            unsafe { tpdf_document_verify_signatures(doc, anchors, 0, 0, &mut zeroed) },
            TpdfStatus::Ok
        );
        for index in 0..unsafe { tpdf_verdicts_count(ignored) } {
            assert_eq!(
                unsafe { tpdf_verdict_weakness_count(ignored, index) },
                unsafe { tpdf_verdict_weakness_count(zeroed, index) }
            );
        }

        // And with the flag set the facade is asked to judge, which for these
        // signatures changes nothing — there is no certificate to be outside
        // the validity of — but the call is the one a host makes.
        let mut judged: *mut TpdfVerdicts = ptr::null_mut();
        assert_eq!(
            unsafe { tpdf_document_verify_signatures(doc, anchors, 1, 1_700_000_000, &mut judged) },
            TpdfStatus::Ok
        );
        let facade = Document::open(bytes).expect("reopens");
        let expected = facade.verify_signatures(&TrustAnchors::new(), Some(1_700_000_000));
        assert_eq!(
            unsafe { tpdf_verdicts_count(judged) } as usize,
            expected.len()
        );
        for (position, verdict) in expected.iter().enumerate() {
            let index = u32::try_from(position).expect("two verdicts");
            assert_eq!(
                unsafe { tpdf_verdict_weakness_count(judged, index) } as usize,
                verdict.weaknesses.len()
            );
        }

        unsafe {
            tpdf_verdicts_free(ignored);
            tpdf_verdicts_free(zeroed);
            tpdf_verdicts_free(judged);
            tpdf_trust_anchors_free(anchors);
            tpdf_document_free(doc);
        }
    }

    /// The handle owns its own reading, so a host that frees the document and
    /// keeps the signatures still has them. Stated in the doc comment; asserted
    /// here, because a borrow would be a use-after-free rather than a wrong
    /// answer.
    #[test]
    fn signatures_outlive_the_document_they_came_from() {
        let bytes = signed_twice();
        let doc = open_bytes(&bytes);
        let mut signatures: *mut TpdfSignatures = ptr::null_mut();
        unsafe { tpdf_document_signatures(doc, &mut signatures) };
        unsafe { tpdf_document_free(doc) };

        assert_eq!(unsafe { tpdf_signatures_count(signatures) }, 2);
        assert_eq!(
            signature_string(signatures, 0, tpdf_signature_sub_filter).as_deref(),
            Some("adbe.pkcs7.detached")
        );
        unsafe { tpdf_signatures_free(signatures) };
    }

    // -- writing: the editor surface (gap 32 milestone 2) -------------------
    //
    // The claim every test below serves is one sentence: **the C ABI writes
    // the same bytes the facade does**. Not similar bytes and not a valid
    // document -- the same bytes, because anything less means the four
    // bindings are four writers and the parity suite is comparing them to each
    // other rather than to the engine.

    /// A null-terminated C string from a Rust one, kept alive by the caller.
    fn c(text: &str) -> CString {
        CString::new(text).expect("no interior nul in a test string")
    }

    /// The committed form fixture, opened through the C ABI.
    fn open_form() -> *mut TpdfDocument {
        open("form-fields.pdf")
    }

    /// An editor over it, through the C ABI.
    fn editor_over(doc: *mut TpdfDocument) -> *mut TpdfEditor {
        let mut editor: *mut TpdfEditor = ptr::null_mut();
        assert_eq!(
            unsafe { tpdf_document_editor(doc, &mut editor) },
            TpdfStatus::Ok
        );
        assert!(!editor.is_null());
        editor
    }

    /// Incremental save options, as both sides of every comparison use them.
    fn incremental_options() -> TpdfWriteOptions {
        let mut options = TpdfWriteOptions {
            mode: TpdfWriteMode::Rewrite as c_int,
            linearize: 0,
            version_major: 0,
            version_minor: 0,
            object_streams: 0,
            compress: 0,
            garbage_collect: 0,
            encryption: ptr::null(),
        };
        assert_eq!(
            unsafe { tpdf_write_options_init(&mut options) },
            TpdfStatus::Ok
        );
        options.mode = TpdfWriteMode::Incremental as c_int;
        options
    }

    /// A saved buffer's bytes, copied out and the handle freed.
    fn take_buffer(buffer: *mut TpdfBuffer) -> Vec<u8> {
        assert!(!buffer.is_null());
        let mut len = 0usize;
        let data = unsafe { tpdf_buffer_data(buffer, &mut len) };
        assert!(!data.is_null());
        assert_eq!(len, unsafe { tpdf_buffer_len(buffer) });
        let bytes = unsafe { std::slice::from_raw_parts(data, len) }.to_vec();
        unsafe { tpdf_buffer_free(buffer) };
        bytes
    }

    /// The fill-and-save script, driven entirely through the C ABI.
    ///
    /// Kept beside the facade-direct twin below so the two read as the same
    /// program written twice, which is what makes a byte difference between
    /// them a difference in the boundary rather than in the script.
    fn fill_and_save_through_the_abi() -> (Vec<u8>, Vec<String>) {
        let doc = open_form();
        let editor = editor_over(doc);
        // Freed here, before a single edit, because the editor holds its own
        // reference to the object store. If that were untrue the rest of this
        // function would be a use-after-free rather than a test.
        unsafe { tpdf_document_free(doc) };

        let mut report: *mut TpdfFillReport = ptr::null_mut();
        assert_eq!(
            unsafe {
                tpdf_editor_fill_field(
                    editor,
                    c("name").as_ptr(),
                    c("Ada Lovelace").as_ptr(),
                    &mut report,
                )
            },
            TpdfStatus::Ok,
            "a widget that cannot be drawn is not a failed fill"
        );

        let mut messages = Vec::new();
        for index in 0..unsafe { tpdf_fill_report_count(report) } {
            let mut text: *mut c_char = ptr::null_mut();
            assert_eq!(
                unsafe { tpdf_fill_report_message(report, index, &mut text) },
                TpdfStatus::Ok
            );
            messages.push(
                unsafe { CStr::from_ptr(text) }
                    .to_string_lossy()
                    .into_owned(),
            );
            unsafe { tpdf_string_free(text) };
        }
        unsafe { tpdf_fill_report_free(report) };

        // The control field, filled through the same call: its report must
        // come back empty, so this script exercises both legs rather than one.
        let mut clean: *mut TpdfFillReport = ptr::null_mut();
        assert_eq!(
            unsafe {
                tpdf_editor_fill_field(
                    editor,
                    c("notes").as_ptr(),
                    c("every surface writes this").as_ptr(),
                    &mut clean,
                )
            },
            TpdfStatus::Ok
        );
        assert_eq!(unsafe { tpdf_fill_report_count(clean) }, 0);
        unsafe { tpdf_fill_report_free(clean) };

        assert_eq!(
            unsafe { tpdf_editor_set_checkbox(editor, c("agree").as_ptr(), 1) },
            TpdfStatus::Ok
        );
        assert_eq!(
            unsafe { tpdf_editor_select_radio(editor, c("colour").as_ptr(), c("red").as_ptr()) },
            TpdfStatus::Ok
        );

        let options = incremental_options();
        let mut buffer: *mut TpdfBuffer = ptr::null_mut();
        assert_eq!(
            unsafe { tpdf_editor_save(editor, &options, &mut buffer) },
            TpdfStatus::Ok
        );
        let bytes = take_buffer(buffer);
        unsafe { tpdf_editor_free(editor) };
        rewritten(
            "the form fixture, filled and saved through the C ABI",
            fixture("form-fields.pdf"),
            &bytes,
        );
        (bytes, messages)
    }

    /// The same script against the facade, in Rust.
    fn fill_and_save_through_the_facade() -> (Vec<u8>, Vec<String>) {
        let document = Document::open(fixture("form-fields.pdf")).expect("the fixture opens");
        let mut editor = document.editor();
        let skipped = editor
            .fill_field("name", "Ada Lovelace")
            .expect("the value is taken");
        let messages = skipped.iter().map(ToString::to_string).collect();
        assert!(editor
            .fill_field("notes", "every surface writes this")
            .expect("the value is taken")
            .is_empty());
        assert!(editor.set_checkbox("agree", true));
        assert!(editor.select_radio("colour", "red"));
        let bytes = editor.save(&WriteOptions {
            mode: WriteMode::Incremental,
            ..WriteOptions::default()
        });
        rewritten(
            "the form fixture, filled and saved through the facade",
            fixture("form-fields.pdf"),
            &bytes,
        );
        (bytes, messages)
    }

    /// The milestone's own exit criterion, and the one the whole design rests
    /// on: **byte-equal**.
    #[test]
    fn filling_and_saving_through_the_abi_is_byte_equal_to_the_facade() {
        let (through_abi, abi_messages) = fill_and_save_through_the_abi();
        let (through_facade, facade_messages) = fill_and_save_through_the_facade();

        assert_eq!(
            through_abi.len(),
            through_facade.len(),
            "the two saves are not even the same length"
        );
        assert_eq!(
            through_abi, through_facade,
            "the C ABI wrote a different document than the facade did"
        );
        assert_eq!(
            abi_messages, facade_messages,
            "and it reported the skipped widget in the same words"
        );
        assert_eq!(
            abi_messages,
            vec!["7 0 R: no usable /Rect (12.5.2)".to_string()],
            "exactly one widget, named"
        );
    }

    /// 7.5.6: an incremental save appends. The original bytes must be a
    /// prefix, because that is what keeps a signature over them covering what
    /// it covered (12.8.1) -- and it is a property of *this boundary's* output
    /// rather than an inherited one, since the C ABI is what chose the mode.
    #[test]
    fn an_incremental_save_through_the_abi_keeps_the_original_as_a_prefix() {
        let original = fixture("form-fields.pdf");
        let (saved, _) = fill_and_save_through_the_abi();
        assert!(saved.len() > original.len());
        assert_eq!(&saved[..original.len()], &original[..]);

        // And the artefact is a document this engine reads back, at the
        // ladder's top rung: ruling 13 makes the check that the bytes are
        // right a first-party one, and this is that check on the C ABI's own
        // output, held as an update of the fixture it was opened over.
        rewritten(
            "the form fixture, updated through the C ABI",
            &original,
            saved,
        );
    }

    /// The fourth outcome, entry by entry: the widget's `ObjRef` and its
    /// defect, not only a sentence about them.
    #[test]
    fn the_fill_report_carries_the_widget_and_the_defect() {
        let doc = open_form();
        let editor = editor_over(doc);
        unsafe { tpdf_document_free(doc) };

        let mut report: *mut TpdfFillReport = ptr::null_mut();
        assert_eq!(
            unsafe {
                tpdf_editor_fill_field(editor, c("name").as_ptr(), c("Ada").as_ptr(), &mut report)
            },
            TpdfStatus::Ok
        );
        assert_eq!(unsafe { tpdf_fill_report_count(report) }, 1);

        let (mut number, mut generation) = (0u32, 0u16);
        assert_eq!(
            unsafe { tpdf_fill_report_widget(report, 0, &mut number, &mut generation) },
            TpdfStatus::Ok
        );
        assert_eq!((number, generation), (7, 0));

        let mut defect = TpdfWidgetDefect::RectMissing;
        assert_eq!(
            unsafe { tpdf_fill_report_defect(report, 0, &mut defect) },
            TpdfStatus::Ok
        );
        assert_eq!(defect, TpdfWidgetDefect::RectMissing);

        // Past the end is refused rather than answered.
        assert_eq!(
            unsafe { tpdf_fill_report_widget(report, 1, &mut number, &mut generation) },
            TpdfStatus::BadArgument
        );

        unsafe { tpdf_fill_report_free(report) };
        unsafe { tpdf_editor_free(editor) };
    }

    /// A field whose every widget can be drawn reports an **empty** report,
    /// which is a success rather than an absence of one.
    ///
    /// This is the control for
    /// [`the_fill_report_carries_the_widget_and_the_defect`]: without it, "the
    /// report was non-empty" cannot be told apart from "the report is always
    /// non-empty", which is what a binding that inverted the condition would
    /// look like from the outside.
    #[test]
    fn a_field_that_draws_cleanly_reports_an_empty_report() {
        let doc = open("form-fields.pdf");
        let editor = editor_over(doc);
        unsafe { tpdf_document_free(doc) };

        let mut report: *mut TpdfFillReport = ptr::null_mut();
        assert_eq!(
            unsafe {
                tpdf_editor_fill_field(
                    editor,
                    c("notes").as_ptr(),
                    c("all drawable").as_ptr(),
                    &mut report,
                )
            },
            TpdfStatus::Ok
        );
        assert!(!report.is_null(), "Ok always writes a report");
        assert_eq!(
            unsafe { tpdf_fill_report_count(report) },
            0,
            "and for an undamaged field it is empty"
        );
        unsafe { tpdf_fill_report_free(report) };
        assert_eq!(unsafe { tpdf_editor_is_dirty(editor) }, 1);

        unsafe { tpdf_editor_free(editor) };
    }

    /// A fill that is refused outright writes **no report at all**, because
    /// nothing was written and there is nothing to report about.
    #[test]
    fn a_refused_fill_writes_no_report_at_all() {
        let doc = open("form-fields.pdf");
        let editor = editor_over(doc);
        unsafe { tpdf_document_free(doc) };

        let mut report: *mut TpdfFillReport = ptr::null_mut();
        assert_eq!(
            unsafe {
                tpdf_editor_fill_field(
                    editor,
                    c("no-such-field").as_ptr(),
                    c("x").as_ptr(),
                    &mut report,
                )
            },
            TpdfStatus::NoSuchField
        );
        assert!(report.is_null());
        assert_eq!(unsafe { tpdf_editor_is_dirty(editor) }, 0);

        // And the report accessors tolerate the null they were just handed.
        assert_eq!(unsafe { tpdf_fill_report_count(report) }, 0);
        unsafe { tpdf_fill_report_free(report) };
        unsafe { tpdf_editor_free(editor) };
    }

    /// Every `FillError` variant reaches C as its own status, so a caller can
    /// tell "there is no such field" from "the field will not take that".
    #[test]
    fn each_fill_refusal_crosses_as_its_own_status() {
        let doc = open("form-fields.pdf");
        let editor = editor_over(doc);
        unsafe { tpdf_document_free(doc) };

        assert_eq!(
            unsafe {
                tpdf_editor_fill_field(editor, c("nope").as_ptr(), c("x").as_ptr(), ptr::null_mut())
            },
            TpdfStatus::NoSuchField
        );

        // /MaxLen is 32 on this field, so 40 characters is refused rather
        // than truncated -- truncation hides a data error inside a file that
        // then looks correctly filled.
        let long = "x".repeat(40);
        assert_eq!(
            unsafe {
                tpdf_editor_fill_field(
                    editor,
                    c("name").as_ptr(),
                    c(&long).as_ptr(),
                    ptr::null_mut(),
                )
            },
            TpdfStatus::ValueRefused
        );
        assert_eq!(
            unsafe { tpdf_editor_is_dirty(editor) },
            0,
            "and a refusal wrote nothing"
        );
        unsafe { tpdf_editor_free(editor) };
    }

    /// Checkpoint, edit, restore -- the round trip, through the boundary.
    #[test]
    fn a_checkpoint_round_trips_through_the_abi() {
        let doc = open("form-fields.pdf");
        let editor = editor_over(doc);
        unsafe { tpdf_document_free(doc) };

        let options = incremental_options();
        let original = fixture("form-fields.pdf");
        let save = || {
            let mut buffer: *mut TpdfBuffer = ptr::null_mut();
            assert_eq!(
                unsafe { tpdf_editor_save(editor, &options, &mut buffer) },
                TpdfStatus::Ok
            );
            let bytes = take_buffer(buffer);
            rewritten(
                "the form fixture, saved around a checkpoint",
                &original,
                &bytes,
            );
            bytes
        };

        assert_eq!(
            unsafe { tpdf_editor_set_checkbox(editor, c("agree").as_ptr(), 1) },
            TpdfStatus::Ok
        );
        let before = save();

        let mut mark: *mut TpdfCheckpoint = ptr::null_mut();
        assert_eq!(
            unsafe { tpdf_editor_checkpoint(editor, &mut mark) },
            TpdfStatus::Ok
        );
        assert!(!mark.is_null());

        assert_eq!(
            unsafe { tpdf_editor_select_radio(editor, c("colour").as_ptr(), c("blue").as_ptr()) },
            TpdfStatus::Ok
        );
        assert_ne!(save(), before, "the second edit changed the file");

        assert_eq!(unsafe { tpdf_editor_restore(editor, mark) }, TpdfStatus::Ok);
        assert_eq!(save(), before, "and the restore undid exactly it");

        // Idempotent, which is the property a host language's `finally` needs:
        // it may run after its own `catch` has already restored.
        for _ in 0..3 {
            assert_eq!(unsafe { tpdf_editor_restore(editor, mark) }, TpdfStatus::Ok);
            assert_eq!(save(), before);
        }

        // The checkpoint is borrowed, not consumed, so it is still the
        // caller's to free -- and freeing it commits nothing.
        unsafe { tpdf_checkpoint_free(mark) };
        assert_eq!(save(), before);
        unsafe { tpdf_editor_free(editor) };
    }

    /// The lifetime claim, made explicitly rather than relied on: the editor
    /// holds its own reference, so the document handle may go first.
    ///
    /// This is what lets the .NET `SafeHandle`s stay independent instead of
    /// needing a parent-child keep-alive, so it is worth a test of its own
    /// rather than being a side effect of the tests above.
    #[test]
    fn an_editor_outlives_the_document_it_came_from() {
        let doc = open("form-fields.pdf");
        let editor = editor_over(doc);
        unsafe { tpdf_document_free(doc) };

        assert_eq!(unsafe { tpdf_editor_page_count(editor) }, 1);
        assert_eq!(unsafe { tpdf_editor_field_count(editor) }, 4);

        let mut name: *mut c_char = ptr::null_mut();
        assert_eq!(
            unsafe { tpdf_editor_field_name(editor, 0, &mut name) },
            TpdfStatus::Ok
        );
        assert_eq!(
            unsafe { CStr::from_ptr(name) }.to_string_lossy(),
            "name",
            "the field list is readable after the document handle is gone"
        );
        unsafe { tpdf_string_free(name) };

        assert_eq!(
            unsafe { tpdf_editor_field_name(editor, 4, &mut name) },
            TpdfStatus::NoSuchField,
            "and an index past the end is named rather than guessed at"
        );
        unsafe { tpdf_editor_free(editor) };
    }

    /// The page operations, and what a refusal says.
    #[test]
    fn page_operations_cross_and_a_refusal_names_the_call() {
        let doc = open("simple-text.pdf");
        let editor = editor_over(doc);
        unsafe { tpdf_document_free(doc) };

        assert_eq!(unsafe { tpdf_editor_page_count(editor) }, 3);
        assert_eq!(
            unsafe { tpdf_editor_rotate_page(editor, 0, 90) },
            TpdfStatus::Ok
        );
        assert_eq!(
            unsafe { tpdf_editor_insert_page(editor, 3, 200.0, 100.0) },
            TpdfStatus::Ok
        );
        assert_eq!(
            unsafe { tpdf_editor_page_count(editor) },
            4,
            "the editor's own view of the page count moved with the edit"
        );
        assert_eq!(
            unsafe { tpdf_editor_move_page(editor, 3, 0) },
            TpdfStatus::Ok
        );
        assert_eq!(
            unsafe { tpdf_editor_delete_page(editor, 0) },
            TpdfStatus::Ok
        );
        assert_eq!(unsafe { tpdf_editor_page_count(editor) }, 3);
        assert_eq!(
            unsafe { tpdf_editor_set_crop_box(editor, 0, 10.0, 10.0, 100.0, 100.0) },
            TpdfStatus::Ok
        );

        // Refusals. The facade answers `bool`, so the status is the same for
        // each and the *message* is what tells them apart (ruling 10).
        assert_eq!(
            unsafe { tpdf_editor_delete_page(editor, 99) },
            TpdfStatus::EditRefused
        );
        let message = unsafe { CStr::from_ptr(tpdf_last_error_message()) }
            .to_string_lossy()
            .into_owned();
        assert_eq!(message, "delete_page refused: index 99");

        assert_eq!(
            unsafe { tpdf_editor_set_crop_box(editor, 0, 10.0, 10.0, 10.0, 100.0) },
            TpdfStatus::EditRefused,
            "a crop box of no area is refused rather than written"
        );
        assert!(unsafe { CStr::from_ptr(tpdf_last_error_message()) }
            .to_string_lossy()
            .starts_with("set_crop_box refused:"));

        assert_eq!(
            unsafe { tpdf_editor_insert_page(editor, 0, f64::NAN, 100.0) },
            TpdfStatus::EditRefused,
            "and a dimension that is not a number reaches no file"
        );

        unsafe { tpdf_editor_free(editor) };
    }

    /// `tpdf_write_options_init` is the facade's defaults and not a second
    /// opinion about them, which is what stops a C caller writing a different
    /// file than a Rust caller with the same intent.
    #[test]
    fn the_default_write_options_are_the_facades_own() {
        let mut options = TpdfWriteOptions {
            mode: TpdfWriteMode::Incremental as c_int,
            linearize: 1,
            version_major: 9,
            version_minor: 9,
            object_streams: 1,
            compress: 0,
            garbage_collect: 1,
            encryption: ptr::null(),
        };
        assert_eq!(
            unsafe { tpdf_write_options_init(&mut options) },
            TpdfStatus::Ok
        );

        let facade = WriteOptions::default();
        assert_eq!(options.mode, TpdfWriteMode::Rewrite as c_int);
        assert_eq!(options.linearize, c_int::from(facade.linearize));
        assert_eq!(options.version_major, u32::from(facade.version.0));
        assert_eq!(options.version_minor, u32::from(facade.version.1));
        assert_eq!(options.object_streams, c_int::from(facade.object_streams));
        assert_eq!(options.compress, c_int::from(facade.compress));
        assert_eq!(options.garbage_collect, c_int::from(facade.garbage_collect));
        assert!(options.encryption.is_null());

        // And a rewrite through the C ABI equals a rewrite through the facade
        // with those same defaults -- the pair of assertions above says the
        // struct matches, and this says the struct is what is used.
        let doc = open("simple-text.pdf");
        let editor = editor_over(doc);
        unsafe { tpdf_document_free(doc) };
        let mut buffer: *mut TpdfBuffer = ptr::null_mut();
        assert_eq!(
            unsafe { tpdf_editor_save(editor, &options, &mut buffer) },
            TpdfStatus::Ok
        );
        let through_abi = take_buffer(buffer);
        unsafe { tpdf_editor_free(editor) };
        rewritten(
            "simple-text.pdf, rewritten through the C ABI with its defaults",
            fixture("simple-text.pdf"),
            &through_abi,
        );

        let document = Document::open(fixture("simple-text.pdf")).expect("it opens");
        let through_facade = document.editor().save(&WriteOptions::default());
        rewritten(
            "simple-text.pdf, rewritten through the facade with its defaults",
            fixture("simple-text.pdf"),
            &through_facade,
        );
        assert_eq!(through_abi, through_facade);
    }

    /// Encryption crosses field for field, and the 48 entropy bytes are the
    /// caller's -- refused rather than invented when they are the wrong
    /// length, because a short buffer read to 48 would encrypt with whatever
    /// followed it in the caller's address space.
    #[test]
    fn encryption_crosses_and_a_wrong_entropy_length_is_refused() {
        let entropy: Vec<u8> = (0..TPDF_ENTROPY_LEN).map(|i| (i * 7) as u8).collect();
        let user = c("open-sesame");
        let owner = c("owner-secret");

        let doc = open("simple-text.pdf");
        let editor = editor_over(doc);
        unsafe { tpdf_document_free(doc) };

        let mut options = incremental_options();
        options.mode = TpdfWriteMode::Rewrite as c_int;

        // Short entropy first: the refusal must come before anything is
        // written.
        let short = TpdfEncryption {
            user_password: user.as_ptr(),
            owner_password: owner.as_ptr(),
            permissions: -1,
            entropy: entropy.as_ptr(),
            entropy_len: TPDF_ENTROPY_LEN - 1,
        };
        options.encryption = &short;
        let mut buffer: *mut TpdfBuffer = ptr::null_mut();
        assert_eq!(
            unsafe { tpdf_editor_save(editor, &options, &mut buffer) },
            TpdfStatus::BadArgument
        );
        assert!(buffer.is_null(), "and nothing was allocated for it");

        let good = TpdfEncryption {
            user_password: user.as_ptr(),
            owner_password: owner.as_ptr(),
            permissions: -1,
            entropy: entropy.as_ptr(),
            entropy_len: TPDF_ENTROPY_LEN,
        };
        options.encryption = &good;
        assert_eq!(
            unsafe { tpdf_editor_save(editor, &options, &mut buffer) },
            TpdfStatus::Ok
        );
        let through_abi = take_buffer(buffer);
        unsafe { tpdf_editor_free(editor) };
        rewritten(
            "simple-text.pdf, encrypted through the C ABI",
            fixture("simple-text.pdf"),
            Locked {
                bytes: through_abi.clone(),
                key: Key::Password("open-sesame"),
            },
        );

        let mut fixed = [0u8; TPDF_ENTROPY_LEN];
        fixed.copy_from_slice(&entropy);
        let document = Document::open(fixture("simple-text.pdf")).expect("it opens");
        let through_facade = document.editor().save(&WriteOptions {
            encryption: Some(Encryption {
                user_password: "open-sesame".to_string(),
                owner_password: "owner-secret".to_string(),
                permissions: -1,
                entropy: fixed,
            }),
            ..WriteOptions::default()
        });
        assert_eq!(
            through_abi, through_facade,
            "fixed entropy is the one input that would otherwise vary, so with \
             it pinned the two sides are byte-identical"
        );

        let reopened = Document::open(through_abi).expect("the encrypted output opens");
        assert!(reopened.is_encrypted());
    }

    /// An owner password left null — "none", as the struct documents it — is
    /// the user's too, so the file opens with the user password and not with
    /// the empty one. Before the facade took Algorithm 3 step (a)'s rule, the
    /// plainest call through this door wrote a file anybody opened with every
    /// permission.
    #[test]
    fn an_owner_password_left_null_is_the_users() {
        let entropy: Vec<u8> = (0..TPDF_ENTROPY_LEN).map(|i| (i * 5) as u8).collect();
        let user = c("open-sesame");
        let doc = open("simple-text.pdf");
        let editor = editor_over(doc);
        unsafe { tpdf_document_free(doc) };

        let mut options = incremental_options();
        options.mode = TpdfWriteMode::Rewrite as c_int;
        let encryption = TpdfEncryption {
            user_password: user.as_ptr(),
            owner_password: ptr::null(),
            permissions: -2056,
            entropy: entropy.as_ptr(),
            entropy_len: TPDF_ENTROPY_LEN,
        };
        options.encryption = &encryption;
        let mut buffer: *mut TpdfBuffer = ptr::null_mut();
        assert_eq!(
            unsafe { tpdf_editor_save(editor, &options, &mut buffer) },
            TpdfStatus::Ok
        );
        let bytes = take_buffer(buffer);
        unsafe { tpdf_editor_free(editor) };
        rewritten(
            "simple-text.pdf, encrypted with no owner password",
            fixture("simple-text.pdf"),
            Locked {
                bytes: bytes.clone(),
                key: Key::Password("open-sesame"),
            },
        );

        let locked = Document::open(bytes.clone()).expect("it opens");
        assert!(locked.authenticate("").is_err(), "the empty password fails");
        let locked = Document::open(bytes).expect("it opens");
        assert_eq!(locked.authenticate("open-sesame"), Ok(AuthLevel::Owner));
    }

    /// Null handles are refused rather than dereferenced, and every new free
    /// accepts null. The read surface has this test; the write surface needs
    /// its own, because none of these functions existed when that one was
    /// written.
    #[test]
    fn null_handles_across_the_write_surface_are_refused() {
        let name = c("name");
        let value = c("Ada");

        assert_eq!(
            unsafe { tpdf_document_editor(ptr::null(), ptr::null_mut()) },
            TpdfStatus::BadArgument
        );
        assert_eq!(unsafe { tpdf_editor_is_dirty(ptr::null()) }, 0);
        assert_eq!(unsafe { tpdf_editor_page_count(ptr::null()) }, 0);
        assert_eq!(unsafe { tpdf_editor_field_count(ptr::null()) }, 0);
        assert_eq!(
            unsafe { tpdf_editor_delete_page(ptr::null_mut(), 0) },
            TpdfStatus::BadArgument
        );
        assert_eq!(
            unsafe { tpdf_editor_move_page(ptr::null_mut(), 0, 1) },
            TpdfStatus::BadArgument
        );
        assert_eq!(
            unsafe { tpdf_editor_rotate_page(ptr::null_mut(), 0, 90) },
            TpdfStatus::BadArgument
        );
        assert_eq!(
            unsafe { tpdf_editor_insert_page(ptr::null_mut(), 0, 10.0, 10.0) },
            TpdfStatus::BadArgument
        );
        assert_eq!(
            unsafe { tpdf_editor_set_crop_box(ptr::null_mut(), 0, 0.0, 0.0, 1.0, 1.0) },
            TpdfStatus::BadArgument
        );
        assert_eq!(
            unsafe { tpdf_editor_append_content(ptr::null_mut(), 0, ptr::null(), 0) },
            TpdfStatus::BadArgument
        );
        assert_eq!(
            unsafe {
                tpdf_editor_fill_field(
                    ptr::null_mut(),
                    name.as_ptr(),
                    value.as_ptr(),
                    ptr::null_mut(),
                )
            },
            TpdfStatus::BadArgument
        );
        assert_eq!(
            unsafe { tpdf_editor_set_checkbox(ptr::null_mut(), name.as_ptr(), 1) },
            TpdfStatus::BadArgument
        );
        assert_eq!(
            unsafe { tpdf_editor_select_radio(ptr::null_mut(), name.as_ptr(), value.as_ptr()) },
            TpdfStatus::BadArgument
        );
        assert_eq!(
            unsafe { tpdf_editor_checkpoint(ptr::null(), ptr::null_mut()) },
            TpdfStatus::BadArgument
        );
        assert_eq!(
            unsafe { tpdf_editor_restore(ptr::null_mut(), ptr::null()) },
            TpdfStatus::BadArgument
        );
        assert_eq!(
            unsafe { tpdf_editor_save(ptr::null(), ptr::null(), ptr::null_mut()) },
            TpdfStatus::BadArgument
        );
        assert_eq!(
            unsafe { tpdf_write_options_init(ptr::null_mut()) },
            TpdfStatus::BadArgument
        );
        assert!(unsafe { tpdf_buffer_data(ptr::null(), ptr::null_mut()) }.is_null());
        assert_eq!(unsafe { tpdf_buffer_len(ptr::null()) }, 0);
        assert_eq!(unsafe { tpdf_fill_report_count(ptr::null()) }, 0);
        assert_eq!(
            unsafe { tpdf_fill_report_message(ptr::null(), 0, ptr::null_mut()) },
            TpdfStatus::BadArgument
        );
        assert_eq!(
            unsafe { tpdf_fill_report_widget(ptr::null(), 0, ptr::null_mut(), ptr::null_mut()) },
            TpdfStatus::BadArgument
        );
        assert_eq!(
            unsafe { tpdf_fill_report_defect(ptr::null(), 0, ptr::null_mut()) },
            TpdfStatus::BadArgument
        );

        // A non-UTF-8 name is refused too, rather than lossily converted into
        // a name the caller did not ask for.
        let doc = open("form-fields.pdf");
        let editor = editor_over(doc);
        unsafe { tpdf_document_free(doc) };
        let invalid: [c_char; 3] = [-1i8 as c_char, -2i8 as c_char, 0];
        assert_eq!(
            unsafe {
                tpdf_editor_fill_field(editor, invalid.as_ptr(), value.as_ptr(), ptr::null_mut())
            },
            TpdfStatus::BadArgument
        );
        unsafe { tpdf_editor_free(editor) };

        // Every new free takes null and does nothing.
        unsafe { tpdf_editor_free(ptr::null_mut()) };
        unsafe { tpdf_checkpoint_free(ptr::null_mut()) };
        unsafe { tpdf_buffer_free(ptr::null_mut()) };
        unsafe { tpdf_fill_report_free(ptr::null_mut()) };
    }

    // -- writing: the builder surface (gap 32 milestone 3) ------------------

    /// The image the build-a-document script draws: eight by eight grey,
    /// generated from a formula so that four languages can produce the same 64
    /// bytes without a fixture file between them.
    ///
    /// That is not a convenience. A parity suite whose four surfaces read the
    /// same image *file* proves they can read a file; one whose four surfaces
    /// compute the same bytes proves the bytes are the same, which is what the
    /// hash is about.
    fn parity_image() -> Vec<u8> {
        (0..64u32).map(|i| ((i * 7) % 256) as u8).collect()
    }

    /// The build-a-document script, driven entirely through the C ABI.
    fn build_through_the_abi() -> Vec<u8> {
        let samples = parity_image();
        let mut builder: *mut TpdfBuilder = ptr::null_mut();
        assert_eq!(unsafe { tpdf_builder_new(&mut builder) }, TpdfStatus::Ok);

        let font = b"F1";
        let helvetica = b"Helvetica";
        assert_eq!(
            unsafe {
                tpdf_builder_add_base_font(
                    builder,
                    font.as_ptr(),
                    font.len(),
                    helvetica.as_ptr(),
                    helvetica.len(),
                )
            },
            TpdfStatus::Ok
        );

        let resource = b"Im1";
        let image = TpdfImage {
            kind: TpdfImageKind::Gray8 as c_int,
            width: 8,
            height: 8,
            data: samples.as_ptr(),
            data_len: samples.len(),
        };
        assert_eq!(
            unsafe { tpdf_builder_add_image(builder, resource.as_ptr(), resource.len(), &image) },
            TpdfStatus::Ok
        );

        let mut one: *mut TpdfPageBuilder = ptr::null_mut();
        assert_eq!(
            unsafe { tpdf_builder_begin_page(builder, 200.0, 200.0, &mut one) },
            TpdfStatus::Ok
        );
        assert_eq!(
            unsafe {
                tpdf_page_builder_text(
                    one,
                    font.as_ptr(),
                    font.len(),
                    14.0,
                    20.0,
                    170.0,
                    c("Page one").as_ptr(),
                )
            },
            TpdfStatus::Ok
        );
        assert_eq!(
            unsafe { tpdf_page_builder_fill_rect(one, 20.0, 40.0, 60.0, 60.0, 0.25) },
            TpdfStatus::Ok
        );
        assert_eq!(
            unsafe {
                tpdf_page_builder_image(
                    one,
                    resource.as_ptr(),
                    resource.len(),
                    100.0,
                    40.0,
                    60.0,
                    60.0,
                )
            },
            TpdfStatus::Ok
        );
        assert_eq!(
            unsafe { tpdf_builder_push_page(builder, one) },
            TpdfStatus::Ok
        );
        unsafe { tpdf_page_builder_free(one) };

        let mut two: *mut TpdfPageBuilder = ptr::null_mut();
        assert_eq!(
            unsafe { tpdf_builder_begin_page(builder, 200.0, 200.0, &mut two) },
            TpdfStatus::Ok
        );
        assert_eq!(
            unsafe {
                tpdf_page_builder_text(
                    two,
                    font.as_ptr(),
                    font.len(),
                    14.0,
                    20.0,
                    170.0,
                    c("Page two").as_ptr(),
                )
            },
            TpdfStatus::Ok
        );
        assert_eq!(
            unsafe { tpdf_builder_push_page(builder, two) },
            TpdfStatus::Ok
        );
        unsafe { tpdf_page_builder_free(two) };

        let title = b"Title";
        assert_eq!(
            unsafe {
                tpdf_builder_set_info(
                    builder,
                    title.as_ptr(),
                    title.len(),
                    c("tinker-pdf write parity").as_ptr(),
                )
            },
            TpdfStatus::Ok
        );

        let mut fit = TpdfDestination {
            kind: TpdfDestKind::Fit as c_int,
            left: 0.0,
            bottom: 0.0,
            right: 0.0,
            top: 0.0,
            zoom: 0.0,
        };
        assert_eq!(
            unsafe { tpdf_destination_init_fit(&mut fit) },
            TpdfStatus::Ok
        );

        let mut entries: Vec<*mut TpdfOutlineEntry> = Vec::new();
        for (index, label) in [(0u32, "Page one"), (1, "Page two")] {
            let mut entry: *mut TpdfOutlineEntry = ptr::null_mut();
            assert_eq!(
                unsafe { tpdf_outline_entry_new(c(label).as_ptr(), &mut entry) },
                TpdfStatus::Ok
            );
            let target = TpdfTarget {
                kind: TpdfTargetKind::Page as c_int,
                page_index: index,
                view: fit,
                uri: ptr::null(),
            };
            assert_eq!(
                unsafe { tpdf_outline_entry_set_target(entry, &target) },
                TpdfStatus::Ok
            );
            entries.push(entry);
        }
        assert_eq!(
            unsafe { tpdf_builder_set_outline(builder, entries.as_ptr(), entries.len()) },
            TpdfStatus::Ok
        );
        for entry in entries {
            unsafe { tpdf_outline_entry_free(entry) };
        }

        let mut buffer: *mut TpdfBuffer = ptr::null_mut();
        assert_eq!(
            unsafe { tpdf_builder_finish(builder, &mut buffer) },
            TpdfStatus::Ok
        );
        let bytes = take_buffer(buffer);
        unsafe { tpdf_builder_free(builder) };
        authored("the build script, through the C ABI", &bytes);
        bytes
    }

    /// The same script against the facade, in Rust.
    fn build_through_the_facade() -> Vec<u8> {
        let samples = parity_image();
        let mut builder = tinker_pdf::DocumentBuilder::new();
        builder.add_base_font(b"F1", b"Helvetica");
        assert!(builder.add_image(
            b"Im1",
            &ImageData::Gray8 {
                width: 8,
                height: 8,
                data: &samples,
            }
        ));

        let mut one = builder.begin_page(200.0, 200.0);
        one.text(b"F1", 14.0, 20.0, 170.0, "Page one");
        one.fill_rect(20.0, 40.0, 60.0, 60.0, 0.25);
        one.image(b"Im1", 100.0, 40.0, 60.0, 60.0);
        builder.push_page(one);

        let mut two = builder.begin_page(200.0, 200.0);
        two.text(b"F1", 14.0, 20.0, 170.0, "Page two");
        builder.push_page(two);

        builder.set_info(b"Title", "tinker-pdf write parity");
        assert!(builder.set_outline(
            [(0u32, "Page one"), (1, "Page two")]
                .into_iter()
                .map(|(index, title)| OutlineEntry {
                    title: title.to_string(),
                    target: Some(Target::Page {
                        index,
                        view: DestKind::Fit,
                    }),
                    open: false,
                    children: Vec::new(),
                    ..OutlineEntry::default()
                })
                .collect()
        ));
        let bytes = builder.finish();
        authored("the build script, through the facade", &bytes);
        bytes
    }

    /// The milestone's own exit criterion: **byte-equal**.
    #[test]
    fn building_a_document_through_the_abi_is_byte_equal_to_the_facade() {
        let through_abi = build_through_the_abi();
        let through_facade = build_through_the_facade();
        assert_eq!(
            through_abi.len(),
            through_facade.len(),
            "the two documents are not even the same length"
        );
        assert_eq!(through_abi, through_facade);

        // And it is a document rather than merely a matching pile of bytes.
        // Ruling 13: the check that the output is right is this engine's own.
        let document = authored("the build script's document", through_abi);
        assert_eq!(document.page_count(), 2);
    }

    /// A consuming call takes the value and leaves the handle, so free stays
    /// symmetric -- and a second call says which call spent it.
    #[test]
    fn a_spent_builder_refuses_and_names_the_call_that_spent_it() {
        let mut builder: *mut TpdfBuilder = ptr::null_mut();
        assert_eq!(unsafe { tpdf_builder_new(&mut builder) }, TpdfStatus::Ok);
        let font = b"F1";
        let helvetica = b"Helvetica";
        assert_eq!(
            unsafe {
                tpdf_builder_add_base_font(
                    builder,
                    font.as_ptr(),
                    font.len(),
                    helvetica.as_ptr(),
                    helvetica.len(),
                )
            },
            TpdfStatus::Ok
        );

        let mut first: *mut TpdfBuffer = ptr::null_mut();
        assert_eq!(
            unsafe { tpdf_builder_finish(builder, &mut first) },
            TpdfStatus::Ok
        );
        assert!(!first.is_null());
        authored("a builder's first finish", take_buffer(first));

        // The second finish is refused rather than producing a second
        // document or freeing the first one again.
        let mut second: *mut TpdfBuffer = ptr::null_mut();
        assert_eq!(
            unsafe { tpdf_builder_finish(builder, &mut second) },
            TpdfStatus::SpentHandle
        );
        assert!(second.is_null(), "and nothing was written to the out slot");
        assert_eq!(
            unsafe { CStr::from_ptr(tpdf_last_error_message()) }.to_string_lossy(),
            "tpdf_builder_finish: this handle was already consumed by \
             tpdf_builder_finish"
        );

        // Every other call on the spent handle refuses the same way, naming
        // the call that spent it rather than the call that failed.
        assert_eq!(
            unsafe {
                tpdf_builder_add_base_font(
                    builder,
                    font.as_ptr(),
                    font.len(),
                    helvetica.as_ptr(),
                    helvetica.len(),
                )
            },
            TpdfStatus::SpentHandle
        );
        assert_eq!(
            unsafe { CStr::from_ptr(tpdf_last_error_message()) }.to_string_lossy(),
            "add_base_font: this handle was consumed by tpdf_builder_finish"
        );

        let mut page: *mut TpdfPageBuilder = ptr::null_mut();
        assert_eq!(
            unsafe { tpdf_builder_begin_page(builder, 10.0, 10.0, &mut page) },
            TpdfStatus::SpentHandle
        );
        assert!(page.is_null());

        // And free is still required, still safe, and still the caller's job.
        unsafe { tpdf_builder_free(builder) };
    }

    /// Pushing a page twice is refused rather than duplicating it.
    #[test]
    fn a_spent_page_refuses_a_second_push() {
        let mut builder: *mut TpdfBuilder = ptr::null_mut();
        assert_eq!(unsafe { tpdf_builder_new(&mut builder) }, TpdfStatus::Ok);
        let font = b"F1";
        let helvetica = b"Helvetica";
        unsafe {
            tpdf_builder_add_base_font(
                builder,
                font.as_ptr(),
                font.len(),
                helvetica.as_ptr(),
                helvetica.len(),
            )
        };

        let mut page: *mut TpdfPageBuilder = ptr::null_mut();
        assert_eq!(
            unsafe { tpdf_builder_begin_page(builder, 100.0, 100.0, &mut page) },
            TpdfStatus::Ok
        );
        assert_eq!(
            unsafe { tpdf_page_builder_fill_rect(page, 0.0, 0.0, 10.0, 10.0, 0.5) },
            TpdfStatus::Ok
        );
        assert_eq!(
            unsafe { tpdf_builder_push_page(builder, page) },
            TpdfStatus::Ok
        );
        assert_eq!(
            unsafe { tpdf_builder_push_page(builder, page) },
            TpdfStatus::SpentHandle
        );
        assert_eq!(
            unsafe { CStr::from_ptr(tpdf_last_error_message()) }.to_string_lossy(),
            "tpdf_builder_push_page: this handle was already consumed by \
             tpdf_builder_push_page"
        );
        // Drawing on a pushed page is refused too: the drawing is in the
        // document now, and a call that appeared to work would silently write
        // into nothing.
        assert_eq!(
            unsafe { tpdf_page_builder_fill_rect(page, 0.0, 0.0, 1.0, 1.0, 0.0) },
            TpdfStatus::SpentHandle
        );

        let mut buffer: *mut TpdfBuffer = ptr::null_mut();
        assert_eq!(
            unsafe { tpdf_builder_finish(builder, &mut buffer) },
            TpdfStatus::Ok
        );
        let bytes = take_buffer(buffer);
        unsafe { tpdf_page_builder_free(page) };
        unsafe { tpdf_builder_free(builder) };

        let document = authored("a page pushed twice", bytes);
        assert_eq!(document.page_count(), 1, "one page, not two");
    }

    /// A page begun and never pushed leaves no trace, so abandoning a handle
    /// is safe rather than merely non-fatal.
    #[test]
    fn a_page_that_is_never_pushed_leaves_no_trace_through_the_abi() {
        let build = |abandon: bool| {
            let mut builder: *mut TpdfBuilder = ptr::null_mut();
            assert_eq!(unsafe { tpdf_builder_new(&mut builder) }, TpdfStatus::Ok);
            let font = b"F1";
            let helvetica = b"Helvetica";
            unsafe {
                tpdf_builder_add_base_font(
                    builder,
                    font.as_ptr(),
                    font.len(),
                    helvetica.as_ptr(),
                    helvetica.len(),
                )
            };

            let mut kept: *mut TpdfPageBuilder = ptr::null_mut();
            unsafe { tpdf_builder_begin_page(builder, 100.0, 100.0, &mut kept) };
            unsafe {
                tpdf_page_builder_text(
                    kept,
                    font.as_ptr(),
                    font.len(),
                    12.0,
                    10.0,
                    50.0,
                    c("kept").as_ptr(),
                )
            };
            unsafe { tpdf_builder_push_page(builder, kept) };
            unsafe { tpdf_page_builder_free(kept) };

            if abandon {
                let mut lost: *mut TpdfPageBuilder = ptr::null_mut();
                unsafe { tpdf_builder_begin_page(builder, 400.0, 400.0, &mut lost) };
                unsafe {
                    tpdf_page_builder_text(
                        lost,
                        font.as_ptr(),
                        font.len(),
                        12.0,
                        10.0,
                        50.0,
                        c("abandoned").as_ptr(),
                    )
                };
                unsafe { tpdf_page_builder_free(lost) };
            }

            let mut buffer: *mut TpdfBuffer = ptr::null_mut();
            assert_eq!(
                unsafe { tpdf_builder_finish(builder, &mut buffer) },
                TpdfStatus::Ok
            );
            let bytes = take_buffer(buffer);
            unsafe { tpdf_builder_free(builder) };
            authored("a page kept, and one abandoned or not begun", &bytes);
            bytes
        };

        let with = build(true);
        let without = build(false);
        assert_eq!(with, without, "byte for byte, as if it had never begun");
        assert!(!String::from_utf8_lossy(&with).contains("abandoned"));
    }

    /// An outline entry is consumed by whichever call takes it into a tree,
    /// and the nesting the facade allows is the nesting that crosses.
    #[test]
    fn outline_entries_nest_and_are_consumed_once() {
        let mut builder: *mut TpdfBuilder = ptr::null_mut();
        assert_eq!(unsafe { tpdf_builder_new(&mut builder) }, TpdfStatus::Ok);
        let font = b"F1";
        let helvetica = b"Helvetica";
        unsafe {
            tpdf_builder_add_base_font(
                builder,
                font.as_ptr(),
                font.len(),
                helvetica.as_ptr(),
                helvetica.len(),
            )
        };
        let mut page: *mut TpdfPageBuilder = ptr::null_mut();
        unsafe { tpdf_builder_begin_page(builder, 100.0, 100.0, &mut page) };
        unsafe { tpdf_builder_push_page(builder, page) };
        unsafe { tpdf_page_builder_free(page) };

        let new = |title: &str| {
            let mut entry: *mut TpdfOutlineEntry = ptr::null_mut();
            assert_eq!(
                unsafe { tpdf_outline_entry_new(c(title).as_ptr(), &mut entry) },
                TpdfStatus::Ok
            );
            entry
        };

        let parent = new("Part one");
        let child = new("Chapter one");
        assert_eq!(
            unsafe { tpdf_outline_entry_set_open(parent, 1) },
            TpdfStatus::Ok
        );
        assert_eq!(
            unsafe { tpdf_outline_entry_add_child(parent, child) },
            TpdfStatus::Ok
        );
        // Adding it again is refused rather than making two of it.
        assert_eq!(
            unsafe { tpdf_outline_entry_add_child(parent, child) },
            TpdfStatus::SpentHandle
        );
        // And an entry cannot be its own child, which would otherwise be a
        // take from a handle that is being borrowed.
        assert_eq!(
            unsafe { tpdf_outline_entry_add_child(parent, parent) },
            TpdfStatus::BadArgument
        );

        let tops = [parent];
        assert_eq!(
            unsafe { tpdf_builder_set_outline(builder, tops.as_ptr(), tops.len()) },
            TpdfStatus::Ok
        );
        unsafe { tpdf_outline_entry_free(parent) };
        unsafe { tpdf_outline_entry_free(child) };

        let mut buffer: *mut TpdfBuffer = ptr::null_mut();
        assert_eq!(
            unsafe { tpdf_builder_finish(builder, &mut buffer) },
            TpdfStatus::Ok
        );
        let bytes = take_buffer(buffer);
        unsafe { tpdf_builder_free(builder) };
        authored("a page and a nested outline", &bytes);

        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("(Part one)"), "the parent is in the outline");
        assert!(text.contains("(Chapter one)"), "and so is the child");
    }

    /// All eight destination kinds cross, and NaN is `null` -- 12.3.2.2's
    /// "retain the current value" -- rather than a coordinate.
    #[test]
    fn every_destination_kind_crosses_and_nan_means_null() {
        let each = [
            (TpdfDestKind::Xyz, 0),
            (TpdfDestKind::Fit, 1),
            (TpdfDestKind::FitH, 2),
            (TpdfDestKind::FitV, 3),
            (TpdfDestKind::FitR, 4),
            (TpdfDestKind::FitB, 5),
            (TpdfDestKind::FitBH, 6),
            (TpdfDestKind::FitBV, 7),
        ];
        for (kind, number) in each {
            assert_eq!(kind as i32, number, "{kind:?}");
        }

        let with = |kind, left: f64, top: f64, zoom: f64| {
            TpdfDestination {
                kind,
                left,
                bottom: 1.0,
                right: 2.0,
                top,
                zoom,
            }
            .to_facade()
            .expect("every kind here is one TpdfDestKind declares")
        };

        assert_eq!(
            with(TpdfDestKind::Xyz as c_int, 10.0, 20.0, f64::NAN),
            DestKind::Xyz {
                left: Some(10.0),
                top: Some(20.0),
                zoom: None,
            },
            "a NaN zoom is /XYZ's null, which is not the same as a zoom of 0"
        );
        assert_eq!(
            with(TpdfDestKind::Xyz as c_int, f64::NAN, f64::NAN, f64::NAN),
            DestKind::Xyz {
                left: None,
                top: None,
                zoom: None,
            }
        );
        assert_eq!(
            with(TpdfDestKind::Fit as c_int, f64::NAN, f64::NAN, f64::NAN),
            DestKind::Fit
        );
        assert_eq!(
            with(TpdfDestKind::FitH as c_int, f64::NAN, 5.0, f64::NAN),
            DestKind::FitH { top: Some(5.0) }
        );
        assert_eq!(
            with(TpdfDestKind::FitV as c_int, 5.0, f64::NAN, f64::NAN),
            DestKind::FitV { left: Some(5.0) }
        );
        assert_eq!(
            with(TpdfDestKind::FitR as c_int, 3.0, 4.0, f64::NAN),
            DestKind::FitR {
                left: 3.0,
                bottom: 1.0,
                right: 2.0,
                top: 4.0,
            }
        );
        assert_eq!(
            with(TpdfDestKind::FitB as c_int, f64::NAN, f64::NAN, f64::NAN),
            DestKind::FitB
        );
        assert_eq!(
            with(TpdfDestKind::FitBH as c_int, f64::NAN, 7.0, f64::NAN),
            DestKind::FitBH { top: Some(7.0) }
        );
        assert_eq!(
            with(TpdfDestKind::FitBV as c_int, 7.0, f64::NAN, f64::NAN),
            DestKind::FitBV { left: Some(7.0) }
        );

        // And the initialiser is /Fit rather than a zeroed struct, which would
        // be /XYZ 0 0 0 -- a different destination that merely looks default.
        let mut fit = TpdfDestination {
            kind: TpdfDestKind::Xyz as c_int,
            left: 0.0,
            bottom: 0.0,
            right: 0.0,
            top: 0.0,
            zoom: 0.0,
        };
        assert_eq!(
            unsafe { tpdf_destination_init_fit(&mut fit) },
            TpdfStatus::Ok
        );
        assert_eq!(fit.to_facade(), Ok(DestKind::Fit));
    }

    /// Null handles across the builder surface, and every new free taking
    /// null.
    #[test]
    fn null_handles_across_the_builder_surface_are_refused() {
        let name = b"F1";
        let target = TpdfTarget {
            kind: TpdfTargetKind::Page as c_int,
            page_index: 0,
            view: TpdfDestination {
                kind: TpdfDestKind::Fit as c_int,
                left: f64::NAN,
                bottom: f64::NAN,
                right: f64::NAN,
                top: f64::NAN,
                zoom: f64::NAN,
            },
            uri: ptr::null(),
        };
        let image = TpdfImage {
            kind: TpdfImageKind::Gray8 as c_int,
            width: 1,
            height: 1,
            data: ptr::null(),
            data_len: 1,
        };

        assert_eq!(
            unsafe { tpdf_builder_new(ptr::null_mut()) },
            TpdfStatus::BadArgument
        );
        assert_eq!(
            unsafe {
                tpdf_builder_add_base_font(
                    ptr::null_mut(),
                    name.as_ptr(),
                    name.len(),
                    name.as_ptr(),
                    name.len(),
                )
            },
            TpdfStatus::BadArgument
        );
        assert_eq!(
            unsafe {
                tpdf_builder_add_embedded_font(
                    ptr::null_mut(),
                    name.as_ptr(),
                    name.len(),
                    name.as_ptr(),
                    name.len(),
                    name.as_ptr(),
                    name.len(),
                )
            },
            TpdfStatus::BadArgument
        );
        assert_eq!(
            unsafe { tpdf_builder_set_subset_fonts(ptr::null_mut(), 1) },
            TpdfStatus::BadArgument
        );
        assert_eq!(
            unsafe { tpdf_builder_add_image(ptr::null_mut(), name.as_ptr(), name.len(), &image) },
            TpdfStatus::BadArgument
        );
        assert_eq!(
            unsafe {
                tpdf_builder_set_info(ptr::null_mut(), name.as_ptr(), name.len(), ptr::null())
            },
            TpdfStatus::BadArgument
        );
        assert_eq!(
            unsafe { tpdf_builder_begin_page(ptr::null_mut(), 1.0, 1.0, ptr::null_mut()) },
            TpdfStatus::BadArgument
        );
        assert_eq!(
            unsafe { tpdf_builder_push_page(ptr::null_mut(), ptr::null_mut()) },
            TpdfStatus::BadArgument
        );
        assert_eq!(
            unsafe { tpdf_builder_set_outline(ptr::null_mut(), ptr::null(), 0) },
            TpdfStatus::BadArgument
        );
        assert_eq!(
            unsafe { tpdf_builder_finish(ptr::null_mut(), ptr::null_mut()) },
            TpdfStatus::BadArgument
        );
        assert_eq!(
            unsafe {
                tpdf_page_builder_text(
                    ptr::null_mut(),
                    name.as_ptr(),
                    name.len(),
                    1.0,
                    0.0,
                    0.0,
                    ptr::null(),
                )
            },
            TpdfStatus::BadArgument
        );
        assert_eq!(
            unsafe { tpdf_page_builder_fill_rect(ptr::null_mut(), 0.0, 0.0, 1.0, 1.0, 0.5) },
            TpdfStatus::BadArgument
        );
        assert_eq!(
            unsafe {
                tpdf_page_builder_image(
                    ptr::null_mut(),
                    name.as_ptr(),
                    name.len(),
                    0.0,
                    0.0,
                    1.0,
                    1.0,
                )
            },
            TpdfStatus::BadArgument
        );
        assert_eq!(
            unsafe { tpdf_page_builder_set_fill_rgb(ptr::null_mut(), 0.0, 0.0, 0.0) },
            TpdfStatus::BadArgument
        );
        assert_eq!(
            unsafe { tpdf_page_builder_set_stroke_rgb(ptr::null_mut(), 0.0, 0.0, 0.0) },
            TpdfStatus::BadArgument
        );
        assert_eq!(
            unsafe { tpdf_page_builder_set_crop_box(ptr::null_mut(), 0.0, 0.0, 1.0, 1.0) },
            TpdfStatus::BadArgument
        );
        assert_eq!(
            unsafe { tpdf_page_builder_raw(ptr::null_mut(), ptr::null(), 0) },
            TpdfStatus::BadArgument
        );
        assert_eq!(
            unsafe { tpdf_page_builder_link(ptr::null_mut(), 0.0, 0.0, 1.0, 1.0, &target) },
            TpdfStatus::BadArgument
        );
        assert_eq!(
            unsafe { tpdf_outline_entry_new(ptr::null(), ptr::null_mut()) },
            TpdfStatus::BadArgument
        );
        assert_eq!(
            unsafe { tpdf_outline_entry_set_target(ptr::null_mut(), &target) },
            TpdfStatus::BadArgument
        );
        assert_eq!(
            unsafe { tpdf_outline_entry_set_open(ptr::null_mut(), 1) },
            TpdfStatus::BadArgument
        );
        assert_eq!(
            unsafe { tpdf_outline_entry_add_child(ptr::null_mut(), ptr::null_mut()) },
            TpdfStatus::BadArgument
        );
        assert_eq!(
            unsafe { tpdf_destination_init_fit(ptr::null_mut()) },
            TpdfStatus::BadArgument
        );

        // A null image payload is refused rather than read.
        let mut builder: *mut TpdfBuilder = ptr::null_mut();
        assert_eq!(unsafe { tpdf_builder_new(&mut builder) }, TpdfStatus::Ok);
        assert_eq!(
            unsafe { tpdf_builder_add_image(builder, name.as_ptr(), name.len(), &image) },
            TpdfStatus::BadArgument
        );
        assert_eq!(
            unsafe { tpdf_builder_add_image(builder, name.as_ptr(), name.len(), ptr::null()) },
            TpdfStatus::BadArgument
        );
        unsafe { tpdf_builder_free(builder) };

        unsafe { tpdf_builder_free(ptr::null_mut()) };
        unsafe { tpdf_page_builder_free(ptr::null_mut()) };
        unsafe { tpdf_outline_entry_free(ptr::null_mut()) };
    }

    // ---- the streaming surface ---------------------------------------------

    fn last_error() -> String {
        let message = unsafe { tpdf_last_error_message() };
        if message.is_null() {
            return String::new();
        }
        unsafe { CStr::from_ptr(message) }
            .to_string_lossy()
            .into_owned()
    }

    /// The bytes every streaming test serves, and a counter of what was asked
    /// for, so a test can assert the engine did not read the whole file.
    struct Served {
        bytes: Vec<u8>,
        /// Ranges refused before this offset, to force a miss.
        refuse_from: u64,
        reads: std::sync::atomic::AtomicU64,
        freed: std::sync::atomic::AtomicBool,
    }

    thread_local! {
        static SERVED: RefCell<Option<std::sync::Arc<Served>>> = const { RefCell::new(None) };
    }

    fn served() -> std::sync::Arc<Served> {
        SERVED.with(|cell| cell.borrow().clone().expect("a source was installed"))
    }

    extern "C" fn served_len(_ctx: *mut c_void) -> u64 {
        served().bytes.len() as u64
    }

    extern "C" fn served_read(_ctx: *mut c_void, offset: u64, out: *mut u8, capacity: u64) -> i64 {
        let served = served();
        served
            .reads
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if offset >= served.refuse_from {
            return -1;
        }
        let start = offset as usize;
        let end = (start + capacity as usize).min(served.bytes.len());
        if start >= end {
            return 0;
        }
        // Deliberately short: half of what was asked for, rounded up, so the
        // engine's loop over partial reads runs on every single call rather
        // than only on a source that happens to be chunked.
        let half = (end - start).div_ceil(2);
        unsafe { std::ptr::copy_nonoverlapping(served.bytes[start..].as_ptr(), out, half) };
        half as i64
    }

    extern "C" fn served_free(_ctx: *mut c_void) {
        served()
            .freed
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }

    fn install(bytes: Vec<u8>, refuse_from: u64) -> std::sync::Arc<Served> {
        let served = std::sync::Arc::new(Served {
            bytes,
            refuse_from,
            reads: std::sync::atomic::AtomicU64::new(0),
            freed: std::sync::atomic::AtomicBool::new(false),
        });
        SERVED.with(|cell| *cell.borrow_mut() = Some(served.clone()));
        served
    }

    fn vtable() -> TpdfSourceVtable {
        TpdfSourceVtable {
            len: Some(served_len),
            read: Some(served_read),
            free: Some(served_free),
        }
    }

    /// The projection works end to end: a document opened through the vtable
    /// answers the same page count as the same bytes opened directly.
    ///
    /// Short reads on every call, because the trait allows them and a host
    /// that serves fewer bytes than asked is the normal case over a network.
    #[test]
    fn a_document_opens_through_the_vtable_and_reads_the_same() {
        let bytes = fixture("simple-text.pdf");
        let expected = {
            let mut doc = ptr::null_mut();
            let status = unsafe { tpdf_document_open(bytes.as_ptr(), bytes.len(), &raw mut doc) };
            assert_eq!(status, TpdfStatus::Ok);
            let pages = unsafe { tpdf_document_page_count(doc) };
            unsafe { tpdf_document_free(doc) };
            pages
        };

        let served = install(bytes, u64::MAX);
        let mut doc = ptr::null_mut();
        let status =
            unsafe { tpdf_document_open_streaming(vtable(), ptr::null_mut(), &raw mut doc) };
        assert_eq!(status, TpdfStatus::Ok, "{}", last_error());
        assert_eq!(unsafe { tpdf_document_page_count(doc) }, expected);
        assert_eq!(unsafe { tpdf_document_is_streamed(doc) }, 1);
        assert!(
            served.reads.load(std::sync::atomic::Ordering::Relaxed) > 0,
            "the engine asked the host for bytes rather than reading them itself"
        );

        assert!(!served.freed.load(std::sync::atomic::Ordering::Relaxed));
        unsafe { tpdf_document_free(doc) };
        assert!(
            served.freed.load(std::sync::atomic::Ordering::Relaxed),
            "freeing the document frees the host's context"
        );
    }

    /// A refused range is `SourceMiss` and not `NotAPdf`.
    ///
    /// The distinction is the whole point of the seam: one says "fetch these
    /// bytes and ask again", the other says "stop, this is not a document".
    /// A host told the wrong one either retries forever or gives up on a file
    /// that was fine.
    #[test]
    fn a_refused_range_is_a_miss_rather_than_a_broken_document() {
        let bytes = fixture("simple-text.pdf");
        // Refuse everything: even the tail window cannot be read.
        install(bytes, 0);
        let mut doc = ptr::null_mut();
        let status =
            unsafe { tpdf_document_open_streaming(vtable(), ptr::null_mut(), &raw mut doc) };
        assert_eq!(status, TpdfStatus::SourceMiss, "{}", last_error());
        assert!(doc.is_null());
        assert!(
            last_error().contains("not available"),
            "the message names what was wanted: {}",
            last_error()
        );
    }

    /// A vtable missing a required function is refused, and the context is
    /// still freed.
    ///
    /// The host handed over ownership of `ctx` with the call. A refusal that
    /// kept it would be a leak the host cannot see and cannot reach.
    #[test]
    fn an_incomplete_vtable_is_refused_and_the_context_is_still_freed() {
        for missing in ["len", "read"] {
            let served = install(fixture("simple-text.pdf"), u64::MAX);
            let mut table = vtable();
            match missing {
                "len" => table.len = None,
                _ => table.read = None,
            }
            let mut doc = ptr::null_mut();
            let status =
                unsafe { tpdf_document_open_streaming(table, ptr::null_mut(), &raw mut doc) };
            assert_eq!(status, TpdfStatus::BadArgument, "missing {missing}");
            assert!(
                served.freed.load(std::sync::atomic::Ordering::Relaxed),
                "missing {missing}: the context leaked"
            );
        }
    }

    /// A null `out` is refused before anything else happens.
    #[test]
    fn a_null_out_pointer_is_refused() {
        install(fixture("simple-text.pdf"), u64::MAX);
        let status =
            unsafe { tpdf_document_open_streaming(vtable(), ptr::null_mut(), ptr::null_mut()) };
        assert_eq!(status, TpdfStatus::BadArgument);
    }

    /// A catalog and an empty tree whose table's entry for the tree points
    /// into the header: an open of the bytes patches it, where a streamed
    /// open trusts the table until a read reaches the entry.
    fn damaged() -> Vec<u8> {
        let mut bytes = b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n\
xref\n0 3\n\
0000000000 65535 f \n\
0000000009 00000 n \n\
0000000058 00000 n \n\
trailer\n<< /Size 3 /Root 1 0 R >>\nstartxref\n110\n%%EOF\n"
            .to_vec();
        let table = bytes
            .windows(9)
            .position(|w| w == b"xref\n0 3\n")
            .expect("a classic table");
        let entry = table + 9 + 2 * 20;
        bytes[entry..entry + 10].copy_from_slice(b"0000000004");
        bytes
    }

    /// The rule's question crosses: a clean document served through the
    /// vtable answers as its bytes would, and a damaged one, whose open from
    /// bytes patches its table, does not; a document opened from bytes always
    /// does, and a null handle does not.
    #[test]
    fn a_streamed_document_says_whether_it_answers_as_buffered() {
        for (name, bytes, answers) in [
            ("clean", fixture("simple-text.pdf"), 1),
            ("damaged", damaged(), 0),
        ] {
            install(bytes.clone(), u64::MAX);
            let mut doc = ptr::null_mut();
            let status =
                unsafe { tpdf_document_open_streaming(vtable(), ptr::null_mut(), &raw mut doc) };
            assert_eq!(status, TpdfStatus::Ok, "{name}: {}", last_error());
            assert_eq!(unsafe { tpdf_document_is_streamed(doc) }, 1, "{name}");
            assert_eq!(
                unsafe { tpdf_document_answers_as_buffered(doc) },
                answers,
                "{name}, streamed"
            );
            unsafe { tpdf_document_free(doc) };

            let mut buffered = ptr::null_mut();
            let status =
                unsafe { tpdf_document_open(bytes.as_ptr(), bytes.len(), &raw mut buffered) };
            assert_eq!(status, TpdfStatus::Ok, "{name}: {}", last_error());
            assert_eq!(
                unsafe { tpdf_document_answers_as_buffered(buffered) },
                1,
                "{name}, from bytes"
            );
            unsafe { tpdf_document_free(buffered) };
        }
        assert_eq!(unsafe { tpdf_document_answers_as_buffered(ptr::null()) }, 0);
    }

    // -----------------------------------------------------------------------
    // Form scripts across the ABI
    // -----------------------------------------------------------------------

    /// A calculating form with every trigger class on one field, so one
    /// fixture answers every question below.
    ///
    /// `total` is `net * 2`, formats as currency, refuses a keystroke that is
    /// not a digit and validates against a ceiling. A helper the document
    /// defines is what the calculate action calls, which is the shape a real
    /// generated form has.
    fn scripted_form() -> Vec<u8> {
        const BYTES: &str = "%PDF-1.7
1 0 obj
<< /Type /Catalog /Pages 2 0 R
   /AcroForm << /Fields [10 0 R 11 0 R] /CO [11 0 R] >>
   /Names << /JavaScript 20 0 R >> >>
endobj
2 0 obj
<< /Type /Pages /Count 1 /Kids [3 0 R] >>
endobj
3 0 obj
<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Annots [10 0 R 11 0 R] >>
endobj
10 0 obj
<< /FT /Tx /T (net) /V (100) /Rect [10 250 290 270] /Subtype /Widget /Type /Annot >>
endobj
11 0 obj
<< /FT /Tx /T (total) /V (0) /Rect [10 190 290 210] /Subtype /Widget /Type /Annot
   /AA << /C << /S /JavaScript /JS (event.value = twice\\(getField\\('net'\\).value\\);) >>
          /F << /S /JavaScript /JS (AFNumber_Format\\(2, 0, 0, 0, \"GBP \", true\\);) >>
          /K << /S /JavaScript /JS (if \\(event.change < '0' || event.change > '9'\\) \
{ event.rc = false; }) >>
          /V << /S /JavaScript /JS (if \\(event.value > 500\\) { event.rc = false; }) >> >> >>
endobj
20 0 obj
<< /Names [(helpers) 21 0 R] >>
endobj
21 0 obj
<< /S /JavaScript /JS (function twice\\(n\\) { return n * 2; }) >>
endobj
trailer
<< /Size 22 /Root 1 0 R >>
%%EOF
";
        BYTES.as_bytes().to_vec()
    }

    /// Takes a string out-parameter, or `None` when the call left it null.
    fn taken(text: *mut c_char) -> Option<String> {
        if text.is_null() {
            return None;
        }
        let value = unsafe { CStr::from_ptr(text) }
            .to_string_lossy()
            .into_owned();
        unsafe { tpdf_string_free(text) };
        Some(value)
    }

    /// Ruling 11 as an equality, for the pass: the C ABI computes what the
    /// facade computes over the same bytes, under the same policy.
    #[test]
    fn a_pass_across_the_abi_computes_what_the_facade_computes() {
        let bytes = scripted_form();
        let facade = Document::open(bytes.clone()).expect("the fixture opens");
        let mut expected = facade.editor();
        let expected = expected
            .recalculate_under(ScriptPolicy::default().allow(Trigger::Document))
            .expect("the helper is in scope");

        let doc = open_bytes(&bytes);
        let editor = editor_over(doc);
        let mut report: *mut TpdfRecalculation = ptr::null_mut();
        assert_eq!(
            unsafe {
                tpdf_editor_recalculate(
                    editor,
                    TPDF_SCRIPT_DEFAULT | TPDF_SCRIPT_DOCUMENT,
                    &mut report,
                )
            },
            TpdfStatus::Ok
        );
        assert_eq!(
            unsafe { tpdf_recalculation_changed_count(report) } as usize,
            expected.changed.len()
        );
        let mut name: *mut c_char = ptr::null_mut();
        let mut value: *mut c_char = ptr::null_mut();
        assert_eq!(
            unsafe { tpdf_recalculation_changed_name(report, 0, &mut name) },
            TpdfStatus::Ok
        );
        assert_eq!(
            unsafe { tpdf_recalculation_changed_value(report, 0, &mut value) },
            TpdfStatus::Ok
        );
        assert_eq!(taken(name).as_deref(), Some("total"));
        assert_eq!(taken(value).as_deref(), Some("200"));

        // The validate action was not run, and the report says which field
        // that was (ruling 10) rather than leaving it to be assumed.
        assert_eq!(unsafe { tpdf_recalculation_refused_count(report) }, 1);
        let mut refused: *mut c_char = ptr::null_mut();
        assert_eq!(
            unsafe { tpdf_recalculation_refused_name(report, 0, &mut refused) },
            TpdfStatus::Ok
        );
        assert_eq!(taken(refused).as_deref(), Some("total"));
        // Every widget in this fixture carries 12.5.2 table 164's `/Rect`, so
        // nothing was left showing what it was showing, and no cascade was
        // cut. Both are asserted rather than assumed: a report whose only
        // non-zero count is the one the test looked at would pass while the
        // other two answered anything at all.
        assert_eq!(unsafe { tpdf_recalculation_skipped_count(report) }, 0);
        assert_eq!(unsafe { tpdf_recalculation_cascades_cut_count(report) }, 0);

        unsafe { tpdf_recalculation_free(report) };
        unsafe { tpdf_editor_free(editor) };
        unsafe { tpdf_document_free(doc) };
    }

    /// Without the document trigger the helper is not in scope, the pass
    /// refuses, and nothing was written — the same answer the facade gives.
    #[test]
    fn a_pass_without_the_document_trigger_refuses_and_writes_nothing() {
        let bytes = scripted_form();
        let doc = open_bytes(&bytes);
        let editor = editor_over(doc);
        let mut report: *mut TpdfRecalculation = ptr::null_mut();
        assert_eq!(
            unsafe { tpdf_editor_recalculate(editor, TPDF_SCRIPT_DEFAULT, &mut report) },
            TpdfStatus::ScriptRefused
        );
        assert!(report.is_null(), "nothing to free on a refusal");
        assert_eq!(unsafe { tpdf_editor_is_dirty(editor) }, 0);
        let message = last_error();
        assert!(
            message.contains("total"),
            "the refusal names the field: {message}"
        );
        unsafe { tpdf_editor_free(editor) };
        unsafe { tpdf_document_free(doc) };
    }

    /// The format action's display string crosses as a string of its own, and
    /// `/V` is untouched. A C ABI has no `DisplayString`, so what stops the
    /// mistake there is that the two are separate calls with separate names.
    #[test]
    fn a_format_action_hands_over_a_display_string_and_leaves_the_value() {
        let bytes = scripted_form();
        let doc = open_bytes(&bytes);
        let editor = editor_over(doc);

        let mut shown: *mut c_char = ptr::null_mut();
        assert_eq!(
            unsafe {
                tpdf_editor_formatted_value(
                    editor,
                    c("total").as_ptr(),
                    TPDF_SCRIPT_DEFAULT,
                    &mut shown,
                )
            },
            TpdfStatus::Ok
        );
        assert_eq!(taken(shown).as_deref(), Some("GBP 0.00"));

        let mut value: *mut c_char = ptr::null_mut();
        assert_eq!(
            unsafe { tpdf_editor_field_value(editor, 1, &mut value) },
            TpdfStatus::Ok
        );
        assert_eq!(taken(value).as_deref(), Some("0"), "/V is untouched");

        // A field with no format action hands back null rather than empty.
        let mut none: *mut c_char = ptr::null_mut();
        assert_eq!(
            unsafe {
                tpdf_editor_formatted_value(
                    editor,
                    c("net").as_ptr(),
                    TPDF_SCRIPT_DEFAULT,
                    &mut none,
                )
            },
            TpdfStatus::Ok
        );
        assert!(none.is_null());

        unsafe { tpdf_editor_free(editor) };
        unsafe { tpdf_document_free(doc) };
    }

    /// Both events, both directions. A refusal is `Ok` with `accepted` zero,
    /// because a form saying no is the form working.
    #[test]
    fn the_two_events_cross_with_their_verdicts() {
        let bytes = scripted_form();
        let doc = open_bytes(&bytes);
        let editor = editor_over(doc);
        let policy = TPDF_SCRIPT_DEFAULT | TPDF_SCRIPT_KEYSTROKE | TPDF_SCRIPT_VALIDATE;

        for (change, accepted) in [("7", 1), ("!", 0)] {
            let mut yes: c_int = -1;
            let mut out: *mut c_char = ptr::null_mut();
            assert_eq!(
                unsafe {
                    tpdf_editor_keystroke(
                        editor,
                        c("total").as_ptr(),
                        c(change).as_ptr(),
                        0,
                        0,
                        0,
                        policy,
                        &mut yes,
                        &mut out,
                    )
                },
                TpdfStatus::Ok,
                "a refusal is not an error"
            );
            assert_eq!(yes, accepted, "keystroke {change}");
            assert_eq!(
                taken(out).as_deref(),
                if accepted == 1 { Some(change) } else { None }
            );
        }

        for (value, accepted) in [("120", 1), ("900", 0)] {
            let mut yes: c_int = -1;
            let mut out: *mut c_char = ptr::null_mut();
            assert_eq!(
                unsafe {
                    tpdf_editor_validate(
                        editor,
                        c("total").as_ptr(),
                        c(value).as_ptr(),
                        policy,
                        &mut yes,
                        &mut out,
                    )
                },
                TpdfStatus::Ok
            );
            assert_eq!(yes, accepted, "validate {value}");
            assert_eq!(
                taken(out).as_deref(),
                if accepted == 1 { Some(value) } else { None }
            );
        }

        // Under the default policy the same two calls refuse by name, and
        // asking changed nothing either way.
        let mut yes: c_int = -1;
        assert_eq!(
            unsafe {
                tpdf_editor_validate(
                    editor,
                    c("total").as_ptr(),
                    c("120").as_ptr(),
                    TPDF_SCRIPT_DEFAULT,
                    &mut yes,
                    ptr::null_mut(),
                )
            },
            TpdfStatus::ScriptRefused
        );
        assert_eq!(unsafe { tpdf_editor_is_dirty(editor) }, 0);

        unsafe { tpdf_editor_free(editor) };
        unsafe { tpdf_document_free(doc) };
    }

    /// The bitmask is the policy, bit for bit, and a bit this build does not
    /// know is ignored rather than refused.
    #[test]
    fn the_policy_bits_are_the_policy() {
        assert_eq!(policy_of(TPDF_SCRIPT_DEFAULT), ScriptPolicy::default());
        assert_eq!(policy_of(0), ScriptPolicy::nothing());
        assert_eq!(
            policy_of(
                TPDF_SCRIPT_CALCULATE
                    | TPDF_SCRIPT_FORMAT
                    | TPDF_SCRIPT_KEYSTROKE
                    | TPDF_SCRIPT_VALIDATE
                    | TPDF_SCRIPT_DOCUMENT
                    | TPDF_SCRIPT_CATALOG
            ),
            ScriptPolicy::everything()
        );
        // A host compiled against a later header gets this build's answer.
        assert_eq!(
            policy_of(TPDF_SCRIPT_DEFAULT | 1 << 20),
            ScriptPolicy::default()
        );
        assert_eq!(
            policy_of(TPDF_SCRIPT_KEYSTROKE),
            ScriptPolicy::nothing().allow(Trigger::Keystroke)
        );
    }

    /// Null handles are refused rather than dereferenced, on every one of the
    /// new entry points (ruling 1 does not stop at the ABI).
    #[test]
    fn the_script_entry_points_refuse_a_null_handle() {
        let mut report: *mut TpdfRecalculation = ptr::null_mut();
        assert_eq!(
            unsafe { tpdf_editor_recalculate(ptr::null_mut(), TPDF_SCRIPT_DEFAULT, &mut report) },
            TpdfStatus::BadArgument
        );
        let mut out: *mut c_char = ptr::null_mut();
        assert_eq!(
            unsafe {
                tpdf_editor_formatted_value(
                    ptr::null(),
                    c("a").as_ptr(),
                    TPDF_SCRIPT_DEFAULT,
                    &mut out,
                )
            },
            TpdfStatus::BadArgument
        );
        assert_eq!(
            unsafe {
                tpdf_editor_keystroke(
                    ptr::null(),
                    c("a").as_ptr(),
                    c("b").as_ptr(),
                    0,
                    0,
                    0,
                    TPDF_SCRIPT_DEFAULT,
                    ptr::null_mut(),
                    ptr::null_mut(),
                )
            },
            TpdfStatus::BadArgument
        );
        assert_eq!(
            unsafe {
                tpdf_editor_validate(
                    ptr::null(),
                    c("a").as_ptr(),
                    c("b").as_ptr(),
                    TPDF_SCRIPT_DEFAULT,
                    ptr::null_mut(),
                    ptr::null_mut(),
                )
            },
            TpdfStatus::BadArgument
        );
        assert_eq!(unsafe { tpdf_recalculation_changed_count(ptr::null()) }, 0);
        assert_eq!(unsafe { tpdf_recalculation_refused_count(ptr::null()) }, 0);
        assert_eq!(unsafe { tpdf_recalculation_skipped_count(ptr::null()) }, 0);
        assert_eq!(
            unsafe { tpdf_recalculation_cascades_cut_count(ptr::null()) },
            0
        );
        // Freeing null is the no-op every other free on this surface is.
        unsafe { tpdf_recalculation_free(ptr::null_mut()) };
    }
}
