// A safe C# wrapper over tinker-pdf's C ABI.
//
// The P/Invoke declarations below mirror `crates/tinker-pdf-ffi`. They are
// written out here rather than generated so the binding builds with nothing
// but the .NET SDK; regenerating them with csbindgen is a build-time
// convenience, not a requirement, and either way this file adds no logic of
// its own (ruling 11).
//
// Handle lifetime is the whole job of this wrapper. Every native handle lives
// in a SafeHandle, so a document or bitmap is released exactly once even if an
// exception unwinds past it, and the pixel span a caller gets is tied to the
// bitmap that owns it. The one thing it owns besides is a file: `OpenFile`
// reads one at offsets behind the streaming seam, by the rule every host's
// path open follows (docs/design/streaming-open.md).

using System;
using System.IO;
using System.Runtime.InteropServices;
using Microsoft.Win32.SafeHandles;

namespace TinkerPdf;

/// <summary>How far a password got.</summary>
public enum AuthLevel
{
    /// <summary>Unencrypted, or no password accepted yet.</summary>
    None = 0,

    /// <summary>The user password matched; the document's permissions apply.</summary>
    User = 1,

    /// <summary>The owner password matched; restrictions are lifted.</summary>
    Owner = 2,
}

/// <summary>How a bitmap stores its pixels.</summary>
public enum PixelFormat
{
    /// <summary>One byte of grey.</summary>
    Gray8 = 0,

    /// <summary>Grey and alpha.</summary>
    GrayA8 = 1,

    /// <summary>Red, green, blue.</summary>
    Rgb8 = 2,

    /// <summary>Red, green, blue, alpha.</summary>
    Rgba8 = 3,
}

/// <summary>What a signature's /ByteRange covers, checked against the file.</summary>
/// <remarks>
/// The engine's <c>Coverage</c> carries a revision index on one arm and a
/// named defect on another; neither crosses the C ABI, because a C enum has no
/// payload. The three-way answer does, and it is the one a caller acts on.
/// </remarks>
public enum Coverage
{
    /// <summary>Every byte of the file except the gap holding /Contents.</summary>
    WholeFile = 0,

    /// <summary>
    /// Every byte up to the end of an earlier revision, with later incremental
    /// updates outside it. Which revision does not cross.
    /// </summary>
    Revision = 1,

    /// <summary>Anything else. The reason does not cross.</summary>
    Suspicious = 2,
}

/// <summary>Whether the CMS blob could be read.</summary>
public enum CmsState
{
    /// <summary>It parsed.</summary>
    Read = 0,

    /// <summary>/Contents held no bytes to parse.</summary>
    Absent = 1,

    /// <summary>Bytes were there and would not parse.</summary>
    Unreadable = 2,
}

/// <summary>Whether the document still hashes to what the signature was made over.</summary>
public enum DocumentDigest
{
    /// <summary>The covered bytes digest to what the CMS says they did.</summary>
    Matches = 0,

    /// <summary>They do not: either the bytes changed or the signature was never over them.</summary>
    Differs = 1,

    /// <summary>
    /// Not checked, which is <b>not</b> a failure. Folding this into
    /// <see cref="Differs"/> confuses "we did not look" with "we looked and it
    /// was wrong", which is the shape of every convincing forgery.
    /// </summary>
    NotChecked = 2,
}

/// <summary>Whether the signature verifies against the signer's own public key.</summary>
public enum SignatureCheck
{
    /// <summary>It verifies.</summary>
    Verified = 0,

    /// <summary>The arithmetic ran and the signature is not the one that key would have made.</summary>
    Failed = 1,

    /// <summary>Not checked, and — as with <see cref="DocumentDigest.NotChecked"/> — not a failure.</summary>
    NotChecked = 2,
}

/// <summary>How far the certificate chain reached.</summary>
public enum Chain
{
    /// <summary>A path was built to a caller-supplied anchor and every link verified.</summary>
    AnchoredTo = 0,

    /// <summary>The path ends at a self-signed certificate that is not an anchor.</summary>
    SelfSigned = 1,

    /// <summary>No issuer for some certificate was found, so the path stops.</summary>
    Incomplete = 2,

    /// <summary>A link's signature did not verify, so the path is not a path.</summary>
    Broken = 3,

    /// <summary>
    /// No anchors were supplied, so no path was attempted. Distinct from
    /// <see cref="Incomplete"/>: the caller declined to say what it trusts.
    /// </summary>
    NoAnchors = 4,

    /// <summary>The signer's certificate was not in the blob.</summary>
    NoSignerCertificate = 5,

    /// <summary>The path was not walked, or not to its end. Why does not cross.</summary>
    NotChecked = 6,
}

/// <summary>Something the verdict accepted that a caller should be told about.</summary>
public enum Weakness
{
    /// <summary>The document digest is SHA-1, which is not collision-resistant.</summary>
    Sha1Digest = 0,

    /// <summary>The signature algorithm is SHA-1 with RSA.</summary>
    Sha1Signature = 1,

    /// <summary>The signer's RSA modulus is under 2 048 bits. How far under does not cross.</summary>
    ShortRsaKey = 2,

    /// <summary>The signature covers an earlier revision, so later ones are outside it.</summary>
    CoversOnlyARevision = 3,

    /// <summary>The /ByteRange did not hold up.</summary>
    CoverageSuspicious = 4,

    /// <summary>A certificate's validity window does not contain the instant asked about.</summary>
    OutsideValidity = 5,

    /// <summary>The signer's DSA key is short: a prime under 2 048 bits, or a subgroup under 224. How far under does not cross.</summary>
    ShortDsaKey = 6,
}

/// <summary>How a call went. These numbers are the ABI.</summary>
/// <remarks>
/// 0–7 are frozen, <see cref="NoSuchSignature"/> was appended at 8, the
/// write surface's five at 9–13, and streaming's, the script policy's and the
/// read surface's one each at 14, 15 and 16. A unit test in
/// <c>tinker-pdf-ffi</c> pins
/// every one of them by number, because this enum is a hand transcription and
/// a reordered variant would compile on both sides and mean something
/// different on each.
/// </remarks>
public enum Status
{
    /// <summary>The call succeeded.</summary>
    Ok = 0,

    /// <summary>A pointer argument was null, or a length was nonsense.</summary>
    BadArgument = 1,

    /// <summary>The bytes are not a PDF.</summary>
    NotAPdf = 2,

    /// <summary>The document is encrypted and no password has been accepted.</summary>
    NeedsPassword = 3,

    /// <summary>The password did not match.</summary>
    WrongPassword = 4,

    /// <summary>The page index is past the end of the document.</summary>
    NoSuchPage = 5,

    /// <summary>The document is not encrypted, so there is nothing to authenticate.</summary>
    NotEncrypted = 6,

    /// <summary>The security handler is one this engine does not implement.</summary>
    UnsupportedHandler = 7,

    /// <summary>The signature index is past the last signature the document has.</summary>
    NoSuchSignature = 8,

    /// <summary>
    /// 12.7.3.2: no field carries that fully qualified name — or a field index
    /// is past the last field, which is the same sentence about a different
    /// way of asking.
    /// </summary>
    NoSuchField = 9,

    /// <summary>
    /// The field will not take that value: read-only (12.7.4.1 Table 227),
    /// longer than <c>/MaxLen</c>, or not offered by a non-editable list.
    /// Refusing beats truncating, which hides a data error inside a file that
    /// then looks correctly filled.
    /// </summary>
    ValueRefused = 10,

    /// <summary>
    /// The field's own object is not a dictionary, so there is nowhere to put
    /// <c>/V</c>. A damaged file rather than a rejected value.
    /// </summary>
    FieldUnreadable = 11,

    /// <summary>
    /// The handle was consumed by an earlier call, which the message names.
    /// <c>finish</c>, <c>push_page</c> and <c>add_child</c> consume in Rust;
    /// the handle stays live and stays yours to dispose, and asking it to work
    /// twice is this rather than a double free.
    /// </summary>
    SpentHandle = 12,

    /// <summary>
    /// The edit was refused, and the engine's own answer is a <c>bool</c>, so
    /// the reason does not cross. The message names the call and the argument;
    /// <see cref="Editor.PageCount"/> and <see cref="Editor.FieldCount"/> let
    /// you tell the bounds case apart before the call rather than after.
    /// </summary>
    EditRefused = 13,

    /// <summary>
    /// A streamed source refused a range the engine needed. Not a broken
    /// document: fetch the range the message names and call again.
    /// </summary>
    SourceMiss = 14,

    /// <summary>
    /// A form script would not run, or the policy would not let it. Nothing
    /// was written; the message says which script and why.
    /// </summary>
    ScriptRefused = 15,

    /// <summary>
    /// A stream the document names could not be read — an attachment whose
    /// embedded file is not a stream, or whose filters refused it. Distinct
    /// from a null answer, which is the document naming no stream at all.
    /// </summary>
    StreamUnreadable = 16,

    /// <summary>
    /// Form data the reader would not read in the format asked for, or that
    /// the format cannot carry: not an FDF, not XFDF, an encrypted FDF, a
    /// value XML 1.0 cannot hold, or too large. Nothing was read or written;
    /// the message is the reader's own sentence.
    /// </summary>
    FormDataRefused = 17,

    // The facade's errors, a status an arm.
    // <projected statuses>
    /// <summary>
    /// <c>CalcError::Script</c>: A script would not run. Names the field whose action it was
    /// (12.7.3.2's fully qualified name) and what went wrong.
    /// </summary>
    CalcErrorScript = 18,
    /// <summary>
    /// <c>CalcError::Rejected</c>: The computed values were refused by the fill layer, which named the
    /// first field to refuse and why.
    /// </summary>
    CalcErrorRejected = 19,
    /// <summary>
    /// <c>CalcError::TooManyFields</c>: More fields carry a calculate action than
    /// <c>crate::limits::MAX_CALC_FIELDS</c>. Refused rather than truncated, for the
    /// same reason a failing script refuses the pass.
    /// </summary>
    CalcErrorTooManyFields = 20,
    /// <summary>
    /// <c>CalcError::NoSuchField</c>: <c>formatted_value</c> was asked about a field the form does not have.
    /// </summary>
    CalcErrorNoSuchField = 21,
    /// <summary>
    /// <c>CalcError::Invalid</c>: A field's own <c>/AA /V</c> validate action refused the value the pass
    /// computed for it (12.6.4.16 table 196).
    /// </summary>
    CalcErrorInvalid = 22,
    /// <summary>
    /// <c>CalcError::DocumentScript</c>: A document-level script (7.7.4) would not read as a name table of
    /// function definitions. Names the tree key it came under and why.
    /// </summary>
    CalcErrorDocumentScript = 23,
    /// <summary>
    /// <c>CalcError::Refused</c>: The <c>ScriptPolicy</c> this pass ran under does not allow that trigger
    /// class, and there was a script of that class to run. A build without the
    /// feature <c>scripts</c> has nothing to run one with, and refuses each so.
    /// </summary>
    CalcErrorRefused = 24,
    /// <summary>
    /// <c>DocumentError::PasswordRequired</c>: The document is encrypted and no password has been accepted yet.
    /// </summary>
    DocumentErrorPasswordRequired = 25,
    /// <summary>
    /// <c>DocumentError::UnsupportedEncryption</c>: The document is encrypted with a handler this build does not implement,
    /// and no handler of the host's answered for it
    /// (<c>OpenOptions::security_handler</c>).
    /// </summary>
    DocumentErrorUnsupportedEncryption = 26,
    /// <summary>
    /// <c>AuthError::NotEncrypted</c>: The document is not encrypted, so there is nothing to authenticate.
    /// </summary>
    AuthErrorNotEncrypted = 27,
    /// <summary>
    /// <c>AuthError::UnsupportedHandler</c>: <c>/Filter</c> names a handler this engine does not implement — a vendor's
    /// own, for which no host's handler answered as the document was opened
    /// (<c>crate::SecurityHandler</c>), or <c>/Adobe.PubSec</c> reached through the
    /// *password* door.
    /// </summary>
    AuthErrorUnsupportedHandler = 28,
    /// <summary>
    /// <c>AuthError::WrongPassword</c>: Neither the user nor the owner password matched.
    /// </summary>
    AuthErrorWrongPassword = 29,
    /// <summary>
    /// <c>CosError::NotAStream</c>: The object is not a stream (7.3.8) — including when it does not exist,
    /// since a missing object reads as null (7.3.10).
    /// </summary>
    CosErrorNotAStream = 30,
    /// <summary>
    /// <c>CosError::Filter</c>: <c>/DecodeParms</c> could not describe any stream, or the chain named a
    /// codec that is gated behind a capability.
    /// </summary>
    CosErrorFilter = 31,
    /// <summary>
    /// <c>CosOpenError::NoObjects</c>: Not one indirect object could be located, even after a full rescan.
    /// This is not a PDF by any reader's definition.
    /// </summary>
    CosOpenErrorNoObjects = 32,
    /// <summary>
    /// <c>CosOpenError::SourceUnavailable</c>: The source could not supply the bytes an open must have.
    /// </summary>
    CosOpenErrorSourceUnavailable = 33,
    /// <summary>
    /// <c>ObjectPathError::Malformed</c>: The text is no path: what stands at byte <c>at</c> is neither a step nor a
    /// place to start.
    /// </summary>
    ObjectPathErrorMalformed = 34,
    /// <summary>
    /// <c>ObjectPathError::Missing</c>: Nothing stands at <c>at</c>: its dictionary has no such key, or gives it a
    /// null value, which is having none (7.3.7); its array ends before it; or
    /// there is no such object.
    /// </summary>
    ObjectPathErrorMissing = 35,
    /// <summary>
    /// <c>ObjectPathError::NothingInside</c>: The path goes on past <c>at</c>, and what stands there holds nothing the
    /// next step can name: a number, a string or a name; a null in an array;
    /// or an array, where the step is a key.
    /// </summary>
    ObjectPathErrorNothingInside = 36,
    /// <summary>
    /// <c>ObjectPathError::WriterOwned</c>: <c>at</c> is the trailer itself or an entry of it that the writer works out
    /// for every save (<c>/Size</c>, <c>/Prev</c>, <c>/ID</c>, <c>/Encrypt</c> and the
    /// cross-reference stream's own), which a caller's value could only
    /// contradict (<c>DocumentEditor::set_trailer_entry</c>).
    /// </summary>
    ObjectPathErrorWriterOwned = 37,
    /// <summary>
    /// <c>ObjectPathError::StreamInside</c>: The value given holds a stream, which is an object of its own (7.3.8.1)
    /// and stands in another only by reference: <c>DocumentEditor::put_stream</c>
    /// writes one.
    /// </summary>
    ObjectPathErrorStreamInside = 38,
    /// <summary>
    /// <c>ObjectPathError::Unreadable</c>: The entry is in the dictionary of the stream <c>object</c>, whose data
    /// cannot be read and so cannot be written with it.
    /// </summary>
    ObjectPathErrorUnreadable = 39,
    /// <summary>
    /// <c>OpenError::NotAPdf</c>: Nothing in the bytes resembles a PDF: not one indirect object could be
    /// found, even after a full rescan.
    /// </summary>
    OpenErrorNotAPdf = 40,
    /// <summary>
    /// <c>OpenError::Empty</c>: The bytes are empty.
    /// </summary>
    OpenErrorEmpty = 41,
    /// <summary>
    /// <c>OpenError::UnsupportedArchive</c>: The bytes are a container this build recognises and cannot open as a
    /// document.
    /// </summary>
    OpenErrorUnsupportedArchive = 42,
    /// <summary>
    /// <c>OpenError::SourceUnavailable</c>: A <c>ByteSource</c> could not supply the bytes an open must have.
    /// </summary>
    OpenErrorSourceUnavailable = 43,
    /// <summary>
    /// <c>OpenError::NeedsRepair</c>: The document is one that is read otherwise than it is written, and
    /// <c>OpenOptions::refuse_repair</c> asks for one that is not: the first thing
    /// that had to be repaired, and where it is.
    /// </summary>
    OpenErrorNeedsRepair = 44,
    /// <summary>
    /// <c>RevisionError::NoSuchRevision</c>: The file has no revision of that number: they are numbered from 1 to
    /// <c>CosDocument::revision_count</c>.
    /// </summary>
    RevisionErrorNoSuchRevision = 45,
    /// <summary>
    /// <c>RevisionError::SourceUnavailable</c>: A streamed document's source could not supply the bytes it takes: the
    /// range is named, to be fetched before the call is made again.
    /// </summary>
    RevisionErrorSourceUnavailable = 46,
    /// <summary>
    /// <c>RevisionError::NoObjects</c>: The revision's bytes hold not one indirect object, so there is no
    /// document to open.
    /// </summary>
    RevisionErrorNoObjects = 47,
    /// <summary>
    /// <c>RevisionError::Locked</c>: The document is encrypted and no password has opened it, or a revision
    /// states another encryption than the document's, which its password did
    /// not open: what its strings and streams say cannot be compared.
    /// </summary>
    RevisionErrorLocked = 48,
    /// <summary>
    /// <c>ScriptError::TooLong</c>: Source past <c>crate::limits::MAX_SCRIPT_LEN</c>, or a <c>/JS</c> the field model
    /// already reported as <c>crate::form::Script::Oversize</c>.
    /// </summary>
    ScriptErrorTooLong = 49,
    /// <summary>
    /// <c>ScriptError::BadToken</c>: A character the subset's grammar has no token for.
    /// </summary>
    ScriptErrorBadToken = 50,
    /// <summary>
    /// <c>ScriptError::TooManyTokens</c>: More tokens than <c>limits::MAX_SCRIPT_TOKENS</c>.
    /// </summary>
    ScriptErrorTooManyTokens = 51,
    /// <summary>
    /// <c>ScriptError::Syntax</c>: Syntax the subset does not accept, including every construct it
    /// deliberately excludes.
    /// </summary>
    ScriptErrorSyntax = 52,
    /// <summary>
    /// <c>ScriptError::TooDeep</c>: Nesting past <c>limits::MAX_SCRIPT_DEPTH</c>.
    /// </summary>
    ScriptErrorTooDeep = 53,
    /// <summary>
    /// <c>ScriptError::OutOfSteps</c>: The step budget ran out. The script does not terminate cheaply, which
    /// for a document-supplied script is the same as not terminating.
    /// </summary>
    ScriptErrorOutOfSteps = 54,
    /// <summary>
    /// <c>ScriptError::UnknownName</c>: A name the subset does not define.
    /// </summary>
    ScriptErrorUnknownName = 55,
    /// <summary>
    /// <c>ScriptError::UnknownMember</c>: A member the subset does not define on that value.
    /// </summary>
    ScriptErrorUnknownMember = 56,
    /// <summary>
    /// <c>ScriptError::NotCallable</c>: A call to something that is not a function.
    /// </summary>
    ScriptErrorNotCallable = 57,
    /// <summary>
    /// <c>ScriptError::BadArgument</c>: An argument of the wrong shape, or a missing one.
    /// </summary>
    ScriptErrorBadArgument = 58,
    /// <summary>
    /// <c>ScriptError::NoSuchField</c>: A field name that is not in the form (12.7.3.2).
    /// </summary>
    ScriptErrorNoSuchField = 59,
    /// <summary>
    /// <c>ScriptError::FieldRefused</c>: The host refused the write — read-only, over <c>/MaxLen</c>, or not an
    /// option the field offers.
    /// </summary>
    ScriptErrorFieldRefused = 60,
    /// <summary>
    /// <c>ScriptError::NotAssignable</c>: Assignment to something that is not a place a value can go.
    /// </summary>
    ScriptErrorNotAssignable = 61,
    /// <summary>
    /// <c>ScriptError::NotStorable</c>: A value that is not a finite number where one is required, or a value
    /// with no sensible text form to store.
    /// </summary>
    ScriptErrorNotStorable = 62,
    /// <summary>
    /// <c>ScriptError::StringTooLong</c>: A string past <c>crate::limits::MAX_SCRIPT_STRING</c>.
    /// </summary>
    ScriptErrorStringTooLong = 63,
    /// <summary>
    /// <c>ScriptError::ArrayTooLong</c>: An array past <c>crate::limits::MAX_SCRIPT_ARRAY</c>.
    /// </summary>
    ScriptErrorArrayTooLong = 64,
    /// <summary>
    /// <c>ScriptError::TooManyVars</c>: More variables than <c>crate::limits::MAX_SCRIPT_VARS</c>.
    /// </summary>
    ScriptErrorTooManyVars = 65,
    /// <summary>
    /// <c>ScriptError::NotADefinition</c>: Something at document scope that is not a function definition
    /// (7.7.4).
    /// </summary>
    ScriptErrorNotADefinition = 66,
    /// <summary>
    /// <c>ScriptError::Recursion</c>: A function that calls itself, directly or through another.
    /// </summary>
    ScriptErrorRecursion = 67,
    /// <summary>
    /// <c>ScriptError::TooManyFunctions</c>: More document-level functions than <c>crate::limits::MAX_SCRIPT_FUNCTIONS</c>.
    /// </summary>
    ScriptErrorTooManyFunctions = 68,
    /// <summary>
    /// <c>TreeWriteError::DuplicateName</c>: Two entries carry this name. 7.9.6 maps each key to one value, and a
    /// reader given two finds whichever its search happens to reach first, so
    /// which one the caller meant is a decision for the caller, not a policy
    /// to hide here.
    /// </summary>
    TreeWriteErrorDuplicateName = 69,
    /// <summary>
    /// <c>TreeWriteError::DuplicateNumber</c>: Two entries carry this number (7.9.7), for the same reason.
    /// </summary>
    TreeWriteErrorDuplicateNumber = 70,
    /// <summary>
    /// <c>TreeWriteError::TooManyEntries</c>: More entries than <c>limits::MAX_TREE_ENTRIES</c>, past which this
    /// repository's own reader stops and warns. Writing a tree that reads back
    /// truncated would be a file that looks complete and is not.
    /// </summary>
    TreeWriteErrorTooManyEntries = 71,
    /// <summary>
    /// <c>TreeWriteError::ReadShort</c>: The document's own tree, whose entries the new one was to hold as well,
    /// is longer or deeper than this repository's reader walks. What it does
    /// not read would be gone from the new tree.
    /// </summary>
    TreeWriteErrorReadShort = 72,
    /// <summary>
    /// <c>ContentTextError</c>: Why a content text makes no pages, and where in it
    /// (<c>crate::DocumentBuilder::add_content_text</c>).
    /// </summary>
    ContentTextError = 73,
    /// <summary>
    /// <c>DestinationError::Profile</c>: <c>Profile::parse</c> refuses the bytes, for its reason.
    /// </summary>
    DestinationErrorProfile = 74,
    /// <summary>
    /// <c>DestinationError::NoOutputDirection</c>: Nothing takes the connection space to the device: no <c>B2A*</c> table or
    /// <c>B2D*</c> tag, and no matrix or curve that inverts.
    /// </summary>
    DestinationErrorNoOutputDirection = 75,
    /// <summary>
    /// <c>DestinationError::DataSpace</c>: A data space other than <c>GRAY</c>, <c>RGB </c> and <c>CMYK</c>, by its signature:
    /// no layout holds its components.
    /// </summary>
    DestinationErrorDataSpace = 76,
    /// <summary>
    /// <c>DestinationError::Class</c>: A device link, an abstract or a named-colour profile, by its class,
    /// which has no device side to render to.
    /// </summary>
    DestinationErrorClass = 77,
    /// <summary>
    /// <c>ImagePagesError</c>: Why <c>DocumentBuilder::add_image_pages</c> added no page.
    /// </summary>
    ImagePagesError = 78,
    /// <summary>
    /// <c>PictureError::UnknownFormat</c>: Its first bytes are those of no format there is a reader for.
    /// </summary>
    PictureErrorUnknownFormat = 79,
    /// <summary>
    /// <c>PictureError::NoPicture</c>: The file has no picture of that number.
    /// </summary>
    PictureErrorNoPicture = 80,
    /// <summary>
    /// <c>PictureError::Damaged</c>: The file ends before the picture does, or some of the picture does not
    /// read.
    /// </summary>
    PictureErrorDamaged = 81,
    /// <summary>
    /// <c>PictureError::Refused</c>: The picture does not read, or is of a kind that no document holds.
    /// </summary>
    PictureErrorRefused = 82,
    /// <summary>
    /// <c>PngReadError::Refused</c>: The decoder refused the file, and this is its own reason: a signature
    /// that is not PNG's, a header Table 11.1 does not permit, a critical
    /// chunk with a bad CRC or one this build does not know, no image data,
    /// or a raster past the sample budget.
    /// </summary>
    PngReadErrorRefused = 83,
    /// <summary>
    /// <c>PngReadError::Incomplete</c>: The raster ended before the height its header declares, so the rows
    /// that never arrived would be zeroes rather than pixels.
    /// </summary>
    PngReadErrorIncomplete = 84,
    /// <summary>
    /// <c>ProofError::Profile</c>: <c>Profile::parse</c> refuses the bytes, for its reason.
    /// </summary>
    ProofErrorProfile = 85,
    /// <summary>
    /// <c>ProofError::NoOutputDirection</c>: Nothing takes the connection space to the device: no <c>B2A*</c> table or
    /// <c>B2D*</c> tag, and no matrix or curve that inverts — an input profile
    /// carrying <c>A2B*</c> tables alone, or a matrix with no inverse.
    /// </summary>
    ProofErrorNoOutputDirection = 86,
    /// <summary>
    /// <c>ProofError::NoInputDirection</c>: Nothing takes the device to the display: no <c>A2B*</c> table of the data
    /// space's channels, and no matrix/TRC or grey model.
    /// </summary>
    ProofErrorNoInputDirection = 87,
    /// <summary>
    /// <c>ProofError::DataSpace</c>: A data space other than <c>GRAY</c>, <c>RGB </c> and <c>CMYK</c>, by its signature:
    /// no canvas holds its components.
    /// </summary>
    ProofErrorDataSpace = 88,
    /// <summary>
    /// <c>ProofError::Class</c>: A device link, an abstract or a named-colour profile, by its class,
    /// which has no device side to proof.
    /// </summary>
    ProofErrorClass = 89,
    /// <summary>
    /// <c>TooManySpots</c>: A plates canvas asked for with more spot channels than
    /// <c>MAX_SPOT_PLATES</c>: refused by name rather than clamped, because which
    /// spots to keep is the caller's plan and not this crate's to choose.
    /// </summary>
    TooManySpots = 90,
    /// <summary>
    /// <c>FontMetricsError::NotAFont</c>: No reader of this engine takes the bytes as a font program.
    /// </summary>
    FontMetricsErrorNotAFont = 91,
    /// <summary>
    /// <c>FontMetricsError::NoSuchFace</c>: A collection has no face of the index asked for.
    /// </summary>
    FontMetricsErrorNoSuchFace = 92,
    /// <summary>
    /// <c>FontMetricsError::Container</c>: A WOFF or WOFF 2.0 container that does not decode within its limit.
    /// </summary>
    FontMetricsErrorContainer = 93,
    /// <summary>
    /// <c>FontMetricsError::NotEmbedded</c>: The document embeds no program for the font.
    /// </summary>
    FontMetricsErrorNotEmbedded = 94,
    /// <summary>
    /// <c>FontMetricsError::Undecodable</c>: The document's program stream does not decode.
    /// </summary>
    FontMetricsErrorUndecodable = 95,
    /// <summary>
    /// <c>ToUnicodeError::NotAFont</c>: The object is no font a content stream selects (9.5): it is no
    /// dictionary, or its <c>/Subtype</c> is not that of a simple font or of a
    /// Type 0 font. A composite font's descendant is one of these.
    /// </summary>
    ToUnicodeErrorNotAFont = 96,
    /// <summary>
    /// <c>ToUnicodeError::EncodingUnread</c>: The font is a composite one whose <c>/Encoding</c> is no CMap this build
    /// reads (9.7.5), so that which codes a string of it shows is not known,
    /// and neither is what a CMap over them would say.
    /// </summary>
    ToUnicodeErrorEncodingUnread = 97,
    /// <summary>
    /// <c>ToUnicodeError::TooLarge</c>: What the font would state is more than a <c>/ToUnicode</c> is written with:
    /// more than 65 536 codes, or a million UTF-16 units of text; or finding
    /// out what it states already is too dear.
    /// </summary>
    ToUnicodeErrorTooLarge = 98,
    /// <summary>
    /// <c>ocr::ImportError::NotRecognised</c>: The file is none of hOCR, ALTO and PAGE XML.
    /// </summary>
    OcrImportErrorNotRecognised = 99,
    /// <summary>
    /// <c>ocr::ImportError::Markup</c>: Markup the reader refuses, with the reader's own refusal: an ALTO or
    /// PAGE XML file that is not well-formed, an hOCR file past the HTML
    /// parser's caps, or a document type declaration with an internal subset
    /// in a file that holds no hOCR page.
    /// </summary>
    OcrImportErrorMarkup = 100,
    /// <summary>
    /// <c>ocr::ImportError::PageWithoutExtent</c>: A page with no extent — an <c>ocr_page</c> with no <c>bbox</c>, an ALTO <c>Page</c>
    /// with no <c>WIDTH</c> or <c>HEIGHT</c>, a PAGE XML <c>Page</c> with no <c>imageWidth</c> or
    /// <c>imageHeight</c>, or one whose extent has no area — named by its position
    /// in the file: no layer can place a page it cannot measure.
    /// </summary>
    OcrImportErrorPageWithoutExtent = 101,
    /// <summary>
    /// <c>ocr::ImportError::UnknownUnit</c>: An ALTO <c>MeasurementUnit</c> other than <c>pixel</c>, <c>mm10</c> and <c>inch1200</c>.
    /// </summary>
    OcrImportErrorUnknownUnit = 102,
    /// <summary>
    /// <c>ocr::LayerError::NoSuchPage</c>: The document the editor edits has no such page.
    /// </summary>
    LayerErrorNoSuchPage = 103,
    /// <summary>
    /// <c>ocr::LayerError::NoArea</c>: The imported page's extent, the rectangle named, or the page's crop
    /// box has no area, or is not finite: nothing can be mapped onto it.
    /// </summary>
    LayerErrorNoArea = 104,
    /// <summary>
    /// <c>ocr::LayerError::TooManyCharacters</c>: The page's words hold more distinct characters than
    /// <c>MAX_LAYER_CHARACTERS</c>.
    /// </summary>
    LayerErrorTooManyCharacters = 105,
    /// <summary>
    /// <c>ArchiveRefusal::NotAZip</c>: A container this build does not read: a RAR of version 4, or a 7z that is
    /// packed by a method there is no decoder for. Bytes that are opened as one
    /// container and are another's, or none's, are refused so too.
    /// </summary>
    ArchiveRefusalNotAZip = 106,
    /// <summary>
    /// <c>ArchiveRefusal::Damaged</c>: The central directory could not be located and no local header was
    /// found either.
    /// </summary>
    ArchiveRefusalDamaged = 107,
    /// <summary>
    /// <c>ArchiveRefusal::Encrypted</c>: Every entry that could have been a page is encrypted, so there is
    /// nothing to page. Neither ZipCrypto nor the AES extensions are in scope.
    /// </summary>
    ArchiveRefusalEncrypted = 108,
    /// <summary>
    /// <c>ArchiveRefusal::MultiDisk</c>: Spanned or multi-disk. The fragment that happens to be here is not the
    /// archive.
    /// </summary>
    ArchiveRefusalMultiDisk = 109,
    /// <summary>
    /// <c>ArchiveRefusal::Zip64OutOfBounds</c>: A Zip64 field declares a size or offset the archive cannot contain.
    /// </summary>
    ArchiveRefusalZip64OutOfBounds = 110,
    /// <summary>
    /// <c>ArchiveRefusal::NoImages</c>: A valid archive holding not one image entry.
    /// </summary>
    ArchiveRefusalNoImages = 111,
    /// <summary>
    /// <c>ArchiveRefusal::TooLarge</c>: A bound was spent: <c>MAX_CBZ_PAGES</c>, <c>MAX_SYNTHESISED_PDF</c>,
    /// <c>crate::xps::MAX_XPS_PARTS</c>, <c>crate::xps::MAX_XPS_PAGES</c>, or one of
    /// the archive reader's own.
    /// </summary>
    ArchiveRefusalTooLarge = 112,
    /// <summary>
    /// <c>ArchiveRefusal::UnreadablePackage</c>: An OPC package that claims to be an XPS and whose own structure will not
    /// read.
    /// </summary>
    ArchiveRefusalUnreadablePackage = 113,
    /// <summary>
    /// <c>ArchiveRefusal::Interleaved</c>: An interleaved package whose pieces (OPC 7.2.4's <c>…/[0].piece</c> items)
    /// do not assemble into a part: a piece number missing or repeated, no
    /// <c>.last</c> piece or one that is not the highest, a number with a leading
    /// zero, or a part stored both whole and in pieces.
    /// </summary>
    ArchiveRefusalInterleaved = 114,
    /// <summary>
    /// <c>ArchiveRefusal::InvalidPartName</c>: A package holding an item that is not a part name (OPC 6.2.2.2) and is
    /// not the content-types item.
    /// </summary>
    ArchiveRefusalInvalidPartName = 115,
    /// <summary>
    /// <c>ArchiveRefusal::AmbiguousPartNames</c>: A package holding two part names equal under OPC 6.2.2.3's ASCII case
    /// folding, or one name derivable from another — <c>/a</c> beside <c>/A</c>, or
    /// <c>/segment1</c> beside <c>/segment1/segment2</c>.
    /// </summary>
    ArchiveRefusalAmbiguousPartNames = 116,
    /// <summary>
    /// <c>ArchiveRefusal::NoFixedPages</c>: An XPS whose fixed payload names no page: a <c>FixedDocumentSequence</c> that
    /// will not read or names no document, or a document set that names no
    /// <c>PageContent</c> between them.
    /// </summary>
    ArchiveRefusalNoFixedPages = 117,
    /// <summary>
    /// <c>ArchiveRefusal::UnreadableContainer</c>: An OCF container whose own <c>META-INF</c> will not read.
    /// </summary>
    ArchiveRefusalUnreadableContainer = 118,
    /// <summary>
    /// <c>ArchiveRefusal::RootfileMissing</c>: A container naming a package document the book does not hold.
    /// </summary>
    ArchiveRefusalRootfileMissing = 119,
    /// <summary>
    /// <c>ArchiveRefusal::EncryptedResources</c>: A book that has no page to read because it is encrypted rather than
    /// obfuscated: its package document is, or content documents of its spine are and
    /// no other can be read.
    /// </summary>
    ArchiveRefusalEncryptedResources = 120,
    /// <summary>
    /// <c>ArchiveRefusal::UnpaginatedBook</c>: An EPUB: recognised, read as far as its container goes, and not laid out.
    /// </summary>
    ArchiveRefusalUnpaginatedBook = 121,
    /// <summary>
    /// <c>ArchiveRefusal::UnreadablePackageDocument</c>: A book whose package document will not read.
    /// </summary>
    ArchiveRefusalUnreadablePackageDocument = 122,
    /// <summary>
    /// <c>ArchiveRefusal::UnsupportedPackageVersion</c>: A package document declaring a version this build does not read.
    /// </summary>
    ArchiveRefusalUnsupportedPackageVersion = 123,
    /// <summary>
    /// <c>ArchiveRefusal::EmptySpine</c>: A package document whose spine holds no <c>itemref</c>.
    /// </summary>
    ArchiveRefusalEmptySpine = 124,
    /// <summary>
    /// <c>ComicInfoDefect::TooLarge</c>: Past <c>MAX_COMIC_INFO_BYTES</c>, so the parse was never attempted.
    /// </summary>
    ComicInfoDefectTooLarge = 125,
    /// <summary>
    /// <c>ComicInfoDefect::EntryRefused</c>: The container would not hand the entry's bytes over: encrypted, a
    /// checksum failure, a compression method not read here, a tar entry that
    /// is not a file.
    /// </summary>
    ComicInfoDefectEntryRefused = 126,
    /// <summary>
    /// <c>ComicInfoDefect::Unreadable</c>: Markup that is not well formed, an encoding that will not decode, a
    /// document type declaration, or one of <c>tinker-pdf-xml</c>'s four caps.
    /// </summary>
    ComicInfoDefectUnreadable = 127,
    /// <summary>
    /// <c>ComicInfoDefect::NotComicInfo</c>: Well-formed markup whose root element is not <c>ComicInfo</c>.
    /// </summary>
    ComicInfoDefectNotComicInfo = 128,
    /// <summary>
    /// <c>XmlError::NotUtf8</c>: The bytes are not UTF-8, and nothing said they were anything else.
    /// </summary>
    XmlErrorNotUtf8 = 129,
    /// <summary>
    /// <c>XmlError::NotUtf16</c>: A byte order mark said UTF-16 and the units are not valid UTF-16: an odd
    /// length, or a lone surrogate.
    /// </summary>
    XmlErrorNotUtf16 = 130,
    /// <summary>
    /// <c>XmlError::UnsupportedEncoding</c>: An encoding this crate does not decode, named in the declaration or by a
    /// UTF-32 byte order mark. UTF-8 and UTF-16 are the two XML requires.
    /// </summary>
    XmlErrorUnsupportedEncoding = 131,
    /// <summary>
    /// <c>XmlError::UnsupportedVersion</c>: <c>version</c> in the XML declaration is not <c>1.0</c>. XML 1.1 has a different
    /// <c>Char</c> production and different line-end rules; refusing it by name is
    /// honest where reading it as 1.0 would be a guess.
    /// </summary>
    XmlErrorUnsupportedVersion = 132,
    /// <summary>
    /// <c>XmlError::IllegalCharacter</c>: A character §2.2's <c>Char</c> production does not admit — a NUL, a C0
    /// control other than tab, newline and carriage return, <c>U+FFFE</c> or
    /// <c>U+FFFF</c>.
    /// </summary>
    XmlErrorIllegalCharacter = 133,
    /// <summary>
    /// <c>XmlError::Unterminated</c>: A construct began and the input ended before it did.
    /// </summary>
    XmlErrorUnterminated = 134,
    /// <summary>
    /// <c>XmlError::DoctypeUnsupported</c>: **<c>&lt;!DOCTYPE</c>.** Refused before one byte past it is read, per ECMA-388
    /// 9.3.2 [M2.71]. This is the variant billion laughs, the quadratic-blowup
    /// variant, an external entity and an internal-subset parameter entity are
    /// each refused as — none of them reaches a cap, because none of them
    /// reaches the grammar that would expand it.
    /// </summary>
    XmlErrorDoctypeUnsupported = 135,
    /// <summary>
    /// <c>XmlError::InternalSubset</c>: **<c>[</c>.** A document type declaration's internal subset, under
    /// <c>Doctype::SkipExternalId</c>, refused at the bracket with nothing inside
    /// it read.
    /// </summary>
    XmlErrorInternalSubset = 136,
    /// <summary>
    /// <c>XmlError::MalformedDoctype</c>: A document type declaration under <c>Doctype::SkipExternalId</c> whose
    /// shape is not <c>'&lt;!DOCTYPE' S Name (S ExternalID)? S? '&gt;'</c> — an external
    /// identifier keyword that is not exactly <c>PUBLIC</c> or <c>SYSTEM</c>, a <c>PUBLIC</c>
    /// with one literal rather than two, an unquoted literal, or anything but
    /// <c>&gt;</c> where the declaration should end.
    /// </summary>
    XmlErrorMalformedDoctype = 137,
    /// <summary>
    /// <c>XmlError::MisplacedDoctype</c>: A document type declaration where §2.8's prolog has no room for one:
    /// inside the root element, after it, or a second one before it. Under
    /// <c>Doctype::SkipExternalId</c> only — <c>Doctype::Refuse</c> answers
    /// <c>Error::DoctypeUnsupported</c> in all four places, since it never asks
    /// where the declaration is.
    /// </summary>
    XmlErrorMisplacedDoctype = 138,
    /// <summary>
    /// <c>XmlError::MarkupDeclaration</c>: <c>&lt;!ENTITY</c>, <c>&lt;!ELEMENT</c>, <c>&lt;!ATTLIST</c> or <c>&lt;!NOTATION</c> outside a document
    /// type declaration, which is the only place any of them may appear.
    /// </summary>
    XmlErrorMarkupDeclaration = 139,
    /// <summary>
    /// <c>XmlError::MalformedDeclaration</c>: The XML declaration is not <c>&lt;?xml version="1.0" …?&gt;</c>: a pseudo-attribute
    /// out of order, one that is not one of the three, or a missing <c>?&gt;</c> — or
    /// an <c>encoding</c> that is not an <c>EncName</c> (XML 1.0 [81]: a letter, then
    /// letters, digits, <c>.</c>, <c>_</c> and <c>-</c>), such as <c> utf-8</c> with white space
    /// in it, or the Encoding Standard's <c>866</c>.
    /// </summary>
    XmlErrorMalformedDeclaration = 140,
    /// <summary>
    /// <c>XmlError::ReservedTarget</c>: A processing instruction whose target is <c>xml</c> in any case, which XML
    /// reserves.
    /// </summary>
    XmlErrorReservedTarget = 141,
    /// <summary>
    /// <c>XmlError::MalformedName</c>: Not a <c>Name</c> (§2.3), or a qualified name with an empty half or two
    /// colons.
    /// </summary>
    XmlErrorMalformedName = 142,
    /// <summary>
    /// <c>XmlError::MalformedTag</c>: A tag whose syntax is not <c>&lt;name (S attribute)* S? ('/')? &gt;</c> — most
    /// often two attributes with no whitespace between them.
    /// </summary>
    XmlErrorMalformedTag = 143,
    /// <summary>
    /// <c>XmlError::ExpectedEquals</c>: An attribute name with no <c>=</c> after it.
    /// </summary>
    XmlErrorExpectedEquals = 144,
    /// <summary>
    /// <c>XmlError::UnquotedAttributeValue</c>: An attribute value that does not begin with <c>"</c> or <c>'</c>.
    /// </summary>
    XmlErrorUnquotedAttributeValue = 145,
    /// <summary>
    /// <c>XmlError::LessThanInAttributeValue</c>: A literal <c>&lt;</c> inside an attribute value, which §3.1 forbids. Usually the
    /// real fault is a start tag whose <c>&gt;</c> is missing.
    /// </summary>
    XmlErrorLessThanInAttributeValue = 146,
    /// <summary>
    /// <c>XmlError::MismatchedEndTag</c>: <c>&lt;/b&gt;</c> where <c>&lt;/a&gt;</c> was owed, or an end tag with nothing open.
    /// </summary>
    XmlErrorMismatchedEndTag = 147,
    /// <summary>
    /// <c>XmlError::DuplicateAttribute</c>: Two attributes on one element with the same name — either the same
    /// qualified name, or two different prefixes bound to the same namespace
    /// (Namespaces §5.3, which is the half a raw-name comparison misses).
    /// </summary>
    XmlErrorDuplicateAttribute = 148,
    /// <summary>
    /// <c>XmlError::UndeclaredPrefix</c>: A prefix used and never bound in scope, or one bound and then undeclared
    /// by an enclosing element's <c>xmlns:p=""</c>.
    /// </summary>
    XmlErrorUndeclaredPrefix = 149,
    /// <summary>
    /// <c>XmlError::ReservedNamespace</c>: A declaration Namespaces reserves: <c>xmlns:xmlns</c>, <c>xmlns:xml</c> bound to
    /// anything but the XML namespace, any other prefix bound to the XML or
    /// xmlns namespace, or <c>xmlns</c> used as a prefix in a name.
    /// </summary>
    XmlErrorReservedNamespace = 150,
    /// <summary>
    /// <c>XmlError::UnknownEntity</c>: A reference to an entity nothing declared: not one of the five
    /// predefined ones, and — in a document whose declaration names an XHTML
    /// 1.x DTD (<c>XHTML_PUBLIC_IDENTIFIERS</c>) — not one of the 253 that DTD
    /// declares either. Refused rather than guessed at, by a name that says
    /// the entity was never declared rather than that the markup is broken.
    /// </summary>
    XmlErrorUnknownEntity = 151,
    /// <summary>
    /// <c>XmlError::BadCharacterReference</c>: A numeric character reference naming a surrogate, a value past
    /// <c>U+10FFFF</c>, or a scalar §2.2 does not admit.
    /// </summary>
    XmlErrorBadCharacterReference = 152,
    /// <summary>
    /// <c>XmlError::TextBeforeRoot</c>: Character data before the root element, which the prolog has no room
    /// for.
    /// </summary>
    XmlErrorTextBeforeRoot = 153,
    /// <summary>
    /// <c>XmlError::ContentAfterRoot</c>: Anything but whitespace, a comment or a processing instruction after the
    /// root element's end tag — a second root, most often.
    /// </summary>
    XmlErrorContentAfterRoot = 154,
    /// <summary>
    /// <c>XmlError::NoRootElement</c>: The input held a prolog and no element.
    /// </summary>
    XmlErrorNoRootElement = 155,
    /// <summary>
    /// <c>XmlError::DepthCap</c>: <c>Limits::max_depth</c>. Per part, and not the total.
    /// </summary>
    XmlErrorDepthCap = 156,
    /// <summary>
    /// <c>XmlError::AttributeCap</c>: <c>Limits::max_attributes</c>. Per element, and not the total.
    /// </summary>
    XmlErrorAttributeCap = 157,
    /// <summary>
    /// <c>XmlError::NameCap</c>: <c>Limits::max_name_len</c>. Per name, and not the total.
    /// </summary>
    XmlErrorNameCap = 158,
    /// <summary>
    /// <c>XmlError::TokenCap</c>: <c>Limits::max_tokens</c>. **The total**, which a per-item cap is not.
    /// </summary>
    XmlErrorTokenCap = 159,
    /// <summary>
    /// <c>XmlError::FormattingCap</c>: <c>limits::MAX_HTML_ACTIVE_FORMATTING</c>: HTML's list of active
    /// formatting elements, which only <c>html</c>'s tree builder keeps.
    /// </summary>
    XmlErrorFormattingCap = 160,
    /// <summary>
    /// <c>XmlError::CloneCap</c>: <c>limits::MAX_HTML_CLONE_BYTES</c>: the attribute bytes <c>html</c>'s tree
    /// builder copies onto clones of formatting elements. A total, per parse.
    /// </summary>
    XmlErrorCloneCap = 161,
    /// <summary>
    /// <c>cbz::RarEntryError::NoSuchEntry</c>: No entry with that index. A caller's bug rather than a file's.
    /// </summary>
    RarEntryErrorNoSuchEntry = 162,
    /// <summary>
    /// <c>cbz::RarEntryError::NotAFile</c>: A directory, or a service record. Neither holds file data.
    /// </summary>
    RarEntryErrorNotAFile = 163,
    /// <summary>
    /// <c>cbz::RarEntryError::Compressed</c>: An entry compressed with RAR 5 methods 1 to 5.
    /// </summary>
    RarEntryErrorCompressed = 164,
    /// <summary>
    /// <c>cbz::RarEntryError::Solid</c>: An entry whose dictionary is the entry before it.
    /// </summary>
    RarEntryErrorSolid = 165,
    /// <summary>
    /// <c>cbz::RarEntryError::Encrypted</c>: An entry whose data is enciphered.
    /// </summary>
    RarEntryErrorEncrypted = 166,
    /// <summary>
    /// <c>cbz::RarEntryError::Truncated</c>: The archive ends before the entry's declared size.
    /// </summary>
    RarEntryErrorTruncated = 167,
    /// <summary>
    /// <c>cbz::RarEntryError::CrcMismatch</c>: The recorded CRC-32 does not match the bytes.
    /// </summary>
    RarEntryErrorCrcMismatch = 168,
    /// <summary>
    /// <c>cbz::RarError::NotARar</c>: No RAR signature at offset zero.
    /// </summary>
    RarErrorNotARar = 169,
    /// <summary>
    /// <c>cbz::RarError::Rar4</c>: The RAR 4 signature, which this build recognises and does not read.
    /// </summary>
    RarErrorRar4 = 170,
    /// <summary>
    /// <c>cbz::RarError::MultiVolume</c>: One volume of a multi-volume set.
    /// </summary>
    RarErrorMultiVolume = 171,
    /// <summary>
    /// <c>cbz::RarError::Encrypted</c>: An encrypted archive: the headers themselves are enciphered, so there
    /// is nothing to walk.
    /// </summary>
    RarErrorEncrypted = 172,
    /// <summary>
    /// <c>cbz::RarError::FirstHeaderCorrupt</c>: The first header does not checksum, so there is no chain to follow.
    /// </summary>
    RarErrorFirstHeaderCorrupt = 173,
    /// <summary>
    /// <c>cbz::RarError::TooManyEntries</c>: Past <c>Limits::max_entries</c>.
    /// </summary>
    RarErrorTooManyEntries = 174,
    /// <summary>
    /// <c>cbz::SevenZipEntryError::NoSuchEntry</c>: No entry with that index. A caller's bug rather than a file's.
    /// </summary>
    SevenZipEntryErrorNoSuchEntry = 175,
    /// <summary>
    /// <c>cbz::SevenZipEntryError::NotAFile</c>: A directory, or an "anti-file" (a deletion marker in an incremental
    /// archive). Neither holds bytes.
    /// </summary>
    SevenZipEntryErrorNotAFile = 176,
    /// <summary>
    /// <c>cbz::SevenZipEntryError::FolderFailed</c>: The folder this entry lives in would not decompress.
    /// </summary>
    SevenZipEntryErrorFolderFailed = 177,
    /// <summary>
    /// <c>cbz::SevenZipEntryError::Bzip2Failed</c>: The folder's bzip2 stream would not decode — the same sentence as
    /// <c>EntryError::FolderFailed</c> for coder <c>040202</c>, carrying bzip2's own
    /// reason, which includes its block and stream CRCs failing.
    /// </summary>
    SevenZipEntryErrorBzip2Failed = 178,
    /// <summary>
    /// <c>cbz::SevenZipEntryError::PpmdFailed</c>: The folder's PPMd stream would not decode, carrying the model's
    /// reason — properties outside 7-Zip's ranges, an arena past the cap, or
    /// a stream the model cannot follow.
    /// </summary>
    SevenZipEntryErrorPpmdFailed = 179,
    /// <summary>
    /// <c>cbz::SevenZipEntryError::Bcj2Failed</c>: The folder's BCJ2 streams are not ones BCJ2's encoder wrote: its
    /// decision stream does not start as a range-coded stream (its first byte
    /// is not zero, or its initial code is <c>FFFFFFFF</c>), or the header declares
    /// the streams other coders decode for it longer than its output could
    /// have read — main, call and jump past the output and three bytes
    /// between them, or the decisions past the output and five. The second is
    /// refused before any of those streams is decoded. (One of BCJ2's streams
    /// running out before its output is <c>EntryError::Truncated</c>.)
    /// </summary>
    SevenZipEntryErrorBcj2Failed = 180,
    /// <summary>
    /// <c>cbz::SevenZipEntryError::CrcMismatch</c>: The folder decompressed and this entry's CRC-32 does not match what the
    /// archive recorded.
    /// </summary>
    SevenZipEntryErrorCrcMismatch = 181,
    /// <summary>
    /// <c>cbz::SevenZipEntryError::Truncated</c>: The folder decompressed to fewer bytes than the substream table says
    /// this entry occupies.
    /// </summary>
    SevenZipEntryErrorTruncated = 182,
    /// <summary>
    /// <c>cbz::SevenZipEntryError::UnsupportedCoder</c>: The archive's coder is one this build does not implement, discovered at
    /// read rather than at open because another folder was readable.
    /// </summary>
    SevenZipEntryErrorUnsupportedCoder = 183,
    /// <summary>
    /// <c>cbz::SevenZipEntryError::TooLarge</c>: The folder's output is past <c>Limits::max_unpacked</c>.
    /// </summary>
    SevenZipEntryErrorTooLarge = 184,
    /// <summary>
    /// <c>cbz::SevenZipError::NotA7z</c>: No <c>7z\xBC\xAF\x27\x1C</c> at offset zero, or a file too short to hold a
    /// signature header.
    /// </summary>
    SevenZipErrorNotA7z = 185,
    /// <summary>
    /// <c>cbz::SevenZipError::StartHeaderCorrupt</c>: The start header's own CRC-32 does not match, so the offset and length
    /// of the real header cannot be trusted to point anywhere.
    /// </summary>
    SevenZipErrorStartHeaderCorrupt = 186,
    /// <summary>
    /// <c>cbz::SevenZipError::HeaderOutOfRange</c>: The header is past <c>Limits::max_unpacked</c>, or points outside the file.
    /// </summary>
    SevenZipErrorHeaderOutOfRange = 187,
    /// <summary>
    /// <c>cbz::SevenZipError::BadHeader</c>: The header decompressed but is not the grammar — a property id out of
    /// place, a count that does not match, a <c>NUMBER</c> that runs off the end.
    /// </summary>
    SevenZipErrorBadHeader = 188,
    /// <summary>
    /// <c>cbz::SevenZipError::HeaderCrcMismatch</c>: The header's own CRC-32 does not match.
    /// </summary>
    SevenZipErrorHeaderCrcMismatch = 189,
    /// <summary>
    /// <c>cbz::SevenZipError::TooManyEntries</c>: Past <c>Limits::max_entries</c>, <c>Limits::max_folders</c> or
    /// <c>Limits::max_coders</c>.
    /// </summary>
    SevenZipErrorTooManyEntries = 190,
    /// <summary>
    /// <c>cbz::SevenZipError::UnsupportedCoder</c>: A coder this build does not implement, by its 7z method id.
    /// </summary>
    SevenZipErrorUnsupportedCoder = 191,
    /// <summary>
    /// <c>cbz::SevenZipError::Encrypted</c>: AES-256 (<c>06F10701</c>). A named non-goal, shared with <c>tinker-pdf-zip</c>.
    /// </summary>
    SevenZipErrorEncrypted = 192,
    /// <summary>
    /// <c>cbz::SevenZipError::NotAChain</c>: A folder whose coder graph is not a tree this build can walk: a coder
    /// with more than one output, an in-stream fed twice or by nothing, a
    /// bind pair naming a stream that does not exist, a cycle, or a coder this
    /// build reads declaring stream counts that are not its own (BCJ2 has four
    /// inputs, every other coder one).
    /// </summary>
    SevenZipErrorNotAChain = 193,
    /// <summary>
    /// <c>cbz::SevenZipError::HeaderNotDecodable</c>: The header decompressed to something, and it was not a header.
    /// </summary>
    SevenZipErrorHeaderNotDecodable = 194,
    /// <summary>
    /// <c>cbz::TarEntryError::NoSuchEntry</c>: No entry with that index. A caller's bug rather than a file's.
    /// </summary>
    TarEntryErrorNoSuchEntry = 195,
    /// <summary>
    /// <c>cbz::TarEntryError::Sparse</c>: A sparse file (GNU type <c>S</c>, or PAX <c>GNU.sparse.*</c>).
    /// </summary>
    TarEntryErrorSparse = 196,
    /// <summary>
    /// <c>cbz::TarEntryError::MultiVolume</c>: A multi-volume continuation (GNU type <c>M</c>). The fragment that happens
    /// to be here is not the file.
    /// </summary>
    TarEntryErrorMultiVolume = 197,
    /// <summary>
    /// <c>cbz::TarEntryError::NotAFile</c>: An entry that holds no file data: a directory, a link, a device node,
    /// or a type flag this build does not know.
    /// </summary>
    TarEntryErrorNotAFile = 198,
    /// <summary>
    /// <c>cbz::TarEntryError::Truncated</c>: The archive ends before the entry's declared size.
    /// </summary>
    TarEntryErrorTruncated = 199,
    /// <summary>
    /// <c>cbz::TarError::NotATar</c>: The first header carries no <c>ustar</c> magic, or the file is shorter than
    /// one header block.
    /// </summary>
    TarErrorNotATar = 200,
    /// <summary>
    /// <c>cbz::TarError::TooManyEntries</c>: Past <c>Limits::max_entries</c>.
    /// </summary>
    TarErrorTooManyEntries = 201,
    /// <summary>
    /// <c>cbz::ZipEntryError::NoSuchEntry</c>: No entry with that index. A caller's bug rather than a file's.
    /// </summary>
    ZipEntryErrorNoSuchEntry = 202,
    /// <summary>
    /// <c>cbz::ZipEntryError::Encrypted</c>: General-purpose bit 0. ZipCrypto and the AES extensions are non-goals.
    /// </summary>
    ZipEntryErrorEncrypted = 203,
    /// <summary>
    /// <c>cbz::ZipEntryError::UnsupportedMethod</c>: A compression method other than stored or deflated, named — or method
    /// 14, 12 or 93 through <c>Archive::read</c>, which carries no decoder for
    /// any of them, and 12 or 93 through <c>Archive::read_with</c>, whose
    /// decoder is LZMA's alone.
    /// </summary>
    ZipEntryErrorUnsupportedMethod = 204,
    /// <summary>
    /// <c>cbz::ZipEntryError::LzmaHeader</c>: A method-14 entry whose APPNOTE 5.8.8 header is not one an LZMA
    /// decoder can start from: shorter than its nine bytes, a properties size
    /// other than five, or a <c>lc</c>/<c>lp</c>/<c>pb</c> byte outside the range the format
    /// can encode (or, from the decoder, one whose <c>lc + lp</c> is past 4).
    /// </summary>
    ZipEntryErrorLzmaHeader = 205,
    /// <summary>
    /// <c>cbz::ZipEntryError::NoChecksum</c>: The archive recorded no CRC for this entry that could be found, so
    /// there is nothing to check the bytes against and they are not handed
    /// back unchecked.
    /// </summary>
    ZipEntryErrorNoChecksum = 206,
    /// <summary>
    /// <c>cbz::ZipEntryError::LocalHeaderLost</c>: The local file header the directory pointed at is not there.
    /// </summary>
    ZipEntryErrorLocalHeaderLost = 207,
    /// <summary>
    /// <c>cbz::ZipEntryError::Truncated</c>: The entry's data runs past the end of the archive, or its deflate
    /// stream ended in the middle of a block.
    /// </summary>
    ZipEntryErrorTruncated = 208,
    /// <summary>
    /// <c>cbz::ZipEntryError::Corrupt</c>: The deflate stream was structurally invalid.
    /// </summary>
    ZipEntryErrorCorrupt = 209,
    /// <summary>
    /// <c>cbz::ZipEntryError::UnsupportedFeature</c>: A method-12 or method-93 stream asking for a feature of its own format
    /// that the decoder handed to <c>Archive::read_coded</c> refuses by name —
    /// see <c>MethodFeature</c>.
    /// </summary>
    ZipEntryErrorUnsupportedFeature = 210,
    /// <summary>
    /// <c>cbz::ZipEntryError::OversizedStream</c>: The stream had more to give than the entry's declared uncompressed
    /// size. The declaration is what bounded the decode, so the excess is
    /// evidence the declaration was a lie rather than a size to allocate for.
    /// </summary>
    ZipEntryErrorOversizedStream = 211,
    /// <summary>
    /// <c>cbz::ZipEntryError::SizeMismatch</c>: What came out is not the length that was declared.
    /// </summary>
    ZipEntryErrorSizeMismatch = 212,
    /// <summary>
    /// <c>cbz::ZipEntryError::ChecksumMismatch</c>: The CRC-32 of the data is not the one the archive recorded. **The
    /// entry is refused, not warned about**: this is the only check that is ever
    /// made of bytes that are passed through untouched.
    /// </summary>
    ZipEntryErrorChecksumMismatch = 213,
    /// <summary>
    /// <c>cbz::ZipEntryError::EntryTooLarge</c>: The entry's declared size is at or past <c>Limits::max_entry_bytes</c>, so
    /// it was refused before anything was inflated. Per-entry, and not the
    /// archive's total.
    /// </summary>
    ZipEntryErrorEntryTooLarge = 214,
    /// <summary>
    /// <c>cbz::ZipEntryError::ArchiveBudgetSpent</c>: <c>Limits::max_inflated_total</c> is spent. The archive's total, which a
    /// per-entry cap is not.
    /// </summary>
    ZipEntryErrorArchiveBudgetSpent = 215,
    /// <summary>
    /// <c>cbz::ZipError::NotAZip</c>: Not a ZIP at all: no end-of-central-directory record and no local file
    /// header anywhere in the bytes.
    /// </summary>
    ZipErrorNotAZip = 216,
    /// <summary>
    /// <c>cbz::ZipError::Damaged</c>: ZIP structure is present and nothing could be recovered from it.
    /// </summary>
    ZipErrorDamaged = 217,
    /// <summary>
    /// <c>cbz::ZipError::MultiDisk</c>: Spanned or multi-disk. A disk number other than zero refuses the
    /// archive rather than reading the fragment that happens to be here.
    /// </summary>
    ZipErrorMultiDisk = 218,
    /// <summary>
    /// <c>cbz::ZipError::Zip64OutOfBounds</c>: A Zip64 locator or record declares a size or offset the archive cannot
    /// contain, or one this platform's <c>usize</c> cannot hold.
    /// </summary>
    ZipErrorZip64OutOfBounds = 219,
    /// <summary>
    /// <c>cbz::ZipError::TooManyEntries</c>: More entries than <c>Limits::max_entries</c>. The archive is refused
    /// rather than truncated to the cap: a truncated entry list is a document
    /// with pages missing from the end and nothing saying so.
    /// </summary>
    ZipErrorTooManyEntries = 220,
    /// <summary>
    /// <c>epub::obfuscation::KeyDefect::NoIdentifier</c>: The package document has no unique identifier, so §4.4.3's key has no
    /// input at all.
    /// </summary>
    KeyDefectNoIdentifier = 221,
    /// <summary>
    /// <c>epub::obfuscation::KeyDefect::IdentifierIsNotAUuid</c>: The unique identifier is not a UUID, which Adobe's algorithm requires
    /// and OCF's does not.
    /// </summary>
    KeyDefectIdentifierIsNotAUuid = 222,
    /// <summary>
    /// <c>epub::ocf::PathDefect::Empty</c>: Nothing, or nothing left after resolution.
    /// </summary>
    PathDefectEmpty = 223,
    /// <summary>
    /// <c>epub::ocf::PathDefect::TooLong</c>: Past <c>MAX_OCF_PATH_LEN</c>.
    /// </summary>
    PathDefectTooLong = 224,
    /// <summary>
    /// <c>epub::ocf::PathDefect::Absolute</c>: A leading <c>/</c>. §4.2.3's paths are relative to the container root and a
    /// container has no absolute one.
    /// </summary>
    PathDefectAbsolute = 225,
    /// <summary>
    /// <c>epub::ocf::PathDefect::Scheme</c>: The first segment carries a <c>:</c>, which is how a scheme is spelled — an
    /// <c>http:</c> or a <c>data:</c> reference names something outside the container,
    /// and this engine performs no I/O of any kind.
    /// </summary>
    PathDefectScheme = 226,
    /// <summary>
    /// <c>epub::ocf::PathDefect::ClimbsOut</c>: A <c>..</c> that climbs above the container root.
    /// </summary>
    PathDefectClimbsOut = 227,
    /// <summary>
    /// <c>epub::ocf::PathDefect::EmptySegment</c>: An empty segment: <c>a//b</c>, or a trailing <c>/</c> naming a directory.
    /// </summary>
    PathDefectEmptySegment = 228,
    /// <summary>
    /// <c>epub::ocf::PathDefect::RestrictedCharacter</c>: One of §4.2.3's forbidden characters: <c>" * : &lt; &gt; ? \ |</c>, a C0 or C1
    /// control, <c>DEL</c>, a <c>.</c> as a name's last character, or a <c>/</c> that arrived
    /// by percent-escape and would otherwise become a separator after the fact.
    /// </summary>
    PathDefectRestrictedCharacter = 229,
    /// <summary>
    /// <c>epub::package::FallbackDefect::NoFallback</c>: The item is not a content document and names no <c>fallback</c>.
    /// </summary>
    FallbackDefectNoFallback = 230,
    /// <summary>
    /// <c>epub::package::FallbackDefect::Unresolved</c>: A <c>fallback</c> names an <c>id</c> the manifest does not hold.
    /// </summary>
    FallbackDefectUnresolved = 231,
    /// <summary>
    /// <c>epub::package::FallbackDefect::Cyclic</c>: The chain revisits an item it has already been through.
    /// </summary>
    FallbackDefectCyclic = 232,
    /// <summary>
    /// <c>epub::package::FallbackDefect::TooDeep</c>: The chain is longer than <c>MAX_EPUB_FALLBACK_DEPTH</c>.
    /// </summary>
    FallbackDefectTooDeep = 233,
    /// <summary>
    /// <c>xps::opc::PackageDefect::Missing</c>: No part of that name — or the name was truncated by the archive reader,
    /// which makes it a different name from the one the package holds.
    /// </summary>
    XpsOpcPackageDefectMissing = 234,
    /// <summary>
    /// <c>xps::opc::PackageDefect::Entry</c>: The archive refused the entry: encrypted, a checksum failure, a
    /// truncation, a method OPC 7.3.6 forbids anyway.
    /// </summary>
    XpsOpcPackageDefectEntry = 235,
    /// <summary>
    /// <c>xps::opc::PackageDefect::Unreadable</c>: The bytes are not the markup this part must hold.
    /// </summary>
    XpsOpcPackageDefectUnreadable = 236,
    /// <summary>
    /// <c>xps::opc::PackageProblem::Interleaved</c>: Pieces (7.2.4) that do not assemble into a part: a piece number missing
    /// or repeated, no <c>.last</c> piece or one that is not the highest, a number
    /// with a leading zero, a piece name that is not one, or a part stored
    /// both whole and in pieces. Refused rather than half-assembled, since the
    /// package does not determine the part's bytes. An interleaved package
    /// whose pieces **do** assemble is read — see the module's header.
    /// </summary>
    PackageProblemInterleaved = 237,
    /// <summary>
    /// <c>xps::opc::PackageProblem::InvalidPartName</c>: An item that is not a part name and is not the content-types item.
    /// </summary>
    PackageProblemInvalidPartName = 238,
    /// <summary>
    /// <c>xps::opc::PackageProblem::AmbiguousPartNames</c>: 6.2.2.3: two names equal under ASCII case folding, or one derivable from
    /// another. Refused rather than resolved to whichever came first, because
    /// "whichever came first" is directory order.
    /// </summary>
    PackageProblemAmbiguousPartNames = 239,
    /// <summary>
    /// <c>xps::opc::PackageProblem::TooManyParts</c>: More parts than the cap allows.
    /// </summary>
    PackageProblemTooManyParts = 240,
    /// <summary>
    /// <c>ArticleError::NoCatalog</c>: The document has no catalog to list them.
    /// </summary>
    ArticleErrorNoCatalog = 241,
    /// <summary>
    /// <c>ArticleError::NoBeads</c>: A thread with no bead, and Table 160 has each name its first.
    /// </summary>
    ArticleErrorNoBeads = 242,
    /// <summary>
    /// <c>ArticleError::NoSuchPage</c>: A bead on a page that the document does not have.
    /// </summary>
    ArticleErrorNoSuchPage = 243,
    /// <summary>
    /// <c>ArticleError::NoArea</c>: A bead whose rectangle has no area, or a side that is no number.
    /// </summary>
    ArticleErrorNoArea = 244,
    /// <summary>
    /// <c>AttachError::NoCatalog</c>: The trailer has no <c>/Root</c> naming a catalog.
    /// </summary>
    AttachErrorNoCatalog = 245,
    /// <summary>
    /// <c>AttachError::NameTaken</c>: A file is already filed under this name. Two entries under one key is
    /// a tree a reader resolves by whichever it reaches first, so which file
    /// the caller meant is theirs to decide.
    /// </summary>
    AttachErrorNameTaken = 246,
    /// <summary>
    /// <c>AttachError::NotAttached</c>: No file is filed under this name.
    /// </summary>
    AttachErrorNotAttached = 247,
    /// <summary>
    /// <c>AttachError::NameShared</c>: The document has more than one file filed under this name, and which of them is
    /// meant is not to be told by it.
    /// </summary>
    AttachErrorNameShared = 248,
    /// <summary>
    /// <c>AttachError::Unreadable</c>: What is filed under this name has no bytes to read: the specification of a file that
    /// is not in the document, or a stream that is missing or that this build cannot
    /// decode.
    /// </summary>
    AttachErrorUnreadable = 249,
    /// <summary>
    /// <c>AttachError::MimeType</c>: The MIME type is empty or carries a byte a name should not: a space,
    /// a control character or anything outside ASCII.
    /// </summary>
    AttachErrorMimeType = 250,
    /// <summary>
    /// <c>AttachError::Date</c>: A date with a field out of range (7.9.4): a year outside 0 to 9999, a
    /// month outside 1 to 12, and so on.
    /// </summary>
    AttachErrorDate = 251,
    /// <summary>
    /// <c>AttachError::Tree</c>: The tree writer refused the entries: more than a reader walks, or a tree
    /// in the document that goes on past what is read of it.
    /// </summary>
    AttachErrorTree = 252,
    /// <summary>
    /// <c>CompareError::Unreadable</c>: One of them cannot be read: it is encrypted, and no password has opened
    /// it or no handler of this build does.
    /// </summary>
    CompareErrorUnreadable = 253,
    /// <summary>
    /// <c>JournalError::NotKept</c>: The editor keeps no journal (<c>DocumentEditor::keep_journal</c>).
    /// </summary>
    JournalErrorNotKept = 254,
    /// <summary>
    /// <c>JournalError::Unfinished</c>: An operation has begun and not ended.
    /// </summary>
    JournalErrorUnfinished = 255,
    /// <summary>
    /// <c>JournalError::OtherBytes</c>: The journal is not one of these bytes. To write: they are neither what the editor's
    /// document was opened from nor an update of it. To read: they are not the ones the
    /// journal was written for.
    /// </summary>
    JournalErrorOtherBytes = 256,
    /// <summary>
    /// <c>JournalError::WouldDecrypt</c>: It would write what came out of an encrypted document in the clear, beside a
    /// document that is not encrypted, or was not opened with its password.
    /// </summary>
    JournalErrorWouldDecrypt = 257,
    /// <summary>
    /// <c>JournalError::Locked</c>: It is encrypted, and the document has not been opened with its password; or it was
    /// written of a document that had not been, and this one is.
    /// </summary>
    JournalErrorLocked = 258,
    /// <summary>
    /// <c>JournalError::NotAJournal</c>: It is no journal.
    /// </summary>
    JournalErrorNotAJournal = 259,
    /// <summary>
    /// <c>JournalError::Version</c>: It is one of another version, this one.
    /// </summary>
    JournalErrorVersion = 260,
    /// <summary>
    /// <c>JournalError::Damaged</c>: It is not whole, or not as it was written.
    /// </summary>
    JournalErrorDamaged = 261,
    /// <summary>
    /// <c>JournalError::TooLarge</c>: It holds more than is read of one: an object larger than one of a document may be,
    /// or more objects than <c>limits::MAX_JOURNAL_STRUCTURE</c> lets it come to.
    /// </summary>
    JournalErrorTooLarge = 262,
    /// <summary>
    /// <c>JournalError::SourceUnavailable</c>: The bytes of the document, which is streamed, cannot all be had from its source.
    /// </summary>
    JournalErrorSourceUnavailable = 263,
    /// <summary>
    /// <c>MergeRefusal</c>: Which document was not put in, and why. None was.
    /// </summary>
    MergeRefusal = 264,
    /// <summary>
    /// <c>RepairError::Locked</c>: It is encrypted and no password has opened it: what its object streams hold
    /// cannot be found.
    /// </summary>
    RepairErrorLocked = 265,
    /// <summary>
    /// <c>RepairError::NoObjects</c>: Not one object is found in it.
    /// </summary>
    RepairErrorNoObjects = 266,
    /// <summary>
    /// <c>RepairError::SourceUnavailable</c>: The bytes of a streamed document cannot all be fetched.
    /// </summary>
    RepairErrorSourceUnavailable = 267,
    /// <summary>
    /// <c>SampleRefusal::NotAnImage</c>: The reference reaches no stream of <c>/Subtype /Image</c>.
    /// </summary>
    SampleRefusalNotAnImage = 268,
    /// <summary>
    /// <c>SampleRefusal::Geometry</c>: The dictionary states no positive 32-bit <c>/Width</c> and <c>/Height</c>, none
    /// of the five depths 8.9.5.1 allows for an image no codec coded, or a
    /// side past the 65 536 a fax and a JBIG2 image are read to; or, for a
    /// page's thumbnail, more pixels than a page is rendered in.
    /// </summary>
    SampleRefusalGeometry = 269,
    /// <summary>
    /// <c>SampleRefusal::External</c>: The stream's bytes are in another file (7.3.8.2), which a save takes in
    /// where it is asked to (<c>crate::write::SaveOptions::external</c>).
    /// </summary>
    SampleRefusalExternal = 270,
    /// <summary>
    /// <c>SampleRefusal::Filter</c>: The stream goes through a filter that gives no samples here: <c>Crypt</c>,
    /// a name this build does not know, an image codec another filter
    /// follows, or one past the most that are read of a stream's.
    /// </summary>
    SampleRefusalFilter = 271,
    /// <summary>
    /// <c>SampleRefusal::Codec</c>: The image codec's own decoder refused the stream.
    /// </summary>
    SampleRefusalCodec = 272,
    /// <summary>
    /// <c>SampleRefusal::Samples</c>: The filters failed, or gave fewer samples than the geometry asks for.
    /// </summary>
    SampleRefusalSamples = 273,
    /// <summary>
    /// <c>SampleRefusal::ColorSpace</c>: No colour space the samples can be read in: a <c>/ColorSpace</c> whose
    /// components cannot be counted, or none at all where the samples do not
    /// say what they are.
    /// </summary>
    SampleRefusalColorSpace = 274,
    /// <summary>
    /// <c>SampleRefusal::Components</c>: The <c>/ColorSpace</c> has another number of components than the codec's
    /// samples.
    /// </summary>
    SampleRefusalComponents = 275,
    /// <summary>
    /// <c>SampleRefusal::Stencil</c>: A stencil mask (8.9.6.2) stored as a JPEG, which has no one bit a
    /// pixel, or as a JPEG 2000 image, which is read for its colour alone.
    /// </summary>
    SampleRefusalStencil = 276,
    /// <summary>
    /// <c>SampleRefusal::CodestreamColour</c>: A JPEG 2000 image with no <c>/ColorSpace</c> over it, whose own colour
    /// specification (7.4.9) is one no device space is.
    /// </summary>
    SampleRefusalCodestreamColour = 277,
    /// <summary>
    /// <c>SourceMiss</c>: A range a source could not supply.
    /// </summary>
    SourceMissError = 278,
    /// <summary>
    /// <c>SpawnError::NoSuchTemplate</c>: The document has no template of this name.
    /// </summary>
    SpawnErrorNoSuchTemplate = 279,
    /// <summary>
    /// <c>SpawnError::PastTheEnd</c>: The page would stand past the end of the document.
    /// </summary>
    SpawnErrorPastTheEnd = 280,
    /// <summary>
    /// <c>SpawnError::NameTaken</c>: The page's fields would be under one that is a field to fill in, which can have
    /// none under it (12.7.3.2).
    /// </summary>
    SpawnErrorNameTaken = 281,
    /// <summary>
    /// <c>annotate::AnnotateError::NoPage</c>: The document has no such page.
    /// </summary>
    AnnotateErrorNoPage = 282,
    /// <summary>
    /// <c>annotate::AnnotateError::NoAnnotation</c>: What is to be changed is no annotation: a reference to nothing, or to something
    /// without a <c>/Subtype</c>, which 12.5.2 requires of one.
    /// </summary>
    AnnotateErrorNoAnnotation = 283,
    /// <summary>
    /// <c>annotate::AnnotateError::Incomplete</c>: What was given was itself read incompletely (<c>Annotation::incomplete</c>), so
    /// writing it would leave out what the reader did.
    /// </summary>
    AnnotateErrorIncomplete = 284,
    /// <summary>
    /// <c>annotate::AnnotateError::Payload</c>: <c>Annotation::payload</c> is not that of <c>Annotation::kind</c>: the entries of
    /// another subtype.
    /// </summary>
    AnnotateErrorPayload = 285,
    /// <summary>
    /// <c>annotate::AnnotateError::Invalid</c>: An entry's value is one its table does not allow.
    /// </summary>
    AnnotateErrorInvalid = 286,
    /// <summary>
    /// <c>bookmarks::ImportError</c>: Why a text is no outline (<c>import</c>).
    /// </summary>
    BookmarksImportError = 287,
    /// <summary>
    /// <c>geo::GeoError::NoMap</c>: The viewport has no map: no measure, or one of another kind.
    /// </summary>
    GeoErrorNoMap = 288,
    /// <summary>
    /// <c>geo::GeoError::Scene</c>: The map is a scene's, whose positions are points of its own space.
    /// </summary>
    GeoErrorScene = 289,
    /// <summary>
    /// <c>geo::GeoError::NoArea</c>: The box has no area, or a corner that is not finite.
    /// </summary>
    GeoErrorNoArea = 290,
    /// <summary>
    /// <c>geo::GeoError::Unregistered</c>: The places the map states do not say where it lies: fewer than three
    /// positions have one, or those that have are all on one line, or the
    /// map's own projection does not hold them.
    /// </summary>
    GeoErrorUnregistered = 291,
    /// <summary>
    /// <c>geo::GeoError::NoSystem</c>: The map does not say which coordinate system it is in.
    /// </summary>
    GeoErrorNoSystem = 292,
    /// <summary>
    /// <c>geo::GeoError::Code</c>: The map states its coordinate system by this code of the EPSG registry
    /// alone, and no copy of the registry is carried.
    /// </summary>
    GeoErrorCode = 293,
    /// <summary>
    /// <c>geo::GeoError::Definition</c>: The text that defines the map's coordinate system is not understood:
    /// what stopped it, in words.
    /// </summary>
    GeoErrorDefinition = 294,
    /// <summary>
    /// <c>geo::GeoError::Geographic</c>: The map is in a geographic system, which has no eastings and northings.
    /// </summary>
    GeoErrorGeographic = 295,
    /// <summary>
    /// <c>geo::GeoError::OffTheMap</c>: The point shows no place, or the place is shown at no point: it is past
    /// a pole, or where the map's projection holds nothing.
    /// </summary>
    GeoErrorOffTheMap = 296,
    /// <summary>
    /// <c>geo::GeoError::NoTransformation</c>: The definition does not say how its datum lies about WGS 84.
    /// </summary>
    GeoErrorNoTransformation = 297,
    /// <summary>
    /// <c>geometry::GeometryError::NoPage</c>: A page was named that the document does not have.
    /// </summary>
    GeometryErrorNoPage = 298,
    /// <summary>
    /// <c>geometry::GeometryError::Setting</c>: A setting, which this names, is no number, or not one a page can be
    /// changed by.
    /// </summary>
    GeometryErrorSetting = 299,
    /// <summary>
    /// <c>geometry::GeometryError::NoRoom</c>: The box would have no room on a page, or nothing would be left of one.
    /// </summary>
    GeometryErrorNoRoom = 300,
    /// <summary>
    /// <c>geometry::GeometryError::Unreadable</c>: The document as the editor has it could not be read.
    /// </summary>
    GeometryErrorUnreadable = 301,
    /// <summary>
    /// <c>geometry::GeometryError::Page</c>: What a page is could not be written.
    /// </summary>
    GeometryErrorPage = 302,
    /// <summary>
    /// <c>impose::ImposeError::NoPage</c>: The document has no page at a place that was given.
    /// </summary>
    ImposeErrorNoPage = 303,
    /// <summary>
    /// <c>impose::ImposeError::Empty</c>: A page shows nothing: its crop box has no area.
    /// </summary>
    ImposeErrorEmpty = 304,
    /// <summary>
    /// <c>impose::ImposeError::Setting</c>: A setting, which this names, is no number, or not one a sheet can be
    /// laid out or drawn with.
    /// </summary>
    ImposeErrorSetting = 305,
    /// <summary>
    /// <c>impose::ImposeError::NoRoom</c>: What stays blank of a sheet leaves no room for a page.
    /// </summary>
    ImposeErrorNoRoom = 306,
    /// <summary>
    /// <c>impose::ImposeError::TooMany</c>: There would be more sheets than a document can have pages.
    /// </summary>
    ImposeErrorTooMany = 307,
    /// <summary>
    /// <c>impose::ImposeError::NoSheets</c>: There are no sheets to draw.
    /// </summary>
    ImposeErrorNoSheets = 308,
    /// <summary>
    /// <c>impose::ImposeError::Unreadable</c>: The new document could not be read, or something of the pages has not arrived
    /// (<c>OpenError::SourceUnavailable</c>).
    /// </summary>
    ImposeErrorUnreadable = 309,
    /// <summary>
    /// <c>measure::CaptionError::NotADimension</c>: The annotation is no dimension (<c>Annotation::is_dimension</c>).
    /// </summary>
    CaptionErrorNotADimension = 310,
    /// <summary>
    /// <c>measure::CaptionError::Unmeasured</c>: Nothing says what it measures.
    /// </summary>
    CaptionErrorUnmeasured = 311,
    /// <summary>
    /// <c>measure::CaptionError::Annotate</c>: The annotation cannot be written with it.
    /// </summary>
    CaptionErrorAnnotate = 312,
    /// <summary>
    /// <c>measure::MeasureError::NoPage</c>: The document has no such page.
    /// </summary>
    MeasureErrorNoPage = 313,
    /// <summary>
    /// <c>measure::MeasureError::NoViewport</c>: <c>Page::viewports</c> lists no viewport at that place.
    /// </summary>
    MeasureErrorNoViewport = 314,
    /// <summary>
    /// <c>measure::MeasureError::NoObject</c>: The reference names neither a dictionary nor a stream, or a stream
    /// whose data cannot be read.
    /// </summary>
    MeasureErrorNoObject = 315,
    /// <summary>
    /// <c>measure::MeasureError::Incomplete</c>: What was given was itself read incompletely (<c>Viewport::incomplete</c>,
    /// <c>Measured::incomplete</c>), so writing it would take away what the
    /// reader left out. A caller that means to does so by clearing the flag.
    /// </summary>
    MeasureErrorIncomplete = 316,
    /// <summary>
    /// <c>measure::MeasureError::Invalid</c>: An entry's value is one its table does not allow.
    /// </summary>
    MeasureErrorInvalid = 317,
    /// <summary>
    /// <c>measure::Unmeasured::NoMeasure</c>: Nothing says what a length there stands for: no viewport holds the first point,
    /// or the one that does has no measure.
    /// </summary>
    UnmeasuredNoMeasure = 318,
    /// <summary>
    /// <c>measure::Unmeasured::NotAScaleDrawing</c>: The measure is not a scale drawing's but of this <c>/Subtype</c>: <c>GEO</c> for a map.
    /// </summary>
    UnmeasuredNotAScaleDrawing = 319,
    /// <summary>
    /// <c>measure::Unmeasured::NoFormats</c>: The measure has no number formats at this entry of Table 262, <c>D</c> for a
    /// distance, or has something there that converts nothing.
    /// </summary>
    UnmeasuredNoFormats = 320,
    /// <summary>
    /// <c>measure::Unmeasured::AxesDiffer</c>: The measure's axes have factors of their own and no <c>/CYX</c>, so nothing says what
    /// a length along one is in the other's unit: time against temperature, say.
    /// </summary>
    UnmeasuredAxesDiffer = 321,
    /// <summary>
    /// <c>measure::Unmeasured::NothingThere</c>: There is nothing of the kind to measure: an annotation of another subtype than
    /// <c>Line</c>, <c>PolyLine</c>, <c>Polygon</c>, <c>Square</c> and <c>Circle</c>, or one of those without its
    /// points; the area of a line; too few points.
    /// </summary>
    UnmeasuredNothingThere = 322,
    /// <summary>
    /// <c>measure::Unmeasured::NoNumber</c>: It is no number: the slope of a line along <c>y</c>, or more than a number can say.
    /// </summary>
    UnmeasuredNoNumber = 323,
    /// <summary>
    /// <c>measure::Unmeasured::TooLong</c>: What would write it is longer than any text of a measurement.
    /// </summary>
    UnmeasuredTooLong = 324,
    /// <summary>
    /// <c>measure::Unmeasured::Incomplete</c>: The measure, or what is measured, was read incompletely
    /// (<c>Viewport::incomplete</c>, <c>Annotation::incomplete</c>).
    /// </summary>
    UnmeasuredIncomplete = 325,
    /// <summary>
    /// <c>overlay::OverlayError::Pages</c>: A list of the <c>PageMap</c> says no pages its document has.
    /// </summary>
    OverlayErrorPages = 326,
    /// <summary>
    /// <c>overlay::OverlayError::Setting</c>: A setting is no number a page can be laid with, or outside what it may
    /// be: which one.
    /// </summary>
    OverlayErrorSetting = 327,
    /// <summary>
    /// <c>overlay::OverlayError::Refused</c>: The document claims to be PDF/A, and what was to be laid on it is not
    /// allowed in one: each reason.
    /// </summary>
    OverlayErrorRefused = 328,
    /// <summary>
    /// <c>overlay::OverlayError::Unreadable</c>: The document as the editor has it could not be read, or something of either that a
    /// page is laid with has not arrived (<c>OpenError::SourceUnavailable</c>).
    /// </summary>
    OverlayErrorUnreadable = 329,
    /// <summary>
    /// <c>overlay::OverlayError::Page</c>: A page could not be drawn on, or one that was to be laid not be read.
    /// </summary>
    OverlayErrorPage = 330,
    /// <summary>
    /// <c>page_objects::EditError::OtherDocument</c>: The page was read from an editor of another document.
    /// </summary>
    EditErrorOtherDocument = 331,
    /// <summary>
    /// <c>page_objects::EditError::PageGone</c>: The editor no longer has the page.
    /// </summary>
    EditErrorPageGone = 332,
    /// <summary>
    /// <c>page_objects::EditError::Stale</c>: The page's content has changed since it was read, or that of a form it or
    /// what is to be drawn on it draws: read it again.
    /// </summary>
    EditErrorStale = 333,
    /// <summary>
    /// <c>page_objects::EditError::TooLarge</c>: The edits would write more into one stream than the 64 MiB one splice
    /// may (<c>tinker_pdf_content::splice::MAX_REPLACED_BYTES</c>), or as much into
    /// copies of forms, one for each thing the placements of a form come to but
    /// the first: a list for each few of them writes less at once.
    /// </summary>
    EditErrorTooLarge = 334,
    /// <summary>
    /// <c>page_objects::EditError::NoSuchObject</c>: The page draws no such object.
    /// </summary>
    EditErrorNoSuchObject = 335,
    /// <summary>
    /// <c>page_objects::EditError::NoSuchParagraph</c>: The page has no such paragraph.
    /// </summary>
    EditErrorNoSuchParagraph = 336,
    /// <summary>
    /// <c>page_objects::EditError::NotOneParagraph</c>: A text is to name the one paragraph of the page that holds it
    /// (<c>WhichParagraph::Holding</c>), and none does or more than one.
    /// </summary>
    EditErrorNotOneParagraph = 337,
    /// <summary>
    /// <c>page_objects::EditError::Overflow</c>: There is no room for the text in the paragraph's own box, nor in the area given
    /// for more of it (<c>ParagraphEdit::area</c>).
    /// </summary>
    EditErrorOverflow = 338,
    /// <summary>
    /// <c>page_objects::EditError::Removed</c>: An edit names an object an edit before it in the list removed, or one
    /// drawn by a form that was.
    /// </summary>
    EditErrorRemoved = 339,
    /// <summary>
    /// <c>page_objects::EditError::AnotherStream</c>: An object is to be moved to a place in another stream than it is drawn by,
    /// out of its form or into one: a copy drawn there and the object removed do
    /// that.
    /// </summary>
    EditErrorAnotherStream = 340,
    /// <summary>
    /// <c>page_objects::EditError::Entangled</c>: The object cannot be taken apart from what is drawn around it, its
    /// content written as 8.2 does not admit: another object's operators stand
    /// inside its path, or what follows takes from it the point its own path
    /// begins at, or a clip it left waiting. Of a form, what is drawn inside it
    /// cannot be changed there: it is drawn inside a path, or it or a form it is
    /// drawn with draws itself again (8.10.1), which a copy would not.
    /// </summary>
    EditErrorEntangled = 341,
    /// <summary>
    /// <c>page_objects::EditError::ClippingText</c>: The run cannot be drawn so but in a text object of its own, and the one
    /// it stands in clips by all its outlines together (9.3.6), so that ending
    /// it for the run would clip what follows by less.
    /// </summary>
    EditErrorClippingText = 342,
    /// <summary>
    /// <c>page_objects::EditError::SplitsSequence</c>: The run cannot be drawn so but in a text object of its own, and it stands
    /// in a marked-content sequence opened inside the one it is in, which 14.6.1
    /// has end before the text object does.
    /// </summary>
    EditErrorSplitsSequence = 343,
    /// <summary>
    /// <c>page_objects::EditError::Singular</c>: The object is drawn under a matrix that cannot be undone, or is asked to
    /// be drawn under one that draws nothing.
    /// </summary>
    EditErrorSingular = 344,
    /// <summary>
    /// <c>page_objects::EditError::NotText</c>: The object shows no text, which an edit of a run's text or font asks it
    /// to.
    /// </summary>
    EditErrorNotText = 345,
    /// <summary>
    /// <c>page_objects::EditError::NoCode</c>: The font has no code that stands for a character of the text.
    /// </summary>
    EditErrorNoCode = 346,
    /// <summary>
    /// <c>page_objects::EditError::NoGlyph</c>: The font's own program has no glyph for a character of the text: its
    /// face never had one, or a subset left it out.
    /// </summary>
    EditErrorNoGlyph = 347,
    /// <summary>
    /// <c>page_objects::EditError::NoText</c>: The run shows a glyph nothing says the text of, so that what it says
    /// cannot be shown in another font.
    /// </summary>
    EditErrorNoText = 348,
    /// <summary>
    /// <c>page_objects::EditError::PartlyRead</c>: The run is written with more operands than the interpreter reads of one
    /// operator, so that all it shows is not known to show again.
    /// </summary>
    EditErrorPartlyRead = 349,
    /// <summary>
    /// <c>page_objects::EditError::BadNumber</c>: A number asked for is not one its operator admits: one that is not
    /// finite, or a dash below zero or of nothing but zeros.
    /// </summary>
    EditErrorBadNumber = 350,
    /// <summary>
    /// <c>page_objects::EditError::BadColor</c>: A colour asked for gives its space another number of components than the
    /// space has.
    /// </summary>
    EditErrorBadColor = 351,
    /// <summary>
    /// <c>page_objects::EditError::NoSuchResource</c>: An edit names a resource the object's stream does not have.
    /// </summary>
    EditErrorNoSuchResource = 352,
    /// <summary>
    /// <c>page_objects::EditError::NoSuchLayer</c>: What an object is to be put in is no layer of the document: neither a group that it lists
    /// as one nor what several of them decide about (8.11.2).
    /// </summary>
    EditErrorNoSuchLayer = 353,
    /// <summary>
    /// <c>page_objects::EditError::TooDeep</c>: The object is drawn where as many graphics states are saved as the
    /// interpreter holds, 64, so that no <c>q</c> can be opened round it; or what is to
    /// be drawn there draws forms one inside another past the depth it goes to
    /// (<c>tinker_pdf_content::MAX_FORM_DEPTH</c>).
    /// </summary>
    EditErrorTooDeep = 354,
    /// <summary>
    /// <c>page_objects::EditError::Clipped</c>: The place is under a clip that what is to be drawn there is not, and no
    /// operator draws outside it (8.5.4): one that is no shape of three or four
    /// straight sides holding the page, or all that the object paints.
    /// </summary>
    EditErrorClipped = 355,
    /// <summary>
    /// <c>page_objects::EditError::CutByClip</c>: What the run shows of a paragraph is to stand where a clip the run is drawn
    /// under would cut it, and no operator draws outside of one (8.5.4).
    /// </summary>
    EditErrorCutByClip = 356,
    /// <summary>
    /// <c>page_objects::EditError::Hidden</c>: The place is inside a hidden layer (8.11) that what is to be drawn there
    /// is not in, and would never show.
    /// </summary>
    EditErrorHidden = 357,
    /// <summary>
    /// <c>page_objects::EditError::SharedSequence</c>: The object shares a marked-content sequence with others that do not go
    /// with it, and the sequence says which one it is or what it all stands for
    /// — an <c>/MCID</c> (14.7.4.2), an <c>/ActualText</c>, an <c>/Alt</c> or an <c>/E</c> — so that
    /// it can be neither written twice nor parted.
    /// </summary>
    EditErrorSharedSequence = 358,
    /// <summary>
    /// <c>page_objects::EditError::NotWhole</c>: The operators to be drawn do not read as whole objects: an operator
    /// stands where 8.2 does not admit it or has other operands than Annex A
    /// gives it, something is opened and not closed, or closed and not opened,
    /// or nothing is drawn.
    /// </summary>
    EditErrorNotWhole = 359,
    /// <summary>
    /// <c>page_objects::EditError::TiedToPlace</c>: The object was drawn by something the place does not have and no operator
    /// gives it there.
    /// </summary>
    EditErrorTiedToPlace = 360,
    /// <summary>
    /// <c>page_objects::ReadError::NoSuchPage</c>: The document has no such page.
    /// </summary>
    ReadErrorNoSuchPage = 361,
    /// <summary>
    /// <c>page_objects::ReadError::Unreadable</c>: The editor's document could not be read back with its edits.
    /// </summary>
    ReadErrorUnreadable = 362,
    /// <summary>
    /// <c>page_ranges::PageRangeError</c>: Why a list of pages could not be read, or is not one for a document.
    /// </summary>
    PageRangeError = 363,
    /// <summary>
    /// <c>page_ranges::UnevenSides</c>: Sides that are not the two of one stack: there is neither a back to every
    /// front nor one to every front but the last.
    /// </summary>
    UnevenSides = 364,
    /// <summary>
    /// <c>portfolio::PortfolioError::NoCatalog</c>: The trailer has no <c>/Root</c> naming a catalog.
    /// </summary>
    PortfolioErrorNoCatalog = 365,
    /// <summary>
    /// <c>portfolio::PortfolioError::File</c>: The file that is asked for is not one of the document's, or its files cannot be
    /// written anew.
    /// </summary>
    PortfolioErrorFile = 366,
    /// <summary>
    /// <c>portfolio::PortfolioError::FieldKey</c>: A field has no key, or one that another has or that the document needs for itself
    /// (<c>Type</c>).
    /// </summary>
    PortfolioErrorFieldKey = 367,
    /// <summary>
    /// <c>portfolio::PortfolioError::NoSuchField</c>: What is sorted by, or listed of a file or a folder, is under a field that the
    /// portfolio does not have.
    /// </summary>
    PortfolioErrorNoSuchField = 368,
    /// <summary>
    /// <c>portfolio::PortfolioError::WrongKind</c>: What is listed under the field of this key is not of its kind: a text, a date or a
    /// finite number where it lists that, and nothing where it lists what is known of the
    /// file itself.
    /// </summary>
    PortfolioErrorWrongKind = 369,
    /// <summary>
    /// <c>portfolio::PortfolioError::NoNavigator</c>: The files are to be shown by a navigator of the document's own, and it has none.
    /// </summary>
    PortfolioErrorNoNavigator = 370,
    /// <summary>
    /// <c>portfolio::PortfolioError::NoSuchFolder</c>: No folder has this number.
    /// </summary>
    PortfolioErrorNoSuchFolder = 371,
    /// <summary>
    /// <c>portfolio::PortfolioError::FolderNumber</c>: Two folders have this number.
    /// </summary>
    PortfolioErrorFolderNumber = 372,
    /// <summary>
    /// <c>portfolio::PortfolioError::FolderName</c>: A folder's name is none that a file can have: nothing, more than 255 characters, a
    /// control character or one of <c>/ \ : * ? " &lt; &gt; |</c> in it, or a full stop at its end.
    /// </summary>
    PortfolioErrorFolderName = 373,
    /// <summary>
    /// <c>portfolio::PortfolioError::FolderTwice</c>: Two folders that are in one folder have this name, whether its letters are capitals
    /// or not.
    /// </summary>
    PortfolioErrorFolderTwice = 374,
    /// <summary>
    /// <c>portfolio::PortfolioError::FolderInUse</c>: The folder of this number is not among those the portfolio is to have, and this file
    /// is in it.
    /// </summary>
    PortfolioErrorFolderInUse = 375,
    /// <summary>
    /// <c>portfolio::PortfolioError::TooManyFolders</c>: More folders than are read of a document, or one that is further down than is read.
    /// </summary>
    PortfolioErrorTooManyFolders = 376,
    /// <summary>
    /// <c>portfolio::PortfolioError::Date</c>: A date with a part out of range (7.9.4).
    /// </summary>
    PortfolioErrorDate = 377,
    /// <summary>
    /// <c>split::SplitError::Setting</c>: No document can be split by the setting named.
    /// </summary>
    SplitErrorSetting = 378,
    /// <summary>
    /// <c>split::SplitError::NoItems</c>: The document has no outline, or none of its items goes to a page.
    /// </summary>
    SplitErrorNoItems = 379,
    /// <summary>
    /// <c>split::SplitError::Empty</c>: The piece has no pages.
    /// </summary>
    SplitErrorEmpty = 380,
    /// <summary>
    /// <c>split::SplitError::NoPage</c>: The document has no such page.
    /// </summary>
    SplitErrorNoPage = 381,
    /// <summary>
    /// <c>three_d::ArtworkError::NoStream</c>: The annotation names no stream.
    /// </summary>
    ArtworkErrorNoStream = 382,
    /// <summary>
    /// <c>three_d::ArtworkError::Unreadable</c>: The stream's data cannot be read.
    /// </summary>
    ArtworkErrorUnreadable = 383,
    /// <summary>
    /// <c>three_d::ArtworkError::Format</c>: It is in a format that is not read here.
    /// </summary>
    ArtworkErrorFormat = 384,
    /// <summary>
    /// <c>three_d::ArtworkError::Scene</c>: Its bytes are not what they should be.
    /// </summary>
    ArtworkErrorScene = 385,
    /// <summary>
    /// <c>three_d::scene::Refused::CutOff</c>: Its data breaks off.
    /// </summary>
    RefusedCutOff = 386,
    /// <summary>
    /// <c>three_d::scene::Refused::Broken</c>: Its data contradicts itself or points outside its own lists.
    /// </summary>
    RefusedBroken = 387,
    /// <summary>
    /// <c>three_d::scene::Refused::TooLarge</c>: It holds more than its <c>Budget</c> has left, which is
    /// <c>MAX_DECODED_BYTES</c> at the most.
    /// </summary>
    RefusedTooLarge = 388,
    /// <summary>
    /// <c>three_d::scene::Refused::TooLong</c>: It takes more steps than its <c>Budget</c> has left, which
    /// is <c>MAX_DECODE_STEPS</c> at the most, or a
    /// picture more samples, which is
    /// <c>MAX_DRAWN_SAMPLES</c>.
    /// </summary>
    RefusedTooLong = 389,
    /// <summary>
    /// <c>three_d::scene::Refused::Elsewhere</c>: It is in another file, which is not opened.
    /// </summary>
    RefusedElsewhere = 390,
    /// <summary>
    /// <c>three_d::scene::Refused::Undecoded</c>: It is in a format that nothing here decodes. See
    /// <c>Scene::with_decoder</c>.
    /// </summary>
    RefusedUndecoded = 391,
    /// <summary>
    /// <c>three_d::scene::SceneError::NoHeader</c>: They do not begin with the header of a U3D file (ECMA-363 9.4.1).
    /// </summary>
    SceneErrorNoHeader = 392,
    /// <summary>
    /// <c>thumbnails::ThumbnailError::NoSuchPage</c>: A page was asked for that the document does not have.
    /// </summary>
    ThumbnailErrorNoSuchPage = 393,
    /// <summary>
    /// <c>thumbnails::ThumbnailError::Unreadable</c>: The document as it is edited does not open.
    /// </summary>
    ThumbnailErrorUnreadable = 394,
    /// <summary>
    /// <c>AddFieldError::NameMalformed</c>: The name is empty, or one of its partial names is — a leading,
    /// trailing or doubled period (12.7.3.2).
    /// </summary>
    AddFieldErrorNameMalformed = 395,
    /// <summary>
    /// <c>AddFieldError::NameTaken</c>: A field of that fully qualified name exists already, or a group of
    /// them; two fields answering to one name are one field a filler cannot
    /// address.
    /// </summary>
    AddFieldErrorNameTaken = 396,
    /// <summary>
    /// <c>AddFieldError::AncestorIsTerminal</c>: A field on the way down the name is a terminal field, which has
    /// widgets rather than kids (12.7.3.1).
    /// </summary>
    AddFieldErrorAncestorIsTerminal = 397,
    /// <summary>
    /// <c>AddFieldError::NoSuchPage</c>: There is no page at that index.
    /// </summary>
    AddFieldErrorNoSuchPage = 398,
    /// <summary>
    /// <c>AddFieldError::RectUnusable</c>: A rectangle with no area, or with a coordinate that is not a number:
    /// 12.5.2 Table 164 requires a real box to draw in.
    /// </summary>
    AddFieldErrorRectUnusable = 399,
    /// <summary>
    /// <c>AddFieldError::ExportUnusable</c>: A button's export value is empty, is <c>Off</c>, repeats another button's,
    /// or cannot be a name (7.3.5: no NUL byte, and Annex C's 127 bytes).
    /// </summary>
    AddFieldErrorExportUnusable = 400,
    /// <summary>
    /// <c>AddFieldError::NoButtons</c>: A radio group with no buttons.
    /// </summary>
    AddFieldErrorNoButtons = 401,
    /// <summary>
    /// <c>AddFieldError::ValueRefused</c>: An initial value the field would refuse from a user: longer than
    /// <c>/MaxLen</c>, not among a list's options, or not one of the radio
    /// group's export values.
    /// </summary>
    AddFieldErrorValueRefused = 402,
    /// <summary>
    /// <c>AddFieldError::SelectionUnusable</c>: An option that is to start selected or be shown first and that a list box
    /// does not have, or several to start selected in one that takes one.
    /// </summary>
    AddFieldErrorSelectionUnusable = 403,
    /// <summary>
    /// <c>AddFieldError::FlagsContradictKind</c>: Flags that contradict the kind: one of the four bits the kind decides,
    /// Edit on a list box, or Comb on a text field that has no greatest length or
    /// is multiline, a password or a file's name (12.7.4.3 Table 228).
    /// </summary>
    AddFieldErrorFlagsContradictKind = 404,
    /// <summary>
    /// <c>AddFieldError::FontSizeUnusable</c>: A font size that is negative or not a number.
    /// </summary>
    AddFieldErrorFontSizeUnusable = 405,
    /// <summary>
    /// <c>AddFieldError::ColourUnusable</c>: A colour that is not one, three or four numbers from zero to one.
    /// </summary>
    AddFieldErrorColourUnusable = 406,
    /// <summary>
    /// <c>AddFieldError::BorderUnusable</c>: A border with a width that is negative or not a number, or with dashes
    /// that are none, or negative, or all of no length (8.4.3.6).
    /// </summary>
    AddFieldErrorBorderUnusable = 407,
    /// <summary>
    /// <c>AddFieldError::RotationUnusable</c>: A look that is turned by what is not 0, 90, 180 or 270 degrees
    /// (12.5.6.19 Table 189).
    /// </summary>
    AddFieldErrorRotationUnusable = 408,
    /// <summary>
    /// <c>AddFieldError::IconUnusable</c>: A push button's icon that is no form XObject with a box of some size,
    /// and no image XObject.
    /// </summary>
    AddFieldErrorIconUnusable = 409,
    /// <summary>
    /// <c>AddFieldError::NoCatalog</c>: The document has no catalog to hang a form on.
    /// </summary>
    AddFieldErrorNoCatalog = 410,
    /// <summary>
    /// <c>AddFieldRejection</c>: Which of several fields was refused, and why (<c>DocumentEditor::add_fields</c>).
    /// </summary>
    AddFieldRejection = 411,
    /// <summary>
    /// <c>AppendError::NotThisDocument</c>: The editor edits another document than the one handed in: an
    /// update's offsets count from its own document's start, and its trailer
    /// chains to that document's last section, so read after another
    /// document's bytes it names nothing that is there. "The same" is the
    /// same object layer — <c>Document::editor</c>, or a <c>DocumentEditor</c> over
    /// <c>Document::cos</c>'s own handle — and not equal bytes opened again.
    /// </summary>
    AppendErrorNotThisDocument = 412,
    /// <summary>
    /// <c>AppendError::Reopen</c>: The document and its update did not reopen: only a reopen that opens
    /// the whole document again can fail, as <c>crate::Document::open</c> fails,
    /// and a streamed document whose bytes cannot all be fetched for it is
    /// <c>crate::OpenError::SourceUnavailable</c>, naming the range.
    /// </summary>
    AppendErrorReopen = 413,
    /// <summary>
    /// <c>CjkFontError::Name</c>: The font's name is empty.
    /// </summary>
    CjkFontErrorName = 414,
    /// <summary>
    /// <c>CjkFontError::Collection</c>: The registry and ordering are of no collection a predefined CMap of
    /// Unicode codes is over: Adobe's GB1, CNS1, Japan1 and Korea1 (9.7.5.2
    /// Table 118).
    /// </summary>
    CjkFontErrorCollection = 415,
    /// <summary>
    /// <c>CjkFontError::Supplement</c>: No supplement is given, or one the collection does not have.
    /// </summary>
    CjkFontErrorSupplement = 416,
    /// <summary>
    /// <c>CjkFontError::NoTables</c>: This build carries no CMap tables (the font crate's <c>cmap-predefined</c>
    /// feature is off), so it cannot tell which glyph a character has.
    /// </summary>
    CjkFontErrorNoTables = 417,
    /// <summary>
    /// <c>FillError::NoSuchField</c>: No field carries that fully qualified name (12.7.3.2).
    /// </summary>
    FillErrorNoSuchField = 418,
    /// <summary>
    /// <c>FillError::ValueRefused</c>: The field will not take this value: it is read-only (Table 227), the
    /// value is longer than <c>/MaxLen</c>, or a non-editable list does not offer
    /// it. Refusing beats truncating, which hides a data error inside a file
    /// that then looks correctly filled.
    /// </summary>
    FillErrorValueRefused = 419,
    /// <summary>
    /// <c>FillError::FieldUnreadable</c>: The field's own object is not a dictionary, so there is nowhere to put
    /// <c>/V</c>.
    /// </summary>
    FillErrorFieldUnreadable = 420,
    /// <summary>
    /// <c>FillRejection</c>: Which field refused, and why (ruling 10: a warning names its object).
    /// </summary>
    FillRejection = 421,
    /// <summary>
    /// <c>HtmlBoxError::Setting</c>: A setting is no number a box can be laid out or drawn with, is outside what it
    /// may be, or, for <c>layer</c>, is no layer of the document's: which one.
    /// </summary>
    HtmlBoxErrorSetting = 422,
    /// <summary>
    /// <c>HtmlBoxError::Html</c>: The markup or its stylesheet was refused.
    /// </summary>
    HtmlBoxErrorHtml = 423,
    /// <summary>
    /// <c>HtmlBoxError::Refused</c>: The document claims to be PDF/A, and what was to be put on its pages is not
    /// allowed in one: each reason.
    /// </summary>
    HtmlBoxErrorRefused = 424,
    /// <summary>
    /// <c>HtmlBoxError::Claim</c>: The document claims to keep to a standard that does not allow this on its
    /// pages: a link that the document's structure says nothing of.
    /// </summary>
    HtmlBoxErrorClaim = 425,
    /// <summary>
    /// <c>HtmlBoxError::Unreadable</c>: The document as the editor has it could not be read.
    /// </summary>
    HtmlBoxErrorUnreadable = 426,
    /// <summary>
    /// <c>HtmlBoxError::Page</c>: A page is not there, or could not be drawn on.
    /// </summary>
    HtmlBoxErrorPage = 427,
    /// <summary>
    /// <c>HtmlError::StyleRefused</c>: The cascade refused the document: one of <c>tinker-pdf-css</c>'s caps —
    /// elements, rules, declarations, selector matches, a sheet's length — was
    /// spent, by the markup and its own sheets or by the stylesheet the caller
    /// handed over, which is never dropped silently.
    /// </summary>
    HtmlErrorStyleRefused = 428,
    /// <summary>
    /// <c>HtmlError::LayoutRefused</c>: Layout or fragmentation refused it: one of <c>tinker-pdf-layout</c>'s caps
    /// was spent.
    /// </summary>
    HtmlErrorLayoutRefused = 429,
    /// <summary>
    /// <c>HtmlTreeError::NoSuchNode</c>: The tree has no such node: it is another tree's.
    /// </summary>
    HtmlTreeErrorNoSuchNode = 430,
    /// <summary>
    /// <c>HtmlTreeError::NotAnElement</c>: Only an element has an attribute, or something in it, and the node is a text.
    /// </summary>
    HtmlTreeErrorNotAnElement = 431,
    /// <summary>
    /// <c>HtmlTreeError::InsideItself</c>: An element is not put inside itself, or inside something that is in it.
    /// </summary>
    HtmlTreeErrorInsideItself = 432,
    /// <summary>
    /// <c>HtmlTreeError::NoParent</c>: Nothing can be put beside a node that is in no element: the document element,
    /// or one that is in no place.
    /// </summary>
    HtmlTreeErrorNoParent = 433,
    /// <summary>
    /// <c>HtmlTreeError::Name</c>: No markup can spell the name of the element, or of the attribute.
    /// </summary>
    HtmlTreeErrorName = 434,
    /// <summary>
    /// <c>HtmlTreeError::Selector</c>: The selector is not one of CSS's, or is of a kind that is not read here.
    /// </summary>
    HtmlTreeErrorSelector = 435,
    /// <summary>
    /// <c>HtmlTreeError::TooManyMatches</c>: Trying the selector on every element takes more than
    /// <c>tinker_pdf_css::limits::MAX_SELECTOR_MATCHES</c> comparisons.
    /// </summary>
    HtmlTreeErrorTooManyMatches = 436,
    /// <summary>
    /// <c>PageLabelError::NoCatalog</c>: The trailer has no <c>/Root</c> naming a catalog to hang the tree on.
    /// </summary>
    PageLabelErrorNoCatalog = 437,
    /// <summary>
    /// <c>PageLabelError::NoFirstPage</c>: No range starts at page 0. 12.4.2: "the tree shall include a value for
    /// page index 0", because a page before the first range has no label and
    /// a reader shows it as nothing at all.
    /// </summary>
    PageLabelErrorNoFirstPage = 438,
    /// <summary>
    /// <c>PageLabelError::PastLastPage</c>: A range starts at a page the document does not have.
    /// </summary>
    PageLabelErrorPastLastPage = 439,
    /// <summary>
    /// <c>PageLabelError::StartBelowOne</c>: A range numbers from 0 (Table 159: <c>/St</c> shall be at least 1).
    /// </summary>
    PageLabelErrorStartBelowOne = 440,
    /// <summary>
    /// <c>PageLabelError::Tree</c>: The tree writer refused the ranges: two starting at one page, or more
    /// than a reader walks.
    /// </summary>
    PageLabelErrorTree = 441,
    /// <summary>
    /// <c>SaveRefusal::WouldDecrypt</c>: The save would write an encrypted document's plaintext — or what was
    /// copied in from one — with no encryption, without being asked to
    /// decrypt.
    /// </summary>
    SaveRefusalWouldDecrypt = 442,
    /// <summary>
    /// <c>SaveRefusal::OwnerAuthorityNeeded</c>: The save would replace or remove the encryption of a document opened
    /// with the user's authority, from whom the owner withholds permissions:
    /// <c>permissions</c> is what the user holds, and <c>SaveRefusal::withheld</c>
    /// names the rest.
    /// </summary>
    SaveRefusalOwnerAuthorityNeeded = 443,
    /// <summary>
    /// <c>SaveRefusal::NotEncrypted</c>: <c>DocumentEditor::check_decrypt</c> on a document that is not
    /// encrypted.
    /// </summary>
    SaveRefusalNotEncrypted = 444,
    /// <summary>
    /// <c>content_filter::FilterError::NoSuchPage</c>: The document has no such page.
    /// </summary>
    ContentFilterFilterErrorNoSuchPage = 445,
    /// <summary>
    /// <c>content_filter::FilterError::NoSuchStream</c>: The document has no stream there that decodes.
    /// </summary>
    ContentFilterFilterErrorNoSuchStream = 446,
    /// <summary>
    /// <c>content_filter::FilterError::Unreadable</c>: The editor's document could not be read back with its edits, which a
    /// filter that asks for the graphics state needs.
    /// </summary>
    ContentFilterFilterErrorUnreadable = 447,
    /// <summary>
    /// <c>content_filter::FilterError::TooLarge</c>: The filter writes more than 64 MiB beyond what it takes the place of
    /// (<c>tinker_pdf_content::splice::MAX_REPLACED_BYTES</c>), or more than
    /// <c>MAX_DRAWN_BYTES</c> with what the <c>Pass</c> wrote before. Or a rewriting of the whole
    /// document would have more than that to copy before it begins, or more than as much
    /// again for what stays as it was to draw what it drew.
    /// </summary>
    ContentFilterFilterErrorTooLarge = 448,
    /// <summary>
    /// <c>content_filter::FilterError::TooMany</c>: The filter changes one stream in more places than are told apart
    /// (<c>tinker_pdf_content::filter::MAX_PLACES</c>).
    /// </summary>
    ContentFilterFilterErrorTooMany = 449,
    /// <summary>
    /// <c>content_filter::FilterError::NoArea</c>: What is to be kept of the pages, or taken out of them, has no area.
    /// </summary>
    ContentFilterFilterErrorNoArea = 450,
    /// <summary>
    /// <c>form_actions::SubmitError::NoUrl</c>: The action does not say where to.
    /// </summary>
    SubmitErrorNoUrl = 451,
    /// <summary>
    /// <c>form_actions::SubmitError::FileUnread</c>: A field is for a file, and the contents of the one it names are not to be had of
    /// <c>Sender::read</c>.
    /// </summary>
    SubmitErrorFileUnread = 452,
    /// <summary>
    /// <c>form_actions::SubmitError::Data</c>: The data cannot be written in the format that is asked for, there are more of them than
    /// <c>MAX_FORM_DATA_BYTES</c>, or no password has opened the document that has them.
    /// </summary>
    SubmitErrorData = 453,
    /// <summary>
    /// <c>form_actions::SubmitError::DocumentUnread</c>: The document goes along, and its bytes are not all to be had.
    /// </summary>
    SubmitErrorDocumentUnread = 454,
    /// <summary>
    /// <c>form_actions::SubmitError::Save</c>: The document goes along, and may not be written.
    /// </summary>
    SubmitErrorSave = 455,
    /// <summary>
    /// <c>form_actions::SubmitError::Flag</c>: What the flag at this position asks for (Table 237, counted from 1) is not to be told of
    /// the document: 11, the markup annotations that the user made, where it has any and
    /// <c>Sender::user</c> does not say who that is.
    /// </summary>
    SubmitErrorFlag = 456,
    /// <summary>
    /// <c>form_batch::ExportError::NotRepresentable</c>: What the field of this name has, or the name itself, has a character that XML has none
    /// for: a control character other than a tab and the ends of a line. The other formats
    /// have it.
    /// </summary>
    ExportErrorNotRepresentable = 457,
    /// <summary>
    /// <c>form_batch::ExportError::TooLarge</c>: They are more than 2^28 bytes of text.
    /// </summary>
    ExportErrorTooLarge = 458,
    /// <summary>
    /// <c>form_batch::ImportError</c>: Why a text could not be read (<c>FormTable::from_csv</c>, <c>FormTable::from_json</c>,
    /// <c>fields_from_json</c>, <c>import</c>).
    /// </summary>
    FormBatchImportError = 459,
    /// <summary>
    /// <c>form_batch::JoinError::NoCopies</c>: There are none, and a document of nothing is no document.
    /// </summary>
    JoinErrorNoCopies = 460,
    /// <summary>
    /// <c>form_batch::JoinError::Refused</c>: One could not be put in.
    /// </summary>
    JoinErrorRefused = 461,
    /// <summary>
    /// <c>form_batch::JoinError::Unreadable</c>: One is no document once it is saved.
    /// </summary>
    JoinErrorUnreadable = 462,
    /// <summary>
    /// <c>form_data::FdfRejection::Field</c>: A field does not take its value, or there is no such field.
    /// </summary>
    FdfRejectionField = 463,
    /// <summary>
    /// <c>form_data::FdfRejection::Page</c>: A page of the file cannot be made as it has it.
    /// </summary>
    FdfRejectionPage = 464,
    /// <summary>
    /// <c>form_data::FdfRejection::Scripts</c>: The scripts of the file cannot be added to those of the document.
    /// </summary>
    FdfRejectionScripts = 465,
    /// <summary>
    /// <c>form_data::FdfRejection::Annotations</c>: The annotations of the file cannot be put beside those of the document, and why, as
    /// <c>import_annotations</c> has it.
    /// </summary>
    FdfRejectionAnnotations = 466,
    /// <summary>
    /// <c>form_data::FormDataError::NotFdf</c>: The bytes do not parse as a PDF-syntax file at all.
    /// </summary>
    FormDataErrorNotFdf = 467,
    /// <summary>
    /// <c>form_data::FormDataError::NoFdfDictionary</c>: The file parses, but its root has no <c>/FDF</c> dictionary (12.7.7.3.1).
    /// </summary>
    FormDataErrorNoFdfDictionary = 468,
    /// <summary>
    /// <c>form_data::FormDataError::Encrypted</c>: The FDF is encrypted and does not open without its password
    /// (<c>FdfFile::read_with_password</c>, <c>read_fdf_annotations_with_password</c>).
    /// </summary>
    FormDataErrorEncrypted = 469,
    /// <summary>
    /// <c>form_data::FormDataError::WrongPassword</c>: The FDF is encrypted, and this is not its password.
    /// <c>FdfData::read_with_password</c> says which damage to a file looks the same.
    /// </summary>
    FormDataErrorWrongPassword = 470,
    /// <summary>
    /// <c>form_data::FormDataError::UnsupportedEncryption</c>: The FDF is encrypted, and not in a way that a password of it opens here: for the
    /// holders of certificates, by a handler of its own, or by a revision of the encryption of
    /// forms data that is not known (12.7.7.3.1 Table 244).
    /// </summary>
    FormDataErrorUnsupportedEncryption = 471,
    /// <summary>
    /// <c>form_data::FormDataError::Xml</c>: The XML is not well formed, or refused under the reader's bounds.
    /// </summary>
    FormDataErrorXml = 472,
    /// <summary>
    /// <c>form_data::FormDataError::NotXfdf</c>: Well-formed XML whose root is not <c>&lt;xfdf&gt;</c>.
    /// </summary>
    FormDataErrorNotXfdf = 473,
    /// <summary>
    /// <c>form_data::FormDataError::NotRepresentable</c>: A name or value XML 1.0 cannot carry — a control character other than
    /// tab, line feed and carriage return — so no XFDF can hold it. The field
    /// is named.
    /// </summary>
    FormDataErrorNotRepresentable = 474,
    /// <summary>
    /// <c>form_data::FormDataError::TooLarge</c>: Reading the file would hand back more than <c>MAX_FORM_DATA_BYTES</c> of
    /// names, values and warnings. Refused whole, because part of a form's
    /// data imports as a different form. So is what is said of annotations that
    /// comes to more, in a file or in a document.
    /// </summary>
    FormDataErrorTooLarge = 475,
    /// <summary>
    /// <c>form_data::FormDataError::Locked</c>: The document that annotations are taken out of, or put into, or whose
    /// form is to be submitted, is encrypted and no password has opened it.
    /// </summary>
    FormDataErrorLocked = 476,
    /// <summary>
    /// <c>form_data::FormDataError::Unreadable</c>: Bytes of the document that annotations are taken out of, or put into, have
    /// not arrived or cannot be read.
    /// </summary>
    FormDataErrorUnreadable = 477,
    /// <summary>
    /// <c>form_data::FormDataError::NoSuchRevision</c>: The document that annotations are taken out of has no revision of the
    /// number that they are to be new since.
    /// </summary>
    FormDataErrorNoSuchRevision = 478,
    /// <summary>
    /// <c>layout_api::LayoutError::Style</c>: A <c>Style</c> declares what CSS has no such thing as: a property it does not have,
    /// or a value that the property does not take.
    /// </summary>
    LayoutErrorStyle = 479,
    /// <summary>
    /// <c>layout_api::LayoutError::Html</c>: The cascade or the layout refused it at one of its caps.
    /// </summary>
    LayoutErrorHtml = 480,
    /// <summary>
    /// <c>layout_api::LayoutError::Box</c>: The box it was to be laid out in is none that anything can be.
    /// </summary>
    LayoutErrorBox = 481,
    /// <summary>
    /// <c>layout_api::LayoutError::Table</c>: A table that is written as its rows come cannot be (<c>Layout::stream_table</c>).
    /// </summary>
    LayoutErrorTable = 482,
    /// <summary>
    /// <c>layout_api::LayoutError::Sink</c>: What the document goes to as it is made took no more of it
    /// (<c>DocumentBuilder::sink_error</c>).
    /// </summary>
    LayoutErrorSink = 483,
    /// <summary>
    /// <c>media::SoundError::External</c>: It is in a file of its own (<c>Sound::file</c>), which says itself how its samples are
    /// written.
    /// </summary>
    SoundErrorExternal = 484,
    /// <summary>
    /// <c>media::SoundError::Internal</c>: It is in the document, and no other file has it.
    /// </summary>
    SoundErrorInternal = 485,
    /// <summary>
    /// <c>media::SoundError::Compressed</c>: Its samples are compressed by something that no table has: its name.
    /// </summary>
    SoundErrorCompressed = 486,
    /// <summary>
    /// <c>media::SoundError::Encoding</c>: Its samples are written in no way that a table has: its name.
    /// </summary>
    SoundErrorEncoding = 487,
    /// <summary>
    /// <c>media::SoundError::Bits</c>: No sample has so many bits as it says that its samples have: from 1 to 32 are read.
    /// </summary>
    SoundErrorBits = 488,
    /// <summary>
    /// <c>media::SoundError::Channels</c>: No sound has so many channels, or no WAVE file has.
    /// </summary>
    SoundErrorChannels = 489,
    /// <summary>
    /// <c>media::SoundError::Rate</c>: It does not say how many samples there are to a second, or it says what no WAVE file does.
    /// </summary>
    SoundErrorRate = 490,
    /// <summary>
    /// <c>media::SoundError::Unreadable</c>: Its stream does not decode.
    /// </summary>
    SoundErrorUnreadable = 491,
    /// <summary>
    /// <c>media::SoundError::TooLong</c>: The WAVE file would be longer than the longest stream that is decoded
    /// (<c>limits::MAX_DECODED_STREAM</c>).
    /// </summary>
    SoundErrorTooLong = 492,
    /// <summary>
    /// <c>media::SoundError::File</c>: The file it is in is not to be had.
    /// </summary>
    SoundErrorFile = 493,
    /// <summary>
    /// <c>pagination::PaginationError::Token</c>: A token in one of the texts stands for nothing.
    /// </summary>
    PaginationErrorToken = 494,
    /// <summary>
    /// <c>pagination::PaginationError::NoNumber</c>: None of the texts of a Bates numbering has the token <c>{bates}</c>.
    /// </summary>
    PaginationErrorNoNumber = 495,
    /// <summary>
    /// <c>pagination::PaginationError::Style</c>: The style's size or its leading is none text can be set with, or a
    /// document cannot embed one of its fonts.
    /// </summary>
    PaginationErrorStyle = 496,
    /// <summary>
    /// <c>pagination::PaginationError::Refused</c>: The document claims to be PDF/A, and what was to be drawn is not
    /// allowed in one: what the builder refused.
    /// </summary>
    PaginationErrorRefused = 497,
    /// <summary>
    /// <c>pagination::PaginationError::Unreadable</c>: The document as the editor has it could not be read.
    /// </summary>
    PaginationErrorUnreadable = 498,
    /// <summary>
    /// <c>pagination::PaginationError::Page</c>: A page could not be drawn on.
    /// </summary>
    PaginationErrorPage = 499,
    /// <summary>
    /// <c>pagination::TokenError</c>: A token that stands for nothing.
    /// </summary>
    TokenError = 500,
    /// <summary>
    /// <c>review::MigrateError::Compare</c>: The two versions cannot be compared.
    /// </summary>
    MigrateErrorCompare = 501,
    /// <summary>
    /// <c>review::MigrateError::Unreadable</c>: The new version as the editor has it cannot be read, or something of either has not
    /// arrived (<c>OpenError::SourceUnavailable</c>).
    /// </summary>
    MigrateErrorUnreadable = 502,
    /// <summary>
    /// <c>review::SummaryError::NoComments</c>: The document has no comment, or none that is asked for.
    /// </summary>
    SummaryErrorNoComments = 503,
    /// <summary>
    /// <c>review::SummaryError::NoSuchPlace</c>: The document has no such place: it is past its last page.
    /// </summary>
    SummaryErrorNoSuchPlace = 504,
    /// <summary>
    /// <c>review::SummaryError::NoRoom</c>: The margins, or the size of the pages or of the text, leave no room for a line of a
    /// comment.
    /// </summary>
    SummaryErrorNoRoom = 505,
    /// <summary>
    /// <c>review::SummaryError::Refused</c>: The document claims to be PDF/A, and what was to be drawn is not allowed in one:
    /// what the builder refused.
    /// </summary>
    SummaryErrorRefused = 506,
    /// <summary>
    /// <c>review::SummaryError::Unreadable</c>: The document as the editor has it could not be read.
    /// </summary>
    SummaryErrorUnreadable = 507,
    /// <summary>
    /// <c>review::SummaryError::Labels</c>: The document's page labels could not be written.
    /// </summary>
    SummaryErrorLabels = 508,
    /// <summary>
    /// <c>rich_text::RichTextError::Empty</c>: There is nothing in it.
    /// </summary>
    RichTextErrorEmpty = 509,
    /// <summary>
    /// <c>rich_text::RichTextError::TooLarge</c>: Its elements or their styles are more than are read of one text.
    /// </summary>
    RichTextErrorTooLarge = 510,
    /// <summary>
    /// <c>toc::TocError::NoOutline</c>: The document has no outline, or one with no title in it.
    /// </summary>
    TocErrorNoOutline = 511,
    /// <summary>
    /// <c>toc::TocError::NoSuchPlace</c>: The document has no such place: it is past its last page.
    /// </summary>
    TocErrorNoSuchPlace = 512,
    /// <summary>
    /// <c>toc::TocError::NoRoom</c>: The margins, or the size of the pages or of the text, leave no room for
    /// a line of an entry.
    /// </summary>
    TocErrorNoRoom = 513,
    /// <summary>
    /// <c>toc::TocError::Refused</c>: The document claims to be PDF/A, and what was to be drawn is not
    /// allowed in one: what the builder refused.
    /// </summary>
    TocErrorRefused = 514,
    /// <summary>
    /// <c>toc::TocError::Unreadable</c>: The document as the editor has it could not be read.
    /// </summary>
    TocErrorUnreadable = 515,
    /// <summary>
    /// <c>toc::TocError::Labels</c>: The document's page labels could not be written.
    /// </summary>
    TocErrorLabels = 516,
    /// <summary>
    /// <c>typeset::TextFontError::NotAFont</c>: No reader of this engine takes the bytes as a font program.
    /// </summary>
    TextFontErrorNotAFont = 517,
    /// <summary>
    /// <c>typeset::TextFontError::NoSuchFace</c>: A collection has no face of the index asked for.
    /// </summary>
    TextFontErrorNoSuchFace = 518,
    /// <summary>
    /// <c>typeset::TextFontError::Container</c>: A WOFF or WOFF 2.0 container that does not decode within its limit.
    /// </summary>
    TextFontErrorContainer = 519,
    /// <summary>
    /// <c>typeset::TextFontError::NotOpenType</c>: A bare CFF or a Type 1 program, which carries no <c>cmap</c> to find a
    /// character's glyph in and no layout tables to shape a run by.
    /// </summary>
    TextFontErrorNotOpenType = 520,
    /// <summary>
    /// <c>typeset::TextFontError::NoOutlines</c>: A face with no <c>glyf</c>, <c>CFF </c> or <c>CFF2</c> outlines, as one of bitmaps
    /// alone: a document has no way to embed it.
    /// </summary>
    TextFontErrorNoOutlines = 521,
    /// <summary>
    /// <c>typeset::TextFontError::Instance</c>: The face does not have the instance asked for, or its variation
    /// tables do not give one.
    /// </summary>
    TextFontErrorInstance = 522,
    /// <summary>
    /// <c>watermark::WatermarkError::Setting</c>: A setting is no number a watermark can be drawn with, or outside what
    /// it may be: which one.
    /// </summary>
    WatermarkErrorSetting = 523,
    /// <summary>
    /// <c>watermark::WatermarkError::Source</c>: There is nothing to draw: a text without a letter, a size nothing can be
    /// set at, an image that is not what it says it is, or a record that no
    /// longer has what it showed.
    /// </summary>
    WatermarkErrorSource = 524,
    /// <summary>
    /// <c>watermark::WatermarkError::Refused</c>: The document claims to be PDF/A, and what was to be drawn is not
    /// allowed in one: what the builder refuses.
    /// </summary>
    WatermarkErrorRefused = 525,
    /// <summary>
    /// <c>watermark::WatermarkError::Claim</c>: The document claims to keep to a standard that does not allow a
    /// watermark by this <c>Carrier</c>, or on this <c>Occasion</c>.
    /// </summary>
    WatermarkErrorClaim = 526,
    /// <summary>
    /// <c>watermark::WatermarkError::Unreadable</c>: The document as the editor has it could not be read, or something of the artwork
    /// has not arrived (<c>OpenError::SourceUnavailable</c>).
    /// </summary>
    WatermarkErrorUnreadable = 527,
    /// <summary>
    /// <c>watermark::WatermarkError::Page</c>: A page could not be drawn on.
    /// </summary>
    WatermarkErrorPage = 528,
    /// <summary>
    /// <c>write::InternaliseError::NotExternal</c>: The object is no stream whose bytes are in another file.
    /// </summary>
    InternaliseErrorNotExternal = 529,
    /// <summary>
    /// <c>write::InternaliseError::Encrypted</c>: Its <c>/FFilter</c> has a <c>/Crypt</c> filter other than <c>/Identity</c> (7.4.10): the
    /// file is ciphertext under one of the document's crypt filters, which what is
    /// written here need not be.
    /// </summary>
    InternaliseErrorEncrypted = 530,
    /// <summary>
    /// <c>ArchivalRefusal::UnembeddedFont</c>: A font with no embedded program: the standard 14, or a named-encoding
    /// font over one.
    /// </summary>
    ArchivalRefusalUnembeddedFont = 531,
    /// <summary>
    /// <c>ArchivalRefusal::Transparency</c>: Transparency in a part 1 document, which forbids it outright.
    /// </summary>
    ArchivalRefusalTransparency = 532,
    /// <summary>
    /// <c>ArchivalRefusal::DeviceColour</c>: A device colour space the destination profile does not admit.
    /// </summary>
    ArchivalRefusalDeviceColour = 533,
    /// <summary>
    /// <c>ArchivalRefusal::InfoEntry</c>: An <c>/Info</c> entry part 4 does not admit.
    /// </summary>
    ArchivalRefusalInfoEntry = 534,
    /// <summary>
    /// <c>ArchivalRefusal::LevelNotInPart</c>: A conformance level the part does not define.
    /// </summary>
    ArchivalRefusalLevelNotInPart = 535,
    /// <summary>
    /// <c>ArchivalRefusal::LevelMissing</c>: A part 1-to-3 profile with no conformance level.
    /// </summary>
    ArchivalRefusalLevelMissing = 536,
    /// <summary>
    /// <c>ArchivalRefusal::UntaggedPage</c>: Level A with a page that tagged nothing.
    /// </summary>
    ArchivalRefusalUntaggedPage = 537,
    /// <summary>
    /// <c>ArchivalRefusal::LanguageMissing</c>: Level A with no natural language.
    /// </summary>
    ArchivalRefusalLanguageMissing = 538,
    /// <summary>
    /// <c>ArchivalRefusal::DestinationProfileMissing</c>: A profile with no destination profile bytes.
    /// </summary>
    ArchivalRefusalDestinationProfileMissing = 539,
    /// <summary>
    /// <c>ArchivalRefusal::OptionalContent</c>: Optional content in a part 1 document, which forbids it outright: the
    /// catalog of such a file may not carry <c>/OCProperties</c>.
    /// </summary>
    ArchivalRefusalOptionalContent = 540,
    /// <summary>
    /// <c>ArchivalRefusal::LayerConfigurationName</c>: A way of showing the document's layers that is to have the name of
    /// another (<c>DocumentBuilder::add_layer_configuration</c>), under parts 2
    /// to 4: ISO 19005-2 6.9 requires each to have one that no other has.
    /// </summary>
    ArchivalRefusalLayerConfigurationName = 541,
    /// <summary>
    /// <c>ArchivalRefusal::LayerOrder</c>: An order of the document's layers that leaves one of them out
    /// (<c>DocumentBuilder::set_layer_order</c>), under parts 2 to 4: ISO
    /// 19005-2 6.9 requires one that is there to name every layer.
    /// </summary>
    ArchivalRefusalLayerOrder = 542,
    /// <summary>
    /// <c>ArchivalRefusal::UndescribedColorant</c>: A <c>/DeviceN</c> naming a spot colour its <c>/Colorants</c> does not describe,
    /// under parts 2 to 4: ISO 19005-2 6.2.4.4 requires an entry for every
    /// spot colour a <c>/DeviceN</c> uses.
    /// </summary>
    ArchivalRefusalUndescribedColorant = 543,
    /// <summary>
    /// <c>ArchivalRefusal::InconsistentSeparation</c>: A <c>/Separation</c> for a colorant an earlier one already names, with a
    /// different alternate or tint transform, under parts 2 to 4: ISO
    /// 19005-2 6.2.4.4 requires every <c>/Separation</c> array of one name in a
    /// file to agree on both.
    /// </summary>
    ArchivalRefusalInconsistentSeparation = 544,
    /// <summary>
    /// <c>ArchivalRefusal::AssociatedFile</c>: An associated file (ISO 32000-2 14.13) under a part that admits no
    /// embedded file this writer can vouch for. Part 1 forbids embedded files
    /// outright; part 2, and part 4 without level F, require the embedded
    /// file itself to conform (veraPDF's published rules 6.8-5 and 6.9-3),
    /// which nothing here can check of a caller's bytes; and part 4 level F
    /// requires an <c>/EmbeddedFiles</c> name tree (6.9-5) this writer does not
    /// keep. Part 3 admits them, and they are written.
    /// </summary>
    ArchivalRefusalAssociatedFile = 545,
    /// <summary>
    /// <c>ArchivalRefusal::SampleDepth</c>: An image of more than eight bits a sample in a part 1 document: its
    /// <c>/BitsPerComponent</c> may be 1, 2, 4 or 8 (ISO 19005-1 6.2.4), PDF 1.4
    /// having no other.
    /// </summary>
    ArchivalRefusalSampleDepth = 546,
    /// <summary>
    /// <c>ArchivalRefusal::ImageColour</c>: A JPEG 2000 image whose colours its own file alone can state, where the part
    /// does not take the file: one that has to go in by its samples, which the file
    /// says are luminance and colour differences (sYCC), say, and one of another
    /// number of colours than one, three or four (ISO 19005-2 6.2.8.3).
    /// </summary>
    ArchivalRefusalImageColour = 547,
    /// <summary>
    /// <c>ImageFileRefusal::NoSuchImage</c>: There is no image at this position of <c>Page::images</c>'s list.
    /// </summary>
    ImageFileRefusalNoSuchImage = 548,
    /// <summary>
    /// <c>ImageFileRefusal::Undecoded</c>: The listing could not decode the image: <c>PageImage::refused</c>'s
    /// reason.
    /// </summary>
    ImageFileRefusalUndecoded = 549,
    /// <summary>
    /// <c>ImageFileRefusal::Fax</c>: A fax whose <c>/DecodeParms</c> a TIFF's directory cannot state: why.
    /// </summary>
    ImageFileRefusalFax = 550,
    /// <summary>
    /// <c>ImageFileRefusal::Jbig2</c>: A JBIG2 stream and its globals that no file in Annex D's organisation
    /// frames: why.
    /// </summary>
    ImageFileRefusalJbig2 = 551,
    /// <summary>
    /// <c>ImageFileRefusal::Space</c>: An image no codec coded in a space a PNG cannot carry unconverted —
    /// <c>DeviceCMYK</c>, <c>Lab</c>, an <c>ICCBased</c> space of neither one nor three
    /// components, <c>Separation</c>, <c>DeviceN</c>, an <c>/Indexed</c> space over one of
    /// them, or one the listing could not read: the family's name.
    /// </summary>
    ImageFileRefusalSpace = 552,
    /// <summary>
    /// <c>ImageFileRefusal::Png</c>: An image no codec coded whose samples no PNG describes: the encoder's
    /// reason, such as samples fewer than the geometry asks for, which the
    /// listing keeps as the stream gave them.
    /// </summary>
    ImageFileRefusalPng = 553,
    /// <summary>
    /// <c>IndexError::Unreadable</c>: It cannot be read, for the reason a document search names: no
    /// password has opened it, or its encryption is a handler this build does
    /// not implement.
    /// </summary>
    IndexErrorUnreadable = 554,
    /// <summary>
    /// <c>IndexError::TooManyWords</c>: It holds more than <c>MAX_DOCUMENT_WORDS</c> words.
    /// </summary>
    IndexErrorTooManyWords = 555,
    /// <summary>
    /// <c>PatternError</c>: Why a pattern is refused, and where.
    /// </summary>
    PatternError = 556,
    /// <summary>
    /// <c>QueryError::NotOneWord</c>: A string the query holds folds to no word or to more than one: the
    /// string as the query gives it.
    /// </summary>
    QueryErrorNotOneWord = 557,
    /// <summary>
    /// <c>QueryError::OverCap</c>: A number the query states is past its cap: a <c>Near</c>'s <c>within</c> past
    /// <c>MAX_PROXIMITY</c>, or a <c>Fuzzy</c> term's distance past
    /// <c>MAX_EDIT_DISTANCE</c>.
    /// </summary>
    QueryErrorOverCap = 558,
    /// <summary>
    /// <c>QueryError::Empty</c>: An <c>And</c>, an <c>Or</c> or a <c>Phrase</c> holds nothing.
    /// </summary>
    QueryErrorEmpty = 559,
    /// <summary>
    /// <c>RenderPartError::NoSuchXObject</c>: The page's <c>/Resources</c> have no <c>/XObject</c> of this name.
    /// </summary>
    RenderPartErrorNoSuchXObject = 560,
    /// <summary>
    /// <c>RenderPartError::NotAForm</c>: The XObject is not a form: an image, a PostScript XObject, or a stream
    /// with no <c>/Subtype</c> (8.8, Table 87).
    /// </summary>
    RenderPartErrorNotAForm = 561,
    /// <summary>
    /// <c>RenderPartError::UnreadableForm</c>: A form whose stream could not be read.
    /// </summary>
    RenderPartErrorUnreadableForm = 562,
    /// <summary>
    /// <c>RenderPartError::NoSuchAnnotation</c>: There is no entry at this index of <c>/Annots</c>.
    /// </summary>
    RenderPartErrorNoSuchAnnotation = 563,
    /// <summary>
    /// <c>RenderPartError::AnnotationNotDrawn</c>: The annotation exists and has nothing to draw.
    /// </summary>
    RenderPartErrorAnnotationNotDrawn = 564,
    /// <summary>
    /// <c>SinkRefusal::Update</c>: <c>WriteMode::Incremental</c>: an update follows the file it is of.
    /// </summary>
    SinkRefusalUpdate = 565,
    /// <summary>
    /// <c>SinkRefusal::Linearized</c>: <c>WriteOptions::linearize</c>: the first page, and where every other one is, stand
    /// before the rest of the file.
    /// </summary>
    SinkRefusalLinearized = 566,
    /// <summary>
    /// <c>SinkRefusal::ObjectStreams</c>: <c>WriteOptions::object_streams</c>: every object that is no stream would be held until
    /// the last is there to pack it with.
    /// </summary>
    SinkRefusalObjectStreams = 567,
    /// <summary>
    /// <c>SinkRefusal::GarbageCollection</c>: <c>WriteOptions::garbage_collect</c>: the last object may refer to the first.
    /// </summary>
    SinkRefusalGarbageCollection = 568,
    /// <summary>
    /// <c>SinkRefusal::Deduplication</c>: <c>WriteOptions::deduplicate_streams</c>: what refers to a stream is written before one
    /// like it comes.
    /// </summary>
    SinkRefusalDeduplication = 569,
    /// <summary>
    /// <c>SinkRefusal::Roles</c>: <c>WriteOptions::roles</c>: what refers to a stream says what it is for.
    /// </summary>
    SinkRefusalRoles = 570,
    /// <summary>
    /// <c>SinkRefusal::Brotli</c>: <c>StreamCoding::Brotli</c>: a file with a stream of it says so in its header, which is
    /// written before any stream is coded.
    /// </summary>
    SinkRefusalBrotli = 571,
    /// <summary>
    /// <c>SinkRefusal::UndoneFilters</c>: <c>WriteOptions::undo_filters</c>: what is built has the filters it is given.
    /// </summary>
    SinkRefusalUndoneFilters = 572,
    /// <summary>
    /// <c>SinkRefusal::VerbatimMetadata</c>: <c>WriteOptions::verbatim_metadata</c>: what is built came from no file.
    /// </summary>
    SinkRefusalVerbatimMetadata = 573,
    /// <summary>
    /// <c>SinkRefusal::Streamed</c>: Another sink has the document already
    /// (<c>crate::DocumentBuilder::stream_to</c>).
    /// </summary>
    SinkRefusalStreamed = 574,
    /// <summary>
    /// <c>barcode::BarcodeError::Character</c>: A character its field cannot hold there, <c>position</c> characters in.
    /// </summary>
    BarcodeErrorCharacter = 575,
    /// <summary>
    /// <c>barcode::BarcodeError::Length</c>: A field of a length it does not take.
    /// </summary>
    BarcodeErrorLength = 576,
    /// <summary>
    /// <c>barcode::BarcodeError::TooLong</c>: A field that comes to more bars than the format has for it.
    /// </summary>
    BarcodeErrorTooLong = 577,
    /// <summary>
    /// <c>barcode::BarcodeError::Code</c>: Words the error-correction code refused.
    /// </summary>
    BarcodeErrorCode = 578,
    /// <summary>
    /// <c>redact::FlattenError::NoSuchPage</c>: A page was asked for that the document does not have.
    /// </summary>
    FlattenErrorNoSuchPage = 579,
    /// <summary>
    /// <c>redact::FlattenError::NoResolution</c>: The resolution is no number above zero.
    /// </summary>
    FlattenErrorNoResolution = 580,
    /// <summary>
    /// <c>redact::FlattenError::Unreadable</c>: The document as it is edited does not open, or something of the pages, or of what the
    /// document says of them, has not arrived (<c>OpenError::SourceUnavailable</c>).
    /// </summary>
    FlattenErrorUnreadable = 581,
    /// <summary>
    /// <c>subset::ExtendError::NoProgram</c>: The object is no font dictionary whose descriptor — its descendant's,
    /// for a composite font — embeds a program.
    /// </summary>
    ExtendErrorNoProgram = 582,
    /// <summary>
    /// <c>subset::ExtendError::Unreadable</c>: The program's stream does not decode.
    /// </summary>
    ExtendErrorUnreadable = 583,
    /// <summary>
    /// <c>subset::ExtendError::Refused</c>: <c>tinker_pdf_font::extend_subset</c> refused, by name: most often the
    /// face is not the one the subset was cut from.
    /// </summary>
    ExtendErrorRefused = 584,
    /// <summary>
    /// <c>OpenError::Gzip</c>: The bytes are a gzip file (RFC 1952) that does not read, or that wraps more
    /// than one open takes out of it. What a whole one wraps is opened as any other
    /// bytes are, and refused by that one's error.
    /// </summary>
    OpenErrorGzip = 585,
    /// <summary>
    /// <c>ArchivalRefusal::Encrypted</c>: A save that is to encrypt the file, which no part has
    /// (<c>tinker_pdf::write::save_archival</c>). The builder encrypts nothing.
    /// </summary>
    ArchivalRefusalEncrypted = 586,
    /// <summary>
    /// <c>ArchivalRefusal::LaterVersion</c>: A document that is there already and says that it is of a later version of PDF
    /// than a file of the part may be of: of 2.0, under parts 1 to 3. What the version
    /// brought is in it still, and saying an earlier one would not take it out.
    /// </summary>
    ArchivalRefusalLaterVersion = 587,
    /// <summary>
    /// <c>ArchivalRefusal::UnreadableMetadata</c>: A document that is there already, whose metadata cannot be read, so that what it
    /// says cannot be kept beside what the file says under the profile.
    /// </summary>
    ArchivalRefusalUnreadableMetadata = 588,
    /// <summary>
    /// <c>write::NotArchival</c>: Why <c>save_archival</c> wrote no file: every reason there is, those of the standard's each with
    /// its clause.
    /// </summary>
    NotArchival = 589,
    /// <summary>
    /// <c>ArchiveRefusal::NotAMail</c>: Bytes opened as a mail that are none: what they begin with is no field of a
    /// message's header (RFC 5322 2.2), a name and a colon.
    /// </summary>
    ArchiveRefusalNotAMail = 590,
    /// <summary>
    /// <c>FileKeyError::NotEncrypted</c>: The document is not encrypted, so there is nothing to open.
    /// </summary>
    FileKeyErrorNotEncrypted = 591,
    /// <summary>
    /// <c>FileKeyError::UnsupportedAlgorithm</c>: <c>/V</c> names no algorithm that ISO 32000 describes, so there is no saying
    /// what the key is for.
    /// </summary>
    FileKeyErrorUnsupportedAlgorithm = 592,
    /// <summary>
    /// <c>FileKeyError::WrongLength</c>: The key is not as long as the document's.
    /// </summary>
    FileKeyErrorWrongLength = 593,
    /// <summary>
    /// <c>FileKeyError::WrongKey</c>: It is not the document's file key: <c>/U</c>, or from revision 5 on
    /// <c>/Perms</c>, does not decrypt under it to what every document has there.
    /// </summary>
    FileKeyErrorWrongKey = 594,
    /// <summary>
    /// <c>LegacyPasswordError::User</c>: The user password has one.
    /// </summary>
    LegacyPasswordErrorUser = 595,
    /// <summary>
    /// <c>LegacyPasswordError::Owner</c>: The owner password has one.
    /// </summary>
    LegacyPasswordErrorOwner = 596,
    /// <summary>
    /// <c>SinkRefusal::LegacyEncryption</c>: <c>WriteOptions::legacy_encryption</c>: before revision 6 the key is made of the file's
    /// identifier too, and that of every object.
    /// </summary>
    SinkRefusalLegacyEncryption = 597,
    /// <summary>
    /// <c>mobi::MobiError::Truncated</c>: The bytes end inside the header of a database or its list of records.
    /// </summary>
    MobiErrorTruncated = 598,
    /// <summary>
    /// <c>mobi::MobiError::RecordOutOfPlace</c>: A record, by its number, that begins before the one in front of it ends, inside
    /// the list of the records, or past the end of the file.
    /// </summary>
    MobiErrorRecordOutOfPlace = 599,
    /// <summary>
    /// <c>mobi::MobiError::NotABook</c>: The database is none of a book's: its type and its creator are neither
    /// <c>BOOK</c> and <c>MOBI</c> nor those of a PalmDOC, <c>TEXt</c> and <c>REAd</c> or <c>TlDc</c>.
    /// </summary>
    MobiErrorNotABook = 600,
    /// <summary>
    /// <c>mobi::MobiError::NoSuchRecord</c>: There is no such record in the database, or, asked for one of the text, none in
    /// that.
    /// </summary>
    MobiErrorNoSuchRecord = 601,
    /// <summary>
    /// <c>mobi::MobiError::HeaderCut</c>: The first record ends inside a header that is in it, or the header says that it
    /// is shorter than what says so.
    /// </summary>
    MobiErrorHeaderCut = 602,
    /// <summary>
    /// <c>mobi::MobiError::TooFewRecords</c>: The first record says that there are more records of text than there are records.
    /// </summary>
    MobiErrorTooFewRecords = 603,
    /// <summary>
    /// <c>mobi::MobiError::UnknownCompression</c>: The text is compressed in a way that none of the format's numbers, which this is,
    /// stands for.
    /// </summary>
    MobiErrorUnknownCompression = 604,
    /// <summary>
    /// <c>mobi::MobiError::HuffmanCompressed</c>: The text is compressed by *HUFF/CDIC*, which is not read here.
    /// </summary>
    MobiErrorHuffmanCompressed = 605,
    /// <summary>
    /// <c>mobi::MobiError::Encrypted</c>: The text is encrypted, by the scheme of this number.
    /// </summary>
    MobiErrorEncrypted = 606,
    /// <summary>
    /// <c>mobi::MobiError::UnknownEncoding</c>: The header names an encoding, by this number, that is neither windows-1252
    /// (1252) nor UTF-8 (65001).
    /// </summary>
    MobiErrorUnknownEncoding = 607,
    /// <summary>
    /// <c>mobi::MobiError::MetadataMalformed</c>: The header says that it has records of metadata and they do not stand behind it,
    /// or one of them is not in them whole.
    /// </summary>
    MobiErrorMetadataMalformed = 608,
    /// <summary>
    /// <c>mobi::MobiError::TitleOutOfPlace</c>: The name of the book is not inside the first record.
    /// </summary>
    MobiErrorTitleOutOfPlace = 609,
    /// <summary>
    /// <c>mobi::MobiError::TrailerMalformed</c>: What stands behind the text in one of its records, by its number, is longer than
    /// the record is.
    /// </summary>
    MobiErrorTrailerMalformed = 610,
    /// <summary>
    /// <c>mobi::MobiError::TextMalformed</c>: A compressed record of the text, by its number, ends inside a pair or a run of
    /// literals, or copies from before its beginning.
    /// </summary>
    MobiErrorTextMalformed = 611,
    /// <summary>
    /// <c>ofd::OfdError::Archive</c>: The bytes are no archive that opens, for this reason.
    /// </summary>
    OfdErrorArchive = 612,
    /// <summary>
    /// <c>ofd::OfdError::NotAnOfd</c>: The archive has no <c>OFD.xml</c> at its root (6.2).
    /// </summary>
    OfdErrorNotAnOfd = 613,
    /// <summary>
    /// <c>ofd::OfdError::NoSuchFile</c>: The package has no file of this path.
    /// </summary>
    OfdErrorNoSuchFile = 614,
    /// <summary>
    /// <c>ofd::OfdError::Unreadable</c>: The file of this path does not come out of the archive: it is encrypted, or
    /// compressed by another method than Deflate, the only one the draft has (6.1), or
    /// damaged, or past what one archive may inflate to in all, in which a file counts each
    /// time that it is read.
    /// </summary>
    OfdErrorUnreadable = 615,
    /// <summary>
    /// <c>ofd::OfdError::Malformed</c>: The file of this path is no well-formed XML, or more of it than is read.
    /// </summary>
    OfdErrorMalformed = 616,
    /// <summary>
    /// <c>ofd::OfdError::WrongRoot</c>: The root of a file is not the element of the draft's that it has to be.
    /// </summary>
    OfdErrorWrongRoot = 617,
    /// <summary>
    /// <c>OpenError::SecurityHandler</c>: What <c>OpenOptions::security_handler</c> answered for the document cannot
    /// be used, and which way: a fault of the host's, not of the file's.
    /// </summary>
    OpenErrorSecurityHandler = 618,
    /// <summary>
    /// <c>wrapper::WrapError::CoverEncrypted</c>: The cover is encrypted itself, and would open to nobody the wrapper is
    /// for.
    /// </summary>
    WrapErrorCoverEncrypted = 619,
    /// <summary>
    /// <c>wrapper::WrapError::NotEncrypted</c>: What was to be carried is not an encrypted PDF: it does not open as one,
    /// or it opens to anybody.
    /// </summary>
    WrapErrorNotEncrypted = 620,
    /// <summary>
    /// <c>wrapper::WrapError::Name</c>: <c>/Subtype</c> or <c>/Version</c> cannot be a name: it is empty, or has a NUL.
    /// </summary>
    WrapErrorName = 621,
    /// <summary>
    /// <c>wrapper::WrapError::File</c>: The file could not be attached.
    /// </summary>
    WrapErrorFile = 622,
    /// <summary>
    /// <c>wrapper::WrapError::Portfolio</c>: The document's collection could not be written.
    /// </summary>
    WrapErrorPortfolio = 623,
    /// <summary>
    /// <c>HandlerFault::KeyLength</c>: The key is of a length that its cipher does not take.
    /// </summary>
    HandlerFaultKeyLength = 624,
    /// <summary>
    /// <c>HandlerFault::PrivateCipher</c>: The cipher is <c>EncryptionCipher::Private</c>, which is no cipher a key can
    /// be given for: the host has it, and decrypts by <c>Unlocked::PerObject</c>.
    /// </summary>
    HandlerFaultPrivateCipher = 625,
    /// <summary>
    /// <c>print_marks::PrintMarksError::Setting</c>: A setting, which this names, is no number a mark can be drawn by.
    /// </summary>
    PrintMarksErrorSetting = 626,
    /// <summary>
    /// <c>print_marks::PrintMarksError::Token</c>: A token in the information stands for nothing.
    /// </summary>
    PrintMarksErrorToken = 627,
    /// <summary>
    /// <c>print_marks::PrintMarksError::Style</c>: The size of the information's style or its leading is none text can be set
    /// with, or a document cannot embed one of its fonts.
    /// </summary>
    PrintMarksErrorStyle = 628,
    /// <summary>
    /// <c>print_marks::PrintMarksError::Refused</c>: The document claims to be PDF/A, and a mark is not allowed in one: colour bars
    /// where nothing says what its inks look like.
    /// </summary>
    PrintMarksErrorRefused = 629,
    /// <summary>
    /// <c>print_marks::PrintMarksError::Unreadable</c>: The document as the editor has it could not be read.
    /// </summary>
    PrintMarksErrorUnreadable = 630,
    /// <summary>
    /// <c>print_marks::PrintMarksError::Page</c>: A page could not be changed.
    /// </summary>
    PrintMarksErrorPage = 631,
    /// <summary>
    /// <c>PwgError::Type</c>: The standard has no such type of samples (Table 12).
    /// </summary>
    PwgErrorType = 632,
    /// <summary>
    /// <c>PwgError::Picture</c>: The page has no pixels, or fewer than it says, or lines longer than a
    /// header can say.
    /// </summary>
    PwgErrorPicture = 633,
    /// <summary>
    /// <c>PwgError::Samples</c>: The page's samples aren't of the type its header has, and aren't made
    /// into it: a bitmap of eight bits for one of sixteen, a destination's
    /// values for a space they aren't values of, plates of other colorants.
    /// </summary>
    PwgErrorSamples = 634,
    /// <summary>
    /// <c>PwgError::Resolution</c>: A resolution of nothing.
    /// </summary>
    PwgErrorResolution = 635,
    /// <summary>
    /// <c>PwgError::PageSize</c>: The size that is stated, in points or by a media name, isn't the
    /// bitmap's at its resolution, which is <c>bitmap</c>.
    /// </summary>
    PwgErrorPageSize = 636,
    /// <summary>
    /// <c>PwgError::LeadingEdge</c>: The edge that is stated isn't the one the bitmap's rows lie along.
    /// </summary>
    PwgErrorLeadingEdge = 637,
    /// <summary>
    /// <c>PwgError::ImageBox</c>: The image box that is stated has nothing in it, or isn't inside the
    /// bitmap.
    /// </summary>
    PwgErrorImageBox = 638,
    /// <summary>
    /// <c>PwgError::AlternatePrimary</c>: A colour to print in place of black, for a page of several colours.
    /// </summary>
    PwgErrorAlternatePrimary = 639,
    /// <summary>
    /// <c>PwgError::Text</c>: A text longer than 63 characters, or with one that isn't ASCII's or is
    /// NUL: which field.
    /// </summary>
    PwgErrorText = 640,
    /// <summary>
    /// <c>PwgError::MediaPosition</c>: A tray or a roll of a number the standard has no value for.
    /// </summary>
    PwgErrorMediaPosition = 641,
    /// <summary>
    /// <c>PwgError::VendorData</c>: More vendor data than a header has room for: how many octets.
    /// </summary>
    PwgErrorVendorData = 642,
    /// <summary>
    /// <c>PwgError::Pages</c>: The stream has another number of pages than its headers say.
    /// </summary>
    PwgErrorPages = 643,
    /// <summary>
    /// <c>signature::ClearSignatureError::NoSuchField</c>: The document has no field of this name.
    /// </summary>
    ClearSignatureErrorNoSuchField = 644,
    /// <summary>
    /// <c>signature::ClearSignatureError::NotASignatureField</c>: The field of this name is no signature field.
    /// </summary>
    ClearSignatureErrorNotASignatureField = 645,
    /// <summary>
    /// <c>signature::ClearSignatureError::NotSigned</c>: The signature field of this name has no signature.
    /// </summary>
    ClearSignatureErrorNotSigned = 646,
    /// <summary>
    /// <c>signature::ClearSignatureError::IsCertification</c>: The signature is the document's certification (12.8.2.2), at this level: <c>clear</c> does
    /// not take that away, and <c>clear_certification</c> does.
    /// </summary>
    ClearSignatureErrorIsCertification = 647,
    /// <summary>
    /// <c>signature::ClearSignatureError::IsNoCertification</c>: The signature in the field of this name certifies nothing, so <c>clear_certification</c>
    /// leaves it to <c>clear</c>.
    /// </summary>
    ClearSignatureErrorIsNoCertification = 648,
    /// <summary>
    /// <c>signature::ClearSignatureError::Certified</c>: Another signature certifies the document and permits no change (12.8.2.2).
    /// </summary>
    ClearSignatureErrorCertified = 649,
    /// <summary>
    /// <c>signature::ClearSignatureError::Locked</c>: Another signature locks the field (12.8.2.4), or has a lock that is not read whole
    /// since the document's signatures say too much (<c>super::CoverageDefect::Unread</c>).
    /// </summary>
    ClearSignatureErrorLocked = 650,
    /// <summary>
    /// <c>form_actions::ActionError::NoCatalog</c>: The document has no catalog to say it in.
    /// </summary>
    ActionErrorNoCatalog = 651,
    /// <summary>
    /// <c>form_actions::ActionError::NoSuchPage</c>: It has no page at this place.
    /// </summary>
    ActionErrorNoSuchPage = 652,
    /// <summary>
    /// <c>form_actions::ActionError::NoSuchField</c>: It has no field of this name.
    /// </summary>
    ActionErrorNoSuchField = 653,
    /// <summary>
    /// <c>form_actions::ActionError::NotThere</c>: The object is no annotation, or one of a type that has no action of the kind.
    /// </summary>
    ActionErrorNotThere = 654,
    /// <summary>
    /// <c>form_actions::ActionError::LinkToNothing</c>: The link would do nothing (12.5.6.5): one that is to do nothing is taken out.
    /// </summary>
    ActionErrorLinkToNothing = 655,
    /// <summary>
    /// <c>form_actions::ActionError::OfAField</c>: An annotation has no action for this: it is done to a field.
    /// </summary>
    ActionErrorOfAField = 656,
    /// <summary>
    /// <c>form_actions::ActionError::NotAScript</c>: What is done to the document, and what a field is formatted, changed, validated and
    /// calculated by, can be a script alone (Tables 196 and 197), and this is the type of an
    /// action that is none.
    /// </summary>
    ActionErrorNotAScript = 657,
    /// <summary>
    /// <c>form_actions::ActionError::Unwritable</c>: An action says less than its type asks for, or what no reader would find.
    /// </summary>
    ActionErrorUnwritable = 658,
    /// <summary>
    /// <c>form_actions::ActionError::Scripts</c>: The scripts of the document cannot be written again as a tree (7.9.6): there would be more
    /// than are read, or not all that there are can be, and those would be lost.
    /// </summary>
    ActionErrorScripts = 659,
    /// <summary>
    /// <c>json_form::JsonFormError::Unreadable</c>: It cannot be read: its strings and its streams would be said to be what they are not.
    /// </summary>
    JsonFormErrorUnreadable = 660,
    /// <summary>
    /// <c>json_form::JsonFormError::TooLarge</c>: It would have more than <c>MAX_JSON_MULTIPLE</c> bytes for each byte of the file.
    /// </summary>
    JsonFormErrorTooLarge = 661,
    /// <summary>
    /// <c>xmp::XmpError::NoNamespace</c>: The name is in no namespace (6.2).
    /// </summary>
    XmpErrorNoNamespace = 662,
    /// <summary>
    /// <c>xmp::XmpError::BadName</c>: The name is none that XML has: it is empty, or has a character such as a space or a
    /// colon that no name has.
    /// </summary>
    XmpErrorBadName = 663,
    /// <summary>
    /// <c>xmp::XmpError::ReservedName</c>: The name is one of RDF's or of XML's own, of which XMP has <c>rdf:type</c> and no other
    /// (6.2). The language of a value is <c>XmpValue::language</c>.
    /// </summary>
    XmpErrorReservedName = 664,
    /// <summary>
    /// <c>xmp::XmpError::Repeated</c>: Two fields of a structure, or two qualifiers of a value, have one name.
    /// </summary>
    XmpErrorRepeated = 665,
    /// <summary>
    /// <c>xmp::XmpError::BadCharacter</c>: A text has a character that XML does not have, not by a reference either: a control
    /// character but for the tab and the two that end a line, or U+FFFE or U+FFFF.
    /// </summary>
    XmpErrorBadCharacter = 666,
    /// <summary>
    /// <c>xmp::XmpError::BadLanguage</c>: The language of a value is no language tag.
    /// </summary>
    XmpErrorBadLanguage = 667,
    /// <summary>
    /// <c>xmp::XmpError::TooDeep</c>: The values stand deeper in one another than are read of a packet, of which there are
    /// sixty at the most.
    /// </summary>
    XmpErrorTooDeep = 668,
    /// <summary>
    /// <c>AssociateError::Version</c>: The document declares this version. Associated files came with 2.0, and before it with
    /// PDF/A-3, which a document says that it is in its metadata.
    /// </summary>
    AssociateErrorVersion = 669,
    /// <summary>
    /// <c>AssociateError::NoSuchHolder</c>: The document has no such page, no structure tree, or no such object; or the object is none
    /// that has files.
    /// </summary>
    AssociateErrorNoSuchHolder = 670,
    /// <summary>
    /// <c>AssociateError::Unwritable</c>: <c>NewAssociatedFile::is_writable</c> refuses the file.
    /// </summary>
    AssociateErrorUnwritable = 671,
    /// <summary>
    /// <c>AssociateError::TooMany</c>: The holder would have more files than are read of one.
    /// </summary>
    AssociateErrorTooMany = 672,
    /// <summary>
    /// <c>AssociateError::NoSuchFile</c>: The holder has no file at this place.
    /// </summary>
    AssociateErrorNoSuchFile = 673,
    /// <summary>
    /// <c>AccessibleHtmlError::NotTagged</c>: It has no structure tree: nothing says what its text is, so there is nothing to
    /// write. <c>Document::export</c> infers what it can of such a document.
    /// </summary>
    AccessibleHtmlErrorNotTagged = 674,
    /// <summary>
    /// <c>structure_edit::StructureEditError::NoStructure</c>: The document has no structure tree, or one whose root is no object of its own, which no
    /// element could name (14.7.2).
    /// </summary>
    StructureEditErrorNoStructure = 675,
    /// <summary>
    /// <c>structure_edit::StructureEditError::NotInTree</c>: This is no element of the tree: it is nothing of the kind, or what it says that it is
    /// in does not have it, which <c>crate::structure::repair</c> mends.
    /// </summary>
    StructureEditErrorNotInTree = 676,
    /// <summary>
    /// <c>structure_edit::StructureEditError::Cycle</c>: The element would be in itself.
    /// </summary>
    StructureEditErrorCycle = 677,
    /// <summary>
    /// <c>structure_edit::StructureEditError::TooDeep</c>: Elements would be deeper in one another than are read.
    /// </summary>
    StructureEditErrorTooDeep = 678,
    /// <summary>
    /// <c>structure_edit::StructureEditError::TooMany</c>: An element would have more kids than are read of one, or has more in it than is read.
    /// </summary>
    StructureEditErrorTooMany = 679,
    /// <summary>
    /// <c>structure_edit::StructureEditError::NoNamespace</c>: The document has no namespace of this URI.
    /// </summary>
    StructureEditErrorNoNamespace = 680,
    /// <summary>
    /// <c>structure_edit::StructureEditError::NoRole</c>: Nothing says what an element of this type is: it is none that the standard has, and the
    /// document maps it to none.
    /// </summary>
    StructureEditErrorNoRole = 681,
    /// <summary>
    /// <c>structure_edit::StructureEditError::NotAdmitted</c>: The tree would have an element where its type does not belong, or without one that it
    /// belongs with: what <c>crate::Document::validate_pdfua</c> would find.
    /// </summary>
    StructureEditErrorNotAdmitted = 682,
    /// <summary>
    /// <c>structure_edit::StructureEditError::ContentNotAdmitted</c>: Content would be in the root of the tree, or in an element of this standard type, which
    /// has elements in it and nothing else.
    /// </summary>
    StructureEditErrorContentNotAdmitted = 683,
    /// <summary>
    /// <c>structure_edit::StructureEditError::HasContent</c>: Something in the element is content.
    /// </summary>
    StructureEditErrorHasContent = 684,
    /// <summary>
    /// <c>OutputError::UnknownFormat</c>: No format is called so (<c>OutputFormat::all</c>).
    /// </summary>
    OutputErrorUnknownFormat = 685,
    /// <summary>
    /// <c>OutputError::NoSuchPage</c>: The document has no such page.
    /// </summary>
    OutputErrorNoSuchPage = 686,
    /// <summary>
    /// <c>OutputError::NotAPicture</c>: The page is no picture that the format has.
    /// </summary>
    OutputErrorNotAPicture = 687,
    /// <summary>
    /// <c>OutputError::PageAgain</c>: The page was written before, and each page of the file is told from the others by
    /// its number in the document.
    /// </summary>
    OutputErrorPageAgain = 688,
    /// <summary>
    /// <c>OutputError::NoPages</c>: No page was written, and a file of the format has one.
    /// </summary>
    OutputErrorNoPages = 689,
    /// <summary>
    /// <c>OutputError::NotTheWhole</c>: The format is of a whole document, and other pages were written than all that there
    /// are, in their order.
    /// </summary>
    OutputErrorNotTheWhole = 690,
    /// <summary>
    /// <c>OutputError::AccessibleHtml</c>: The document has no semantic HTML.
    /// </summary>
    OutputErrorAccessibleHtml = 691,
    /// <summary>
    /// <c>OutputError::NotArchival</c>: The document is not the PDF/A that was asked for.
    /// </summary>
    OutputErrorNotArchival = 692,
    /// <summary>
    /// <c>OutputError::Pwg</c>: A stream of PWG Raster has no such page.
    /// </summary>
    OutputErrorPwg = 693,
    /// <summary>
    /// <c>OutputError::Resolutions</c>: A page is drawn in square pixels, and <c>OutputOptions::pwg</c> says that they are not.
    /// </summary>
    OutputErrorResolutions = 694,
    /// <summary>
    /// <c>OpenError::Limit</c>: One of <c>OpenOptions::limits</c> is past the most that it may be: which one, what was
    /// asked and what may be. Nothing was read.
    /// </summary>
    OpenErrorLimit = 695,
    /// <summary>
    /// <c>OpenError::NotInThisBuild</c>: The bytes are of a format that this build was made without what opens it:
    /// a build with this part of the engine opens them, or says what is wrong with
    /// them.
    /// </summary>
    OpenErrorNotInThisBuild = 696,
    // </projected statuses>
}

/// <summary>What is wrong with a widget an appearance could not be written for.</summary>
public enum WidgetDefect
{
    /// <summary>
    /// 12.5.2 Table 164: <c>/Rect</c> is required for every annotation and
    /// this one has none, or none that is a usable rectangle.
    /// </summary>
    RectMissing = 0,
}

/// <summary>Which shape of output a save produces (7.5.6).</summary>
public enum WriteMode
{
    /// <summary>Emit every object afresh, each under the number it has.</summary>
    Rewrite = 0,

    /// <summary>
    /// Append changed objects to the original bytes, so the original survives
    /// as a prefix and a signature over it still covers what it covered
    /// (12.8.1).
    /// </summary>
    Incremental = 1,
}

/// <summary>How a destination positions the page it names (12.3.2.2 Table 151).</summary>
public enum DestKind
{
    /// <summary><c>/XYZ left top zoom</c>.</summary>
    Xyz = 0,

    /// <summary><c>/Fit</c>: fit the whole page.</summary>
    Fit = 1,

    /// <summary><c>/FitH top</c>: fit the width.</summary>
    FitH = 2,

    /// <summary><c>/FitV left</c>: fit the height.</summary>
    FitV = 3,

    /// <summary><c>/FitR left bottom right top</c>: fit a rectangle.</summary>
    FitR = 4,

    /// <summary><c>/FitB</c>: fit the bounding box of the page's contents.</summary>
    FitB = 5,

    /// <summary><c>/FitBH top</c>: fit the bounding box's width.</summary>
    FitBH = 6,

    /// <summary><c>/FitBV left</c>: fit the bounding box's height.</summary>
    FitBV = 7,
}

/// <summary>Which arm of the engine's image description a payload carries.</summary>
public enum ImageKind
{
    /// <summary>
    /// JPEG bytes, placed <b>as they are</b> and never re-encoded, because
    /// recompression is generational quality loss the caller cannot undo.
    /// Width and height are read from the bytes.
    /// </summary>
    Jpeg = 0,

    /// <summary>Eight-bit RGB, three bytes per pixel, row-major from the top.</summary>
    Rgb8 = 1,

    /// <summary>Eight-bit greyscale, one byte per pixel.</summary>
    Gray8 = 2,
}

/// <summary>
/// Every kind of record a command stream holds (<c>TpdfCommandKind</c>), as the
/// facade's <c>CommandKind</c> lists them, numbered from zero.
/// </summary>
/// <remarks>
/// A kind's number on the wire is another number, which
/// <see cref="Command.Number"/> carries. These numbers are transcribed by hand,
/// so <c>crates/tinker-pdf-ffi</c> pins every one, and
/// <c>tests/binding_enums.rs</c> holds every arm here to the header's.
/// </remarks>
public enum CommandKind
{
    /// <summary>The stream's end, which the cursor reads after its last record and the encoder writes itself.</summary>
    End = 0,

    /// <summary>A function a state or a definition refers to.</summary>
    Function = 1,

    /// <summary>A halftone.</summary>
    Halftone = 2,

    /// <summary>A state's stored parameters.</summary>
    Stored = 3,

    /// <summary>What a colour paints by colorant.</summary>
    Colorants = 4,

    /// <summary>What a colour was resolved from.</summary>
    Source = 5,

    /// <summary>A graphics state a command refers to.</summary>
    State = 6,

    /// <summary><c>BT</c>.</summary>
    BeginText = 7,

    /// <summary>Consecutive glyphs of one font, size, writing mode and state.</summary>
    GlyphRun = 8,

    /// <summary><c>ET</c>.</summary>
    EndText = 9,

    /// <summary>A path filled.</summary>
    FillPath = 10,

    /// <summary>A path stroked.</summary>
    StrokePath = 11,

    /// <summary>A path clipped to.</summary>
    ClipPath = 12,

    /// <summary><c>q</c>.</summary>
    SaveState = 13,

    /// <summary><c>Q</c>.</summary>
    RestoreState = 14,

    /// <summary>An image XObject or an inline image drawn.</summary>
    DrawImage = 15,

    /// <summary><c>sh</c>.</summary>
    DrawShading = 16,

    /// <summary>Marked content begun.</summary>
    BeginMarkedContent = 17,

    /// <summary>Marked content ended.</summary>
    EndMarkedContent = 18,

    /// <summary>A form XObject entered.</summary>
    BeginForm = 19,

    /// <summary>A form XObject left.</summary>
    EndForm = 20,

    /// <summary>A transparency group begun.</summary>
    BeginGroup = 21,

    /// <summary>A transparency group ended.</summary>
    EndGroup = 22,

    /// <summary>A soft mask begun.</summary>
    BeginSoftMask = 23,

    /// <summary>A soft mask ended.</summary>
    EndSoftMask = 24,

    /// <summary>The soft mask cleared.</summary>
    ClearSoftMask = 25,

    /// <summary>The interpretation offered no further group.</summary>
    GroupBudgetSpent = 26,

    /// <summary>A stream not run again inside itself.</summary>
    RecursionRefused = 27,

    /// <summary>The interpretation ran no further nested content.</summary>
    NestedBudgetSpent = 28,

    /// <summary>The page's crop box, rotation, group space, usage and index: a page stream's first record.</summary>
    Page = 29,

    /// <summary>An annotation's appearance: its calls follow, in its scope.</summary>
    Annotation = 30,

    /// <summary>A font no name resolved, where the interpretation met it.</summary>
    MissingFont = 31,

    /// <summary>A colour space read with a repair.</summary>
    RepairedSpace = 32,

    /// <summary>A form's, a soft mask group's or an appearance's resource scope.</summary>
    Scope = 33,

    /// <summary>A glyph's outline in a scope (<see cref="CommandStream.OutlineAt"/>).</summary>
    Outline = 34,

    /// <summary>Which font a scope's font id is.</summary>
    FontIdentity = 35,

    /// <summary>An ICC profile's bytes.</summary>
    Profile = 36,

    /// <summary>A colour space.</summary>
    ColorSpace = 37,

    /// <summary>An image XObject a scope names.</summary>
    Image = 38,

    /// <summary>An inline image of the stream's calls.</summary>
    InlineImage = 39,

    /// <summary>An image's decode at one reduction (<see cref="CommandStream.ImageAt"/>).</summary>
    ImageDecode = 40,

    /// <summary>A shading's definition.</summary>
    ShadingDefinition = 41,

    /// <summary>What a shading name answers in a scope.</summary>
    Shading = 42,

    /// <summary>What a pattern name answers in a scope.</summary>
    Pattern = 43,

    /// <summary>A tiling cell, its own stream.</summary>
    Cell = 44,

    /// <summary>A nested stream past the depth cap, not run.</summary>
    DepthRefused = 45,

    /// <summary>A Type 3 glyph's procedure begins running in its font's own resources.</summary>
    BeginType3Glyph = 46,

    /// <summary>That procedure has run.</summary>
    EndType3Glyph = 47,
}

/// <summary>What a command-stream field holds (<c>TpdfCommandFieldTag</c>).</summary>
public enum CommandFieldTag
{
    /// <summary>An absent value.</summary>
    Nothing = 0,

    /// <summary>An unsigned integer; a reference to a record is one.</summary>
    Unsigned = 1,

    /// <summary>A signed integer.</summary>
    Signed = 2,

    /// <summary>A real, its bits as written.</summary>
    Real = 3,

    /// <summary>Bytes.</summary>
    Bytes = 4,

    /// <summary>Reals.</summary>
    Reals = 5,

    /// <summary>Unsigned integers.</summary>
    Naturals = 6,

    /// <summary>Byte strings.</summary>
    Strings = 7,
}

/// <summary>What a page's resources answered for an image at one reduction (<c>TpdfImageAnswer</c>).</summary>
public enum ImageAnswer
{
    /// <summary>No image: the name named none.</summary>
    Absent = 0,

    /// <summary>The image, decoded.</summary>
    Image = 1,

    /// <summary>A decode this build refused, its codec named.</summary>
    Refused = 2,
}

/// <summary>
/// How a render will be used (<c>TpdfUsage</c>): the event whose
/// optional-content states a command stream's calls carry (ISO 32000-2
/// 8.11.4.4).
/// </summary>
public enum Usage
{
    /// <summary>Viewed on a screen: <c>/Event /View</c>.</summary>
    View = 0,

    /// <summary>Printed: <c>/Event /Print</c>.</summary>
    Print = 1,

    /// <summary>
    /// Saved to a format that does not support optional content, a raster
    /// image among them: <c>/Event /Export</c>.
    /// </summary>
    Export = 2,
}

/// <summary>Thrown when the engine reports a failure.</summary>
public sealed class PdfException : Exception
{
    internal PdfException(string message, Status status = Status.BadArgument, object? error = null)
        : base(message)
    {
        Status = status;
        Error = error;
    }

    /// <summary>
    /// The facade's own error, with what its arm carries, where the call is one
    /// that answers with one: the type the call's documentation names.
    /// </summary>
    public object? Error { get; }

    /// <summary>
    /// Which failure, as the C ABI numbered it.
    /// </summary>
    /// <remarks>
    /// Carried rather than folded into the message so a caller can branch on
    /// it — telling <see cref="Status.NoSuchField"/> from
    /// <see cref="Status.ValueRefused"/> is the difference between "your form
    /// changed" and "your data is wrong", and a string comparison is not a way
    /// to make that distinction.
    /// </remarks>
    public Status Status { get; }
}

internal static partial class Native
{
    private const string Library = "tinker_pdf_ffi";

    [DllImport(Library)]
    internal static extern IntPtr tpdf_last_error_message();

    [DllImport(Library)]
    internal static extern IntPtr tpdf_version();

    [DllImport(Library)]
    internal static extern int tpdf_document_open(byte[] bytes, nuint len, out IntPtr doc);

    // The streaming seam. The vtable crosses by value, three function
    // pointers laid out as `layout.rs` pins `TpdfSourceVtable`.
    [DllImport(Library)]
    internal static extern int tpdf_document_open_streaming(
        SourceVtableRaw vtable, IntPtr ctx, out IntPtr doc);

    [DllImport(Library)]
    internal static extern int tpdf_byte_source_new(
        SourceVtableRaw vtable, IntPtr ctx, out IntPtr source);

    [DllImport(Library)]
    internal static extern int tpdf_document_is_streamed(IntPtr doc);

    [DllImport(Library)]
    internal static extern int tpdf_document_answers_as_buffered(IntPtr doc);

    [DllImport(Library)]
    internal static extern void tpdf_document_free(IntPtr doc);

    [DllImport(Library)]
    internal static extern int tpdf_document_set_fonts(
        IntPtr doc,
        byte[]? regular, nuint regularLen,
        byte[]? bold, nuint boldLen,
        byte[]? italic, nuint italicLen,
        byte[]? boldItalic, nuint boldItalicLen);

    // Each root is a pinned array of its UTF-8 bytes, the pointers and the
    // lengths two parallel arrays.
    [DllImport(Library)]
    internal static extern int tpdf_document_use_system_fonts(
        IntPtr doc, IntPtr[] roots, nuint[] rootLens, nuint rootCount);

    [DllImport(Library)]
    internal static extern uint tpdf_document_page_count(IntPtr doc);

    [DllImport(Library)]
    internal static extern int tpdf_document_is_encrypted(IntPtr doc);

    [DllImport(Library)]
    internal static extern int tpdf_document_authenticate(
        IntPtr doc, byte[] password, out int level);

    [DllImport(Library)]
    internal static extern int tpdf_document_may_print(IntPtr doc);

    [DllImport(Library)]
    internal static extern int tpdf_page_size(
        IntPtr doc, uint index, out double width, out double height);

    [DllImport(Library)]
    internal static extern int tpdf_page_text(IntPtr doc, uint index, out IntPtr text);

    [DllImport(Library)]
    internal static extern void tpdf_string_free(IntPtr text);

    [DllImport(Library)]
    internal static extern int tpdf_page_render(
        IntPtr doc, uint index, double scale, int format, out IntPtr bitmap);

    [DllImport(Library)]
    internal static extern uint tpdf_bitmap_width(IntPtr bitmap);

    [DllImport(Library)]
    internal static extern uint tpdf_bitmap_height(IntPtr bitmap);

    [DllImport(Library)]
    internal static extern nuint tpdf_bitmap_stride(IntPtr bitmap);

    [DllImport(Library)]
    internal static extern IntPtr tpdf_bitmap_data(IntPtr bitmap, out nuint len);

    [DllImport(Library)]
    internal static extern void tpdf_bitmap_free(IntPtr bitmap);

    // ---- signatures, read (12.8) ------------------------------------------
    //
    // Reading only. `save_signed` and the `Signer` callback are not projected
    // through the C ABI at all, so there is nothing here to declare for them.

    [DllImport(Library)]
    internal static extern int tpdf_document_signatures(IntPtr doc, out IntPtr signatures);

    [DllImport(Library)]
    internal static extern uint tpdf_signatures_count(IntPtr signatures);

    [DllImport(Library)]
    internal static extern void tpdf_signatures_free(IntPtr signatures);

    [DllImport(Library)]
    internal static extern int tpdf_signature_field_name(
        IntPtr signatures, uint index, out IntPtr text);

    [DllImport(Library)]
    internal static extern int tpdf_signature_sub_filter(
        IntPtr signatures, uint index, out IntPtr text);

    [DllImport(Library)]
    internal static extern int tpdf_signature_reason(
        IntPtr signatures, uint index, out IntPtr text);

    [DllImport(Library)]
    internal static extern int tpdf_signature_location(
        IntPtr signatures, uint index, out IntPtr text);

    [DllImport(Library)]
    internal static extern int tpdf_signature_name(
        IntPtr signatures, uint index, out IntPtr text);

    [DllImport(Library)]
    internal static extern int tpdf_signature_coverage(
        IntPtr signatures, uint index, out int coverage);

    [DllImport(Library)]
    internal static extern int tpdf_signature_covers_whole_file(IntPtr signatures, uint index);

    [DllImport(Library)]
    internal static extern int tpdf_signature_is_usage_rights(IntPtr signatures, uint index);

    [DllImport(Library)]
    internal static extern uint tpdf_signature_certification_level(IntPtr signatures, uint index);

    [DllImport(Library)]
    internal static extern uint tpdf_signature_span_count(IntPtr signatures, uint index);

    [DllImport(Library)]
    internal static extern int tpdf_signature_span(
        IntPtr signatures, uint index, uint span, out ulong start, out ulong length);

    [DllImport(Library)]
    internal static extern IntPtr tpdf_trust_anchors_new();

    [DllImport(Library)]
    internal static extern int tpdf_trust_anchors_add(IntPtr anchors, byte[] der, nuint len);

    [DllImport(Library)]
    internal static extern uint tpdf_trust_anchors_count(IntPtr anchors);

    [DllImport(Library)]
    internal static extern void tpdf_trust_anchors_free(IntPtr anchors);

    [DllImport(Library)]
    internal static extern int tpdf_document_verify_signatures(
        IntPtr doc, IntPtr anchors, int judgeValidity, long at, out IntPtr verdicts);

    [DllImport(Library)]
    internal static extern uint tpdf_verdicts_count(IntPtr verdicts);

    [DllImport(Library)]
    internal static extern void tpdf_verdicts_free(IntPtr verdicts);

    [DllImport(Library)]
    internal static extern int tpdf_verdict_cms_state(IntPtr verdicts, uint index, out int state);

    [DllImport(Library)]
    internal static extern int tpdf_verdict_document_digest(
        IntPtr verdicts, uint index, out int digest);

    [DllImport(Library)]
    internal static extern int tpdf_verdict_signature_check(
        IntPtr verdicts, uint index, out int check);

    [DllImport(Library)]
    internal static extern int tpdf_verdict_chain(IntPtr verdicts, uint index, out int chain);

    [DllImport(Library)]
    internal static extern int tpdf_verdict_signer_subject(
        IntPtr verdicts, uint index, out IntPtr text);

    [DllImport(Library)]
    internal static extern int tpdf_verdict_signer_issuer(
        IntPtr verdicts, uint index, out IntPtr text);

    // `ref` rather than `out`, and the one place this file departs from the
    // shape of the others: this call returns a flag rather than a status, and
    // when the flag is 0 the engine writes nothing. An `out` would leave the
    // caller's slots holding whatever was on the stack while the compiler
    // believed them assigned; `ref` forces the caller to initialise them, so a
    // "there is no signer" answer reads back as the zeros it was given.
    [DllImport(Library)]
    internal static extern int tpdf_verdict_signer_validity(
        IntPtr verdicts, uint index, ref long notBefore, ref long notAfter);

    [DllImport(Library)]
    internal static extern uint tpdf_verdict_weakness_count(IntPtr verdicts, uint index);

    [DllImport(Library)]
    internal static extern int tpdf_verdict_weakness(
        IntPtr verdicts, uint index, uint weakness, out int value);

    internal static string? TakeString(IntPtr raw)
    {
        if (raw == IntPtr.Zero)
        {
            return null;
        }
        try
        {
            return Marshal.PtrToStringUTF8(raw);
        }
        finally
        {
            tpdf_string_free(raw);
        }
    }

    /// <summary>A text whose length was written beside it, taken and freed: a
    /// null byte may stand inside it.</summary>
    internal static string? TakeText(IntPtr raw, nuint length)
    {
        if (raw == IntPtr.Zero)
        {
            return null;
        }
        try
        {
            return Marshal.PtrToStringUTF8(raw, checked((int)length));
        }
        finally
        {
            tpdf_string_free(raw);
        }
    }

    internal static void Check(int status)
    {
        if (status == 0)
        {
            return;
        }
        var pointer = tpdf_last_error_message();
        var message = pointer == IntPtr.Zero
            ? $"tinker-pdf error {status}"
            : Marshal.PtrToStringUTF8(pointer) ?? $"tinker-pdf error {status}";
        throw new PdfException(message, (Status)status, LastError());
    }

    // ---- the write surface (gap 32) --------------------------------------
    //
    // Transcribed by hand from `crates/tinker-pdf-ffi/src/lib.rs`, which is
    // the contract: the crate ships no generated header. A unit test on the
    // Rust side pins every enum discriminant these declarations name, because
    // a reordered variant would compile on both sides and mean something
    // different on each.
    //
    // Resource and font *names* cross as pointer+length rather than as
    // strings, matching the facade's `&[u8]`: a PDF name is bytes, and a
    // marshalled string would decide an encoding on the caller's behalf.

    [DllImport(Library)]
    internal static extern int tpdf_document_validate(IntPtr doc, out IntPtr defects);

    [DllImport(Library)]
    internal static extern uint tpdf_defects_count(IntPtr defects);

    [DllImport(Library)]
    internal static extern int tpdf_defect_rule(IntPtr defects, uint index, out IntPtr text);

    [DllImport(Library)]
    internal static extern int tpdf_defect_message(IntPtr defects, uint index, out IntPtr text);

    [DllImport(Library)]
    internal static extern void tpdf_defects_free(IntPtr defects);

    [DllImport(Library)]
    internal static extern int tpdf_write_options_init(out WriteOptionsRaw options);

    [DllImport(Library)]
    internal static extern int tpdf_document_editor(IntPtr doc, out IntPtr editor);

    [DllImport(Library)]
    internal static extern void tpdf_editor_free(IntPtr editor);

    [DllImport(Library)]
    internal static extern int tpdf_editor_is_dirty(IntPtr editor);

    [DllImport(Library)]
    internal static extern uint tpdf_editor_page_count(IntPtr editor);

    [DllImport(Library)]
    internal static extern int tpdf_editor_delete_page(IntPtr editor, uint index);

    [DllImport(Library)]
    internal static extern int tpdf_editor_move_page(IntPtr editor, uint from, uint to);

    [DllImport(Library)]
    internal static extern int tpdf_editor_rotate_page(IntPtr editor, uint index, long degrees);

    [DllImport(Library)]
    internal static extern int tpdf_editor_insert_page(
        IntPtr editor, uint index, double width, double height);

    [DllImport(Library)]
    internal static extern int tpdf_editor_set_crop_box(
        IntPtr editor, uint index, double x0, double y0, double x1, double y1);

    [DllImport(Library)]
    internal static extern int tpdf_editor_append_content(
        IntPtr editor, uint page, byte[] operators, nuint len);

    [DllImport(Library)]
    internal static extern uint tpdf_editor_field_count(IntPtr editor);

    [DllImport(Library)]
    internal static extern int tpdf_editor_field_name(IntPtr editor, uint index, out IntPtr text);

    [DllImport(Library)]
    internal static extern int tpdf_editor_field_value(IntPtr editor, uint index, out IntPtr text);

    [DllImport(Library)]
    internal static extern int tpdf_editor_fill_field(
        IntPtr editor, byte[] name, byte[] value, out IntPtr report);

    [DllImport(Library)]
    internal static extern int tpdf_editor_set_checkbox(IntPtr editor, byte[] name, int on);

    [DllImport(Library)]
    internal static extern int tpdf_editor_select_radio(
        IntPtr editor, byte[] name, byte[] option);

    [DllImport(Library)]
    internal static extern int tpdf_editor_checkpoint(IntPtr editor, out IntPtr checkpoint);

    [DllImport(Library)]
    internal static extern int tpdf_editor_restore(IntPtr editor, IntPtr checkpoint);

    [DllImport(Library)]
    internal static extern void tpdf_checkpoint_free(IntPtr checkpoint);

    [DllImport(Library)]
    internal static extern int tpdf_editor_save(
        IntPtr editor, ref WriteOptionsRaw options, out IntPtr buffer);

    [DllImport(Library)]
    internal static extern IntPtr tpdf_buffer_data(IntPtr buffer, out nuint len);

    [DllImport(Library)]
    internal static extern nuint tpdf_buffer_len(IntPtr buffer);

    [DllImport(Library)]
    internal static extern void tpdf_buffer_free(IntPtr buffer);

    [DllImport(Library)]
    internal static extern uint tpdf_fill_report_count(IntPtr report);

    [DllImport(Library)]
    internal static extern int tpdf_fill_report_message(
        IntPtr report, uint index, out IntPtr text);

    [DllImport(Library)]
    internal static extern int tpdf_fill_report_widget(
        IntPtr report, uint index, out uint number, out ushort generation);

    [DllImport(Library)]
    internal static extern int tpdf_fill_report_defect(IntPtr report, uint index, out int defect);

    [DllImport(Library)]
    internal static extern void tpdf_fill_report_free(IntPtr report);

    [DllImport(Library)]
    internal static extern int tpdf_builder_new(out IntPtr builder);

    [DllImport(Library)]
    internal static extern void tpdf_builder_free(IntPtr builder);

    [DllImport(Library)]
    internal static extern int tpdf_builder_add_base_font(
        IntPtr builder, byte[] resource, nuint resourceLen, byte[] baseFont, nuint baseFontLen);

    [DllImport(Library)]
    internal static extern int tpdf_builder_add_embedded_font(
        IntPtr builder,
        byte[] resource, nuint resourceLen,
        byte[] baseFont, nuint baseFontLen,
        byte[] program, nuint programLen);

    [DllImport(Library)]
    internal static extern int tpdf_builder_set_subset_fonts(IntPtr builder, int subset);

    [DllImport(Library)]
    internal static extern int tpdf_builder_add_image(
        IntPtr builder, byte[] resource, nuint resourceLen, ref ImageRaw image);

    [DllImport(Library)]
    internal static extern int tpdf_builder_set_info(
        IntPtr builder, byte[] key, nuint keyLen, byte[] value);

    [DllImport(Library)]
    internal static extern int tpdf_builder_begin_page(
        IntPtr builder, double width, double height, out IntPtr page);

    [DllImport(Library)]
    internal static extern int tpdf_builder_push_page(IntPtr builder, IntPtr page);

    [DllImport(Library)]
    internal static extern int tpdf_builder_set_outline(
        IntPtr builder, IntPtr[] entries, nuint count);

    [DllImport(Library)]
    internal static extern int tpdf_builder_finish(IntPtr builder, out IntPtr buffer);

    [DllImport(Library)]
    internal static extern void tpdf_page_builder_free(IntPtr page);

    [DllImport(Library)]
    internal static extern int tpdf_page_builder_text(
        IntPtr page, byte[] font, nuint fontLen,
        double size, double x, double y, byte[] text);

    [DllImport(Library)]
    internal static extern int tpdf_page_builder_fill_rect(
        IntPtr page, double x, double y, double w, double h, double grey);

    [DllImport(Library)]
    internal static extern int tpdf_page_builder_image(
        IntPtr page, byte[] resource, nuint resourceLen,
        double x, double y, double w, double h);

    [DllImport(Library)]
    internal static extern int tpdf_page_builder_set_fill_rgb(
        IntPtr page, double r, double g, double b);

    [DllImport(Library)]
    internal static extern int tpdf_page_builder_set_stroke_rgb(
        IntPtr page, double r, double g, double b);

    [DllImport(Library)]
    internal static extern int tpdf_page_builder_set_crop_box(
        IntPtr page, double x0, double y0, double x1, double y1);

    [DllImport(Library)]
    internal static extern int tpdf_page_builder_raw(IntPtr page, byte[] operators, nuint len);

    [DllImport(Library)]
    internal static extern int tpdf_page_builder_link(
        IntPtr page, double x0, double y0, double x1, double y1, ref TargetRaw target);

    [DllImport(Library)]
    internal static extern int tpdf_destination_init_fit(out DestinationRaw destination);

    [DllImport(Library)]
    internal static extern int tpdf_outline_entry_new(byte[] title, out IntPtr entry);

    [DllImport(Library)]
    internal static extern int tpdf_outline_entry_set_target(IntPtr entry, ref TargetRaw target);

    [DllImport(Library)]
    internal static extern int tpdf_outline_entry_set_open(IntPtr entry, int open);

    [DllImport(Library)]
    internal static extern int tpdf_outline_entry_add_child(IntPtr parent, IntPtr child);

    [DllImport(Library)]
    internal static extern void tpdf_outline_entry_free(IntPtr entry);

    /// <summary>A null-terminated UTF-8 copy, which is what every string
    /// argument on this boundary is.</summary>
    internal static byte[] Utf8(string text) =>
        System.Text.Encoding.UTF8.GetBytes(text + '\0');

    /// <summary>The same of the argument <paramref name="name"/>, refused
    /// where a null character inside it would end it there.</summary>
    internal static byte[] Text(string text, string name) =>
        text.Contains('\0')
            ? throw new ArgumentException("It holds a null character.", name)
            : Utf8(text);
}

/// <summary>
/// <c>TpdfWriteOptions</c>, field for field.
/// </summary>
/// <remarks>
/// Sequential layout with every field an <c>int</c>, <c>uint</c> or pointer,
/// because the Rust side widened its booleans and version pair for exactly
/// this: a hand-written P/Invoke should have no packing to guess at.
///
/// Never zero one of these and use it. A zeroed struct is a <i>rewrite at
/// version 0.0</i>, which is not the engine's default and not a version any
/// reader knows; <see cref="WriteOptions.ToRaw"/> starts from
/// <c>tpdf_write_options_init</c> instead.
/// </remarks>
[StructLayout(LayoutKind.Sequential)]
internal struct WriteOptionsRaw
{
    internal int Mode;
    internal int Linearize;
    internal uint VersionMajor;
    internal uint VersionMinor;
    internal int ObjectStreams;
    internal int Compress;
    internal int GarbageCollect;
    internal IntPtr Encryption;
}

/// <summary><c>TpdfEncryption</c>, field for field.</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct EncryptionRaw
{
    internal IntPtr UserPassword;
    internal IntPtr OwnerPassword;
    internal int Permissions;
    internal IntPtr Entropy;
    internal nuint EntropyLen;
}

/// <summary><c>TpdfDestination</c>, field for field.</summary>
/// <remarks>
/// A component that is <c>double.NaN</c> is 12.3.2.2's <c>null</c> — "retain
/// the current value" — rather than a coordinate.
/// </remarks>
[StructLayout(LayoutKind.Sequential)]
internal struct DestinationRaw
{
    internal int Kind;
    internal double Left;
    internal double Bottom;
    internal double Right;
    internal double Top;
    internal double Zoom;
}

/// <summary><c>TpdfTarget</c>, field for field.</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct TargetRaw
{
    internal int Kind;
    internal uint PageIndex;
    internal DestinationRaw View;
    internal IntPtr Uri;
}

/// <summary><c>TpdfImage</c>, field for field.</summary>
[StructLayout(LayoutKind.Sequential)]
internal struct ImageRaw
{
    internal int Kind;
    internal uint Width;
    internal uint Height;
    internal IntPtr Data;
    internal nuint DataLen;
}

/// <summary>
/// <c>TpdfSourceVtable</c>: its <c>len</c>, <c>read</c> and <c>free</c>, three
/// function pointers in that order.
/// </summary>
[StructLayout(LayoutKind.Sequential)]
internal struct SourceVtableRaw
{
    internal IntPtr Len;
    internal IntPtr Read;
    internal IntPtr Free;
}

internal sealed class DocumentHandle : SafeHandle
{
    internal DocumentHandle() : base(IntPtr.Zero, ownsHandle: true) { }

    public override bool IsInvalid => handle == IntPtr.Zero;

    protected override bool ReleaseHandle()
    {
        Native.tpdf_document_free(handle);
        return true;
    }
}

/// <summary>
/// A document's bytes on demand, which a host implements: what
/// <see cref="ByteSources.AsByteSource"/> makes a source the engine reads of.
/// </summary>
/// <remarks>
/// The engine asks from whatever thread is working, and from several at once,
/// so an implementation must be safe for concurrent use. One that throws has
/// not the range it was asked for. One that is <see cref="IDisposable"/> is
/// disposed with the last document and the last <see cref="ByteSource"/> over
/// it.
/// </remarks>
public interface IByteSource
{
    /// <summary>The document's length, fixed for the life of the source.</summary>
    long Length { get; }

    /// <summary>
    /// Writes at most <paramref name="into"/>'s length of bytes from
    /// <paramref name="offset"/> and returns how many, or a negative number to
    /// say the range is not here: the call that needed it fails, naming the
    /// range, and the caller fetches it and asks again.
    /// </summary>
    int ReadAt(long offset, Span<byte> into);
}

/// <summary>What makes a <see cref="ByteSource"/> of a host's own.</summary>
public static class ByteSources
{
    /// <summary>
    /// <paramref name="source"/> as the engine has one, for every call that
    /// takes a source: one that counts what is asked of it, for one.
    /// </summary>
    public static ByteSource AsByteSource(this IByteSource source)
    {
        ArgumentNullException.ThrowIfNull(source);
        Native.Check(Native.tpdf_byte_source_new(HostSource.Vtable, HostSource.Context(source), out var raw));
        return ByteSource.Own(raw);
    }
}

/// <summary>
/// The engine's side of an <see cref="IByteSource"/>: <c>TpdfSourceVtable</c>,
/// whose context is a <see cref="GCHandle"/> to the source, which its
/// <c>free</c> releases. No exception crosses into the engine.
/// </summary>
internal static class HostSource
{
    [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
    private delegate ulong LenCallback(IntPtr ctx);

    [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
    private delegate long ReadCallback(IntPtr ctx, ulong offset, IntPtr output, ulong capacity);

    [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
    private delegate void FreeCallback(IntPtr ctx);

    // Held for the life of the process: the engine calls through these
    // pointers, from any thread, for as long as any streamed document lives.
    private static readonly LenCallback LenOf = Len;
    private static readonly ReadCallback ReadOf = Read;
    private static readonly FreeCallback FreeOf = Free;

    internal static readonly SourceVtableRaw Vtable = new()
    {
        Len = Marshal.GetFunctionPointerForDelegate(LenOf),
        Read = Marshal.GetFunctionPointerForDelegate(ReadOf),
        Free = Marshal.GetFunctionPointerForDelegate(FreeOf),
    };

    /// <summary>
    /// The context of <paramref name="source"/>, which the engine owns with
    /// the call it is handed to: it calls <c>free</c> when nothing over the
    /// source is left, or before that call returns where it is refused.
    /// </summary>
    internal static IntPtr Context(IByteSource source) => GCHandle.ToIntPtr(GCHandle.Alloc(source));

    private static IByteSource Of(IntPtr ctx) => (IByteSource)GCHandle.FromIntPtr(ctx).Target!;

    private static ulong Len(IntPtr ctx)
    {
        try
        {
            return checked((ulong)Of(ctx).Length);
        }
        catch
        {
            return 0;
        }
    }

    private static long Read(IntPtr ctx, ulong offset, IntPtr output, ulong capacity)
    {
        try
        {
            // What a span has no room for is asked for again.
            var count = (int)Math.Min(capacity, (ulong)int.MaxValue);
            unsafe
            {
                return Of(ctx).ReadAt(checked((long)offset), new Span<byte>((byte*)output, count));
            }
        }
        catch
        {
            return -1;
        }
    }

    private static void Free(IntPtr ctx)
    {
        try
        {
            var context = GCHandle.FromIntPtr(ctx);
            var source = context.Target;
            context.Free();
            (source as IDisposable)?.Dispose();
        }
        catch
        {
            // Nothing unwinds into the engine.
        }
    }
}

/// <summary>A file read at offsets.</summary>
/// <remarks>
/// Every read names its own offset to <see cref="RandomAccess"/> and none moves
/// a cursor another shares. The length is the file's at open, which every
/// offset in the document is measured against, so bytes appended later are
/// never read, and a read past the end of a file that shrank answers with
/// none, which is a range that is not here.
/// </remarks>
internal sealed class FileSource : IByteSource, IDisposable
{
    private readonly FileStream _file;
    private readonly SafeFileHandle _handle;

    private FileSource(FileStream file)
    {
        _file = file;
        _handle = file.SafeFileHandle;
        Length = file.Length;
    }

    public long Length { get; }

    public int ReadAt(long offset, Span<byte> into) => RandomAccess.Read(_handle, into, offset);

    public void Dispose() => _file.Dispose();

    /// <summary>
    /// <paramref name="path"/> opened on demand: the document's raw handle, or
    /// zero when the streamed open failed.
    /// </summary>
    /// <remarks>
    /// Shared for reading, writing and deletion, as <c>std::fs::File</c>
    /// opens the CLI's and Python's sources, so saving over the path while
    /// the document lives never throws. Throws as opening the file throws.
    /// </remarks>
    internal static IntPtr Open(string path)
    {
        var file = new FileStream(path, new FileStreamOptions
        {
            Mode = FileMode.Open,
            Access = FileAccess.Read,
            Share = FileShare.ReadWrite | FileShare.Delete,
            Options = FileOptions.RandomAccess,
            BufferSize = 0,
        });
        FileSource source;
        try
        {
            source = new FileSource(file);
        }
        catch
        {
            file.Dispose();
            throw;
        }
        var status = Native.tpdf_document_open_streaming(
            HostSource.Vtable, HostSource.Context(source), out var raw);
        return status == 0 ? raw : IntPtr.Zero;
    }
}

internal sealed class BitmapHandle : SafeHandle
{
    internal BitmapHandle() : base(IntPtr.Zero, ownsHandle: true) { }

    public override bool IsInvalid => handle == IntPtr.Zero;

    protected override bool ReleaseHandle()
    {
        Native.tpdf_bitmap_free(handle);
        return true;
    }
}

/// <summary>A rendered page.</summary>
public sealed partial class Bitmap : IDisposable
{
    private readonly BitmapHandle _handle;

    internal Bitmap(IntPtr raw)
    {
        _handle = new BitmapHandle();
        Marshal.InitHandle(_handle, raw);
    }

    /// <summary>Width in pixels.</summary>
    public uint Width => Native.tpdf_bitmap_width(_handle.DangerousGetHandle());

    /// <summary>Height in pixels.</summary>
    public uint Height => Native.tpdf_bitmap_height(_handle.DangerousGetHandle());

    /// <summary>Bytes per row.</summary>
    public nuint Stride => Native.tpdf_bitmap_stride(_handle.DangerousGetHandle());

    /// <summary>
    /// The pixels, as a span over the engine's own memory.
    /// </summary>
    /// <remarks>
    /// Zero-copy, and therefore only valid while this bitmap is alive. Copy it
    /// with <c>ToArray</c> if it must outlive the bitmap.
    /// </remarks>
    public ReadOnlySpan<byte> Pixels
    {
        get
        {
            var pointer = Native.tpdf_bitmap_data(_handle.DangerousGetHandle(), out var len);
            if (pointer == IntPtr.Zero)
            {
                return ReadOnlySpan<byte>.Empty;
            }
            unsafe
            {
                return new ReadOnlySpan<byte>(pointer.ToPointer(), checked((int)len));
            }
        }
    }

    /// <summary>Releases the bitmap.</summary>
    public void Dispose() => _handle.Dispose();
}


internal sealed class SignaturesHandle : SafeHandle
{
    internal SignaturesHandle() : base(IntPtr.Zero, ownsHandle: true) { }

    public override bool IsInvalid => handle == IntPtr.Zero;

    protected override bool ReleaseHandle()
    {
        Native.tpdf_signatures_free(handle);
        return true;
    }
}

internal sealed class TrustAnchorsHandle : SafeHandle
{
    internal TrustAnchorsHandle() : base(IntPtr.Zero, ownsHandle: true) { }

    public override bool IsInvalid => handle == IntPtr.Zero;

    protected override bool ReleaseHandle()
    {
        Native.tpdf_trust_anchors_free(handle);
        return true;
    }
}

internal sealed class VerdictsHandle : SafeHandle
{
    internal VerdictsHandle() : base(IntPtr.Zero, ownsHandle: true) { }

    public override bool IsInvalid => handle == IntPtr.Zero;

    protected override bool ReleaseHandle()
    {
        Native.tpdf_verdicts_free(handle);
        return true;
    }
}

/// <summary>An accessor that hands back an engine-allocated string or null.</summary>
internal delegate int StringAccessor(IntPtr handle, uint index, out IntPtr text);

/// <summary>Every digital signature a document carries (12.8), read.</summary>
/// <remarks>
/// Nothing here is verified; that is <see cref="Document.VerifySignatures"/>.
/// Each entry says what the file claims and what checking that claim against
/// the file established.
///
/// The reading is the engine's own copy, so this outlives the
/// <see cref="Document"/> it came from and is disposed independently.
///
/// Every accessor takes an index below <see cref="Count"/>; anything at or
/// past it throws <see cref="PdfException"/> rather than returning a
/// plausible-looking nothing.
/// </remarks>
public sealed class Signatures : IDisposable
{
    private readonly SignaturesHandle _handle;

    internal Signatures(IntPtr raw)
    {
        _handle = new SignaturesHandle();
        Marshal.InitHandle(_handle, raw);
    }

    /// <summary>How many signatures there are.</summary>
    public uint Count => Native.tpdf_signatures_count(_handle.DangerousGetHandle());

    /// <summary>
    /// The fully qualified name of the field holding the signature (12.7.3.2),
    /// or null when it was reached through the catalog's /Perms instead.
    /// </summary>
    public string? FieldName(uint index) => Text(Native.tpdf_signature_field_name, index);

    /// <summary>
    /// /SubFilter exactly as the document wrote it, recognised or not, or null
    /// when the dictionary has none.
    /// </summary>
    public string? SubFilter(uint index) => Text(Native.tpdf_signature_sub_filter, index);

    /// <summary>/Reason, or null.</summary>
    public string? Reason(uint index) => Text(Native.tpdf_signature_reason, index);

    /// <summary>/Location, or null.</summary>
    public string? Location(uint index) => Text(Native.tpdf_signature_location, index);

    /// <summary>
    /// /Name — who the signer <i>claims</i> to be, which is not the
    /// certificate's answer. That one is
    /// <see cref="Verdicts.SignerSubject"/>.
    /// </summary>
    public string? SignerName(uint index) => Text(Native.tpdf_signature_name, index);

    /// <summary>What the signature's /ByteRange covers, checked against the file.</summary>
    public Coverage CoverageOf(uint index)
    {
        Native.Check(Native.tpdf_signature_coverage(
            _handle.DangerousGetHandle(), index, out var value));
        return (Coverage)value;
    }

    /// <summary>Whether the signature covers every byte of the file.</summary>
    public bool CoversWholeFile(uint index) =>
        Native.tpdf_signature_covers_whole_file(_handle.DangerousGetHandle(), index) != 0;

    /// <summary>
    /// Whether this is a usage-rights signature (12.8.4), which grants a
    /// reader capabilities and makes <b>no claim about the document's
    /// content</b>.
    /// </summary>
    public bool IsUsageRights(uint index) =>
        Native.tpdf_signature_is_usage_rights(_handle.DangerousGetHandle(), index) != 0;

    /// <summary>
    /// The /DocMDP certification level (12.8.2.2): 1, 2 or 3, or 0 for none —
    /// which is what an ordinary approval signature reads as, and also what a
    /// /P value the specification does not define reads as.
    /// </summary>
    public uint CertificationLevel(uint index) =>
        Native.tpdf_signature_certification_level(_handle.DangerousGetHandle(), index);

    /// <summary>How many spans /ByteRange names. Zero when it was unreadable.</summary>
    public uint SpanCount(uint index) =>
        Native.tpdf_signature_span_count(_handle.DangerousGetHandle(), index);

    /// <summary>One span's start and length, as offsets into the file.</summary>
    public (ulong Start, ulong Length) Span(uint index, uint span)
    {
        Native.Check(Native.tpdf_signature_span(
            _handle.DangerousGetHandle(), index, span, out var start, out var length));
        return (start, length);
    }

    private string? Text(StringAccessor accessor, uint index)
    {
        Native.Check(accessor(_handle.DangerousGetHandle(), index, out var raw));
        return Native.TakeString(raw);
    }

    /// <summary>Releases the reading.</summary>
    public void Dispose() => _handle.Dispose();
}

/// <summary>Certificates the caller trusts, as DER.</summary>
/// <remarks>
/// Empty by default and never populated by the engine: there is no bundled
/// root store and there will not be one. A verification run against an empty
/// set reports <see cref="Chain.NoAnchors"/>, which is honest — without
/// something trusted to reach, a chain proves that a key signed something and
/// not whose key it was.
///
/// Anchors go in one at a time because <see cref="Add"/> refuses bytes that
/// are not a certificate at the moment they are offered; a single call taking
/// an array could only say that one of them was bad.
/// </remarks>
public sealed partial class TrustAnchors : IDisposable
{
    private readonly TrustAnchorsHandle _handle;

    /// <summary>An empty set.</summary>
    public TrustAnchors()
    {
        _handle = new TrustAnchorsHandle();
        Marshal.InitHandle(_handle, Native.tpdf_trust_anchors_new());
    }

    internal IntPtr Raw => _handle.DangerousGetHandle();

    /// <summary>How many anchors there are.</summary>
    public uint Count => Native.tpdf_trust_anchors_count(Raw);

    /// <summary>
    /// Adds one DER certificate. Bytes that do not parse throw
    /// <see cref="PdfException"/> and are not kept.
    /// </summary>
    public void Add(byte[] der)
    {
        ArgumentNullException.ThrowIfNull(der);
        Native.Check(Native.tpdf_trust_anchors_add(Raw, der, (nuint)der.Length));
    }

    /// <summary>Releases the anchor set.</summary>
    public void Dispose() => _handle.Dispose();
}

/// <summary>What every signature in a document turns out to prove (12.8).</summary>
/// <remarks>
/// One verdict per signature, in the order <see cref="Signatures"/> returns
/// them, so index <i>i</i> of one names the same signature as index <i>i</i> of
/// the other.
///
/// There is no "is it valid" here, deliberately. Reading a signature is four
/// independent questions — what it covers, whether the covered bytes still
/// hash to what was signed, whether the signature was made by the key in the
/// certificate, and how far that certificate's chain reaches — and any one of
/// them can hold while another does not.
/// </remarks>
public sealed class Verdicts : IDisposable
{
    private readonly VerdictsHandle _handle;

    internal Verdicts(IntPtr raw)
    {
        _handle = new VerdictsHandle();
        Marshal.InitHandle(_handle, raw);
    }

    /// <summary>How many verdicts there are.</summary>
    public uint Count => Native.tpdf_verdicts_count(_handle.DangerousGetHandle());

    /// <summary>Whether the CMS blob could be read.</summary>
    public CmsState CmsStateOf(uint index)
    {
        Native.Check(Native.tpdf_verdict_cms_state(
            _handle.DangerousGetHandle(), index, out var value));
        return (CmsState)value;
    }

    /// <summary>Whether the covered bytes still hash to what was signed.</summary>
    public DocumentDigest DocumentDigestOf(uint index)
    {
        Native.Check(Native.tpdf_verdict_document_digest(
            _handle.DangerousGetHandle(), index, out var value));
        return (DocumentDigest)value;
    }

    /// <summary>Whether the signature verifies against the signer's own key.</summary>
    public SignatureCheck SignatureCheckOf(uint index)
    {
        Native.Check(Native.tpdf_verdict_signature_check(
            _handle.DangerousGetHandle(), index, out var value));
        return (SignatureCheck)value;
    }

    /// <summary>How far the certificate chain reached.</summary>
    public Chain ChainOf(uint index)
    {
        Native.Check(Native.tpdf_verdict_chain(
            _handle.DangerousGetHandle(), index, out var value));
        return (Chain)value;
    }

    /// <summary>
    /// The signer certificate's subject, rendered per RFC 4514, or null when
    /// the verdict names no signer.
    /// </summary>
    public string? SignerSubject(uint index) => Text(Native.tpdf_verdict_signer_subject, index);

    /// <summary>The signer certificate's issuer, or null when there is no signer.</summary>
    public string? SignerIssuer(uint index) => Text(Native.tpdf_verdict_signer_issuer, index);

    /// <summary>
    /// The signer certificate's notBefore and notAfter as seconds since the
    /// Unix epoch, or null when the verdict names no signer.
    /// </summary>
    /// <remarks>
    /// A window, not a judgement. Whether an instant falls inside it is the
    /// caller's to decide, unless it asked
    /// <see cref="Document.VerifySignatures"/> to judge — in which case a miss
    /// is <see cref="Weakness.OutsideValidity"/>.
    /// </remarks>
    public (long NotBefore, long NotAfter)? SignerValidity(uint index)
    {
        long notBefore = 0;
        long notAfter = 0;
        var described = Native.tpdf_verdict_signer_validity(
            _handle.DangerousGetHandle(), index, ref notBefore, ref notAfter);
        return described != 0 ? (notBefore, notAfter) : null;
    }

    /// <summary>How many weaknesses the verdict names.</summary>
    public uint WeaknessCount(uint index) =>
        Native.tpdf_verdict_weakness_count(_handle.DangerousGetHandle(), index);

    /// <summary>One weakness by position.</summary>
    public Weakness WeaknessAt(uint index, uint weakness)
    {
        Native.Check(Native.tpdf_verdict_weakness(
            _handle.DangerousGetHandle(), index, weakness, out var value));
        return (Weakness)value;
    }

    private string? Text(StringAccessor accessor, uint index)
    {
        Native.Check(accessor(_handle.DangerousGetHandle(), index, out var raw));
        return Native.TakeString(raw);
    }

    /// <summary>Releases the verdicts.</summary>
    public void Dispose() => _handle.Dispose();
}

/// <summary>An open PDF document.</summary>
public sealed partial class Document : IDisposable
{
    private readonly DocumentHandle _handle;

    private Document(IntPtr raw)
    {
        _handle = new DocumentHandle();
        Marshal.InitHandle(_handle, raw);
    }

    /// <summary>The engine's version.</summary>
    public static string Version =>
        Marshal.PtrToStringUTF8(Native.tpdf_version()) ?? "unknown";

    /// <summary>Opens a document from bytes.</summary>
    public static Document Open(byte[] bytes)
    {
        ArgumentNullException.ThrowIfNull(bytes);
        Native.Check(Native.tpdf_document_open(bytes, (nuint)bytes.Length, out var raw));
        return new Document(raw);
    }

    /// <summary>
    /// Opens a document from a file, reading it on demand wherever an open of
    /// its bytes would answer the same.
    /// </summary>
    /// <remarks>
    /// The file is opened through the streaming seam and read at offsets, and
    /// the document is kept when it answers as an open of the file's bytes
    /// would (<c>tpdf_document_answers_as_buffered</c>, asked before anything
    /// else is read), as <see cref="IsStreamed"/> then says. Otherwise the file
    /// is read whole and opened as <see cref="Open"/> opens bytes, so a damaged
    /// or a linearized file answers and warns as its bytes do. A file that
    /// will not open or read throws as <see cref="File.ReadAllBytes"/> throws.
    /// After the open, a read the file can no longer answer, because it shrank
    /// or the disk failed, reads as absent for the call that needed it, and
    /// the next call asks again.
    /// </remarks>
    public static Document OpenFile(string path)
    {
        ArgumentNullException.ThrowIfNull(path);
        var raw = FileSource.Open(path);
        if (raw != IntPtr.Zero)
        {
            var streamed = new Document(raw);
            if (Native.tpdf_document_answers_as_buffered(raw) != 0)
            {
                return streamed;
            }
            streamed.Dispose();
        }
        return Open(File.ReadAllBytes(path));
    }

    /// <summary>
    /// Whether the document reads its file on demand: true for one
    /// <see cref="OpenFile"/> kept streamed, false for one opened from bytes.
    /// </summary>
    public bool IsStreamed => Native.tpdf_document_is_streamed(_handle.DangerousGetHandle()) != 0;

    /// <summary>The number of pages.</summary>
    public uint PageCount => Native.tpdf_document_page_count(_handle.DangerousGetHandle());

    /// <summary>Whether the document is encrypted.</summary>
    public bool IsEncrypted =>
        Native.tpdf_document_is_encrypted(_handle.DangerousGetHandle()) != 0;

    /// <summary>
    /// Whether the document permits printing.
    /// </summary>
    /// <remarks>
    /// PDF permissions are advisory: a document that says printing is denied
    /// is asking, not enforcing.
    /// </remarks>
    public bool MayPrint => Native.tpdf_document_may_print(_handle.DangerousGetHandle()) != 0;

    /// <summary>Tries a password, reporting which one matched.</summary>
    public AuthLevel Authenticate(string password)
    {
        var bytes = System.Text.Encoding.UTF8.GetBytes(password + '\0');
        Native.Check(Native.tpdf_document_authenticate(
            _handle.DangerousGetHandle(), bytes, out var level));
        return (AuthLevel)level;
    }

    /// <summary>A page's size in points.</summary>
    public (double Width, double Height) PageSize(uint index)
    {
        Native.Check(Native.tpdf_page_size(
            _handle.DangerousGetHandle(), index, out var w, out var h));
        return (w, h);
    }

    /// <summary>A page's text.</summary>
    public string PageText(uint index)
    {
        Native.Check(Native.tpdf_page_text(_handle.DangerousGetHandle(), index, out var raw));
        try
        {
            return Marshal.PtrToStringUTF8(raw) ?? string.Empty;
        }
        finally
        {
            Native.tpdf_string_free(raw);
        }
    }

    /// <summary>
    /// Supplies a font for documents that embed none.
    /// </summary>
    /// <remarks>
    /// Without one, such a document extracts its text perfectly and draws none
    /// of it: the standard-14 metrics are built in, the outlines are not. The
    /// engine bundles no faces and reads no font directories, so a host that
    /// wants text drawn says where to find it — on .NET, usually a face read
    /// from the system font folder or shipped beside the application.
    ///
    /// The bytes are copied, so the arrays may be reused or collected after
    /// the call. <paramref name="regular"/> is required; the others fall back
    /// to it.
    /// </remarks>
    public void SetFonts(
        byte[] regular,
        byte[]? bold = null,
        byte[]? italic = null,
        byte[]? boldItalic = null)
    {
        ArgumentNullException.ThrowIfNull(regular);

        Native.Check(Native.tpdf_document_set_fonts(
            _handle.DangerousGetHandle(),
            regular, (nuint)regular.Length,
            bold, (nuint)(bold?.Length ?? 0),
            italic, (nuint)(italic?.Length ?? 0),
            boldItalic, (nuint)(boldItalic?.Length ?? 0)));
    }

    /// <summary>
    /// Draws the fonts a document does not embed with the faces the host has
    /// installed.
    /// </summary>
    /// <remarks>
    /// Installs the system-font provider over <paramref name="roots"/>, font
    /// folders or font files, or, given none, over the running system's font
    /// folders. Nothing is read until a page asks for a face, and which face
    /// answers a font is the provider's. Replaces whatever
    /// <see cref="SetFonts"/> or this set before. A root crosses as its UTF-8
    /// bytes.
    /// </remarks>
    public void UseSystemFonts(params string[] roots)
    {
        ArgumentNullException.ThrowIfNull(roots);
        var pinned = new GCHandle[roots.Length];
        try
        {
            var pointers = new IntPtr[roots.Length];
            var lengths = new nuint[roots.Length];
            for (var i = 0; i < roots.Length; i++)
            {
                ArgumentNullException.ThrowIfNull(roots[i], nameof(roots));
                var bytes = System.Text.Encoding.UTF8.GetBytes(roots[i]);
                pinned[i] = GCHandle.Alloc(bytes, GCHandleType.Pinned);
                pointers[i] = pinned[i].AddrOfPinnedObject();
                lengths[i] = (nuint)bytes.Length;
            }
            Native.Check(Native.tpdf_document_use_system_fonts(
                _handle.DangerousGetHandle(), pointers, lengths, (nuint)roots.Length));
        }
        finally
        {
            foreach (var handle in pinned)
            {
                if (handle.IsAllocated)
                {
                    handle.Free();
                }
            }
        }
    }

    /// <summary>Renders a page. A scale of 1.0 is 72 dpi.</summary>
    public Bitmap Render(uint index, double scale = 1.0, PixelFormat format = PixelFormat.Rgb8)
    {
        Native.Check(Native.tpdf_page_render(
            _handle.DangerousGetHandle(), index, scale, (int)format, out var raw));
        return new Bitmap(raw);
    }


    /// <summary>The document's digital signatures (12.8), read.</summary>
    /// <remarks>
    /// Nothing here is verified; that is <see cref="VerifySignatures"/>. The
    /// result owns its own reading, so it may outlive this document.
    /// </remarks>
    public Signatures ReadSignatures()
    {
        Native.Check(Native.tpdf_document_signatures(
            _handle.DangerousGetHandle(), out var raw));
        return new Signatures(raw);
    }

    /// <summary>What every signature in this document turns out to prove (12.8).</summary>
    /// <remarks>
    /// <paramref name="anchors"/> are the certificates the <i>caller</i>
    /// trusts, and it is required: an empty <see cref="TrustAnchors"/> is how a
    /// caller says it trusts nothing, and passing null instead would be this
    /// binding inventing a default the engine has not got.
    ///
    /// <paramref name="at"/> is the instant to judge certificate validity at,
    /// in seconds since the Unix epoch. Null — the default — reports the
    /// validity windows and judges nothing, because "expired" is a claim about
    /// now and a library that invents a now gives a different answer on a
    /// different day for the same bytes.
    /// </remarks>
    public Verdicts VerifySignatures(TrustAnchors anchors, long? at = null)
    {
        ArgumentNullException.ThrowIfNull(anchors);
        Native.Check(Native.tpdf_document_verify_signatures(
            _handle.DangerousGetHandle(),
            anchors.Raw,
            at.HasValue ? 1 : 0,
            at ?? 0,
            out var raw));
        return new Verdicts(raw);
    }

    /// <summary>
    /// The strict structural validator's findings, as rule names (ruling 13).
    /// </summary>
    /// <remarks>
    /// An empty array is a clean document. This is the check that keeps four
    /// byte-identical outputs from being identically wrong: the write-parity
    /// suite compares four surfaces' bytes to each other, and agreement alone
    /// would be satisfied by four copies of a broken file.
    /// </remarks>
    public string[] Validate()
    {
        Native.Check(Native.tpdf_document_validate(
            _handle.DangerousGetHandle(), out var raw));
        try
        {
            var count = Native.tpdf_defects_count(raw);
            var found = new string[count];
            for (uint i = 0; i < count; i++)
            {
                Native.Check(Native.tpdf_defect_rule(raw, i, out var text));
                found[i] = Native.TakeString(text) ?? string.Empty;
            }
            return found;
        }
        finally
        {
            Native.tpdf_defects_free(raw);
        }
    }

    /// <summary>An editor over this document.</summary>
    /// <remarks>
    /// Independent of this <see cref="Document"/>: the engine's editor holds
    /// its own reference to the shared object store, so disposing the document
    /// first is legal and the editor still saves correctly. That is why
    /// <c>EditorHandle</c> needs no keep-alive on its parent — and it is
    /// asserted by the smoke test rather than left inferred.
    /// </remarks>
    public Editor CreateEditor()
    {
        Native.Check(Native.tpdf_document_editor(_handle.DangerousGetHandle(), out var raw));
        return new Editor(raw);
    }

    /// <summary>Releases the document.</summary>
    public void Dispose() => _handle.Dispose();
}

// ---- writing (gap 32 milestone 5) -----------------------------------------
//
// Five more SafeHandles, on the DocumentHandle/BitmapHandle pattern exactly:
// a native handle is released once even if an exception unwinds past it, and
// a finalizer releases one the caller never disposed.

internal sealed class EditorHandle : SafeHandle
{
    internal EditorHandle() : base(IntPtr.Zero, ownsHandle: true) { }

    public override bool IsInvalid => handle == IntPtr.Zero;

    protected override bool ReleaseHandle()
    {
        Native.tpdf_editor_free(handle);
        return true;
    }
}

internal sealed class CheckpointHandle : SafeHandle
{
    internal CheckpointHandle() : base(IntPtr.Zero, ownsHandle: true) { }

    public override bool IsInvalid => handle == IntPtr.Zero;

    protected override bool ReleaseHandle()
    {
        Native.tpdf_checkpoint_free(handle);
        return true;
    }
}

internal sealed class BufferHandle : SafeHandle
{
    internal BufferHandle() : base(IntPtr.Zero, ownsHandle: true) { }

    public override bool IsInvalid => handle == IntPtr.Zero;

    protected override bool ReleaseHandle()
    {
        Native.tpdf_buffer_free(handle);
        return true;
    }
}

internal sealed class BuilderHandle : SafeHandle
{
    internal BuilderHandle() : base(IntPtr.Zero, ownsHandle: true) { }

    public override bool IsInvalid => handle == IntPtr.Zero;

    protected override bool ReleaseHandle()
    {
        Native.tpdf_builder_free(handle);
        return true;
    }
}

internal sealed class PageBuilderHandle : SafeHandle
{
    internal PageBuilderHandle() : base(IntPtr.Zero, ownsHandle: true) { }

    public override bool IsInvalid => handle == IntPtr.Zero;

    protected override bool ReleaseHandle()
    {
        Native.tpdf_page_builder_free(handle);
        return true;
    }
}

internal sealed class OutlineEntryHandle : SafeHandle
{
    internal OutlineEntryHandle() : base(IntPtr.Zero, ownsHandle: true) { }

    public override bool IsInvalid => handle == IntPtr.Zero;

    protected override bool ReleaseHandle()
    {
        Native.tpdf_outline_entry_free(handle);
        return true;
    }
}

/// <summary>A widget a fill wrote a value for and could not draw.</summary>
/// <remarks>
/// <b>The fourth outcome.</b> A fill has three answers, not two: it throws
/// when nothing was written, returns an empty array when the value was written
/// and every widget drawn, and returns a non-empty one when the value was
/// written and these widgets were left showing whatever they showed before,
/// because 12.5.2's required <c>/Rect</c> is missing from them. Ruling 2
/// degrades rather than failing; ruling 10 makes the degradation name the
/// object it happened to.
/// </remarks>
public sealed record SkippedWidget(uint ObjectNumber, ushort Generation, WidgetDefect Reason, string Message)
{
    /// <summary>The engine's own wording, so .NET and Rust say the same
    /// sentence about the same document.</summary>
    public override string ToString() => Message;
}

/// <summary>An editor's state, taken as a value.</summary>
/// <remarks>
/// Not an open transaction: taking one changes nothing, disposing one commits
/// nothing because nothing was pending, and <see cref="Editor.Restore"/> is
/// idempotent — which is what a <c>finally</c> running after its own
/// <c>catch</c> needs.
/// </remarks>
public sealed partial class Checkpoint : IDisposable
{
    private readonly CheckpointHandle _handle;

    internal Checkpoint(IntPtr raw)
    {
        _handle = new CheckpointHandle();
        Marshal.InitHandle(_handle, raw);
    }

    internal IntPtr Raw => _handle.DangerousGetHandle();

    /// <summary>Releases the checkpoint. Nothing is committed.</summary>
    public void Dispose() => _handle.Dispose();
}

/// <summary>How to encrypt on save.</summary>
/// <remarks>
/// <paramref name="Entropy"/> is <b>48 caller-supplied bytes</b> — the 32-byte
/// file key and two 8-byte salts. There is no default and there will not be
/// one: this engine has no opinion about where randomness comes from, and a
/// binding that invented one would violate ruling 11 and hide the single input
/// that makes encrypted output non-reproducible.
/// </remarks>
public sealed record Encryption(
    string UserPassword,
    string OwnerPassword,
    int Permissions,
    byte[] Entropy);

/// <summary>Options for writing, starting from the engine's own defaults.</summary>
/// <remarks>
/// A binding invents no defaults (ruling 11), so a new instance is whatever
/// <c>tpdf_write_options_init</c> fills in and every property overrides one
/// field of it. A .NET caller who sets nothing writes the file a Rust caller
/// who sets nothing writes, byte for byte.
/// </remarks>
public sealed class WriteOptions
{
    /// <summary>Rewrite or incremental (7.5.6).</summary>
    public WriteMode Mode { get; set; } = WriteMode.Rewrite;

    /// <summary>Lay the file out for the first page to arrive first (Annex F).
    /// A request rather than a guarantee.</summary>
    public bool? Linearize { get; set; }

    /// <summary>The PDF version to declare in the header, on a rewrite.</summary>
    public (uint Major, uint Minor)? Version { get; set; }

    /// <summary>Pack eligible objects into object streams (7.5.7).</summary>
    public bool? ObjectStreams { get; set; }

    /// <summary>Compress content streams the caller has not already encoded.</summary>
    public bool? Compress { get; set; }

    /// <summary>Drop objects nothing reaches from the trailer, on a rewrite.</summary>
    public bool? GarbageCollect { get; set; }

    /// <summary>Encrypt on save, or null for a plain file.</summary>
    public Encryption? Encryption { get; set; }

    /// <summary>
    /// The engine's defaults with this object's overrides applied.
    /// </summary>
    /// <remarks>
    /// Starts from <c>tpdf_write_options_init</c> rather than from a zeroed
    /// struct, because a zeroed one is a rewrite at version 0.0 — not the
    /// engine's default and not a version any reader knows.
    /// </remarks>
    internal WriteOptionsRaw ToRaw()
    {
        Native.Check(Native.tpdf_write_options_init(out var raw));
        raw.Mode = (int)Mode;
        if (Linearize.HasValue) raw.Linearize = Linearize.Value ? 1 : 0;
        if (Version.HasValue)
        {
            raw.VersionMajor = Version.Value.Major;
            raw.VersionMinor = Version.Value.Minor;
        }
        if (ObjectStreams.HasValue) raw.ObjectStreams = ObjectStreams.Value ? 1 : 0;
        if (Compress.HasValue) raw.Compress = Compress.Value ? 1 : 0;
        if (GarbageCollect.HasValue) raw.GarbageCollect = GarbageCollect.Value ? 1 : 0;
        return raw;
    }
}

/// <summary>Edits layered over an open document.</summary>
/// <remarks>
/// Independent of the <see cref="Document"/> it came from, so the document may
/// be disposed first.
///
/// <b>Not thread-safe.</b> The read surface is, because every read borrows an
/// immutable shared document; an editor is mutable state, so two threads in
/// one instance is a data race no wrapper can prevent. One per thread, or your
/// own lock.
/// </remarks>
public sealed partial class Editor : IDisposable
{
    private readonly EditorHandle _handle;

    internal Editor(IntPtr raw)
    {
        _handle = new EditorHandle();
        Marshal.InitHandle(_handle, raw);
    }

    private IntPtr Raw => _handle.DangerousGetHandle();

    /// <summary>Whether anything has been changed.</summary>
    public bool IsDirty => Native.tpdf_editor_is_dirty(Raw) != 0;

    /// <summary>
    /// How many pages the document has as this editor sees it, which is not
    /// the document's own count once a page has been inserted or deleted here.
    /// </summary>
    public uint PageCount => Native.tpdf_editor_page_count(Raw);

    /// <summary>How many form fields the document has.</summary>
    public uint FieldCount => Native.tpdf_editor_field_count(Raw);

    /// <summary>A field's fully qualified name (12.7.3.2).</summary>
    public string FieldName(uint index)
    {
        Native.Check(Native.tpdf_editor_field_name(Raw, index, out var raw));
        return Native.TakeString(raw) ?? string.Empty;
    }

    /// <summary>A field's current value as text, empty when it has none.</summary>
    public string FieldValue(uint index)
    {
        Native.Check(Native.tpdf_editor_field_value(Raw, index, out var raw));
        return Native.TakeString(raw) ?? string.Empty;
    }

    /// <summary>Removes a page.</summary>
    public void DeletePage(uint index) => Native.Check(Native.tpdf_editor_delete_page(Raw, index));

    /// <summary>Moves a page to a new position.</summary>
    public void MovePage(uint from, uint to) =>
        Native.Check(Native.tpdf_editor_move_page(Raw, from, to));

    /// <summary>Rotates a page by a quarter-turn multiple, relative to its
    /// current rotation.</summary>
    public void RotatePage(uint index, long degrees) =>
        Native.Check(Native.tpdf_editor_rotate_page(Raw, index, degrees));

    /// <summary>Inserts a blank page at <paramref name="index"/>, which may
    /// equal the page count to append.</summary>
    public void InsertPage(uint index, double width, double height) =>
        Native.Check(Native.tpdf_editor_insert_page(Raw, index, width, height));

    /// <summary>Sets a page's <c>/CropBox</c> (14.11.2).</summary>
    public void SetCropBox(uint index, double x0, double y0, double x1, double y1) =>
        Native.Check(Native.tpdf_editor_set_crop_box(Raw, index, x0, y0, x1, y1));

    /// <summary>Appends operators to a page's content stream.</summary>
    public void AppendContent(uint page, byte[] operators)
    {
        ArgumentNullException.ThrowIfNull(operators);
        Native.Check(Native.tpdf_editor_append_content(
            Raw, page, operators, (nuint)operators.Length));
    }

    /// <summary>
    /// Fills a text or choice field, returning the widgets it could not draw.
    /// </summary>
    /// <remarks>
    /// Throws when <b>nothing</b> was written; returns an array — empty or not
    /// — when the value was written. See <see cref="SkippedWidget"/> for why
    /// an empty one and a non-empty one are both successes.
    /// </remarks>
    public SkippedWidget[] FillField(string name, string value)
    {
        Native.Check(Native.tpdf_editor_fill_field(
            Raw, Native.Utf8(name), Native.Utf8(value), out var report));
        if (report == IntPtr.Zero)
        {
            return Array.Empty<SkippedWidget>();
        }
        try
        {
            var count = Native.tpdf_fill_report_count(report);
            var skipped = new SkippedWidget[count];
            for (uint i = 0; i < count; i++)
            {
                Native.Check(Native.tpdf_fill_report_widget(
                    report, i, out var number, out var generation));
                Native.Check(Native.tpdf_fill_report_defect(report, i, out var defect));
                Native.Check(Native.tpdf_fill_report_message(report, i, out var text));
                skipped[i] = new SkippedWidget(
                    number, generation, (WidgetDefect)defect,
                    Native.TakeString(text) ?? string.Empty);
            }
            return skipped;
        }
        finally
        {
            Native.tpdf_fill_report_free(report);
        }
    }

    /// <summary>Ticks or clears a checkbox.</summary>
    public void SetCheckbox(string name, bool on) =>
        Native.Check(Native.tpdf_editor_set_checkbox(Raw, Native.Utf8(name), on ? 1 : 0));

    /// <summary>Selects one option of a radio group (12.7.4.2).</summary>
    public void SelectRadio(string name, string option) =>
        Native.Check(Native.tpdf_editor_select_radio(
            Raw, Native.Utf8(name), Native.Utf8(option)));

    /// <summary>Takes this editor's state as a value, for
    /// <see cref="Restore"/> to put back.</summary>
    public Checkpoint Checkpoint()
    {
        Native.Check(Native.tpdf_editor_checkpoint(Raw, out var raw));
        return new Checkpoint(raw);
    }

    /// <summary>Puts this editor back to what a checkpoint recorded.</summary>
    /// <remarks>
    /// Idempotent: restoring twice is restoring once. The checkpoint is
    /// borrowed rather than consumed, so one can undo several attempts.
    /// </remarks>
    public void Restore(Checkpoint checkpoint)
    {
        ArgumentNullException.ThrowIfNull(checkpoint);
        Native.Check(Native.tpdf_editor_restore(Raw, checkpoint.Raw));
    }

    /// <summary>Runs <paramref name="body"/> as one edit: it lands together or
    /// not at all.</summary>
    /// <remarks>
    /// <b>Nothing but checkpoint, host-language control flow, restore.</b> The
    /// semantics is the engine's — the same two calls its own
    /// <c>transaction</c> makes — and C# supplies only the <c>try</c>. An
    /// exception is restored from and then <i>rethrown</i>: a rollback that
    /// also hid the reason would be the worst of both.
    /// </remarks>
    public void Transaction(Action body)
    {
        ArgumentNullException.ThrowIfNull(body);
        using var mark = Checkpoint();
        try
        {
            body();
        }
        catch
        {
            Restore(mark);
            throw;
        }
    }

    /// <summary>Saves the edited document.</summary>
    public byte[] Save(WriteOptions? options = null)
    {
        var raw = (options ?? new WriteOptions()).ToRaw();
        var encryption = options?.Encryption;
        if (encryption is null)
        {
            return SaveWith(ref raw);
        }

        ArgumentNullException.ThrowIfNull(encryption.Entropy);
        // Pinned by hand rather than marshalled: the engine borrows these for
        // the duration of the call and copies out of them before returning, so
        // they only have to outlive the call — but they do have to.
        var user = Native.Utf8(encryption.UserPassword);
        var owner = Native.Utf8(encryption.OwnerPassword);
        var entropy = encryption.Entropy;
        unsafe
        {
            fixed (byte* userPtr = user)
            fixed (byte* ownerPtr = owner)
            fixed (byte* entropyPtr = entropy)
            {
                var block = new EncryptionRaw
                {
                    UserPassword = (IntPtr)userPtr,
                    OwnerPassword = (IntPtr)ownerPtr,
                    Permissions = encryption.Permissions,
                    Entropy = (IntPtr)entropyPtr,
                    EntropyLen = (nuint)entropy.Length,
                };
                raw.Encryption = (IntPtr)(&block);
                return SaveWith(ref raw);
            }
        }
    }

    private byte[] SaveWith(ref WriteOptionsRaw raw)
    {
        Native.Check(Native.tpdf_editor_save(Raw, ref raw, out var buffer));
        return Buffers.Take(buffer);
    }

    /// <summary>Releases the editor. Pending edits are discarded; nothing is
    /// written to any document.</summary>
    public void Dispose() => _handle.Dispose();
}

/// <summary>Copying an engine buffer out and releasing it.</summary>
internal static class Buffers
{
    /// <summary>The bytes, copied, with the handle released either way.</summary>
    internal static byte[] Take(IntPtr buffer)
    {
        var handle = new BufferHandle();
        Marshal.InitHandle(handle, buffer);
        using (handle)
        {
            var pointer = Native.tpdf_buffer_data(handle.DangerousGetHandle(), out var len);
            if (pointer == IntPtr.Zero)
            {
                return Array.Empty<byte>();
            }
            var bytes = new byte[checked((int)len)];
            Marshal.Copy(pointer, bytes, 0, bytes.Length);
            return bytes;
        }
    }
}

/// <summary>A page being drawn, owned until it is pushed.</summary>
/// <remarks>
/// Born from a <see cref="DocumentBuilder"/> or not at all: there is no public
/// constructor, because a page whose resource names were never resolved
/// against a builder is a page whose names mean nothing.
///
/// A page begun and never pushed is simply disposed, and the document is
/// byte-for-byte what it would have been.
/// </remarks>
public sealed partial class PageBuilder : IDisposable
{
    private readonly PageBuilderHandle _handle;

    internal PageBuilder(IntPtr raw)
    {
        _handle = new PageBuilderHandle();
        Marshal.InitHandle(_handle, raw);
    }

    internal IntPtr Raw => _handle.DangerousGetHandle();

    /// <summary>Draws text with a registered font.</summary>
    public void Text(byte[] font, double size, double x, double y, string text)
    {
        ArgumentNullException.ThrowIfNull(font);
        Native.Check(Native.tpdf_page_builder_text(
            Raw, font, (nuint)font.Length, size, x, y, Native.Utf8(text)));
    }

    /// <summary>Fills a rectangle in device grey, from black (0) to white (1).</summary>
    public void FillRect(double x, double y, double w, double h, double grey) =>
        Native.Check(Native.tpdf_page_builder_fill_rect(Raw, x, y, w, h, grey));

    /// <summary>Draws a registered image into the given rectangle.</summary>
    public void Image(byte[] resource, double x, double y, double w, double h)
    {
        ArgumentNullException.ThrowIfNull(resource);
        Native.Check(Native.tpdf_page_builder_image(
            Raw, resource, (nuint)resource.Length, x, y, w, h));
    }

    /// <summary>Sets the non-stroking colour.</summary>
    public void SetFillRgb(double r, double g, double b) =>
        Native.Check(Native.tpdf_page_builder_set_fill_rgb(Raw, r, g, b));

    /// <summary>Sets the <b>stroking</b> colour. <c>RG</c>, not <c>rg</c>.</summary>
    public void SetStrokeRgb(double r, double g, double b) =>
        Native.Check(Native.tpdf_page_builder_set_stroke_rgb(Raw, r, g, b));

    /// <summary>Sets this page's <c>/CropBox</c> (7.7.3.3).</summary>
    public void SetCropBox(double x0, double y0, double x1, double y1) =>
        Native.Check(Native.tpdf_page_builder_set_crop_box(Raw, x0, y0, x1, y1));

    /// <summary>Appends content-stream operators verbatim.</summary>
    public void Raw_(byte[] operators)
    {
        ArgumentNullException.ThrowIfNull(operators);
        Native.Check(Native.tpdf_page_builder_raw(Raw, operators, (nuint)operators.Length));
    }

    /// <summary>Adds a link annotation over a rectangle, to a page in this
    /// document (12.5.6.5).</summary>
    public void LinkToPage(double x0, double y0, double x1, double y1, uint page)
    {
        Native.Check(Native.tpdf_destination_init_fit(out var view));
        var target = new TargetRaw
        {
            Kind = 0,
            PageIndex = page,
            View = view,
            Uri = IntPtr.Zero,
        };
        Native.Check(Native.tpdf_page_builder_link(Raw, x0, y0, x1, y1, ref target));
    }

    /// <summary>The same, with the page positioned as <paramref name="view"/>
    /// says (12.3.2.2): any of the eight views, null numbers included.</summary>
    public void LinkToPage(double x0, double y0, double x1, double y1, uint page, View view)
    {
        var target = new TargetRaw
        {
            Kind = 0,
            PageIndex = page,
            View = view.ToRaw(),
            Uri = IntPtr.Zero,
        };
        Native.Check(Native.tpdf_page_builder_link(Raw, x0, y0, x1, y1, ref target));
    }

    /// <summary>Adds a link annotation over a rectangle, to a URI (12.6.4.7).
    /// An IRI is written as the URI RFC 3987 maps it to; one with a character
    /// no IRI has is refused.</summary>
    public void LinkToUri(double x0, double y0, double x1, double y1, string uri)
    {
        ArgumentNullException.ThrowIfNull(uri);
        var bytes = Native.Utf8(uri);
        unsafe
        {
            fixed (byte* pointer = bytes)
            {
                Native.Check(Native.tpdf_destination_init_fit(out var view));
                var target = new TargetRaw
                {
                    Kind = 1,
                    PageIndex = 0,
                    View = view,
                    Uri = (IntPtr)pointer,
                };
                Native.Check(Native.tpdf_page_builder_link(Raw, x0, y0, x1, y1, ref target));
            }
        }
    }

    /// <summary>Releases the page. One never pushed leaves no trace.</summary>
    public void Dispose() => _handle.Dispose();
}

/// <summary>One outline entry under construction (12.3.3).</summary>
/// <remarks>
/// A tree built by handles rather than described by an object graph, because
/// the nesting is what a flat description cannot carry.
/// <see cref="AddChild"/> and <see cref="DocumentBuilder.SetOutline"/> each
/// <b>consume</b> what they take; the handle stays yours to dispose, and using
/// it again is <see cref="Status.SpentHandle"/> rather than two copies of one
/// entry.
/// </remarks>
public sealed class OutlineEntry : IDisposable
{
    private readonly OutlineEntryHandle _handle;

    /// <summary>An entry with a title and no destination.</summary>
    /// <remarks>
    /// 12.3.3 makes <c>/Dest</c> optional, and an entry without one is a real
    /// shape rather than a degraded one: a part title above three chapters
    /// often points nowhere itself.
    /// </remarks>
    public OutlineEntry(string title)
    {
        Native.Check(Native.tpdf_outline_entry_new(Native.Utf8(title), out var raw));
        _handle = new OutlineEntryHandle();
        Marshal.InitHandle(_handle, raw);
    }

    internal IntPtr Raw => _handle.DangerousGetHandle();

    /// <summary>Points the entry at a page in this document.</summary>
    public void SetPageTarget(uint index)
    {
        Native.Check(Native.tpdf_destination_init_fit(out var view));
        var target = new TargetRaw
        {
            Kind = 0,
            PageIndex = index,
            View = view,
            Uri = IntPtr.Zero,
        };
        Native.Check(Native.tpdf_outline_entry_set_target(Raw, ref target));
    }

    /// <summary>Points the entry at a page, positioned as
    /// <paramref name="view"/> says (12.3.2.2).</summary>
    public void SetPageTarget(uint index, View view)
    {
        var target = new TargetRaw
        {
            Kind = 0,
            PageIndex = index,
            View = view.ToRaw(),
            Uri = IntPtr.Zero,
        };
        Native.Check(Native.tpdf_outline_entry_set_target(Raw, ref target));
    }

    /// <summary>Points the entry at a URI.</summary>
    public void SetUriTarget(string uri)
    {
        ArgumentNullException.ThrowIfNull(uri);
        var bytes = Native.Utf8(uri);
        unsafe
        {
            fixed (byte* pointer = bytes)
            {
                Native.Check(Native.tpdf_destination_init_fit(out var view));
                var target = new TargetRaw
                {
                    Kind = 1,
                    PageIndex = 0,
                    View = view,
                    Uri = (IntPtr)pointer,
                };
                Native.Check(Native.tpdf_outline_entry_set_target(Raw, ref target));
            }
        }
    }

    /// <summary>Whether the entry is shown expanded. Ignored for an entry with
    /// no children, which 12.3.3 leaves neither open nor closed.</summary>
    public void SetOpen(bool open) =>
        Native.Check(Native.tpdf_outline_entry_set_open(Raw, open ? 1 : 0));

    /// <summary>Nests one entry under another, <b>consuming</b> the child.</summary>
    public void AddChild(OutlineEntry child)
    {
        ArgumentNullException.ThrowIfNull(child);
        Native.Check(Native.tpdf_outline_entry_add_child(Raw, child.Raw));
    }

    /// <summary>Releases the entry.</summary>
    public void Dispose() => _handle.Dispose();
}

/// <summary>Assembles a document from pages, fonts and images.</summary>
public sealed partial class DocumentBuilder : IDisposable
{
    private readonly BuilderHandle _handle;

    /// <summary>Starts a document.</summary>
    public DocumentBuilder()
    {
        Native.Check(Native.tpdf_builder_new(out var raw));
        _handle = new BuilderHandle();
        Marshal.InitHandle(_handle, raw);
    }

    private IntPtr Raw => _handle.DangerousGetHandle();

    /// <summary>Registers one of the standard 14 fonts under a resource name
    /// (9.6.2.2).</summary>
    public void AddBaseFont(byte[] resource, byte[] baseFont)
    {
        ArgumentNullException.ThrowIfNull(resource);
        ArgumentNullException.ThrowIfNull(baseFont);
        Native.Check(Native.tpdf_builder_add_base_font(
            Raw, resource, (nuint)resource.Length, baseFont, (nuint)baseFont.Length));
    }

    /// <summary>Embeds a TrueType or CFF font program under a resource name.</summary>
    public void AddEmbeddedFont(byte[] resource, byte[] baseFont, byte[] program)
    {
        ArgumentNullException.ThrowIfNull(resource);
        ArgumentNullException.ThrowIfNull(baseFont);
        ArgumentNullException.ThrowIfNull(program);
        Native.Check(Native.tpdf_builder_add_embedded_font(
            Raw,
            resource, (nuint)resource.Length,
            baseFont, (nuint)baseFont.Length,
            program, (nuint)program.Length));
    }

    /// <summary>Whether embedded fonts are subsetted to the glyphs actually
    /// drawn.</summary>
    public void SetSubsetFonts(bool subset) =>
        Native.Check(Native.tpdf_builder_set_subset_fonts(Raw, subset ? 1 : 0));

    /// <summary>Registers an image under a resource name.</summary>
    /// <remarks>
    /// JPEG bytes are placed as they are and never re-encoded, so
    /// <paramref name="width"/> and <paramref name="height"/> are read from the
    /// bytes and ignored for <see cref="ImageKind.Jpeg"/>.
    /// </remarks>
    public void AddImage(byte[] resource, byte[] data, ImageKind kind, uint width, uint height)
    {
        ArgumentNullException.ThrowIfNull(resource);
        ArgumentNullException.ThrowIfNull(data);
        unsafe
        {
            fixed (byte* dataPtr = data)
            {
                var image = new ImageRaw
                {
                    Kind = (int)kind,
                    Width = width,
                    Height = height,
                    Data = (IntPtr)dataPtr,
                    DataLen = (nuint)data.Length,
                };
                Native.Check(Native.tpdf_builder_add_image(
                    Raw, resource, (nuint)resource.Length, ref image));
            }
        }
    }

    /// <summary>Sets an <c>/Info</c> field, such as <c>Title</c>.</summary>
    public void SetInfo(byte[] key, string value)
    {
        ArgumentNullException.ThrowIfNull(key);
        Native.Check(Native.tpdf_builder_set_info(
            Raw, key, (nuint)key.Length, Native.Utf8(value)));
    }

    /// <summary>Sets the document outline from top-level entries,
    /// <b>consuming</b> each (12.3.3).</summary>
    public void SetOutline(params OutlineEntry[] entries)
    {
        ArgumentNullException.ThrowIfNull(entries);
        var raws = new IntPtr[entries.Length];
        for (var i = 0; i < entries.Length; i++)
        {
            raws[i] = entries[i].Raw;
        }
        Native.Check(Native.tpdf_builder_set_outline(Raw, raws, (nuint)raws.Length));
    }

    /// <summary>Starts a page, owned by the caller until
    /// <see cref="PushPage"/> takes it.</summary>
    /// <remarks>
    /// <b>The resource snapshot happens here.</b> A font or image registered
    /// after this call is invisible to this page — the same timing the engine's
    /// own closure form imposes, because it calls this.
    /// </remarks>
    public PageBuilder BeginPage(double width, double height)
    {
        Native.Check(Native.tpdf_builder_begin_page(Raw, width, height, out var raw));
        return new PageBuilder(raw);
    }

    /// <summary>Adds a page the caller has finished drawing,
    /// <b>consuming</b> it.</summary>
    /// <remarks>
    /// A second push of the same page is <see cref="Status.SpentHandle"/>
    /// rather than a second page. Disposing it is still required and still
    /// safe.
    /// </remarks>
    public void PushPage(PageBuilder page)
    {
        ArgumentNullException.ThrowIfNull(page);
        Native.Check(Native.tpdf_builder_push_page(Raw, page.Raw));
    }

    /// <summary>Finishes the document, <b>consuming</b> the builder.</summary>
    /// <remarks>
    /// A second call is <see cref="Status.SpentHandle"/> rather than a second
    /// document. Disposing is still required and still safe.
    /// </remarks>
    public byte[] Finish()
    {
        Native.Check(Native.tpdf_builder_finish(Raw, out var buffer));
        return Buffers.Take(buffer);
    }

    /// <summary>Releases the builder.</summary>
    public void Dispose() => _handle.Dispose();
}
