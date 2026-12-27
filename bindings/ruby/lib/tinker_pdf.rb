# frozen_string_literal: true

# The Ruby binding: Fiddle, Ruby's own standard library, over the C ABI in
# crates/tinker-pdf-ffi, whose header crates/tinker-pdf-ffi/include/tinker_pdf.h
# every declaration below is transcribed from.
#
# Ruling 11 is the whole design: the facade is the only public surface, and a
# binding projects it and adds no logic, caching or defaults of its own. Every
# method here is one C call, or a loop of them over a list the engine hands
# back, and nothing else. Scope and packaging: docs/features/bindings.md.
#
# The library is loaded from TINKER_PDF_LIB when that is set, and otherwise
# from target/release in this checkout (cargo build -p tinker-pdf-ffi
# --release). Structs cross as packed strings whose layouts are the ones the C
# crate pins by offset in its own tests, so a field moved there fails there.
#
# Ownership is the C ABI's: every handle the engine allocates is released by
# its #close, which is safe to call twice, and every String handed back is a
# Ruby copy that outlives its handle.

require 'fiddle'
require 'fiddle/import'
require 'rbconfig'

module TinkerPdf
  # A failure the engine reported: its status, which a caller branches on,
  # and the engine's own sentence, which names the call and the argument.
  class Error < StandardError
    # The status, the engine's own sentence, and the facade's own error with
    # what its arm carries, where the call is one that answers with one; nil
    # otherwise.
    attr_reader :status, :sentence, :error

    def initialize(status, message, error = nil)
      @status = status
      @sentence = message
      @error = error
      super("#{message} (status #{status})")
    end
  end

  # TpdfStatus, transcribed. Append only; the C crate pins every number.
  module Status
    OK = 0
    BAD_ARGUMENT = 1
    NOT_A_PDF = 2
    NEEDS_PASSWORD = 3
    WRONG_PASSWORD = 4
    NO_SUCH_PAGE = 5
    NOT_ENCRYPTED = 6
    UNSUPPORTED_HANDLER = 7
    NO_SUCH_SIGNATURE = 8
    NO_SUCH_FIELD = 9
    VALUE_REFUSED = 10
    FIELD_UNREADABLE = 11
    SPENT_HANDLE = 12
    EDIT_REFUSED = 13
    SOURCE_MISS = 14
    SCRIPT_REFUSED = 15
    STREAM_UNREADABLE = 16
    FORM_DATA_REFUSED = 17

    # The facade's errors, a status an arm.
    # <projected statuses>
    # `CalcError::Script`: A script would not run. Names the field whose action it was
    # (12.7.3.2's fully qualified name) and what went wrong.
    CALC_ERROR_SCRIPT = 18
    # `CalcError::Rejected`: The computed values were refused by the fill layer, which named the
    # first field to refuse and why.
    CALC_ERROR_REJECTED = 19
    # `CalcError::TooManyFields`: More fields carry a calculate action than
    # `crate::limits::MAX_CALC_FIELDS`. Refused rather than truncated, for the
    # same reason a failing script refuses the pass.
    CALC_ERROR_TOO_MANY_FIELDS = 20
    # `CalcError::NoSuchField`: `formatted_value` was asked about a field the form does not have.
    CALC_ERROR_NO_SUCH_FIELD = 21
    # `CalcError::Invalid`: A field's own `/AA /V` validate action refused the value the pass
    # computed for it (12.6.4.16 table 196).
    CALC_ERROR_INVALID = 22
    # `CalcError::DocumentScript`: A document-level script (7.7.4) would not read as a name table of
    # function definitions. Names the tree key it came under and why.
    CALC_ERROR_DOCUMENT_SCRIPT = 23
    # `CalcError::Refused`: The `ScriptPolicy` this pass ran under does not allow that trigger
    # class, and there was a script of that class to run. A build without the
    # feature `scripts` has nothing to run one with, and refuses each so.
    CALC_ERROR_REFUSED = 24
    # `DocumentError::PasswordRequired`: The document is encrypted and no password has been accepted yet.
    DOCUMENT_ERROR_PASSWORD_REQUIRED = 25
    # `DocumentError::UnsupportedEncryption`: The document is encrypted with a handler this build does not implement,
    # and no handler of the host's answered for it
    # (`OpenOptions::security_handler`).
    DOCUMENT_ERROR_UNSUPPORTED_ENCRYPTION = 26
    # `AuthError::NotEncrypted`: The document is not encrypted, so there is nothing to authenticate.
    AUTH_ERROR_NOT_ENCRYPTED = 27
    # `AuthError::UnsupportedHandler`: `/Filter` names a handler this engine does not implement — a vendor's
    # own, for which no host's handler answered as the document was opened
    # (`crate::SecurityHandler`), or `/Adobe.PubSec` reached through the
    # *password* door.
    AUTH_ERROR_UNSUPPORTED_HANDLER = 28
    # `AuthError::WrongPassword`: Neither the user nor the owner password matched.
    AUTH_ERROR_WRONG_PASSWORD = 29
    # `CosError::NotAStream`: The object is not a stream (7.3.8) — including when it does not exist,
    # since a missing object reads as null (7.3.10).
    COS_ERROR_NOT_A_STREAM = 30
    # `CosError::Filter`: `/DecodeParms` could not describe any stream, or the chain named a
    # codec that is gated behind a capability.
    COS_ERROR_FILTER = 31
    # `CosOpenError::NoObjects`: Not one indirect object could be located, even after a full rescan.
    # This is not a PDF by any reader's definition.
    COS_OPEN_ERROR_NO_OBJECTS = 32
    # `CosOpenError::SourceUnavailable`: The source could not supply the bytes an open must have.
    COS_OPEN_ERROR_SOURCE_UNAVAILABLE = 33
    # `ObjectPathError::Malformed`: The text is no path: what stands at byte `at` is neither a step nor a
    # place to start.
    OBJECT_PATH_ERROR_MALFORMED = 34
    # `ObjectPathError::Missing`: Nothing stands at `at`: its dictionary has no such key, or gives it a
    # null value, which is having none (7.3.7); its array ends before it; or
    # there is no such object.
    OBJECT_PATH_ERROR_MISSING = 35
    # `ObjectPathError::NothingInside`: The path goes on past `at`, and what stands there holds nothing the
    # next step can name: a number, a string or a name; a null in an array;
    # or an array, where the step is a key.
    OBJECT_PATH_ERROR_NOTHING_INSIDE = 36
    # `ObjectPathError::WriterOwned`: `at` is the trailer itself or an entry of it that the writer works out
    # for every save (`/Size`, `/Prev`, `/ID`, `/Encrypt` and the
    # cross-reference stream's own), which a caller's value could only
    # contradict (`DocumentEditor::set_trailer_entry`).
    OBJECT_PATH_ERROR_WRITER_OWNED = 37
    # `ObjectPathError::StreamInside`: The value given holds a stream, which is an object of its own (7.3.8.1)
    # and stands in another only by reference: `DocumentEditor::put_stream`
    # writes one.
    OBJECT_PATH_ERROR_STREAM_INSIDE = 38
    # `ObjectPathError::Unreadable`: The entry is in the dictionary of the stream `object`, whose data
    # cannot be read and so cannot be written with it.
    OBJECT_PATH_ERROR_UNREADABLE = 39
    # `OpenError::NotAPdf`: Nothing in the bytes resembles a PDF: not one indirect object could be
    # found, even after a full rescan.
    OPEN_ERROR_NOT_A_PDF = 40
    # `OpenError::Empty`: The bytes are empty.
    OPEN_ERROR_EMPTY = 41
    # `OpenError::UnsupportedArchive`: The bytes are a container this build recognises and cannot open as a
    # document.
    OPEN_ERROR_UNSUPPORTED_ARCHIVE = 42
    # `OpenError::SourceUnavailable`: A `ByteSource` could not supply the bytes an open must have.
    OPEN_ERROR_SOURCE_UNAVAILABLE = 43
    # `OpenError::NeedsRepair`: The document is one that is read otherwise than it is written, and
    # `OpenOptions::refuse_repair` asks for one that is not: the first thing
    # that had to be repaired, and where it is.
    OPEN_ERROR_NEEDS_REPAIR = 44
    # `RevisionError::NoSuchRevision`: The file has no revision of that number: they are numbered from 1 to
    # `CosDocument::revision_count`.
    REVISION_ERROR_NO_SUCH_REVISION = 45
    # `RevisionError::SourceUnavailable`: A streamed document's source could not supply the bytes it takes: the
    # range is named, to be fetched before the call is made again.
    REVISION_ERROR_SOURCE_UNAVAILABLE = 46
    # `RevisionError::NoObjects`: The revision's bytes hold not one indirect object, so there is no
    # document to open.
    REVISION_ERROR_NO_OBJECTS = 47
    # `RevisionError::Locked`: The document is encrypted and no password has opened it, or a revision
    # states another encryption than the document's, which its password did
    # not open: what its strings and streams say cannot be compared.
    REVISION_ERROR_LOCKED = 48
    # `ScriptError::TooLong`: Source past `crate::limits::MAX_SCRIPT_LEN`, or a `/JS` the field model
    # already reported as `crate::form::Script::Oversize`.
    SCRIPT_ERROR_TOO_LONG = 49
    # `ScriptError::BadToken`: A character the subset's grammar has no token for.
    SCRIPT_ERROR_BAD_TOKEN = 50
    # `ScriptError::TooManyTokens`: More tokens than `limits::MAX_SCRIPT_TOKENS`.
    SCRIPT_ERROR_TOO_MANY_TOKENS = 51
    # `ScriptError::Syntax`: Syntax the subset does not accept, including every construct it
    # deliberately excludes.
    SCRIPT_ERROR_SYNTAX = 52
    # `ScriptError::TooDeep`: Nesting past `limits::MAX_SCRIPT_DEPTH`.
    SCRIPT_ERROR_TOO_DEEP = 53
    # `ScriptError::OutOfSteps`: The step budget ran out. The script does not terminate cheaply, which
    # for a document-supplied script is the same as not terminating.
    SCRIPT_ERROR_OUT_OF_STEPS = 54
    # `ScriptError::UnknownName`: A name the subset does not define.
    SCRIPT_ERROR_UNKNOWN_NAME = 55
    # `ScriptError::UnknownMember`: A member the subset does not define on that value.
    SCRIPT_ERROR_UNKNOWN_MEMBER = 56
    # `ScriptError::NotCallable`: A call to something that is not a function.
    SCRIPT_ERROR_NOT_CALLABLE = 57
    # `ScriptError::BadArgument`: An argument of the wrong shape, or a missing one.
    SCRIPT_ERROR_BAD_ARGUMENT = 58
    # `ScriptError::NoSuchField`: A field name that is not in the form (12.7.3.2).
    SCRIPT_ERROR_NO_SUCH_FIELD = 59
    # `ScriptError::FieldRefused`: The host refused the write — read-only, over `/MaxLen`, or not an
    # option the field offers.
    SCRIPT_ERROR_FIELD_REFUSED = 60
    # `ScriptError::NotAssignable`: Assignment to something that is not a place a value can go.
    SCRIPT_ERROR_NOT_ASSIGNABLE = 61
    # `ScriptError::NotStorable`: A value that is not a finite number where one is required, or a value
    # with no sensible text form to store.
    SCRIPT_ERROR_NOT_STORABLE = 62
    # `ScriptError::StringTooLong`: A string past `crate::limits::MAX_SCRIPT_STRING`.
    SCRIPT_ERROR_STRING_TOO_LONG = 63
    # `ScriptError::ArrayTooLong`: An array past `crate::limits::MAX_SCRIPT_ARRAY`.
    SCRIPT_ERROR_ARRAY_TOO_LONG = 64
    # `ScriptError::TooManyVars`: More variables than `crate::limits::MAX_SCRIPT_VARS`.
    SCRIPT_ERROR_TOO_MANY_VARS = 65
    # `ScriptError::NotADefinition`: Something at document scope that is not a function definition
    # (7.7.4).
    SCRIPT_ERROR_NOT_A_DEFINITION = 66
    # `ScriptError::Recursion`: A function that calls itself, directly or through another.
    SCRIPT_ERROR_RECURSION = 67
    # `ScriptError::TooManyFunctions`: More document-level functions than `crate::limits::MAX_SCRIPT_FUNCTIONS`.
    SCRIPT_ERROR_TOO_MANY_FUNCTIONS = 68
    # `TreeWriteError::DuplicateName`: Two entries carry this name. 7.9.6 maps each key to one value, and a
    # reader given two finds whichever its search happens to reach first, so
    # which one the caller meant is a decision for the caller, not a policy
    # to hide here.
    TREE_WRITE_ERROR_DUPLICATE_NAME = 69
    # `TreeWriteError::DuplicateNumber`: Two entries carry this number (7.9.7), for the same reason.
    TREE_WRITE_ERROR_DUPLICATE_NUMBER = 70
    # `TreeWriteError::TooManyEntries`: More entries than `limits::MAX_TREE_ENTRIES`, past which this
    # repository's own reader stops and warns. Writing a tree that reads back
    # truncated would be a file that looks complete and is not.
    TREE_WRITE_ERROR_TOO_MANY_ENTRIES = 71
    # `TreeWriteError::ReadShort`: The document's own tree, whose entries the new one was to hold as well,
    # is longer or deeper than this repository's reader walks. What it does
    # not read would be gone from the new tree.
    TREE_WRITE_ERROR_READ_SHORT = 72
    # `ContentTextError`: Why a content text makes no pages, and where in it
    # (`crate::DocumentBuilder::add_content_text`).
    CONTENT_TEXT_ERROR = 73
    # `DestinationError::Profile`: `Profile::parse` refuses the bytes, for its reason.
    DESTINATION_ERROR_PROFILE = 74
    # `DestinationError::NoOutputDirection`: Nothing takes the connection space to the device: no `B2A*` table or
    # `B2D*` tag, and no matrix or curve that inverts.
    DESTINATION_ERROR_NO_OUTPUT_DIRECTION = 75
    # `DestinationError::DataSpace`: A data space other than `GRAY`, `RGB ` and `CMYK`, by its signature:
    # no layout holds its components.
    DESTINATION_ERROR_DATA_SPACE = 76
    # `DestinationError::Class`: A device link, an abstract or a named-colour profile, by its class,
    # which has no device side to render to.
    DESTINATION_ERROR_CLASS = 77
    # `ImagePagesError`: Why `DocumentBuilder::add_image_pages` added no page.
    IMAGE_PAGES_ERROR = 78
    # `PictureError::UnknownFormat`: Its first bytes are those of no format there is a reader for.
    PICTURE_ERROR_UNKNOWN_FORMAT = 79
    # `PictureError::NoPicture`: The file has no picture of that number.
    PICTURE_ERROR_NO_PICTURE = 80
    # `PictureError::Damaged`: The file ends before the picture does, or some of the picture does not
    # read.
    PICTURE_ERROR_DAMAGED = 81
    # `PictureError::Refused`: The picture does not read, or is of a kind that no document holds.
    PICTURE_ERROR_REFUSED = 82
    # `PngReadError::Refused`: The decoder refused the file, and this is its own reason: a signature
    # that is not PNG's, a header Table 11.1 does not permit, a critical
    # chunk with a bad CRC or one this build does not know, no image data,
    # or a raster past the sample budget.
    PNG_READ_ERROR_REFUSED = 83
    # `PngReadError::Incomplete`: The raster ended before the height its header declares, so the rows
    # that never arrived would be zeroes rather than pixels.
    PNG_READ_ERROR_INCOMPLETE = 84
    # `ProofError::Profile`: `Profile::parse` refuses the bytes, for its reason.
    PROOF_ERROR_PROFILE = 85
    # `ProofError::NoOutputDirection`: Nothing takes the connection space to the device: no `B2A*` table or
    # `B2D*` tag, and no matrix or curve that inverts — an input profile
    # carrying `A2B*` tables alone, or a matrix with no inverse.
    PROOF_ERROR_NO_OUTPUT_DIRECTION = 86
    # `ProofError::NoInputDirection`: Nothing takes the device to the display: no `A2B*` table of the data
    # space's channels, and no matrix/TRC or grey model.
    PROOF_ERROR_NO_INPUT_DIRECTION = 87
    # `ProofError::DataSpace`: A data space other than `GRAY`, `RGB ` and `CMYK`, by its signature:
    # no canvas holds its components.
    PROOF_ERROR_DATA_SPACE = 88
    # `ProofError::Class`: A device link, an abstract or a named-colour profile, by its class,
    # which has no device side to proof.
    PROOF_ERROR_CLASS = 89
    # `TooManySpots`: A plates canvas asked for with more spot channels than
    # `MAX_SPOT_PLATES`: refused by name rather than clamped, because which
    # spots to keep is the caller's plan and not this crate's to choose.
    TOO_MANY_SPOTS = 90
    # `FontMetricsError::NotAFont`: No reader of this engine takes the bytes as a font program.
    FONT_METRICS_ERROR_NOT_A_FONT = 91
    # `FontMetricsError::NoSuchFace`: A collection has no face of the index asked for.
    FONT_METRICS_ERROR_NO_SUCH_FACE = 92
    # `FontMetricsError::Container`: A WOFF or WOFF 2.0 container that does not decode within its limit.
    FONT_METRICS_ERROR_CONTAINER = 93
    # `FontMetricsError::NotEmbedded`: The document embeds no program for the font.
    FONT_METRICS_ERROR_NOT_EMBEDDED = 94
    # `FontMetricsError::Undecodable`: The document's program stream does not decode.
    FONT_METRICS_ERROR_UNDECODABLE = 95
    # `ToUnicodeError::NotAFont`: The object is no font a content stream selects (9.5): it is no
    # dictionary, or its `/Subtype` is not that of a simple font or of a
    # Type 0 font. A composite font's descendant is one of these.
    TO_UNICODE_ERROR_NOT_A_FONT = 96
    # `ToUnicodeError::EncodingUnread`: The font is a composite one whose `/Encoding` is no CMap this build
    # reads (9.7.5), so that which codes a string of it shows is not known,
    # and neither is what a CMap over them would say.
    TO_UNICODE_ERROR_ENCODING_UNREAD = 97
    # `ToUnicodeError::TooLarge`: What the font would state is more than a `/ToUnicode` is written with:
    # more than 65 536 codes, or a million UTF-16 units of text; or finding
    # out what it states already is too dear.
    TO_UNICODE_ERROR_TOO_LARGE = 98
    # `ocr::ImportError::NotRecognised`: The file is none of hOCR, ALTO and PAGE XML.
    OCR_IMPORT_ERROR_NOT_RECOGNISED = 99
    # `ocr::ImportError::Markup`: Markup the reader refuses, with the reader's own refusal: an ALTO or
    # PAGE XML file that is not well-formed, an hOCR file past the HTML
    # parser's caps, or a document type declaration with an internal subset
    # in a file that holds no hOCR page.
    OCR_IMPORT_ERROR_MARKUP = 100
    # `ocr::ImportError::PageWithoutExtent`: A page with no extent — an `ocr_page` with no `bbox`, an ALTO `Page`
    # with no `WIDTH` or `HEIGHT`, a PAGE XML `Page` with no `imageWidth` or
    # `imageHeight`, or one whose extent has no area — named by its position
    # in the file: no layer can place a page it cannot measure.
    OCR_IMPORT_ERROR_PAGE_WITHOUT_EXTENT = 101
    # `ocr::ImportError::UnknownUnit`: An ALTO `MeasurementUnit` other than `pixel`, `mm10` and `inch1200`.
    OCR_IMPORT_ERROR_UNKNOWN_UNIT = 102
    # `ocr::LayerError::NoSuchPage`: The document the editor edits has no such page.
    LAYER_ERROR_NO_SUCH_PAGE = 103
    # `ocr::LayerError::NoArea`: The imported page's extent, the rectangle named, or the page's crop
    # box has no area, or is not finite: nothing can be mapped onto it.
    LAYER_ERROR_NO_AREA = 104
    # `ocr::LayerError::TooManyCharacters`: The page's words hold more distinct characters than
    # `MAX_LAYER_CHARACTERS`.
    LAYER_ERROR_TOO_MANY_CHARACTERS = 105
    # `ArchiveRefusal::NotAZip`: A container this build does not read: a RAR of version 4, or a 7z that is
    # packed by a method there is no decoder for. Bytes that are opened as one
    # container and are another's, or none's, are refused so too.
    ARCHIVE_REFUSAL_NOT_A_ZIP = 106
    # `ArchiveRefusal::Damaged`: The central directory could not be located and no local header was
    # found either.
    ARCHIVE_REFUSAL_DAMAGED = 107
    # `ArchiveRefusal::Encrypted`: Every entry that could have been a page is encrypted, so there is
    # nothing to page. Neither ZipCrypto nor the AES extensions are in scope.
    ARCHIVE_REFUSAL_ENCRYPTED = 108
    # `ArchiveRefusal::MultiDisk`: Spanned or multi-disk. The fragment that happens to be here is not the
    # archive.
    ARCHIVE_REFUSAL_MULTI_DISK = 109
    # `ArchiveRefusal::Zip64OutOfBounds`: A Zip64 field declares a size or offset the archive cannot contain.
    ARCHIVE_REFUSAL_ZIP64_OUT_OF_BOUNDS = 110
    # `ArchiveRefusal::NoImages`: A valid archive holding not one image entry.
    ARCHIVE_REFUSAL_NO_IMAGES = 111
    # `ArchiveRefusal::TooLarge`: A bound was spent: `MAX_CBZ_PAGES`, `MAX_SYNTHESISED_PDF`,
    # `crate::xps::MAX_XPS_PARTS`, `crate::xps::MAX_XPS_PAGES`, or one of
    # the archive reader's own.
    ARCHIVE_REFUSAL_TOO_LARGE = 112
    # `ArchiveRefusal::UnreadablePackage`: An OPC package that claims to be an XPS and whose own structure will not
    # read.
    ARCHIVE_REFUSAL_UNREADABLE_PACKAGE = 113
    # `ArchiveRefusal::Interleaved`: An interleaved package whose pieces (OPC 7.2.4's `…/[0].piece` items)
    # do not assemble into a part: a piece number missing or repeated, no
    # `.last` piece or one that is not the highest, a number with a leading
    # zero, or a part stored both whole and in pieces.
    ARCHIVE_REFUSAL_INTERLEAVED = 114
    # `ArchiveRefusal::InvalidPartName`: A package holding an item that is not a part name (OPC 6.2.2.2) and is
    # not the content-types item.
    ARCHIVE_REFUSAL_INVALID_PART_NAME = 115
    # `ArchiveRefusal::AmbiguousPartNames`: A package holding two part names equal under OPC 6.2.2.3's ASCII case
    # folding, or one name derivable from another — `/a` beside `/A`, or
    # `/segment1` beside `/segment1/segment2`.
    ARCHIVE_REFUSAL_AMBIGUOUS_PART_NAMES = 116
    # `ArchiveRefusal::NoFixedPages`: An XPS whose fixed payload names no page: a `FixedDocumentSequence` that
    # will not read or names no document, or a document set that names no
    # `PageContent` between them.
    ARCHIVE_REFUSAL_NO_FIXED_PAGES = 117
    # `ArchiveRefusal::UnreadableContainer`: An OCF container whose own `META-INF` will not read.
    ARCHIVE_REFUSAL_UNREADABLE_CONTAINER = 118
    # `ArchiveRefusal::RootfileMissing`: A container naming a package document the book does not hold.
    ARCHIVE_REFUSAL_ROOTFILE_MISSING = 119
    # `ArchiveRefusal::EncryptedResources`: A book that has no page to read because it is encrypted rather than
    # obfuscated: its package document is, or content documents of its spine are and
    # no other can be read.
    ARCHIVE_REFUSAL_ENCRYPTED_RESOURCES = 120
    # `ArchiveRefusal::UnpaginatedBook`: An EPUB: recognised, read as far as its container goes, and not laid out.
    ARCHIVE_REFUSAL_UNPAGINATED_BOOK = 121
    # `ArchiveRefusal::UnreadablePackageDocument`: A book whose package document will not read.
    ARCHIVE_REFUSAL_UNREADABLE_PACKAGE_DOCUMENT = 122
    # `ArchiveRefusal::UnsupportedPackageVersion`: A package document declaring a version this build does not read.
    ARCHIVE_REFUSAL_UNSUPPORTED_PACKAGE_VERSION = 123
    # `ArchiveRefusal::EmptySpine`: A package document whose spine holds no `itemref`.
    ARCHIVE_REFUSAL_EMPTY_SPINE = 124
    # `ComicInfoDefect::TooLarge`: Past `MAX_COMIC_INFO_BYTES`, so the parse was never attempted.
    COMIC_INFO_DEFECT_TOO_LARGE = 125
    # `ComicInfoDefect::EntryRefused`: The container would not hand the entry's bytes over: encrypted, a
    # checksum failure, a compression method not read here, a tar entry that
    # is not a file.
    COMIC_INFO_DEFECT_ENTRY_REFUSED = 126
    # `ComicInfoDefect::Unreadable`: Markup that is not well formed, an encoding that will not decode, a
    # document type declaration, or one of `tinker-pdf-xml`'s four caps.
    COMIC_INFO_DEFECT_UNREADABLE = 127
    # `ComicInfoDefect::NotComicInfo`: Well-formed markup whose root element is not `ComicInfo`.
    COMIC_INFO_DEFECT_NOT_COMIC_INFO = 128
    # `XmlError::NotUtf8`: The bytes are not UTF-8, and nothing said they were anything else.
    XML_ERROR_NOT_UTF8 = 129
    # `XmlError::NotUtf16`: A byte order mark said UTF-16 and the units are not valid UTF-16: an odd
    # length, or a lone surrogate.
    XML_ERROR_NOT_UTF16 = 130
    # `XmlError::UnsupportedEncoding`: An encoding this crate does not decode, named in the declaration or by a
    # UTF-32 byte order mark. UTF-8 and UTF-16 are the two XML requires.
    XML_ERROR_UNSUPPORTED_ENCODING = 131
    # `XmlError::UnsupportedVersion`: `version` in the XML declaration is not `1.0`. XML 1.1 has a different
    # `Char` production and different line-end rules; refusing it by name is
    # honest where reading it as 1.0 would be a guess.
    XML_ERROR_UNSUPPORTED_VERSION = 132
    # `XmlError::IllegalCharacter`: A character §2.2's `Char` production does not admit — a NUL, a C0
    # control other than tab, newline and carriage return, `U+FFFE` or
    # `U+FFFF`.
    XML_ERROR_ILLEGAL_CHARACTER = 133
    # `XmlError::Unterminated`: A construct began and the input ended before it did.
    XML_ERROR_UNTERMINATED = 134
    # `XmlError::DoctypeUnsupported`: **`<!DOCTYPE`.** Refused before one byte past it is read, per ECMA-388
    # 9.3.2 [M2.71]. This is the variant billion laughs, the quadratic-blowup
    # variant, an external entity and an internal-subset parameter entity are
    # each refused as — none of them reaches a cap, because none of them
    # reaches the grammar that would expand it.
    XML_ERROR_DOCTYPE_UNSUPPORTED = 135
    # `XmlError::InternalSubset`: **`[`.** A document type declaration's internal subset, under
    # `Doctype::SkipExternalId`, refused at the bracket with nothing inside
    # it read.
    XML_ERROR_INTERNAL_SUBSET = 136
    # `XmlError::MalformedDoctype`: A document type declaration under `Doctype::SkipExternalId` whose
    # shape is not `'<!DOCTYPE' S Name (S ExternalID)? S? '>'` — an external
    # identifier keyword that is not exactly `PUBLIC` or `SYSTEM`, a `PUBLIC`
    # with one literal rather than two, an unquoted literal, or anything but
    # `>` where the declaration should end.
    XML_ERROR_MALFORMED_DOCTYPE = 137
    # `XmlError::MisplacedDoctype`: A document type declaration where §2.8's prolog has no room for one:
    # inside the root element, after it, or a second one before it. Under
    # `Doctype::SkipExternalId` only — `Doctype::Refuse` answers
    # `Error::DoctypeUnsupported` in all four places, since it never asks
    # where the declaration is.
    XML_ERROR_MISPLACED_DOCTYPE = 138
    # `XmlError::MarkupDeclaration`: `<!ENTITY`, `<!ELEMENT`, `<!ATTLIST` or `<!NOTATION` outside a document
    # type declaration, which is the only place any of them may appear.
    XML_ERROR_MARKUP_DECLARATION = 139
    # `XmlError::MalformedDeclaration`: The XML declaration is not `<?xml version="1.0" …?>`: a pseudo-attribute
    # out of order, one that is not one of the three, or a missing `?>` — or
    # an `encoding` that is not an `EncName` (XML 1.0 [81]: a letter, then
    # letters, digits, `.`, `_` and `-`), such as ` utf-8` with white space
    # in it, or the Encoding Standard's `866`.
    XML_ERROR_MALFORMED_DECLARATION = 140
    # `XmlError::ReservedTarget`: A processing instruction whose target is `xml` in any case, which XML
    # reserves.
    XML_ERROR_RESERVED_TARGET = 141
    # `XmlError::MalformedName`: Not a `Name` (§2.3), or a qualified name with an empty half or two
    # colons.
    XML_ERROR_MALFORMED_NAME = 142
    # `XmlError::MalformedTag`: A tag whose syntax is not `<name (S attribute)* S? ('/')? >` — most
    # often two attributes with no whitespace between them.
    XML_ERROR_MALFORMED_TAG = 143
    # `XmlError::ExpectedEquals`: An attribute name with no `=` after it.
    XML_ERROR_EXPECTED_EQUALS = 144
    # `XmlError::UnquotedAttributeValue`: An attribute value that does not begin with `"` or `'`.
    XML_ERROR_UNQUOTED_ATTRIBUTE_VALUE = 145
    # `XmlError::LessThanInAttributeValue`: A literal `<` inside an attribute value, which §3.1 forbids. Usually the
    # real fault is a start tag whose `>` is missing.
    XML_ERROR_LESS_THAN_IN_ATTRIBUTE_VALUE = 146
    # `XmlError::MismatchedEndTag`: `</b>` where `</a>` was owed, or an end tag with nothing open.
    XML_ERROR_MISMATCHED_END_TAG = 147
    # `XmlError::DuplicateAttribute`: Two attributes on one element with the same name — either the same
    # qualified name, or two different prefixes bound to the same namespace
    # (Namespaces §5.3, which is the half a raw-name comparison misses).
    XML_ERROR_DUPLICATE_ATTRIBUTE = 148
    # `XmlError::UndeclaredPrefix`: A prefix used and never bound in scope, or one bound and then undeclared
    # by an enclosing element's `xmlns:p=""`.
    XML_ERROR_UNDECLARED_PREFIX = 149
    # `XmlError::ReservedNamespace`: A declaration Namespaces reserves: `xmlns:xmlns`, `xmlns:xml` bound to
    # anything but the XML namespace, any other prefix bound to the XML or
    # xmlns namespace, or `xmlns` used as a prefix in a name.
    XML_ERROR_RESERVED_NAMESPACE = 150
    # `XmlError::UnknownEntity`: A reference to an entity nothing declared: not one of the five
    # predefined ones, and — in a document whose declaration names an XHTML
    # 1.x DTD (`XHTML_PUBLIC_IDENTIFIERS`) — not one of the 253 that DTD
    # declares either. Refused rather than guessed at, by a name that says
    # the entity was never declared rather than that the markup is broken.
    XML_ERROR_UNKNOWN_ENTITY = 151
    # `XmlError::BadCharacterReference`: A numeric character reference naming a surrogate, a value past
    # `U+10FFFF`, or a scalar §2.2 does not admit.
    XML_ERROR_BAD_CHARACTER_REFERENCE = 152
    # `XmlError::TextBeforeRoot`: Character data before the root element, which the prolog has no room
    # for.
    XML_ERROR_TEXT_BEFORE_ROOT = 153
    # `XmlError::ContentAfterRoot`: Anything but whitespace, a comment or a processing instruction after the
    # root element's end tag — a second root, most often.
    XML_ERROR_CONTENT_AFTER_ROOT = 154
    # `XmlError::NoRootElement`: The input held a prolog and no element.
    XML_ERROR_NO_ROOT_ELEMENT = 155
    # `XmlError::DepthCap`: `Limits::max_depth`. Per part, and not the total.
    XML_ERROR_DEPTH_CAP = 156
    # `XmlError::AttributeCap`: `Limits::max_attributes`. Per element, and not the total.
    XML_ERROR_ATTRIBUTE_CAP = 157
    # `XmlError::NameCap`: `Limits::max_name_len`. Per name, and not the total.
    XML_ERROR_NAME_CAP = 158
    # `XmlError::TokenCap`: `Limits::max_tokens`. **The total**, which a per-item cap is not.
    XML_ERROR_TOKEN_CAP = 159
    # `XmlError::FormattingCap`: `limits::MAX_HTML_ACTIVE_FORMATTING`: HTML's list of active
    # formatting elements, which only `html`'s tree builder keeps.
    XML_ERROR_FORMATTING_CAP = 160
    # `XmlError::CloneCap`: `limits::MAX_HTML_CLONE_BYTES`: the attribute bytes `html`'s tree
    # builder copies onto clones of formatting elements. A total, per parse.
    XML_ERROR_CLONE_CAP = 161
    # `cbz::RarEntryError::NoSuchEntry`: No entry with that index. A caller's bug rather than a file's.
    RAR_ENTRY_ERROR_NO_SUCH_ENTRY = 162
    # `cbz::RarEntryError::NotAFile`: A directory, or a service record. Neither holds file data.
    RAR_ENTRY_ERROR_NOT_A_FILE = 163
    # `cbz::RarEntryError::Compressed`: An entry compressed with RAR 5 methods 1 to 5.
    RAR_ENTRY_ERROR_COMPRESSED = 164
    # `cbz::RarEntryError::Solid`: An entry whose dictionary is the entry before it.
    RAR_ENTRY_ERROR_SOLID = 165
    # `cbz::RarEntryError::Encrypted`: An entry whose data is enciphered.
    RAR_ENTRY_ERROR_ENCRYPTED = 166
    # `cbz::RarEntryError::Truncated`: The archive ends before the entry's declared size.
    RAR_ENTRY_ERROR_TRUNCATED = 167
    # `cbz::RarEntryError::CrcMismatch`: The recorded CRC-32 does not match the bytes.
    RAR_ENTRY_ERROR_CRC_MISMATCH = 168
    # `cbz::RarError::NotARar`: No RAR signature at offset zero.
    RAR_ERROR_NOT_A_RAR = 169
    # `cbz::RarError::Rar4`: The RAR 4 signature, which this build recognises and does not read.
    RAR_ERROR_RAR4 = 170
    # `cbz::RarError::MultiVolume`: One volume of a multi-volume set.
    RAR_ERROR_MULTI_VOLUME = 171
    # `cbz::RarError::Encrypted`: An encrypted archive: the headers themselves are enciphered, so there
    # is nothing to walk.
    RAR_ERROR_ENCRYPTED = 172
    # `cbz::RarError::FirstHeaderCorrupt`: The first header does not checksum, so there is no chain to follow.
    RAR_ERROR_FIRST_HEADER_CORRUPT = 173
    # `cbz::RarError::TooManyEntries`: Past `Limits::max_entries`.
    RAR_ERROR_TOO_MANY_ENTRIES = 174
    # `cbz::SevenZipEntryError::NoSuchEntry`: No entry with that index. A caller's bug rather than a file's.
    SEVEN_ZIP_ENTRY_ERROR_NO_SUCH_ENTRY = 175
    # `cbz::SevenZipEntryError::NotAFile`: A directory, or an "anti-file" (a deletion marker in an incremental
    # archive). Neither holds bytes.
    SEVEN_ZIP_ENTRY_ERROR_NOT_A_FILE = 176
    # `cbz::SevenZipEntryError::FolderFailed`: The folder this entry lives in would not decompress.
    SEVEN_ZIP_ENTRY_ERROR_FOLDER_FAILED = 177
    # `cbz::SevenZipEntryError::Bzip2Failed`: The folder's bzip2 stream would not decode — the same sentence as
    # `EntryError::FolderFailed` for coder `040202`, carrying bzip2's own
    # reason, which includes its block and stream CRCs failing.
    SEVEN_ZIP_ENTRY_ERROR_BZIP2_FAILED = 178
    # `cbz::SevenZipEntryError::PpmdFailed`: The folder's PPMd stream would not decode, carrying the model's
    # reason — properties outside 7-Zip's ranges, an arena past the cap, or
    # a stream the model cannot follow.
    SEVEN_ZIP_ENTRY_ERROR_PPMD_FAILED = 179
    # `cbz::SevenZipEntryError::Bcj2Failed`: The folder's BCJ2 streams are not ones BCJ2's encoder wrote: its
    # decision stream does not start as a range-coded stream (its first byte
    # is not zero, or its initial code is `FFFFFFFF`), or the header declares
    # the streams other coders decode for it longer than its output could
    # have read — main, call and jump past the output and three bytes
    # between them, or the decisions past the output and five. The second is
    # refused before any of those streams is decoded. (One of BCJ2's streams
    # running out before its output is `EntryError::Truncated`.)
    SEVEN_ZIP_ENTRY_ERROR_BCJ2_FAILED = 180
    # `cbz::SevenZipEntryError::CrcMismatch`: The folder decompressed and this entry's CRC-32 does not match what the
    # archive recorded.
    SEVEN_ZIP_ENTRY_ERROR_CRC_MISMATCH = 181
    # `cbz::SevenZipEntryError::Truncated`: The folder decompressed to fewer bytes than the substream table says
    # this entry occupies.
    SEVEN_ZIP_ENTRY_ERROR_TRUNCATED = 182
    # `cbz::SevenZipEntryError::UnsupportedCoder`: The archive's coder is one this build does not implement, discovered at
    # read rather than at open because another folder was readable.
    SEVEN_ZIP_ENTRY_ERROR_UNSUPPORTED_CODER = 183
    # `cbz::SevenZipEntryError::TooLarge`: The folder's output is past `Limits::max_unpacked`.
    SEVEN_ZIP_ENTRY_ERROR_TOO_LARGE = 184
    # `cbz::SevenZipError::NotA7z`: No `7z\xBC\xAF\x27\x1C` at offset zero, or a file too short to hold a
    # signature header.
    SEVEN_ZIP_ERROR_NOT_A7Z = 185
    # `cbz::SevenZipError::StartHeaderCorrupt`: The start header's own CRC-32 does not match, so the offset and length
    # of the real header cannot be trusted to point anywhere.
    SEVEN_ZIP_ERROR_START_HEADER_CORRUPT = 186
    # `cbz::SevenZipError::HeaderOutOfRange`: The header is past `Limits::max_unpacked`, or points outside the file.
    SEVEN_ZIP_ERROR_HEADER_OUT_OF_RANGE = 187
    # `cbz::SevenZipError::BadHeader`: The header decompressed but is not the grammar — a property id out of
    # place, a count that does not match, a `NUMBER` that runs off the end.
    SEVEN_ZIP_ERROR_BAD_HEADER = 188
    # `cbz::SevenZipError::HeaderCrcMismatch`: The header's own CRC-32 does not match.
    SEVEN_ZIP_ERROR_HEADER_CRC_MISMATCH = 189
    # `cbz::SevenZipError::TooManyEntries`: Past `Limits::max_entries`, `Limits::max_folders` or
    # `Limits::max_coders`.
    SEVEN_ZIP_ERROR_TOO_MANY_ENTRIES = 190
    # `cbz::SevenZipError::UnsupportedCoder`: A coder this build does not implement, by its 7z method id.
    SEVEN_ZIP_ERROR_UNSUPPORTED_CODER = 191
    # `cbz::SevenZipError::Encrypted`: AES-256 (`06F10701`). A named non-goal, shared with `tinker-pdf-zip`.
    SEVEN_ZIP_ERROR_ENCRYPTED = 192
    # `cbz::SevenZipError::NotAChain`: A folder whose coder graph is not a tree this build can walk: a coder
    # with more than one output, an in-stream fed twice or by nothing, a
    # bind pair naming a stream that does not exist, a cycle, or a coder this
    # build reads declaring stream counts that are not its own (BCJ2 has four
    # inputs, every other coder one).
    SEVEN_ZIP_ERROR_NOT_A_CHAIN = 193
    # `cbz::SevenZipError::HeaderNotDecodable`: The header decompressed to something, and it was not a header.
    SEVEN_ZIP_ERROR_HEADER_NOT_DECODABLE = 194
    # `cbz::TarEntryError::NoSuchEntry`: No entry with that index. A caller's bug rather than a file's.
    TAR_ENTRY_ERROR_NO_SUCH_ENTRY = 195
    # `cbz::TarEntryError::Sparse`: A sparse file (GNU type `S`, or PAX `GNU.sparse.*`).
    TAR_ENTRY_ERROR_SPARSE = 196
    # `cbz::TarEntryError::MultiVolume`: A multi-volume continuation (GNU type `M`). The fragment that happens
    # to be here is not the file.
    TAR_ENTRY_ERROR_MULTI_VOLUME = 197
    # `cbz::TarEntryError::NotAFile`: An entry that holds no file data: a directory, a link, a device node,
    # or a type flag this build does not know.
    TAR_ENTRY_ERROR_NOT_A_FILE = 198
    # `cbz::TarEntryError::Truncated`: The archive ends before the entry's declared size.
    TAR_ENTRY_ERROR_TRUNCATED = 199
    # `cbz::TarError::NotATar`: The first header carries no `ustar` magic, or the file is shorter than
    # one header block.
    TAR_ERROR_NOT_A_TAR = 200
    # `cbz::TarError::TooManyEntries`: Past `Limits::max_entries`.
    TAR_ERROR_TOO_MANY_ENTRIES = 201
    # `cbz::ZipEntryError::NoSuchEntry`: No entry with that index. A caller's bug rather than a file's.
    ZIP_ENTRY_ERROR_NO_SUCH_ENTRY = 202
    # `cbz::ZipEntryError::Encrypted`: General-purpose bit 0. ZipCrypto and the AES extensions are non-goals.
    ZIP_ENTRY_ERROR_ENCRYPTED = 203
    # `cbz::ZipEntryError::UnsupportedMethod`: A compression method other than stored or deflated, named — or method
    # 14, 12 or 93 through `Archive::read`, which carries no decoder for
    # any of them, and 12 or 93 through `Archive::read_with`, whose
    # decoder is LZMA's alone.
    ZIP_ENTRY_ERROR_UNSUPPORTED_METHOD = 204
    # `cbz::ZipEntryError::LzmaHeader`: A method-14 entry whose APPNOTE 5.8.8 header is not one an LZMA
    # decoder can start from: shorter than its nine bytes, a properties size
    # other than five, or a `lc`/`lp`/`pb` byte outside the range the format
    # can encode (or, from the decoder, one whose `lc + lp` is past 4).
    ZIP_ENTRY_ERROR_LZMA_HEADER = 205
    # `cbz::ZipEntryError::NoChecksum`: The archive recorded no CRC for this entry that could be found, so
    # there is nothing to check the bytes against and they are not handed
    # back unchecked.
    ZIP_ENTRY_ERROR_NO_CHECKSUM = 206
    # `cbz::ZipEntryError::LocalHeaderLost`: The local file header the directory pointed at is not there.
    ZIP_ENTRY_ERROR_LOCAL_HEADER_LOST = 207
    # `cbz::ZipEntryError::Truncated`: The entry's data runs past the end of the archive, or its deflate
    # stream ended in the middle of a block.
    ZIP_ENTRY_ERROR_TRUNCATED = 208
    # `cbz::ZipEntryError::Corrupt`: The deflate stream was structurally invalid.
    ZIP_ENTRY_ERROR_CORRUPT = 209
    # `cbz::ZipEntryError::UnsupportedFeature`: A method-12 or method-93 stream asking for a feature of its own format
    # that the decoder handed to `Archive::read_coded` refuses by name —
    # see `MethodFeature`.
    ZIP_ENTRY_ERROR_UNSUPPORTED_FEATURE = 210
    # `cbz::ZipEntryError::OversizedStream`: The stream had more to give than the entry's declared uncompressed
    # size. The declaration is what bounded the decode, so the excess is
    # evidence the declaration was a lie rather than a size to allocate for.
    ZIP_ENTRY_ERROR_OVERSIZED_STREAM = 211
    # `cbz::ZipEntryError::SizeMismatch`: What came out is not the length that was declared.
    ZIP_ENTRY_ERROR_SIZE_MISMATCH = 212
    # `cbz::ZipEntryError::ChecksumMismatch`: The CRC-32 of the data is not the one the archive recorded. **The
    # entry is refused, not warned about**: this is the only check that is ever
    # made of bytes that are passed through untouched.
    ZIP_ENTRY_ERROR_CHECKSUM_MISMATCH = 213
    # `cbz::ZipEntryError::EntryTooLarge`: The entry's declared size is at or past `Limits::max_entry_bytes`, so
    # it was refused before anything was inflated. Per-entry, and not the
    # archive's total.
    ZIP_ENTRY_ERROR_ENTRY_TOO_LARGE = 214
    # `cbz::ZipEntryError::ArchiveBudgetSpent`: `Limits::max_inflated_total` is spent. The archive's total, which a
    # per-entry cap is not.
    ZIP_ENTRY_ERROR_ARCHIVE_BUDGET_SPENT = 215
    # `cbz::ZipError::NotAZip`: Not a ZIP at all: no end-of-central-directory record and no local file
    # header anywhere in the bytes.
    ZIP_ERROR_NOT_A_ZIP = 216
    # `cbz::ZipError::Damaged`: ZIP structure is present and nothing could be recovered from it.
    ZIP_ERROR_DAMAGED = 217
    # `cbz::ZipError::MultiDisk`: Spanned or multi-disk. A disk number other than zero refuses the
    # archive rather than reading the fragment that happens to be here.
    ZIP_ERROR_MULTI_DISK = 218
    # `cbz::ZipError::Zip64OutOfBounds`: A Zip64 locator or record declares a size or offset the archive cannot
    # contain, or one this platform's `usize` cannot hold.
    ZIP_ERROR_ZIP64_OUT_OF_BOUNDS = 219
    # `cbz::ZipError::TooManyEntries`: More entries than `Limits::max_entries`. The archive is refused
    # rather than truncated to the cap: a truncated entry list is a document
    # with pages missing from the end and nothing saying so.
    ZIP_ERROR_TOO_MANY_ENTRIES = 220
    # `epub::obfuscation::KeyDefect::NoIdentifier`: The package document has no unique identifier, so §4.4.3's key has no
    # input at all.
    KEY_DEFECT_NO_IDENTIFIER = 221
    # `epub::obfuscation::KeyDefect::IdentifierIsNotAUuid`: The unique identifier is not a UUID, which Adobe's algorithm requires
    # and OCF's does not.
    KEY_DEFECT_IDENTIFIER_IS_NOT_A_UUID = 222
    # `epub::ocf::PathDefect::Empty`: Nothing, or nothing left after resolution.
    PATH_DEFECT_EMPTY = 223
    # `epub::ocf::PathDefect::TooLong`: Past `MAX_OCF_PATH_LEN`.
    PATH_DEFECT_TOO_LONG = 224
    # `epub::ocf::PathDefect::Absolute`: A leading `/`. §4.2.3's paths are relative to the container root and a
    # container has no absolute one.
    PATH_DEFECT_ABSOLUTE = 225
    # `epub::ocf::PathDefect::Scheme`: The first segment carries a `:`, which is how a scheme is spelled — an
    # `http:` or a `data:` reference names something outside the container,
    # and this engine performs no I/O of any kind.
    PATH_DEFECT_SCHEME = 226
    # `epub::ocf::PathDefect::ClimbsOut`: A `..` that climbs above the container root.
    PATH_DEFECT_CLIMBS_OUT = 227
    # `epub::ocf::PathDefect::EmptySegment`: An empty segment: `a//b`, or a trailing `/` naming a directory.
    PATH_DEFECT_EMPTY_SEGMENT = 228
    # `epub::ocf::PathDefect::RestrictedCharacter`: One of §4.2.3's forbidden characters: `" * : < > ? \ |`, a C0 or C1
    # control, `DEL`, a `.` as a name's last character, or a `/` that arrived
    # by percent-escape and would otherwise become a separator after the fact.
    PATH_DEFECT_RESTRICTED_CHARACTER = 229
    # `epub::package::FallbackDefect::NoFallback`: The item is not a content document and names no `fallback`.
    FALLBACK_DEFECT_NO_FALLBACK = 230
    # `epub::package::FallbackDefect::Unresolved`: A `fallback` names an `id` the manifest does not hold.
    FALLBACK_DEFECT_UNRESOLVED = 231
    # `epub::package::FallbackDefect::Cyclic`: The chain revisits an item it has already been through.
    FALLBACK_DEFECT_CYCLIC = 232
    # `epub::package::FallbackDefect::TooDeep`: The chain is longer than `MAX_EPUB_FALLBACK_DEPTH`.
    FALLBACK_DEFECT_TOO_DEEP = 233
    # `xps::opc::PackageDefect::Missing`: No part of that name — or the name was truncated by the archive reader,
    # which makes it a different name from the one the package holds.
    XPS_OPC_PACKAGE_DEFECT_MISSING = 234
    # `xps::opc::PackageDefect::Entry`: The archive refused the entry: encrypted, a checksum failure, a
    # truncation, a method OPC 7.3.6 forbids anyway.
    XPS_OPC_PACKAGE_DEFECT_ENTRY = 235
    # `xps::opc::PackageDefect::Unreadable`: The bytes are not the markup this part must hold.
    XPS_OPC_PACKAGE_DEFECT_UNREADABLE = 236
    # `xps::opc::PackageProblem::Interleaved`: Pieces (7.2.4) that do not assemble into a part: a piece number missing
    # or repeated, no `.last` piece or one that is not the highest, a number
    # with a leading zero, a piece name that is not one, or a part stored
    # both whole and in pieces. Refused rather than half-assembled, since the
    # package does not determine the part's bytes. An interleaved package
    # whose pieces **do** assemble is read — see the module's header.
    PACKAGE_PROBLEM_INTERLEAVED = 237
    # `xps::opc::PackageProblem::InvalidPartName`: An item that is not a part name and is not the content-types item.
    PACKAGE_PROBLEM_INVALID_PART_NAME = 238
    # `xps::opc::PackageProblem::AmbiguousPartNames`: 6.2.2.3: two names equal under ASCII case folding, or one derivable from
    # another. Refused rather than resolved to whichever came first, because
    # "whichever came first" is directory order.
    PACKAGE_PROBLEM_AMBIGUOUS_PART_NAMES = 239
    # `xps::opc::PackageProblem::TooManyParts`: More parts than the cap allows.
    PACKAGE_PROBLEM_TOO_MANY_PARTS = 240
    # `ArticleError::NoCatalog`: The document has no catalog to list them.
    ARTICLE_ERROR_NO_CATALOG = 241
    # `ArticleError::NoBeads`: A thread with no bead, and Table 160 has each name its first.
    ARTICLE_ERROR_NO_BEADS = 242
    # `ArticleError::NoSuchPage`: A bead on a page that the document does not have.
    ARTICLE_ERROR_NO_SUCH_PAGE = 243
    # `ArticleError::NoArea`: A bead whose rectangle has no area, or a side that is no number.
    ARTICLE_ERROR_NO_AREA = 244
    # `AttachError::NoCatalog`: The trailer has no `/Root` naming a catalog.
    ATTACH_ERROR_NO_CATALOG = 245
    # `AttachError::NameTaken`: A file is already filed under this name. Two entries under one key is
    # a tree a reader resolves by whichever it reaches first, so which file
    # the caller meant is theirs to decide.
    ATTACH_ERROR_NAME_TAKEN = 246
    # `AttachError::NotAttached`: No file is filed under this name.
    ATTACH_ERROR_NOT_ATTACHED = 247
    # `AttachError::NameShared`: The document has more than one file filed under this name, and which of them is
    # meant is not to be told by it.
    ATTACH_ERROR_NAME_SHARED = 248
    # `AttachError::Unreadable`: What is filed under this name has no bytes to read: the specification of a file that
    # is not in the document, or a stream that is missing or that this build cannot
    # decode.
    ATTACH_ERROR_UNREADABLE = 249
    # `AttachError::MimeType`: The MIME type is empty or carries a byte a name should not: a space,
    # a control character or anything outside ASCII.
    ATTACH_ERROR_MIME_TYPE = 250
    # `AttachError::Date`: A date with a field out of range (7.9.4): a year outside 0 to 9999, a
    # month outside 1 to 12, and so on.
    ATTACH_ERROR_DATE = 251
    # `AttachError::Tree`: The tree writer refused the entries: more than a reader walks, or a tree
    # in the document that goes on past what is read of it.
    ATTACH_ERROR_TREE = 252
    # `CompareError::Unreadable`: One of them cannot be read: it is encrypted, and no password has opened
    # it or no handler of this build does.
    COMPARE_ERROR_UNREADABLE = 253
    # `JournalError::NotKept`: The editor keeps no journal (`DocumentEditor::keep_journal`).
    JOURNAL_ERROR_NOT_KEPT = 254
    # `JournalError::Unfinished`: An operation has begun and not ended.
    JOURNAL_ERROR_UNFINISHED = 255
    # `JournalError::OtherBytes`: The journal is not one of these bytes. To write: they are neither what the editor's
    # document was opened from nor an update of it. To read: they are not the ones the
    # journal was written for.
    JOURNAL_ERROR_OTHER_BYTES = 256
    # `JournalError::WouldDecrypt`: It would write what came out of an encrypted document in the clear, beside a
    # document that is not encrypted, or was not opened with its password.
    JOURNAL_ERROR_WOULD_DECRYPT = 257
    # `JournalError::Locked`: It is encrypted, and the document has not been opened with its password; or it was
    # written of a document that had not been, and this one is.
    JOURNAL_ERROR_LOCKED = 258
    # `JournalError::NotAJournal`: It is no journal.
    JOURNAL_ERROR_NOT_A_JOURNAL = 259
    # `JournalError::Version`: It is one of another version, this one.
    JOURNAL_ERROR_VERSION = 260
    # `JournalError::Damaged`: It is not whole, or not as it was written.
    JOURNAL_ERROR_DAMAGED = 261
    # `JournalError::TooLarge`: It holds more than is read of one: an object larger than one of a document may be,
    # or more objects than `limits::MAX_JOURNAL_STRUCTURE` lets it come to.
    JOURNAL_ERROR_TOO_LARGE = 262
    # `JournalError::SourceUnavailable`: The bytes of the document, which is streamed, cannot all be had from its source.
    JOURNAL_ERROR_SOURCE_UNAVAILABLE = 263
    # `MergeRefusal`: Which document was not put in, and why. None was.
    MERGE_REFUSAL = 264
    # `RepairError::Locked`: It is encrypted and no password has opened it: what its object streams hold
    # cannot be found.
    REPAIR_ERROR_LOCKED = 265
    # `RepairError::NoObjects`: Not one object is found in it.
    REPAIR_ERROR_NO_OBJECTS = 266
    # `RepairError::SourceUnavailable`: The bytes of a streamed document cannot all be fetched.
    REPAIR_ERROR_SOURCE_UNAVAILABLE = 267
    # `SampleRefusal::NotAnImage`: The reference reaches no stream of `/Subtype /Image`.
    SAMPLE_REFUSAL_NOT_AN_IMAGE = 268
    # `SampleRefusal::Geometry`: The dictionary states no positive 32-bit `/Width` and `/Height`, none
    # of the five depths 8.9.5.1 allows for an image no codec coded, or a
    # side past the 65 536 a fax and a JBIG2 image are read to; or, for a
    # page's thumbnail, more pixels than a page is rendered in.
    SAMPLE_REFUSAL_GEOMETRY = 269
    # `SampleRefusal::External`: The stream's bytes are in another file (7.3.8.2), which a save takes in
    # where it is asked to (`crate::write::SaveOptions::external`).
    SAMPLE_REFUSAL_EXTERNAL = 270
    # `SampleRefusal::Filter`: The stream goes through a filter that gives no samples here: `Crypt`,
    # a name this build does not know, an image codec another filter
    # follows, or one past the most that are read of a stream's.
    SAMPLE_REFUSAL_FILTER = 271
    # `SampleRefusal::Codec`: The image codec's own decoder refused the stream.
    SAMPLE_REFUSAL_CODEC = 272
    # `SampleRefusal::Samples`: The filters failed, or gave fewer samples than the geometry asks for.
    SAMPLE_REFUSAL_SAMPLES = 273
    # `SampleRefusal::ColorSpace`: No colour space the samples can be read in: a `/ColorSpace` whose
    # components cannot be counted, or none at all where the samples do not
    # say what they are.
    SAMPLE_REFUSAL_COLOR_SPACE = 274
    # `SampleRefusal::Components`: The `/ColorSpace` has another number of components than the codec's
    # samples.
    SAMPLE_REFUSAL_COMPONENTS = 275
    # `SampleRefusal::Stencil`: A stencil mask (8.9.6.2) stored as a JPEG, which has no one bit a
    # pixel, or as a JPEG 2000 image, which is read for its colour alone.
    SAMPLE_REFUSAL_STENCIL = 276
    # `SampleRefusal::CodestreamColour`: A JPEG 2000 image with no `/ColorSpace` over it, whose own colour
    # specification (7.4.9) is one no device space is.
    SAMPLE_REFUSAL_CODESTREAM_COLOUR = 277
    # `SourceMiss`: A range a source could not supply.
    SOURCE_MISS_ERROR = 278
    # `SpawnError::NoSuchTemplate`: The document has no template of this name.
    SPAWN_ERROR_NO_SUCH_TEMPLATE = 279
    # `SpawnError::PastTheEnd`: The page would stand past the end of the document.
    SPAWN_ERROR_PAST_THE_END = 280
    # `SpawnError::NameTaken`: The page's fields would be under one that is a field to fill in, which can have
    # none under it (12.7.3.2).
    SPAWN_ERROR_NAME_TAKEN = 281
    # `annotate::AnnotateError::NoPage`: The document has no such page.
    ANNOTATE_ERROR_NO_PAGE = 282
    # `annotate::AnnotateError::NoAnnotation`: What is to be changed is no annotation: a reference to nothing, or to something
    # without a `/Subtype`, which 12.5.2 requires of one.
    ANNOTATE_ERROR_NO_ANNOTATION = 283
    # `annotate::AnnotateError::Incomplete`: What was given was itself read incompletely (`Annotation::incomplete`), so
    # writing it would leave out what the reader did.
    ANNOTATE_ERROR_INCOMPLETE = 284
    # `annotate::AnnotateError::Payload`: `Annotation::payload` is not that of `Annotation::kind`: the entries of
    # another subtype.
    ANNOTATE_ERROR_PAYLOAD = 285
    # `annotate::AnnotateError::Invalid`: An entry's value is one its table does not allow.
    ANNOTATE_ERROR_INVALID = 286
    # `bookmarks::ImportError`: Why a text is no outline (`import`).
    BOOKMARKS_IMPORT_ERROR = 287
    # `geo::GeoError::NoMap`: The viewport has no map: no measure, or one of another kind.
    GEO_ERROR_NO_MAP = 288
    # `geo::GeoError::Scene`: The map is a scene's, whose positions are points of its own space.
    GEO_ERROR_SCENE = 289
    # `geo::GeoError::NoArea`: The box has no area, or a corner that is not finite.
    GEO_ERROR_NO_AREA = 290
    # `geo::GeoError::Unregistered`: The places the map states do not say where it lies: fewer than three
    # positions have one, or those that have are all on one line, or the
    # map's own projection does not hold them.
    GEO_ERROR_UNREGISTERED = 291
    # `geo::GeoError::NoSystem`: The map does not say which coordinate system it is in.
    GEO_ERROR_NO_SYSTEM = 292
    # `geo::GeoError::Code`: The map states its coordinate system by this code of the EPSG registry
    # alone, and no copy of the registry is carried.
    GEO_ERROR_CODE = 293
    # `geo::GeoError::Definition`: The text that defines the map's coordinate system is not understood:
    # what stopped it, in words.
    GEO_ERROR_DEFINITION = 294
    # `geo::GeoError::Geographic`: The map is in a geographic system, which has no eastings and northings.
    GEO_ERROR_GEOGRAPHIC = 295
    # `geo::GeoError::OffTheMap`: The point shows no place, or the place is shown at no point: it is past
    # a pole, or where the map's projection holds nothing.
    GEO_ERROR_OFF_THE_MAP = 296
    # `geo::GeoError::NoTransformation`: The definition does not say how its datum lies about WGS 84.
    GEO_ERROR_NO_TRANSFORMATION = 297
    # `geometry::GeometryError::NoPage`: A page was named that the document does not have.
    GEOMETRY_ERROR_NO_PAGE = 298
    # `geometry::GeometryError::Setting`: A setting, which this names, is no number, or not one a page can be
    # changed by.
    GEOMETRY_ERROR_SETTING = 299
    # `geometry::GeometryError::NoRoom`: The box would have no room on a page, or nothing would be left of one.
    GEOMETRY_ERROR_NO_ROOM = 300
    # `geometry::GeometryError::Unreadable`: The document as the editor has it could not be read.
    GEOMETRY_ERROR_UNREADABLE = 301
    # `geometry::GeometryError::Page`: What a page is could not be written.
    GEOMETRY_ERROR_PAGE = 302
    # `impose::ImposeError::NoPage`: The document has no page at a place that was given.
    IMPOSE_ERROR_NO_PAGE = 303
    # `impose::ImposeError::Empty`: A page shows nothing: its crop box has no area.
    IMPOSE_ERROR_EMPTY = 304
    # `impose::ImposeError::Setting`: A setting, which this names, is no number, or not one a sheet can be
    # laid out or drawn with.
    IMPOSE_ERROR_SETTING = 305
    # `impose::ImposeError::NoRoom`: What stays blank of a sheet leaves no room for a page.
    IMPOSE_ERROR_NO_ROOM = 306
    # `impose::ImposeError::TooMany`: There would be more sheets than a document can have pages.
    IMPOSE_ERROR_TOO_MANY = 307
    # `impose::ImposeError::NoSheets`: There are no sheets to draw.
    IMPOSE_ERROR_NO_SHEETS = 308
    # `impose::ImposeError::Unreadable`: The new document could not be read, or something of the pages has not arrived
    # (`OpenError::SourceUnavailable`).
    IMPOSE_ERROR_UNREADABLE = 309
    # `measure::CaptionError::NotADimension`: The annotation is no dimension (`Annotation::is_dimension`).
    CAPTION_ERROR_NOT_A_DIMENSION = 310
    # `measure::CaptionError::Unmeasured`: Nothing says what it measures.
    CAPTION_ERROR_UNMEASURED = 311
    # `measure::CaptionError::Annotate`: The annotation cannot be written with it.
    CAPTION_ERROR_ANNOTATE = 312
    # `measure::MeasureError::NoPage`: The document has no such page.
    MEASURE_ERROR_NO_PAGE = 313
    # `measure::MeasureError::NoViewport`: `Page::viewports` lists no viewport at that place.
    MEASURE_ERROR_NO_VIEWPORT = 314
    # `measure::MeasureError::NoObject`: The reference names neither a dictionary nor a stream, or a stream
    # whose data cannot be read.
    MEASURE_ERROR_NO_OBJECT = 315
    # `measure::MeasureError::Incomplete`: What was given was itself read incompletely (`Viewport::incomplete`,
    # `Measured::incomplete`), so writing it would take away what the
    # reader left out. A caller that means to does so by clearing the flag.
    MEASURE_ERROR_INCOMPLETE = 316
    # `measure::MeasureError::Invalid`: An entry's value is one its table does not allow.
    MEASURE_ERROR_INVALID = 317
    # `measure::Unmeasured::NoMeasure`: Nothing says what a length there stands for: no viewport holds the first point,
    # or the one that does has no measure.
    UNMEASURED_NO_MEASURE = 318
    # `measure::Unmeasured::NotAScaleDrawing`: The measure is not a scale drawing's but of this `/Subtype`: `GEO` for a map.
    UNMEASURED_NOT_A_SCALE_DRAWING = 319
    # `measure::Unmeasured::NoFormats`: The measure has no number formats at this entry of Table 262, `D` for a
    # distance, or has something there that converts nothing.
    UNMEASURED_NO_FORMATS = 320
    # `measure::Unmeasured::AxesDiffer`: The measure's axes have factors of their own and no `/CYX`, so nothing says what
    # a length along one is in the other's unit: time against temperature, say.
    UNMEASURED_AXES_DIFFER = 321
    # `measure::Unmeasured::NothingThere`: There is nothing of the kind to measure: an annotation of another subtype than
    # `Line`, `PolyLine`, `Polygon`, `Square` and `Circle`, or one of those without its
    # points; the area of a line; too few points.
    UNMEASURED_NOTHING_THERE = 322
    # `measure::Unmeasured::NoNumber`: It is no number: the slope of a line along `y`, or more than a number can say.
    UNMEASURED_NO_NUMBER = 323
    # `measure::Unmeasured::TooLong`: What would write it is longer than any text of a measurement.
    UNMEASURED_TOO_LONG = 324
    # `measure::Unmeasured::Incomplete`: The measure, or what is measured, was read incompletely
    # (`Viewport::incomplete`, `Annotation::incomplete`).
    UNMEASURED_INCOMPLETE = 325
    # `overlay::OverlayError::Pages`: A list of the `PageMap` says no pages its document has.
    OVERLAY_ERROR_PAGES = 326
    # `overlay::OverlayError::Setting`: A setting is no number a page can be laid with, or outside what it may
    # be: which one.
    OVERLAY_ERROR_SETTING = 327
    # `overlay::OverlayError::Refused`: The document claims to be PDF/A, and what was to be laid on it is not
    # allowed in one: each reason.
    OVERLAY_ERROR_REFUSED = 328
    # `overlay::OverlayError::Unreadable`: The document as the editor has it could not be read, or something of either that a
    # page is laid with has not arrived (`OpenError::SourceUnavailable`).
    OVERLAY_ERROR_UNREADABLE = 329
    # `overlay::OverlayError::Page`: A page could not be drawn on, or one that was to be laid not be read.
    OVERLAY_ERROR_PAGE = 330
    # `page_objects::EditError::OtherDocument`: The page was read from an editor of another document.
    EDIT_ERROR_OTHER_DOCUMENT = 331
    # `page_objects::EditError::PageGone`: The editor no longer has the page.
    EDIT_ERROR_PAGE_GONE = 332
    # `page_objects::EditError::Stale`: The page's content has changed since it was read, or that of a form it or
    # what is to be drawn on it draws: read it again.
    EDIT_ERROR_STALE = 333
    # `page_objects::EditError::TooLarge`: The edits would write more into one stream than the 64 MiB one splice
    # may (`tinker_pdf_content::splice::MAX_REPLACED_BYTES`), or as much into
    # copies of forms, one for each thing the placements of a form come to but
    # the first: a list for each few of them writes less at once.
    EDIT_ERROR_TOO_LARGE = 334
    # `page_objects::EditError::NoSuchObject`: The page draws no such object.
    EDIT_ERROR_NO_SUCH_OBJECT = 335
    # `page_objects::EditError::NoSuchParagraph`: The page has no such paragraph.
    EDIT_ERROR_NO_SUCH_PARAGRAPH = 336
    # `page_objects::EditError::NotOneParagraph`: A text is to name the one paragraph of the page that holds it
    # (`WhichParagraph::Holding`), and none does or more than one.
    EDIT_ERROR_NOT_ONE_PARAGRAPH = 337
    # `page_objects::EditError::Overflow`: There is no room for the text in the paragraph's own box, nor in the area given
    # for more of it (`ParagraphEdit::area`).
    EDIT_ERROR_OVERFLOW = 338
    # `page_objects::EditError::Removed`: An edit names an object an edit before it in the list removed, or one
    # drawn by a form that was.
    EDIT_ERROR_REMOVED = 339
    # `page_objects::EditError::AnotherStream`: An object is to be moved to a place in another stream than it is drawn by,
    # out of its form or into one: a copy drawn there and the object removed do
    # that.
    EDIT_ERROR_ANOTHER_STREAM = 340
    # `page_objects::EditError::Entangled`: The object cannot be taken apart from what is drawn around it, its
    # content written as 8.2 does not admit: another object's operators stand
    # inside its path, or what follows takes from it the point its own path
    # begins at, or a clip it left waiting. Of a form, what is drawn inside it
    # cannot be changed there: it is drawn inside a path, or it or a form it is
    # drawn with draws itself again (8.10.1), which a copy would not.
    EDIT_ERROR_ENTANGLED = 341
    # `page_objects::EditError::ClippingText`: The run cannot be drawn so but in a text object of its own, and the one
    # it stands in clips by all its outlines together (9.3.6), so that ending
    # it for the run would clip what follows by less.
    EDIT_ERROR_CLIPPING_TEXT = 342
    # `page_objects::EditError::SplitsSequence`: The run cannot be drawn so but in a text object of its own, and it stands
    # in a marked-content sequence opened inside the one it is in, which 14.6.1
    # has end before the text object does.
    EDIT_ERROR_SPLITS_SEQUENCE = 343
    # `page_objects::EditError::Singular`: The object is drawn under a matrix that cannot be undone, or is asked to
    # be drawn under one that draws nothing.
    EDIT_ERROR_SINGULAR = 344
    # `page_objects::EditError::NotText`: The object shows no text, which an edit of a run's text or font asks it
    # to.
    EDIT_ERROR_NOT_TEXT = 345
    # `page_objects::EditError::NoCode`: The font has no code that stands for a character of the text.
    EDIT_ERROR_NO_CODE = 346
    # `page_objects::EditError::NoGlyph`: The font's own program has no glyph for a character of the text: its
    # face never had one, or a subset left it out.
    EDIT_ERROR_NO_GLYPH = 347
    # `page_objects::EditError::NoText`: The run shows a glyph nothing says the text of, so that what it says
    # cannot be shown in another font.
    EDIT_ERROR_NO_TEXT = 348
    # `page_objects::EditError::PartlyRead`: The run is written with more operands than the interpreter reads of one
    # operator, so that all it shows is not known to show again.
    EDIT_ERROR_PARTLY_READ = 349
    # `page_objects::EditError::BadNumber`: A number asked for is not one its operator admits: one that is not
    # finite, or a dash below zero or of nothing but zeros.
    EDIT_ERROR_BAD_NUMBER = 350
    # `page_objects::EditError::BadColor`: A colour asked for gives its space another number of components than the
    # space has.
    EDIT_ERROR_BAD_COLOR = 351
    # `page_objects::EditError::NoSuchResource`: An edit names a resource the object's stream does not have.
    EDIT_ERROR_NO_SUCH_RESOURCE = 352
    # `page_objects::EditError::NoSuchLayer`: What an object is to be put in is no layer of the document: neither a group that it lists
    # as one nor what several of them decide about (8.11.2).
    EDIT_ERROR_NO_SUCH_LAYER = 353
    # `page_objects::EditError::TooDeep`: The object is drawn where as many graphics states are saved as the
    # interpreter holds, 64, so that no `q` can be opened round it; or what is to
    # be drawn there draws forms one inside another past the depth it goes to
    # (`tinker_pdf_content::MAX_FORM_DEPTH`).
    EDIT_ERROR_TOO_DEEP = 354
    # `page_objects::EditError::Clipped`: The place is under a clip that what is to be drawn there is not, and no
    # operator draws outside it (8.5.4): one that is no shape of three or four
    # straight sides holding the page, or all that the object paints.
    EDIT_ERROR_CLIPPED = 355
    # `page_objects::EditError::CutByClip`: What the run shows of a paragraph is to stand where a clip the run is drawn
    # under would cut it, and no operator draws outside of one (8.5.4).
    EDIT_ERROR_CUT_BY_CLIP = 356
    # `page_objects::EditError::Hidden`: The place is inside a hidden layer (8.11) that what is to be drawn there
    # is not in, and would never show.
    EDIT_ERROR_HIDDEN = 357
    # `page_objects::EditError::SharedSequence`: The object shares a marked-content sequence with others that do not go
    # with it, and the sequence says which one it is or what it all stands for
    # — an `/MCID` (14.7.4.2), an `/ActualText`, an `/Alt` or an `/E` — so that
    # it can be neither written twice nor parted.
    EDIT_ERROR_SHARED_SEQUENCE = 358
    # `page_objects::EditError::NotWhole`: The operators to be drawn do not read as whole objects: an operator
    # stands where 8.2 does not admit it or has other operands than Annex A
    # gives it, something is opened and not closed, or closed and not opened,
    # or nothing is drawn.
    EDIT_ERROR_NOT_WHOLE = 359
    # `page_objects::EditError::TiedToPlace`: The object was drawn by something the place does not have and no operator
    # gives it there.
    EDIT_ERROR_TIED_TO_PLACE = 360
    # `page_objects::ReadError::NoSuchPage`: The document has no such page.
    READ_ERROR_NO_SUCH_PAGE = 361
    # `page_objects::ReadError::Unreadable`: The editor's document could not be read back with its edits.
    READ_ERROR_UNREADABLE = 362
    # `page_ranges::PageRangeError`: Why a list of pages could not be read, or is not one for a document.
    PAGE_RANGE_ERROR = 363
    # `page_ranges::UnevenSides`: Sides that are not the two of one stack: there is neither a back to every
    # front nor one to every front but the last.
    UNEVEN_SIDES = 364
    # `portfolio::PortfolioError::NoCatalog`: The trailer has no `/Root` naming a catalog.
    PORTFOLIO_ERROR_NO_CATALOG = 365
    # `portfolio::PortfolioError::File`: The file that is asked for is not one of the document's, or its files cannot be
    # written anew.
    PORTFOLIO_ERROR_FILE = 366
    # `portfolio::PortfolioError::FieldKey`: A field has no key, or one that another has or that the document needs for itself
    # (`Type`).
    PORTFOLIO_ERROR_FIELD_KEY = 367
    # `portfolio::PortfolioError::NoSuchField`: What is sorted by, or listed of a file or a folder, is under a field that the
    # portfolio does not have.
    PORTFOLIO_ERROR_NO_SUCH_FIELD = 368
    # `portfolio::PortfolioError::WrongKind`: What is listed under the field of this key is not of its kind: a text, a date or a
    # finite number where it lists that, and nothing where it lists what is known of the
    # file itself.
    PORTFOLIO_ERROR_WRONG_KIND = 369
    # `portfolio::PortfolioError::NoNavigator`: The files are to be shown by a navigator of the document's own, and it has none.
    PORTFOLIO_ERROR_NO_NAVIGATOR = 370
    # `portfolio::PortfolioError::NoSuchFolder`: No folder has this number.
    PORTFOLIO_ERROR_NO_SUCH_FOLDER = 371
    # `portfolio::PortfolioError::FolderNumber`: Two folders have this number.
    PORTFOLIO_ERROR_FOLDER_NUMBER = 372
    # `portfolio::PortfolioError::FolderName`: A folder's name is none that a file can have: nothing, more than 255 characters, a
    # control character or one of `/ \ : * ? " < > |` in it, or a full stop at its end.
    PORTFOLIO_ERROR_FOLDER_NAME = 373
    # `portfolio::PortfolioError::FolderTwice`: Two folders that are in one folder have this name, whether its letters are capitals
    # or not.
    PORTFOLIO_ERROR_FOLDER_TWICE = 374
    # `portfolio::PortfolioError::FolderInUse`: The folder of this number is not among those the portfolio is to have, and this file
    # is in it.
    PORTFOLIO_ERROR_FOLDER_IN_USE = 375
    # `portfolio::PortfolioError::TooManyFolders`: More folders than are read of a document, or one that is further down than is read.
    PORTFOLIO_ERROR_TOO_MANY_FOLDERS = 376
    # `portfolio::PortfolioError::Date`: A date with a part out of range (7.9.4).
    PORTFOLIO_ERROR_DATE = 377
    # `split::SplitError::Setting`: No document can be split by the setting named.
    SPLIT_ERROR_SETTING = 378
    # `split::SplitError::NoItems`: The document has no outline, or none of its items goes to a page.
    SPLIT_ERROR_NO_ITEMS = 379
    # `split::SplitError::Empty`: The piece has no pages.
    SPLIT_ERROR_EMPTY = 380
    # `split::SplitError::NoPage`: The document has no such page.
    SPLIT_ERROR_NO_PAGE = 381
    # `three_d::ArtworkError::NoStream`: The annotation names no stream.
    ARTWORK_ERROR_NO_STREAM = 382
    # `three_d::ArtworkError::Unreadable`: The stream's data cannot be read.
    ARTWORK_ERROR_UNREADABLE = 383
    # `three_d::ArtworkError::Format`: It is in a format that is not read here.
    ARTWORK_ERROR_FORMAT = 384
    # `three_d::ArtworkError::Scene`: Its bytes are not what they should be.
    ARTWORK_ERROR_SCENE = 385
    # `three_d::scene::Refused::CutOff`: Its data breaks off.
    REFUSED_CUT_OFF = 386
    # `three_d::scene::Refused::Broken`: Its data contradicts itself or points outside its own lists.
    REFUSED_BROKEN = 387
    # `three_d::scene::Refused::TooLarge`: It holds more than its `Budget` has left, which is
    # `MAX_DECODED_BYTES` at the most.
    REFUSED_TOO_LARGE = 388
    # `three_d::scene::Refused::TooLong`: It takes more steps than its `Budget` has left, which
    # is `MAX_DECODE_STEPS` at the most, or a
    # picture more samples, which is
    # `MAX_DRAWN_SAMPLES`.
    REFUSED_TOO_LONG = 389
    # `three_d::scene::Refused::Elsewhere`: It is in another file, which is not opened.
    REFUSED_ELSEWHERE = 390
    # `three_d::scene::Refused::Undecoded`: It is in a format that nothing here decodes. See
    # `Scene::with_decoder`.
    REFUSED_UNDECODED = 391
    # `three_d::scene::SceneError::NoHeader`: They do not begin with the header of a U3D file (ECMA-363 9.4.1).
    SCENE_ERROR_NO_HEADER = 392
    # `thumbnails::ThumbnailError::NoSuchPage`: A page was asked for that the document does not have.
    THUMBNAIL_ERROR_NO_SUCH_PAGE = 393
    # `thumbnails::ThumbnailError::Unreadable`: The document as it is edited does not open.
    THUMBNAIL_ERROR_UNREADABLE = 394
    # `AddFieldError::NameMalformed`: The name is empty, or one of its partial names is — a leading,
    # trailing or doubled period (12.7.3.2).
    ADD_FIELD_ERROR_NAME_MALFORMED = 395
    # `AddFieldError::NameTaken`: A field of that fully qualified name exists already, or a group of
    # them; two fields answering to one name are one field a filler cannot
    # address.
    ADD_FIELD_ERROR_NAME_TAKEN = 396
    # `AddFieldError::AncestorIsTerminal`: A field on the way down the name is a terminal field, which has
    # widgets rather than kids (12.7.3.1).
    ADD_FIELD_ERROR_ANCESTOR_IS_TERMINAL = 397
    # `AddFieldError::NoSuchPage`: There is no page at that index.
    ADD_FIELD_ERROR_NO_SUCH_PAGE = 398
    # `AddFieldError::RectUnusable`: A rectangle with no area, or with a coordinate that is not a number:
    # 12.5.2 Table 164 requires a real box to draw in.
    ADD_FIELD_ERROR_RECT_UNUSABLE = 399
    # `AddFieldError::ExportUnusable`: A button's export value is empty, is `Off`, repeats another button's,
    # or cannot be a name (7.3.5: no NUL byte, and Annex C's 127 bytes).
    ADD_FIELD_ERROR_EXPORT_UNUSABLE = 400
    # `AddFieldError::NoButtons`: A radio group with no buttons.
    ADD_FIELD_ERROR_NO_BUTTONS = 401
    # `AddFieldError::ValueRefused`: An initial value the field would refuse from a user: longer than
    # `/MaxLen`, not among a list's options, or not one of the radio
    # group's export values.
    ADD_FIELD_ERROR_VALUE_REFUSED = 402
    # `AddFieldError::SelectionUnusable`: An option that is to start selected or be shown first and that a list box
    # does not have, or several to start selected in one that takes one.
    ADD_FIELD_ERROR_SELECTION_UNUSABLE = 403
    # `AddFieldError::FlagsContradictKind`: Flags that contradict the kind: one of the four bits the kind decides,
    # Edit on a list box, or Comb on a text field that has no greatest length or
    # is multiline, a password or a file's name (12.7.4.3 Table 228).
    ADD_FIELD_ERROR_FLAGS_CONTRADICT_KIND = 404
    # `AddFieldError::FontSizeUnusable`: A font size that is negative or not a number.
    ADD_FIELD_ERROR_FONT_SIZE_UNUSABLE = 405
    # `AddFieldError::ColourUnusable`: A colour that is not one, three or four numbers from zero to one.
    ADD_FIELD_ERROR_COLOUR_UNUSABLE = 406
    # `AddFieldError::BorderUnusable`: A border with a width that is negative or not a number, or with dashes
    # that are none, or negative, or all of no length (8.4.3.6).
    ADD_FIELD_ERROR_BORDER_UNUSABLE = 407
    # `AddFieldError::RotationUnusable`: A look that is turned by what is not 0, 90, 180 or 270 degrees
    # (12.5.6.19 Table 189).
    ADD_FIELD_ERROR_ROTATION_UNUSABLE = 408
    # `AddFieldError::IconUnusable`: A push button's icon that is no form XObject with a box of some size,
    # and no image XObject.
    ADD_FIELD_ERROR_ICON_UNUSABLE = 409
    # `AddFieldError::NoCatalog`: The document has no catalog to hang a form on.
    ADD_FIELD_ERROR_NO_CATALOG = 410
    # `AddFieldRejection`: Which of several fields was refused, and why (`DocumentEditor::add_fields`).
    ADD_FIELD_REJECTION = 411
    # `AppendError::NotThisDocument`: The editor edits another document than the one handed in: an
    # update's offsets count from its own document's start, and its trailer
    # chains to that document's last section, so read after another
    # document's bytes it names nothing that is there. "The same" is the
    # same object layer — `Document::editor`, or a `DocumentEditor` over
    # `Document::cos`'s own handle — and not equal bytes opened again.
    APPEND_ERROR_NOT_THIS_DOCUMENT = 412
    # `AppendError::Reopen`: The document and its update did not reopen: only a reopen that opens
    # the whole document again can fail, as `crate::Document::open` fails,
    # and a streamed document whose bytes cannot all be fetched for it is
    # `crate::OpenError::SourceUnavailable`, naming the range.
    APPEND_ERROR_REOPEN = 413
    # `CjkFontError::Name`: The font's name is empty.
    CJK_FONT_ERROR_NAME = 414
    # `CjkFontError::Collection`: The registry and ordering are of no collection a predefined CMap of
    # Unicode codes is over: Adobe's GB1, CNS1, Japan1 and Korea1 (9.7.5.2
    # Table 118).
    CJK_FONT_ERROR_COLLECTION = 415
    # `CjkFontError::Supplement`: No supplement is given, or one the collection does not have.
    CJK_FONT_ERROR_SUPPLEMENT = 416
    # `CjkFontError::NoTables`: This build carries no CMap tables (the font crate's `cmap-predefined`
    # feature is off), so it cannot tell which glyph a character has.
    CJK_FONT_ERROR_NO_TABLES = 417
    # `FillError::NoSuchField`: No field carries that fully qualified name (12.7.3.2).
    FILL_ERROR_NO_SUCH_FIELD = 418
    # `FillError::ValueRefused`: The field will not take this value: it is read-only (Table 227), the
    # value is longer than `/MaxLen`, or a non-editable list does not offer
    # it. Refusing beats truncating, which hides a data error inside a file
    # that then looks correctly filled.
    FILL_ERROR_VALUE_REFUSED = 419
    # `FillError::FieldUnreadable`: The field's own object is not a dictionary, so there is nowhere to put
    # `/V`.
    FILL_ERROR_FIELD_UNREADABLE = 420
    # `FillRejection`: Which field refused, and why (ruling 10: a warning names its object).
    FILL_REJECTION = 421
    # `HtmlBoxError::Setting`: A setting is no number a box can be laid out or drawn with, is outside what it
    # may be, or, for `layer`, is no layer of the document's: which one.
    HTML_BOX_ERROR_SETTING = 422
    # `HtmlBoxError::Html`: The markup or its stylesheet was refused.
    HTML_BOX_ERROR_HTML = 423
    # `HtmlBoxError::Refused`: The document claims to be PDF/A, and what was to be put on its pages is not
    # allowed in one: each reason.
    HTML_BOX_ERROR_REFUSED = 424
    # `HtmlBoxError::Claim`: The document claims to keep to a standard that does not allow this on its
    # pages: a link that the document's structure says nothing of.
    HTML_BOX_ERROR_CLAIM = 425
    # `HtmlBoxError::Unreadable`: The document as the editor has it could not be read.
    HTML_BOX_ERROR_UNREADABLE = 426
    # `HtmlBoxError::Page`: A page is not there, or could not be drawn on.
    HTML_BOX_ERROR_PAGE = 427
    # `HtmlError::StyleRefused`: The cascade refused the document: one of `tinker-pdf-css`'s caps —
    # elements, rules, declarations, selector matches, a sheet's length — was
    # spent, by the markup and its own sheets or by the stylesheet the caller
    # handed over, which is never dropped silently.
    HTML_ERROR_STYLE_REFUSED = 428
    # `HtmlError::LayoutRefused`: Layout or fragmentation refused it: one of `tinker-pdf-layout`'s caps
    # was spent.
    HTML_ERROR_LAYOUT_REFUSED = 429
    # `HtmlTreeError::NoSuchNode`: The tree has no such node: it is another tree's.
    HTML_TREE_ERROR_NO_SUCH_NODE = 430
    # `HtmlTreeError::NotAnElement`: Only an element has an attribute, or something in it, and the node is a text.
    HTML_TREE_ERROR_NOT_AN_ELEMENT = 431
    # `HtmlTreeError::InsideItself`: An element is not put inside itself, or inside something that is in it.
    HTML_TREE_ERROR_INSIDE_ITSELF = 432
    # `HtmlTreeError::NoParent`: Nothing can be put beside a node that is in no element: the document element,
    # or one that is in no place.
    HTML_TREE_ERROR_NO_PARENT = 433
    # `HtmlTreeError::Name`: No markup can spell the name of the element, or of the attribute.
    HTML_TREE_ERROR_NAME = 434
    # `HtmlTreeError::Selector`: The selector is not one of CSS's, or is of a kind that is not read here.
    HTML_TREE_ERROR_SELECTOR = 435
    # `HtmlTreeError::TooManyMatches`: Trying the selector on every element takes more than
    # `tinker_pdf_css::limits::MAX_SELECTOR_MATCHES` comparisons.
    HTML_TREE_ERROR_TOO_MANY_MATCHES = 436
    # `PageLabelError::NoCatalog`: The trailer has no `/Root` naming a catalog to hang the tree on.
    PAGE_LABEL_ERROR_NO_CATALOG = 437
    # `PageLabelError::NoFirstPage`: No range starts at page 0. 12.4.2: "the tree shall include a value for
    # page index 0", because a page before the first range has no label and
    # a reader shows it as nothing at all.
    PAGE_LABEL_ERROR_NO_FIRST_PAGE = 438
    # `PageLabelError::PastLastPage`: A range starts at a page the document does not have.
    PAGE_LABEL_ERROR_PAST_LAST_PAGE = 439
    # `PageLabelError::StartBelowOne`: A range numbers from 0 (Table 159: `/St` shall be at least 1).
    PAGE_LABEL_ERROR_START_BELOW_ONE = 440
    # `PageLabelError::Tree`: The tree writer refused the ranges: two starting at one page, or more
    # than a reader walks.
    PAGE_LABEL_ERROR_TREE = 441
    # `SaveRefusal::WouldDecrypt`: The save would write an encrypted document's plaintext — or what was
    # copied in from one — with no encryption, without being asked to
    # decrypt.
    SAVE_REFUSAL_WOULD_DECRYPT = 442
    # `SaveRefusal::OwnerAuthorityNeeded`: The save would replace or remove the encryption of a document opened
    # with the user's authority, from whom the owner withholds permissions:
    # `permissions` is what the user holds, and `SaveRefusal::withheld`
    # names the rest.
    SAVE_REFUSAL_OWNER_AUTHORITY_NEEDED = 443
    # `SaveRefusal::NotEncrypted`: `DocumentEditor::check_decrypt` on a document that is not
    # encrypted.
    SAVE_REFUSAL_NOT_ENCRYPTED = 444
    # `content_filter::FilterError::NoSuchPage`: The document has no such page.
    CONTENT_FILTER_FILTER_ERROR_NO_SUCH_PAGE = 445
    # `content_filter::FilterError::NoSuchStream`: The document has no stream there that decodes.
    CONTENT_FILTER_FILTER_ERROR_NO_SUCH_STREAM = 446
    # `content_filter::FilterError::Unreadable`: The editor's document could not be read back with its edits, which a
    # filter that asks for the graphics state needs.
    CONTENT_FILTER_FILTER_ERROR_UNREADABLE = 447
    # `content_filter::FilterError::TooLarge`: The filter writes more than 64 MiB beyond what it takes the place of
    # (`tinker_pdf_content::splice::MAX_REPLACED_BYTES`), or more than
    # `MAX_DRAWN_BYTES` with what the `Pass` wrote before. Or a rewriting of the whole
    # document would have more than that to copy before it begins, or more than as much
    # again for what stays as it was to draw what it drew.
    CONTENT_FILTER_FILTER_ERROR_TOO_LARGE = 448
    # `content_filter::FilterError::TooMany`: The filter changes one stream in more places than are told apart
    # (`tinker_pdf_content::filter::MAX_PLACES`).
    CONTENT_FILTER_FILTER_ERROR_TOO_MANY = 449
    # `content_filter::FilterError::NoArea`: What is to be kept of the pages, or taken out of them, has no area.
    CONTENT_FILTER_FILTER_ERROR_NO_AREA = 450
    # `form_actions::SubmitError::NoUrl`: The action does not say where to.
    SUBMIT_ERROR_NO_URL = 451
    # `form_actions::SubmitError::FileUnread`: A field is for a file, and the contents of the one it names are not to be had of
    # `Sender::read`.
    SUBMIT_ERROR_FILE_UNREAD = 452
    # `form_actions::SubmitError::Data`: The data cannot be written in the format that is asked for, there are more of them than
    # `MAX_FORM_DATA_BYTES`, or no password has opened the document that has them.
    SUBMIT_ERROR_DATA = 453
    # `form_actions::SubmitError::DocumentUnread`: The document goes along, and its bytes are not all to be had.
    SUBMIT_ERROR_DOCUMENT_UNREAD = 454
    # `form_actions::SubmitError::Save`: The document goes along, and may not be written.
    SUBMIT_ERROR_SAVE = 455
    # `form_actions::SubmitError::Flag`: What the flag at this position asks for (Table 237, counted from 1) is not to be told of
    # the document: 11, the markup annotations that the user made, where it has any and
    # `Sender::user` does not say who that is.
    SUBMIT_ERROR_FLAG = 456
    # `form_batch::ExportError::NotRepresentable`: What the field of this name has, or the name itself, has a character that XML has none
    # for: a control character other than a tab and the ends of a line. The other formats
    # have it.
    EXPORT_ERROR_NOT_REPRESENTABLE = 457
    # `form_batch::ExportError::TooLarge`: They are more than 2^28 bytes of text.
    EXPORT_ERROR_TOO_LARGE = 458
    # `form_batch::ImportError`: Why a text could not be read (`FormTable::from_csv`, `FormTable::from_json`,
    # `fields_from_json`, `import`).
    FORM_BATCH_IMPORT_ERROR = 459
    # `form_batch::JoinError::NoCopies`: There are none, and a document of nothing is no document.
    JOIN_ERROR_NO_COPIES = 460
    # `form_batch::JoinError::Refused`: One could not be put in.
    JOIN_ERROR_REFUSED = 461
    # `form_batch::JoinError::Unreadable`: One is no document once it is saved.
    JOIN_ERROR_UNREADABLE = 462
    # `form_data::FdfRejection::Field`: A field does not take its value, or there is no such field.
    FDF_REJECTION_FIELD = 463
    # `form_data::FdfRejection::Page`: A page of the file cannot be made as it has it.
    FDF_REJECTION_PAGE = 464
    # `form_data::FdfRejection::Scripts`: The scripts of the file cannot be added to those of the document.
    FDF_REJECTION_SCRIPTS = 465
    # `form_data::FdfRejection::Annotations`: The annotations of the file cannot be put beside those of the document, and why, as
    # `import_annotations` has it.
    FDF_REJECTION_ANNOTATIONS = 466
    # `form_data::FormDataError::NotFdf`: The bytes do not parse as a PDF-syntax file at all.
    FORM_DATA_ERROR_NOT_FDF = 467
    # `form_data::FormDataError::NoFdfDictionary`: The file parses, but its root has no `/FDF` dictionary (12.7.7.3.1).
    FORM_DATA_ERROR_NO_FDF_DICTIONARY = 468
    # `form_data::FormDataError::Encrypted`: The FDF is encrypted and does not open without its password
    # (`FdfFile::read_with_password`, `read_fdf_annotations_with_password`).
    FORM_DATA_ERROR_ENCRYPTED = 469
    # `form_data::FormDataError::WrongPassword`: The FDF is encrypted, and this is not its password.
    # `FdfData::read_with_password` says which damage to a file looks the same.
    FORM_DATA_ERROR_WRONG_PASSWORD = 470
    # `form_data::FormDataError::UnsupportedEncryption`: The FDF is encrypted, and not in a way that a password of it opens here: for the
    # holders of certificates, by a handler of its own, or by a revision of the encryption of
    # forms data that is not known (12.7.7.3.1 Table 244).
    FORM_DATA_ERROR_UNSUPPORTED_ENCRYPTION = 471
    # `form_data::FormDataError::Xml`: The XML is not well formed, or refused under the reader's bounds.
    FORM_DATA_ERROR_XML = 472
    # `form_data::FormDataError::NotXfdf`: Well-formed XML whose root is not `<xfdf>`.
    FORM_DATA_ERROR_NOT_XFDF = 473
    # `form_data::FormDataError::NotRepresentable`: A name or value XML 1.0 cannot carry — a control character other than
    # tab, line feed and carriage return — so no XFDF can hold it. The field
    # is named.
    FORM_DATA_ERROR_NOT_REPRESENTABLE = 474
    # `form_data::FormDataError::TooLarge`: Reading the file would hand back more than `MAX_FORM_DATA_BYTES` of
    # names, values and warnings. Refused whole, because part of a form's
    # data imports as a different form. So is what is said of annotations that
    # comes to more, in a file or in a document.
    FORM_DATA_ERROR_TOO_LARGE = 475
    # `form_data::FormDataError::Locked`: The document that annotations are taken out of, or put into, or whose
    # form is to be submitted, is encrypted and no password has opened it.
    FORM_DATA_ERROR_LOCKED = 476
    # `form_data::FormDataError::Unreadable`: Bytes of the document that annotations are taken out of, or put into, have
    # not arrived or cannot be read.
    FORM_DATA_ERROR_UNREADABLE = 477
    # `form_data::FormDataError::NoSuchRevision`: The document that annotations are taken out of has no revision of the
    # number that they are to be new since.
    FORM_DATA_ERROR_NO_SUCH_REVISION = 478
    # `layout_api::LayoutError::Style`: A `Style` declares what CSS has no such thing as: a property it does not have,
    # or a value that the property does not take.
    LAYOUT_ERROR_STYLE = 479
    # `layout_api::LayoutError::Html`: The cascade or the layout refused it at one of its caps.
    LAYOUT_ERROR_HTML = 480
    # `layout_api::LayoutError::Box`: The box it was to be laid out in is none that anything can be.
    LAYOUT_ERROR_BOX = 481
    # `layout_api::LayoutError::Table`: A table that is written as its rows come cannot be (`Layout::stream_table`).
    LAYOUT_ERROR_TABLE = 482
    # `layout_api::LayoutError::Sink`: What the document goes to as it is made took no more of it
    # (`DocumentBuilder::sink_error`).
    LAYOUT_ERROR_SINK = 483
    # `media::SoundError::External`: It is in a file of its own (`Sound::file`), which says itself how its samples are
    # written.
    SOUND_ERROR_EXTERNAL = 484
    # `media::SoundError::Internal`: It is in the document, and no other file has it.
    SOUND_ERROR_INTERNAL = 485
    # `media::SoundError::Compressed`: Its samples are compressed by something that no table has: its name.
    SOUND_ERROR_COMPRESSED = 486
    # `media::SoundError::Encoding`: Its samples are written in no way that a table has: its name.
    SOUND_ERROR_ENCODING = 487
    # `media::SoundError::Bits`: No sample has so many bits as it says that its samples have: from 1 to 32 are read.
    SOUND_ERROR_BITS = 488
    # `media::SoundError::Channels`: No sound has so many channels, or no WAVE file has.
    SOUND_ERROR_CHANNELS = 489
    # `media::SoundError::Rate`: It does not say how many samples there are to a second, or it says what no WAVE file does.
    SOUND_ERROR_RATE = 490
    # `media::SoundError::Unreadable`: Its stream does not decode.
    SOUND_ERROR_UNREADABLE = 491
    # `media::SoundError::TooLong`: The WAVE file would be longer than the longest stream that is decoded
    # (`limits::MAX_DECODED_STREAM`).
    SOUND_ERROR_TOO_LONG = 492
    # `media::SoundError::File`: The file it is in is not to be had.
    SOUND_ERROR_FILE = 493
    # `pagination::PaginationError::Token`: A token in one of the texts stands for nothing.
    PAGINATION_ERROR_TOKEN = 494
    # `pagination::PaginationError::NoNumber`: None of the texts of a Bates numbering has the token `{bates}`.
    PAGINATION_ERROR_NO_NUMBER = 495
    # `pagination::PaginationError::Style`: The style's size or its leading is none text can be set with, or a
    # document cannot embed one of its fonts.
    PAGINATION_ERROR_STYLE = 496
    # `pagination::PaginationError::Refused`: The document claims to be PDF/A, and what was to be drawn is not
    # allowed in one: what the builder refused.
    PAGINATION_ERROR_REFUSED = 497
    # `pagination::PaginationError::Unreadable`: The document as the editor has it could not be read.
    PAGINATION_ERROR_UNREADABLE = 498
    # `pagination::PaginationError::Page`: A page could not be drawn on.
    PAGINATION_ERROR_PAGE = 499
    # `pagination::TokenError`: A token that stands for nothing.
    TOKEN_ERROR = 500
    # `review::MigrateError::Compare`: The two versions cannot be compared.
    MIGRATE_ERROR_COMPARE = 501
    # `review::MigrateError::Unreadable`: The new version as the editor has it cannot be read, or something of either has not
    # arrived (`OpenError::SourceUnavailable`).
    MIGRATE_ERROR_UNREADABLE = 502
    # `review::SummaryError::NoComments`: The document has no comment, or none that is asked for.
    SUMMARY_ERROR_NO_COMMENTS = 503
    # `review::SummaryError::NoSuchPlace`: The document has no such place: it is past its last page.
    SUMMARY_ERROR_NO_SUCH_PLACE = 504
    # `review::SummaryError::NoRoom`: The margins, or the size of the pages or of the text, leave no room for a line of a
    # comment.
    SUMMARY_ERROR_NO_ROOM = 505
    # `review::SummaryError::Refused`: The document claims to be PDF/A, and what was to be drawn is not allowed in one:
    # what the builder refused.
    SUMMARY_ERROR_REFUSED = 506
    # `review::SummaryError::Unreadable`: The document as the editor has it could not be read.
    SUMMARY_ERROR_UNREADABLE = 507
    # `review::SummaryError::Labels`: The document's page labels could not be written.
    SUMMARY_ERROR_LABELS = 508
    # `rich_text::RichTextError::Empty`: There is nothing in it.
    RICH_TEXT_ERROR_EMPTY = 509
    # `rich_text::RichTextError::TooLarge`: Its elements or their styles are more than are read of one text.
    RICH_TEXT_ERROR_TOO_LARGE = 510
    # `toc::TocError::NoOutline`: The document has no outline, or one with no title in it.
    TOC_ERROR_NO_OUTLINE = 511
    # `toc::TocError::NoSuchPlace`: The document has no such place: it is past its last page.
    TOC_ERROR_NO_SUCH_PLACE = 512
    # `toc::TocError::NoRoom`: The margins, or the size of the pages or of the text, leave no room for
    # a line of an entry.
    TOC_ERROR_NO_ROOM = 513
    # `toc::TocError::Refused`: The document claims to be PDF/A, and what was to be drawn is not
    # allowed in one: what the builder refused.
    TOC_ERROR_REFUSED = 514
    # `toc::TocError::Unreadable`: The document as the editor has it could not be read.
    TOC_ERROR_UNREADABLE = 515
    # `toc::TocError::Labels`: The document's page labels could not be written.
    TOC_ERROR_LABELS = 516
    # `typeset::TextFontError::NotAFont`: No reader of this engine takes the bytes as a font program.
    TEXT_FONT_ERROR_NOT_A_FONT = 517
    # `typeset::TextFontError::NoSuchFace`: A collection has no face of the index asked for.
    TEXT_FONT_ERROR_NO_SUCH_FACE = 518
    # `typeset::TextFontError::Container`: A WOFF or WOFF 2.0 container that does not decode within its limit.
    TEXT_FONT_ERROR_CONTAINER = 519
    # `typeset::TextFontError::NotOpenType`: A bare CFF or a Type 1 program, which carries no `cmap` to find a
    # character's glyph in and no layout tables to shape a run by.
    TEXT_FONT_ERROR_NOT_OPEN_TYPE = 520
    # `typeset::TextFontError::NoOutlines`: A face with no `glyf`, `CFF ` or `CFF2` outlines, as one of bitmaps
    # alone: a document has no way to embed it.
    TEXT_FONT_ERROR_NO_OUTLINES = 521
    # `typeset::TextFontError::Instance`: The face does not have the instance asked for, or its variation
    # tables do not give one.
    TEXT_FONT_ERROR_INSTANCE = 522
    # `watermark::WatermarkError::Setting`: A setting is no number a watermark can be drawn with, or outside what
    # it may be: which one.
    WATERMARK_ERROR_SETTING = 523
    # `watermark::WatermarkError::Source`: There is nothing to draw: a text without a letter, a size nothing can be
    # set at, an image that is not what it says it is, or a record that no
    # longer has what it showed.
    WATERMARK_ERROR_SOURCE = 524
    # `watermark::WatermarkError::Refused`: The document claims to be PDF/A, and what was to be drawn is not
    # allowed in one: what the builder refuses.
    WATERMARK_ERROR_REFUSED = 525
    # `watermark::WatermarkError::Claim`: The document claims to keep to a standard that does not allow a
    # watermark by this `Carrier`, or on this `Occasion`.
    WATERMARK_ERROR_CLAIM = 526
    # `watermark::WatermarkError::Unreadable`: The document as the editor has it could not be read, or something of the artwork
    # has not arrived (`OpenError::SourceUnavailable`).
    WATERMARK_ERROR_UNREADABLE = 527
    # `watermark::WatermarkError::Page`: A page could not be drawn on.
    WATERMARK_ERROR_PAGE = 528
    # `write::InternaliseError::NotExternal`: The object is no stream whose bytes are in another file.
    INTERNALISE_ERROR_NOT_EXTERNAL = 529
    # `write::InternaliseError::Encrypted`: Its `/FFilter` has a `/Crypt` filter other than `/Identity` (7.4.10): the
    # file is ciphertext under one of the document's crypt filters, which what is
    # written here need not be.
    INTERNALISE_ERROR_ENCRYPTED = 530
    # `ArchivalRefusal::UnembeddedFont`: A font with no embedded program: the standard 14, or a named-encoding
    # font over one.
    ARCHIVAL_REFUSAL_UNEMBEDDED_FONT = 531
    # `ArchivalRefusal::Transparency`: Transparency in a part 1 document, which forbids it outright.
    ARCHIVAL_REFUSAL_TRANSPARENCY = 532
    # `ArchivalRefusal::DeviceColour`: A device colour space the destination profile does not admit.
    ARCHIVAL_REFUSAL_DEVICE_COLOUR = 533
    # `ArchivalRefusal::InfoEntry`: An `/Info` entry part 4 does not admit.
    ARCHIVAL_REFUSAL_INFO_ENTRY = 534
    # `ArchivalRefusal::LevelNotInPart`: A conformance level the part does not define.
    ARCHIVAL_REFUSAL_LEVEL_NOT_IN_PART = 535
    # `ArchivalRefusal::LevelMissing`: A part 1-to-3 profile with no conformance level.
    ARCHIVAL_REFUSAL_LEVEL_MISSING = 536
    # `ArchivalRefusal::UntaggedPage`: Level A with a page that tagged nothing.
    ARCHIVAL_REFUSAL_UNTAGGED_PAGE = 537
    # `ArchivalRefusal::LanguageMissing`: Level A with no natural language.
    ARCHIVAL_REFUSAL_LANGUAGE_MISSING = 538
    # `ArchivalRefusal::DestinationProfileMissing`: A profile with no destination profile bytes.
    ARCHIVAL_REFUSAL_DESTINATION_PROFILE_MISSING = 539
    # `ArchivalRefusal::OptionalContent`: Optional content in a part 1 document, which forbids it outright: the
    # catalog of such a file may not carry `/OCProperties`.
    ARCHIVAL_REFUSAL_OPTIONAL_CONTENT = 540
    # `ArchivalRefusal::LayerConfigurationName`: A way of showing the document's layers that is to have the name of
    # another (`DocumentBuilder::add_layer_configuration`), under parts 2
    # to 4: ISO 19005-2 6.9 requires each to have one that no other has.
    ARCHIVAL_REFUSAL_LAYER_CONFIGURATION_NAME = 541
    # `ArchivalRefusal::LayerOrder`: An order of the document's layers that leaves one of them out
    # (`DocumentBuilder::set_layer_order`), under parts 2 to 4: ISO
    # 19005-2 6.9 requires one that is there to name every layer.
    ARCHIVAL_REFUSAL_LAYER_ORDER = 542
    # `ArchivalRefusal::UndescribedColorant`: A `/DeviceN` naming a spot colour its `/Colorants` does not describe,
    # under parts 2 to 4: ISO 19005-2 6.2.4.4 requires an entry for every
    # spot colour a `/DeviceN` uses.
    ARCHIVAL_REFUSAL_UNDESCRIBED_COLORANT = 543
    # `ArchivalRefusal::InconsistentSeparation`: A `/Separation` for a colorant an earlier one already names, with a
    # different alternate or tint transform, under parts 2 to 4: ISO
    # 19005-2 6.2.4.4 requires every `/Separation` array of one name in a
    # file to agree on both.
    ARCHIVAL_REFUSAL_INCONSISTENT_SEPARATION = 544
    # `ArchivalRefusal::AssociatedFile`: An associated file (ISO 32000-2 14.13) under a part that admits no
    # embedded file this writer can vouch for. Part 1 forbids embedded files
    # outright; part 2, and part 4 without level F, require the embedded
    # file itself to conform (veraPDF's published rules 6.8-5 and 6.9-3),
    # which nothing here can check of a caller's bytes; and part 4 level F
    # requires an `/EmbeddedFiles` name tree (6.9-5) this writer does not
    # keep. Part 3 admits them, and they are written.
    ARCHIVAL_REFUSAL_ASSOCIATED_FILE = 545
    # `ArchivalRefusal::SampleDepth`: An image of more than eight bits a sample in a part 1 document: its
    # `/BitsPerComponent` may be 1, 2, 4 or 8 (ISO 19005-1 6.2.4), PDF 1.4
    # having no other.
    ARCHIVAL_REFUSAL_SAMPLE_DEPTH = 546
    # `ArchivalRefusal::ImageColour`: A JPEG 2000 image whose colours its own file alone can state, where the part
    # does not take the file: one that has to go in by its samples, which the file
    # says are luminance and colour differences (sYCC), say, and one of another
    # number of colours than one, three or four (ISO 19005-2 6.2.8.3).
    ARCHIVAL_REFUSAL_IMAGE_COLOUR = 547
    # `ImageFileRefusal::NoSuchImage`: There is no image at this position of `Page::images`'s list.
    IMAGE_FILE_REFUSAL_NO_SUCH_IMAGE = 548
    # `ImageFileRefusal::Undecoded`: The listing could not decode the image: `PageImage::refused`'s
    # reason.
    IMAGE_FILE_REFUSAL_UNDECODED = 549
    # `ImageFileRefusal::Fax`: A fax whose `/DecodeParms` a TIFF's directory cannot state: why.
    IMAGE_FILE_REFUSAL_FAX = 550
    # `ImageFileRefusal::Jbig2`: A JBIG2 stream and its globals that no file in Annex D's organisation
    # frames: why.
    IMAGE_FILE_REFUSAL_JBIG2 = 551
    # `ImageFileRefusal::Space`: An image no codec coded in a space a PNG cannot carry unconverted —
    # `DeviceCMYK`, `Lab`, an `ICCBased` space of neither one nor three
    # components, `Separation`, `DeviceN`, an `/Indexed` space over one of
    # them, or one the listing could not read: the family's name.
    IMAGE_FILE_REFUSAL_SPACE = 552
    # `ImageFileRefusal::Png`: An image no codec coded whose samples no PNG describes: the encoder's
    # reason, such as samples fewer than the geometry asks for, which the
    # listing keeps as the stream gave them.
    IMAGE_FILE_REFUSAL_PNG = 553
    # `IndexError::Unreadable`: It cannot be read, for the reason a document search names: no
    # password has opened it, or its encryption is a handler this build does
    # not implement.
    INDEX_ERROR_UNREADABLE = 554
    # `IndexError::TooManyWords`: It holds more than `MAX_DOCUMENT_WORDS` words.
    INDEX_ERROR_TOO_MANY_WORDS = 555
    # `PatternError`: Why a pattern is refused, and where.
    PATTERN_ERROR = 556
    # `QueryError::NotOneWord`: A string the query holds folds to no word or to more than one: the
    # string as the query gives it.
    QUERY_ERROR_NOT_ONE_WORD = 557
    # `QueryError::OverCap`: A number the query states is past its cap: a `Near`'s `within` past
    # `MAX_PROXIMITY`, or a `Fuzzy` term's distance past
    # `MAX_EDIT_DISTANCE`.
    QUERY_ERROR_OVER_CAP = 558
    # `QueryError::Empty`: An `And`, an `Or` or a `Phrase` holds nothing.
    QUERY_ERROR_EMPTY = 559
    # `RenderPartError::NoSuchXObject`: The page's `/Resources` have no `/XObject` of this name.
    RENDER_PART_ERROR_NO_SUCH_X_OBJECT = 560
    # `RenderPartError::NotAForm`: The XObject is not a form: an image, a PostScript XObject, or a stream
    # with no `/Subtype` (8.8, Table 87).
    RENDER_PART_ERROR_NOT_A_FORM = 561
    # `RenderPartError::UnreadableForm`: A form whose stream could not be read.
    RENDER_PART_ERROR_UNREADABLE_FORM = 562
    # `RenderPartError::NoSuchAnnotation`: There is no entry at this index of `/Annots`.
    RENDER_PART_ERROR_NO_SUCH_ANNOTATION = 563
    # `RenderPartError::AnnotationNotDrawn`: The annotation exists and has nothing to draw.
    RENDER_PART_ERROR_ANNOTATION_NOT_DRAWN = 564
    # `SinkRefusal::Update`: `WriteMode::Incremental`: an update follows the file it is of.
    SINK_REFUSAL_UPDATE = 565
    # `SinkRefusal::Linearized`: `WriteOptions::linearize`: the first page, and where every other one is, stand
    # before the rest of the file.
    SINK_REFUSAL_LINEARIZED = 566
    # `SinkRefusal::ObjectStreams`: `WriteOptions::object_streams`: every object that is no stream would be held until
    # the last is there to pack it with.
    SINK_REFUSAL_OBJECT_STREAMS = 567
    # `SinkRefusal::GarbageCollection`: `WriteOptions::garbage_collect`: the last object may refer to the first.
    SINK_REFUSAL_GARBAGE_COLLECTION = 568
    # `SinkRefusal::Deduplication`: `WriteOptions::deduplicate_streams`: what refers to a stream is written before one
    # like it comes.
    SINK_REFUSAL_DEDUPLICATION = 569
    # `SinkRefusal::Roles`: `WriteOptions::roles`: what refers to a stream says what it is for.
    SINK_REFUSAL_ROLES = 570
    # `SinkRefusal::Brotli`: `StreamCoding::Brotli`: a file with a stream of it says so in its header, which is
    # written before any stream is coded.
    SINK_REFUSAL_BROTLI = 571
    # `SinkRefusal::UndoneFilters`: `WriteOptions::undo_filters`: what is built has the filters it is given.
    SINK_REFUSAL_UNDONE_FILTERS = 572
    # `SinkRefusal::VerbatimMetadata`: `WriteOptions::verbatim_metadata`: what is built came from no file.
    SINK_REFUSAL_VERBATIM_METADATA = 573
    # `SinkRefusal::Streamed`: Another sink has the document already
    # (`crate::DocumentBuilder::stream_to`).
    SINK_REFUSAL_STREAMED = 574
    # `barcode::BarcodeError::Character`: A character its field cannot hold there, `position` characters in.
    BARCODE_ERROR_CHARACTER = 575
    # `barcode::BarcodeError::Length`: A field of a length it does not take.
    BARCODE_ERROR_LENGTH = 576
    # `barcode::BarcodeError::TooLong`: A field that comes to more bars than the format has for it.
    BARCODE_ERROR_TOO_LONG = 577
    # `barcode::BarcodeError::Code`: Words the error-correction code refused.
    BARCODE_ERROR_CODE = 578
    # `redact::FlattenError::NoSuchPage`: A page was asked for that the document does not have.
    FLATTEN_ERROR_NO_SUCH_PAGE = 579
    # `redact::FlattenError::NoResolution`: The resolution is no number above zero.
    FLATTEN_ERROR_NO_RESOLUTION = 580
    # `redact::FlattenError::Unreadable`: The document as it is edited does not open, or something of the pages, or of what the
    # document says of them, has not arrived (`OpenError::SourceUnavailable`).
    FLATTEN_ERROR_UNREADABLE = 581
    # `subset::ExtendError::NoProgram`: The object is no font dictionary whose descriptor — its descendant's,
    # for a composite font — embeds a program.
    EXTEND_ERROR_NO_PROGRAM = 582
    # `subset::ExtendError::Unreadable`: The program's stream does not decode.
    EXTEND_ERROR_UNREADABLE = 583
    # `subset::ExtendError::Refused`: `tinker_pdf_font::extend_subset` refused, by name: most often the
    # face is not the one the subset was cut from.
    EXTEND_ERROR_REFUSED = 584
    # `OpenError::Gzip`: The bytes are a gzip file (RFC 1952) that does not read, or that wraps more
    # than one open takes out of it. What a whole one wraps is opened as any other
    # bytes are, and refused by that one's error.
    OPEN_ERROR_GZIP = 585
    # `ArchivalRefusal::Encrypted`: A save that is to encrypt the file, which no part has
    # (`tinker_pdf::write::save_archival`). The builder encrypts nothing.
    ARCHIVAL_REFUSAL_ENCRYPTED = 586
    # `ArchivalRefusal::LaterVersion`: A document that is there already and says that it is of a later version of PDF
    # than a file of the part may be of: of 2.0, under parts 1 to 3. What the version
    # brought is in it still, and saying an earlier one would not take it out.
    ARCHIVAL_REFUSAL_LATER_VERSION = 587
    # `ArchivalRefusal::UnreadableMetadata`: A document that is there already, whose metadata cannot be read, so that what it
    # says cannot be kept beside what the file says under the profile.
    ARCHIVAL_REFUSAL_UNREADABLE_METADATA = 588
    # `write::NotArchival`: Why `save_archival` wrote no file: every reason there is, those of the standard's each with
    # its clause.
    NOT_ARCHIVAL = 589
    # `ArchiveRefusal::NotAMail`: Bytes opened as a mail that are none: what they begin with is no field of a
    # message's header (RFC 5322 2.2), a name and a colon.
    ARCHIVE_REFUSAL_NOT_A_MAIL = 590
    # `FileKeyError::NotEncrypted`: The document is not encrypted, so there is nothing to open.
    FILE_KEY_ERROR_NOT_ENCRYPTED = 591
    # `FileKeyError::UnsupportedAlgorithm`: `/V` names no algorithm that ISO 32000 describes, so there is no saying
    # what the key is for.
    FILE_KEY_ERROR_UNSUPPORTED_ALGORITHM = 592
    # `FileKeyError::WrongLength`: The key is not as long as the document's.
    FILE_KEY_ERROR_WRONG_LENGTH = 593
    # `FileKeyError::WrongKey`: It is not the document's file key: `/U`, or from revision 5 on
    # `/Perms`, does not decrypt under it to what every document has there.
    FILE_KEY_ERROR_WRONG_KEY = 594
    # `LegacyPasswordError::User`: The user password has one.
    LEGACY_PASSWORD_ERROR_USER = 595
    # `LegacyPasswordError::Owner`: The owner password has one.
    LEGACY_PASSWORD_ERROR_OWNER = 596
    # `SinkRefusal::LegacyEncryption`: `WriteOptions::legacy_encryption`: before revision 6 the key is made of the file's
    # identifier too, and that of every object.
    SINK_REFUSAL_LEGACY_ENCRYPTION = 597
    # `mobi::MobiError::Truncated`: The bytes end inside the header of a database or its list of records.
    MOBI_ERROR_TRUNCATED = 598
    # `mobi::MobiError::RecordOutOfPlace`: A record, by its number, that begins before the one in front of it ends, inside
    # the list of the records, or past the end of the file.
    MOBI_ERROR_RECORD_OUT_OF_PLACE = 599
    # `mobi::MobiError::NotABook`: The database is none of a book's: its type and its creator are neither
    # `BOOK` and `MOBI` nor those of a PalmDOC, `TEXt` and `REAd` or `TlDc`.
    MOBI_ERROR_NOT_A_BOOK = 600
    # `mobi::MobiError::NoSuchRecord`: There is no such record in the database, or, asked for one of the text, none in
    # that.
    MOBI_ERROR_NO_SUCH_RECORD = 601
    # `mobi::MobiError::HeaderCut`: The first record ends inside a header that is in it, or the header says that it
    # is shorter than what says so.
    MOBI_ERROR_HEADER_CUT = 602
    # `mobi::MobiError::TooFewRecords`: The first record says that there are more records of text than there are records.
    MOBI_ERROR_TOO_FEW_RECORDS = 603
    # `mobi::MobiError::UnknownCompression`: The text is compressed in a way that none of the format's numbers, which this is,
    # stands for.
    MOBI_ERROR_UNKNOWN_COMPRESSION = 604
    # `mobi::MobiError::HuffmanCompressed`: The text is compressed by *HUFF/CDIC*, which is not read here.
    MOBI_ERROR_HUFFMAN_COMPRESSED = 605
    # `mobi::MobiError::Encrypted`: The text is encrypted, by the scheme of this number.
    MOBI_ERROR_ENCRYPTED = 606
    # `mobi::MobiError::UnknownEncoding`: The header names an encoding, by this number, that is neither windows-1252
    # (1252) nor UTF-8 (65001).
    MOBI_ERROR_UNKNOWN_ENCODING = 607
    # `mobi::MobiError::MetadataMalformed`: The header says that it has records of metadata and they do not stand behind it,
    # or one of them is not in them whole.
    MOBI_ERROR_METADATA_MALFORMED = 608
    # `mobi::MobiError::TitleOutOfPlace`: The name of the book is not inside the first record.
    MOBI_ERROR_TITLE_OUT_OF_PLACE = 609
    # `mobi::MobiError::TrailerMalformed`: What stands behind the text in one of its records, by its number, is longer than
    # the record is.
    MOBI_ERROR_TRAILER_MALFORMED = 610
    # `mobi::MobiError::TextMalformed`: A compressed record of the text, by its number, ends inside a pair or a run of
    # literals, or copies from before its beginning.
    MOBI_ERROR_TEXT_MALFORMED = 611
    # `ofd::OfdError::Archive`: The bytes are no archive that opens, for this reason.
    OFD_ERROR_ARCHIVE = 612
    # `ofd::OfdError::NotAnOfd`: The archive has no `OFD.xml` at its root (6.2).
    OFD_ERROR_NOT_AN_OFD = 613
    # `ofd::OfdError::NoSuchFile`: The package has no file of this path.
    OFD_ERROR_NO_SUCH_FILE = 614
    # `ofd::OfdError::Unreadable`: The file of this path does not come out of the archive: it is encrypted, or
    # compressed by another method than Deflate, the only one the draft has (6.1), or
    # damaged, or past what one archive may inflate to in all, in which a file counts each
    # time that it is read.
    OFD_ERROR_UNREADABLE = 615
    # `ofd::OfdError::Malformed`: The file of this path is no well-formed XML, or more of it than is read.
    OFD_ERROR_MALFORMED = 616
    # `ofd::OfdError::WrongRoot`: The root of a file is not the element of the draft's that it has to be.
    OFD_ERROR_WRONG_ROOT = 617
    # `OpenError::SecurityHandler`: What `OpenOptions::security_handler` answered for the document cannot
    # be used, and which way: a fault of the host's, not of the file's.
    OPEN_ERROR_SECURITY_HANDLER = 618
    # `wrapper::WrapError::CoverEncrypted`: The cover is encrypted itself, and would open to nobody the wrapper is
    # for.
    WRAP_ERROR_COVER_ENCRYPTED = 619
    # `wrapper::WrapError::NotEncrypted`: What was to be carried is not an encrypted PDF: it does not open as one,
    # or it opens to anybody.
    WRAP_ERROR_NOT_ENCRYPTED = 620
    # `wrapper::WrapError::Name`: `/Subtype` or `/Version` cannot be a name: it is empty, or has a NUL.
    WRAP_ERROR_NAME = 621
    # `wrapper::WrapError::File`: The file could not be attached.
    WRAP_ERROR_FILE = 622
    # `wrapper::WrapError::Portfolio`: The document's collection could not be written.
    WRAP_ERROR_PORTFOLIO = 623
    # `HandlerFault::KeyLength`: The key is of a length that its cipher does not take.
    HANDLER_FAULT_KEY_LENGTH = 624
    # `HandlerFault::PrivateCipher`: The cipher is `EncryptionCipher::Private`, which is no cipher a key can
    # be given for: the host has it, and decrypts by `Unlocked::PerObject`.
    HANDLER_FAULT_PRIVATE_CIPHER = 625
    # `print_marks::PrintMarksError::Setting`: A setting, which this names, is no number a mark can be drawn by.
    PRINT_MARKS_ERROR_SETTING = 626
    # `print_marks::PrintMarksError::Token`: A token in the information stands for nothing.
    PRINT_MARKS_ERROR_TOKEN = 627
    # `print_marks::PrintMarksError::Style`: The size of the information's style or its leading is none text can be set
    # with, or a document cannot embed one of its fonts.
    PRINT_MARKS_ERROR_STYLE = 628
    # `print_marks::PrintMarksError::Refused`: The document claims to be PDF/A, and a mark is not allowed in one: colour bars
    # where nothing says what its inks look like.
    PRINT_MARKS_ERROR_REFUSED = 629
    # `print_marks::PrintMarksError::Unreadable`: The document as the editor has it could not be read.
    PRINT_MARKS_ERROR_UNREADABLE = 630
    # `print_marks::PrintMarksError::Page`: A page could not be changed.
    PRINT_MARKS_ERROR_PAGE = 631
    # `PwgError::Type`: The standard has no such type of samples (Table 12).
    PWG_ERROR_TYPE = 632
    # `PwgError::Picture`: The page has no pixels, or fewer than it says, or lines longer than a
    # header can say.
    PWG_ERROR_PICTURE = 633
    # `PwgError::Samples`: The page's samples aren't of the type its header has, and aren't made
    # into it: a bitmap of eight bits for one of sixteen, a destination's
    # values for a space they aren't values of, plates of other colorants.
    PWG_ERROR_SAMPLES = 634
    # `PwgError::Resolution`: A resolution of nothing.
    PWG_ERROR_RESOLUTION = 635
    # `PwgError::PageSize`: The size that is stated, in points or by a media name, isn't the
    # bitmap's at its resolution, which is `bitmap`.
    PWG_ERROR_PAGE_SIZE = 636
    # `PwgError::LeadingEdge`: The edge that is stated isn't the one the bitmap's rows lie along.
    PWG_ERROR_LEADING_EDGE = 637
    # `PwgError::ImageBox`: The image box that is stated has nothing in it, or isn't inside the
    # bitmap.
    PWG_ERROR_IMAGE_BOX = 638
    # `PwgError::AlternatePrimary`: A colour to print in place of black, for a page of several colours.
    PWG_ERROR_ALTERNATE_PRIMARY = 639
    # `PwgError::Text`: A text longer than 63 characters, or with one that isn't ASCII's or is
    # NUL: which field.
    PWG_ERROR_TEXT = 640
    # `PwgError::MediaPosition`: A tray or a roll of a number the standard has no value for.
    PWG_ERROR_MEDIA_POSITION = 641
    # `PwgError::VendorData`: More vendor data than a header has room for: how many octets.
    PWG_ERROR_VENDOR_DATA = 642
    # `PwgError::Pages`: The stream has another number of pages than its headers say.
    PWG_ERROR_PAGES = 643
    # `signature::ClearSignatureError::NoSuchField`: The document has no field of this name.
    CLEAR_SIGNATURE_ERROR_NO_SUCH_FIELD = 644
    # `signature::ClearSignatureError::NotASignatureField`: The field of this name is no signature field.
    CLEAR_SIGNATURE_ERROR_NOT_A_SIGNATURE_FIELD = 645
    # `signature::ClearSignatureError::NotSigned`: The signature field of this name has no signature.
    CLEAR_SIGNATURE_ERROR_NOT_SIGNED = 646
    # `signature::ClearSignatureError::IsCertification`: The signature is the document's certification (12.8.2.2), at this level: `clear` does
    # not take that away, and `clear_certification` does.
    CLEAR_SIGNATURE_ERROR_IS_CERTIFICATION = 647
    # `signature::ClearSignatureError::IsNoCertification`: The signature in the field of this name certifies nothing, so `clear_certification`
    # leaves it to `clear`.
    CLEAR_SIGNATURE_ERROR_IS_NO_CERTIFICATION = 648
    # `signature::ClearSignatureError::Certified`: Another signature certifies the document and permits no change (12.8.2.2).
    CLEAR_SIGNATURE_ERROR_CERTIFIED = 649
    # `signature::ClearSignatureError::Locked`: Another signature locks the field (12.8.2.4), or has a lock that is not read whole
    # since the document's signatures say too much (`super::CoverageDefect::Unread`).
    CLEAR_SIGNATURE_ERROR_LOCKED = 650
    # `form_actions::ActionError::NoCatalog`: The document has no catalog to say it in.
    ACTION_ERROR_NO_CATALOG = 651
    # `form_actions::ActionError::NoSuchPage`: It has no page at this place.
    ACTION_ERROR_NO_SUCH_PAGE = 652
    # `form_actions::ActionError::NoSuchField`: It has no field of this name.
    ACTION_ERROR_NO_SUCH_FIELD = 653
    # `form_actions::ActionError::NotThere`: The object is no annotation, or one of a type that has no action of the kind.
    ACTION_ERROR_NOT_THERE = 654
    # `form_actions::ActionError::LinkToNothing`: The link would do nothing (12.5.6.5): one that is to do nothing is taken out.
    ACTION_ERROR_LINK_TO_NOTHING = 655
    # `form_actions::ActionError::OfAField`: An annotation has no action for this: it is done to a field.
    ACTION_ERROR_OF_A_FIELD = 656
    # `form_actions::ActionError::NotAScript`: What is done to the document, and what a field is formatted, changed, validated and
    # calculated by, can be a script alone (Tables 196 and 197), and this is the type of an
    # action that is none.
    ACTION_ERROR_NOT_A_SCRIPT = 657
    # `form_actions::ActionError::Unwritable`: An action says less than its type asks for, or what no reader would find.
    ACTION_ERROR_UNWRITABLE = 658
    # `form_actions::ActionError::Scripts`: The scripts of the document cannot be written again as a tree (7.9.6): there would be more
    # than are read, or not all that there are can be, and those would be lost.
    ACTION_ERROR_SCRIPTS = 659
    # `json_form::JsonFormError::Unreadable`: It cannot be read: its strings and its streams would be said to be what they are not.
    JSON_FORM_ERROR_UNREADABLE = 660
    # `json_form::JsonFormError::TooLarge`: It would have more than `MAX_JSON_MULTIPLE` bytes for each byte of the file.
    JSON_FORM_ERROR_TOO_LARGE = 661
    # `xmp::XmpError::NoNamespace`: The name is in no namespace (6.2).
    XMP_ERROR_NO_NAMESPACE = 662
    # `xmp::XmpError::BadName`: The name is none that XML has: it is empty, or has a character such as a space or a
    # colon that no name has.
    XMP_ERROR_BAD_NAME = 663
    # `xmp::XmpError::ReservedName`: The name is one of RDF's or of XML's own, of which XMP has `rdf:type` and no other
    # (6.2). The language of a value is `XmpValue::language`.
    XMP_ERROR_RESERVED_NAME = 664
    # `xmp::XmpError::Repeated`: Two fields of a structure, or two qualifiers of a value, have one name.
    XMP_ERROR_REPEATED = 665
    # `xmp::XmpError::BadCharacter`: A text has a character that XML does not have, not by a reference either: a control
    # character but for the tab and the two that end a line, or U+FFFE or U+FFFF.
    XMP_ERROR_BAD_CHARACTER = 666
    # `xmp::XmpError::BadLanguage`: The language of a value is no language tag.
    XMP_ERROR_BAD_LANGUAGE = 667
    # `xmp::XmpError::TooDeep`: The values stand deeper in one another than are read of a packet, of which there are
    # sixty at the most.
    XMP_ERROR_TOO_DEEP = 668
    # `AssociateError::Version`: The document declares this version. Associated files came with 2.0, and before it with
    # PDF/A-3, which a document says that it is in its metadata.
    ASSOCIATE_ERROR_VERSION = 669
    # `AssociateError::NoSuchHolder`: The document has no such page, no structure tree, or no such object; or the object is none
    # that has files.
    ASSOCIATE_ERROR_NO_SUCH_HOLDER = 670
    # `AssociateError::Unwritable`: `NewAssociatedFile::is_writable` refuses the file.
    ASSOCIATE_ERROR_UNWRITABLE = 671
    # `AssociateError::TooMany`: The holder would have more files than are read of one.
    ASSOCIATE_ERROR_TOO_MANY = 672
    # `AssociateError::NoSuchFile`: The holder has no file at this place.
    ASSOCIATE_ERROR_NO_SUCH_FILE = 673
    # `AccessibleHtmlError::NotTagged`: It has no structure tree: nothing says what its text is, so there is nothing to
    # write. `Document::export` infers what it can of such a document.
    ACCESSIBLE_HTML_ERROR_NOT_TAGGED = 674
    # `structure_edit::StructureEditError::NoStructure`: The document has no structure tree, or one whose root is no object of its own, which no
    # element could name (14.7.2).
    STRUCTURE_EDIT_ERROR_NO_STRUCTURE = 675
    # `structure_edit::StructureEditError::NotInTree`: This is no element of the tree: it is nothing of the kind, or what it says that it is
    # in does not have it, which `crate::structure::repair` mends.
    STRUCTURE_EDIT_ERROR_NOT_IN_TREE = 676
    # `structure_edit::StructureEditError::Cycle`: The element would be in itself.
    STRUCTURE_EDIT_ERROR_CYCLE = 677
    # `structure_edit::StructureEditError::TooDeep`: Elements would be deeper in one another than are read.
    STRUCTURE_EDIT_ERROR_TOO_DEEP = 678
    # `structure_edit::StructureEditError::TooMany`: An element would have more kids than are read of one, or has more in it than is read.
    STRUCTURE_EDIT_ERROR_TOO_MANY = 679
    # `structure_edit::StructureEditError::NoNamespace`: The document has no namespace of this URI.
    STRUCTURE_EDIT_ERROR_NO_NAMESPACE = 680
    # `structure_edit::StructureEditError::NoRole`: Nothing says what an element of this type is: it is none that the standard has, and the
    # document maps it to none.
    STRUCTURE_EDIT_ERROR_NO_ROLE = 681
    # `structure_edit::StructureEditError::NotAdmitted`: The tree would have an element where its type does not belong, or without one that it
    # belongs with: what `crate::Document::validate_pdfua` would find.
    STRUCTURE_EDIT_ERROR_NOT_ADMITTED = 682
    # `structure_edit::StructureEditError::ContentNotAdmitted`: Content would be in the root of the tree, or in an element of this standard type, which
    # has elements in it and nothing else.
    STRUCTURE_EDIT_ERROR_CONTENT_NOT_ADMITTED = 683
    # `structure_edit::StructureEditError::HasContent`: Something in the element is content.
    STRUCTURE_EDIT_ERROR_HAS_CONTENT = 684
    # `OutputError::UnknownFormat`: No format is called so (`OutputFormat::all`).
    OUTPUT_ERROR_UNKNOWN_FORMAT = 685
    # `OutputError::NoSuchPage`: The document has no such page.
    OUTPUT_ERROR_NO_SUCH_PAGE = 686
    # `OutputError::NotAPicture`: The page is no picture that the format has.
    OUTPUT_ERROR_NOT_A_PICTURE = 687
    # `OutputError::PageAgain`: The page was written before, and each page of the file is told from the others by
    # its number in the document.
    OUTPUT_ERROR_PAGE_AGAIN = 688
    # `OutputError::NoPages`: No page was written, and a file of the format has one.
    OUTPUT_ERROR_NO_PAGES = 689
    # `OutputError::NotTheWhole`: The format is of a whole document, and other pages were written than all that there
    # are, in their order.
    OUTPUT_ERROR_NOT_THE_WHOLE = 690
    # `OutputError::AccessibleHtml`: The document has no semantic HTML.
    OUTPUT_ERROR_ACCESSIBLE_HTML = 691
    # `OutputError::NotArchival`: The document is not the PDF/A that was asked for.
    OUTPUT_ERROR_NOT_ARCHIVAL = 692
    # `OutputError::Pwg`: A stream of PWG Raster has no such page.
    OUTPUT_ERROR_PWG = 693
    # `OutputError::Resolutions`: A page is drawn in square pixels, and `OutputOptions::pwg` says that they are not.
    OUTPUT_ERROR_RESOLUTIONS = 694
    # `OpenError::Limit`: One of `OpenOptions::limits` is past the most that it may be: which one, what was
    # asked and what may be. Nothing was read.
    OPEN_ERROR_LIMIT = 695
    # `OpenError::NotInThisBuild`: The bytes are of a format that this build was made without what opens it:
    # a build with this part of the engine opens them, or says what is wrong with
    # them.
    OPEN_ERROR_NOT_IN_THIS_BUILD = 696
    # </projected statuses>
  end

  # The C declarations, one per line, as the header spells them with enums as
  # `int` and handles as `void *`.
  module Native
    extend Fiddle::Importer

    def self.library_path
      return ENV['TINKER_PDF_LIB'] if ENV['TINKER_PDF_LIB']

      name = case RbConfig::CONFIG['host_os']
             when /darwin/ then 'libtinker_pdf_ffi.dylib'
             when /mswin|mingw/ then 'tinker_pdf_ffi.dll'
             else 'libtinker_pdf_ffi.so'
             end
      File.expand_path("../../../target/release/#{name}", __dir__)
    end

    dlload library_path

    extern 'const char *tpdf_last_error_message(void)'
    extern 'const char *tpdf_version(void)'
    extern 'void tpdf_string_free(char *text)'
    extern 'void tpdf_host_let_go(void *ctx)'
    extern 'int tpdf_document_open(const uint8_t *bytes, size_t len, void **out)'
    extern 'void tpdf_document_free(void *doc)'
    extern 'uint32_t tpdf_document_page_count(const void *doc)'
    extern 'int tpdf_page_text(const void *doc, uint32_t index, char **out)'
    extern 'int tpdf_document_set_fonts(void *doc, const uint8_t *regular, size_t regular_len, ' \
           'const uint8_t *bold, size_t bold_len, const uint8_t *italic, size_t italic_len, ' \
           'const uint8_t *bold_italic, size_t bold_italic_len)'
    extern 'int tpdf_document_use_system_fonts(void *doc, const void *roots, const size_t *root_lens, ' \
           'size_t root_count)'
    extern 'int tpdf_page_render(const void *doc, uint32_t index, double scale, int format, void **out)'
    extern 'uint32_t tpdf_bitmap_width(const void *bitmap)'
    extern 'uint32_t tpdf_bitmap_height(const void *bitmap)'
    extern 'size_t tpdf_bitmap_stride(const void *bitmap)'
    extern 'const uint8_t *tpdf_bitmap_data(const void *bitmap, size_t *out_len)'
    extern 'void tpdf_bitmap_free(void *bitmap)'
    extern 'int tpdf_document_validate(const void *doc, void **out)'
    extern 'uint32_t tpdf_defects_count(const void *defects)'
    extern 'int tpdf_defect_rule(const void *defects, uint32_t index, char **out)'
    extern 'void tpdf_defects_free(void *defects)'

    extern 'int tpdf_write_options_init(void *out)'
    extern 'int tpdf_document_editor(const void *doc, void **out)'
    extern 'void tpdf_editor_free(void *editor)'
    extern 'int tpdf_editor_fill_field(void *editor, const char *name, const char *value, void **out_report)'
    extern 'int tpdf_editor_set_checkbox(void *editor, const char *name, int on)'
    extern 'int tpdf_editor_select_radio(void *editor, const char *name, const char *option)'
    extern 'int tpdf_editor_save(const void *editor, const void *options, void **out)'
    extern 'const uint8_t *tpdf_buffer_data(const void *buffer, size_t *out_len)'
    extern 'void tpdf_buffer_free(void *buffer)'
    extern 'uint32_t tpdf_fill_report_count(const void *report)'
    extern 'int tpdf_fill_report_message(const void *report, uint32_t index, char **out)'
    extern 'int tpdf_fill_report_widget(const void *report, uint32_t index, uint32_t *out_number, uint16_t *out_generation)'
    extern 'void tpdf_fill_report_free(void *report)'

    extern 'int tpdf_builder_new(void **out)'
    extern 'void tpdf_builder_free(void *builder)'
    extern 'int tpdf_builder_add_base_font(void *builder, const uint8_t *resource, size_t resource_len, ' \
           'const uint8_t *base_font, size_t base_font_len)'
    extern 'int tpdf_builder_add_image(void *builder, const uint8_t *resource, size_t resource_len, const void *image)'
    extern 'int tpdf_builder_set_info(void *builder, const uint8_t *key, size_t key_len, const char *value)'
    extern 'int tpdf_builder_begin_page(void *builder, double width, double height, void **out)'
    extern 'int tpdf_builder_push_page(void *builder, void *page)'
    extern 'int tpdf_builder_set_outline(void *builder, void *entries, size_t count)'
    extern 'int tpdf_builder_finish(void *builder, void **out)'
    extern 'void tpdf_page_builder_free(void *page)'
    extern 'int tpdf_page_builder_text(void *page, const uint8_t *font, size_t font_len, double size, ' \
           'double x, double y, const char *text)'
    extern 'int tpdf_page_builder_fill_rect(void *page, double x, double y, double w, double h, double grey)'
    extern 'int tpdf_page_builder_image(void *page, const uint8_t *resource, size_t resource_len, ' \
           'double x, double y, double w, double h)'
    extern 'int tpdf_page_builder_link(void *page, double x0, double y0, double x1, double y1, const void *target)'
    extern 'int tpdf_outline_entry_new(const char *title, void **out)'
    extern 'int tpdf_outline_entry_set_target(void *entry, const void *target)'
    extern 'int tpdf_outline_entry_set_open(void *entry, int open)'
    extern 'int tpdf_outline_entry_add_child(void *parent, void *child)'
    extern 'void tpdf_outline_entry_free(void *entry)'

    extern 'int tpdf_editor_set_page_labels(void *editor, const void *ranges, size_t count)'
    extern 'int tpdf_editor_attach_file(void *editor, const void *file, uint32_t *out_object, uint16_t *out_generation)'
    extern 'int tpdf_editor_set_outline(void *editor, void *entries, size_t count)'
    extern 'int tpdf_editor_set_info(void *editor, int key, const char *value, int *out_sync)'
    extern 'int tpdf_editor_set_info_date(void *editor, int key, const void *date, int *out_sync)'
    extern 'int tpdf_editor_set_trapped(void *editor, int trapped, int *out_sync)'
    extern 'int tpdf_editor_set_xmp_metadata(void *editor, const uint8_t *data, size_t len, int *out_sync)'
    extern 'int tpdf_editor_set_page_boundary(void *editor, uint32_t index, int boundary, ' \
           'double x0, double y0, double x1, double y1)'
    extern 'int tpdf_page_boundary(const void *doc, uint32_t index, int boundary, ' \
           'double *x0, double *y0, double *x1, double *y1)'
    extern 'int tpdf_editor_sanitise(void *editor, const void *what, void **out)'
    extern 'uint32_t tpdf_sanitise_report_count(const void *report, int list)'
    extern 'int tpdf_sanitise_report_entry(const void *report, int list, uint32_t index, int *out_what, ' \
           'int *out_has_object, uint32_t *out_object, uint16_t *out_generation)'
    extern 'int tpdf_sanitise_report_action(const void *report, int list, uint32_t index, void **out_data, size_t *out_len)'
    extern 'uint32_t tpdf_sanitise_report_path_count(const void *report, uint32_t index)'
    extern 'int tpdf_sanitise_report_path_step(const void *report, uint32_t index, uint32_t step, int *out_is_index, ' \
           'uint64_t *out_position, void **out_key_data, size_t *out_key_len)'
    extern 'void tpdf_sanitise_report_free(void *report)'

    extern 'int tpdf_document_info(const void *doc, int key, char **out)'
    extern 'int tpdf_document_trapped(const void *doc, int *out)'
    extern 'int tpdf_document_pdf_version(const void *doc, char **out)'
    extern 'int tpdf_document_page_labels(const void *doc, void **out)'
    extern 'uint32_t tpdf_page_labels_count(const void *labels)'
    extern 'int tpdf_page_label_text(const void *labels, uint32_t index, char **out)'
    extern 'void tpdf_page_labels_free(void *labels)'
    extern 'int tpdf_document_xmp_metadata(const void *doc, void **out)'
    extern 'int tpdf_document_outline(const void *doc, void **out)'
    extern 'uint32_t tpdf_outline_count(const void *outline)'
    extern 'int tpdf_outline_item(const void *outline, uint32_t index, uint32_t *out_depth, int *out_open)'
    extern 'int tpdf_outline_title(const void *outline, uint32_t index, char **out)'
    extern 'int tpdf_outline_destination(const void *outline, uint32_t index, void *out)'
    extern 'int tpdf_outline_destination_bytes(const void *outline, uint32_t index, void **out_data, size_t *out_len)'
    extern 'void tpdf_outline_free(void *outline)'
    extern 'int tpdf_page_links(const void *doc, uint32_t index, void **out)'
    extern 'uint32_t tpdf_links_count(const void *links)'
    extern 'int tpdf_link_rect(const void *links, uint32_t index, double *x0, double *y0, double *x1, double *y1)'
    extern 'int tpdf_link_reference(const void *links, uint32_t index, int *out_present, ' \
           'uint32_t *out_object, uint16_t *out_generation)'
    extern 'int tpdf_link_action(const void *links, uint32_t index, int *out_kind, void *out_destination)'
    extern 'int tpdf_link_action_bytes(const void *links, uint32_t index, void **out_data, size_t *out_len)'
    extern 'int tpdf_link_destination_bytes(const void *links, uint32_t index, void **out_data, size_t *out_len)'
    extern 'void tpdf_links_free(void *links)'
    extern 'int tpdf_document_attachments(const void *doc, void **out)'
    extern 'uint32_t tpdf_attachments_count(const void *attachments)'
    extern 'int tpdf_attachment_name(const void *attachments, uint32_t index, char **out)'
    extern 'int tpdf_attachment_filename(const void *attachments, uint32_t index, char **out)'
    extern 'int tpdf_attachment_description(const void *attachments, uint32_t index, char **out)'
    extern 'int tpdf_attachment_size(const void *attachments, uint32_t index, int *out_present, int64_t *out_size)'
    extern 'int tpdf_attachment_data(const void *attachments, uint32_t index, void **out)'
    extern 'void tpdf_attachments_free(void *attachments)'
    extern 'int tpdf_document_warnings(const void *doc, void **out)'
    extern 'uint32_t tpdf_warnings_count(const void *warnings)'
    extern 'int tpdf_warning_location(const void *warnings, uint32_t index, uint64_t *out_offset, ' \
           'int *out_has_object, uint32_t *out_object, uint16_t *out_generation)'
    extern 'int tpdf_warning_kind(const void *warnings, uint32_t index, char **out)'
    extern 'int tpdf_warning_message(const void *warnings, uint32_t index, char **out)'
    extern 'void tpdf_warnings_free(void *warnings)'

    extern 'int tpdf_document_signatures(const void *doc, void **out)'
    extern 'uint32_t tpdf_signatures_count(const void *signatures)'
    extern 'void tpdf_signatures_free(void *signatures)'
    extern 'int tpdf_signature_field_name(const void *signatures, uint32_t index, char **out)'
    extern 'int tpdf_signature_sub_filter(const void *signatures, uint32_t index, char **out)'
    extern 'int tpdf_signature_reason(const void *signatures, uint32_t index, char **out)'
    extern 'int tpdf_signature_location(const void *signatures, uint32_t index, char **out)'
    extern 'int tpdf_signature_name(const void *signatures, uint32_t index, char **out)'
    extern 'int tpdf_signature_coverage(const void *signatures, uint32_t index, int *out)'
    extern 'int tpdf_signature_covers_whole_file(const void *signatures, uint32_t index)'
    extern 'int tpdf_signature_is_usage_rights(const void *signatures, uint32_t index)'
    extern 'uint32_t tpdf_signature_certification_level(const void *signatures, uint32_t index)'
    extern 'uint32_t tpdf_signature_span_count(const void *signatures, uint32_t index)'
    extern 'int tpdf_signature_span(const void *signatures, uint32_t index, uint32_t span, ' \
           'uint64_t *out_start, uint64_t *out_length)'
    extern 'void *tpdf_trust_anchors_new(void)'
    extern 'int tpdf_trust_anchors_add(void *anchors, const uint8_t *der, size_t len)'
    extern 'uint32_t tpdf_trust_anchors_count(const void *anchors)'
    extern 'void tpdf_trust_anchors_free(void *anchors)'
    extern 'int tpdf_document_verify_signatures(const void *doc, const void *anchors, int judge_validity, ' \
           'int64_t at, void **out)'
    extern 'uint32_t tpdf_verdicts_count(const void *verdicts)'
    extern 'void tpdf_verdicts_free(void *verdicts)'
    extern 'int tpdf_verdict_cms_state(const void *verdicts, uint32_t index, int *out)'
    extern 'int tpdf_verdict_document_digest(const void *verdicts, uint32_t index, int *out)'
    extern 'int tpdf_verdict_signature_check(const void *verdicts, uint32_t index, int *out)'
    extern 'int tpdf_verdict_chain(const void *verdicts, uint32_t index, int *out)'
    extern 'int tpdf_verdict_signer_subject(const void *verdicts, uint32_t index, char **out)'
    extern 'int tpdf_verdict_signer_issuer(const void *verdicts, uint32_t index, char **out)'
    extern 'int tpdf_verdict_signer_validity(const void *verdicts, uint32_t index, int64_t *out_not_before, ' \
           'int64_t *out_not_after)'
    extern 'uint32_t tpdf_verdict_weakness_count(const void *verdicts, uint32_t index)'
    extern 'int tpdf_verdict_weakness(const void *verdicts, uint32_t index, uint32_t weakness, int *out)'

    extern 'int tpdf_document_is_streamed(const void *doc)'
    extern 'int tpdf_document_answers_as_buffered(const void *doc)'
    extern 'int tpdf_document_is_encrypted(const void *doc)'
    extern 'int tpdf_document_authenticate(void *doc, const char *password, int *out_level)'
    extern 'int tpdf_document_may_print(const void *doc)'
    extern 'int tpdf_page_size(const void *doc, uint32_t index, double *out_width, double *out_height)'
    extern 'int tpdf_defect_message(const void *defects, uint32_t index, char **out)'
    extern 'int tpdf_editor_is_dirty(const void *editor)'
    extern 'uint32_t tpdf_editor_page_count(const void *editor)'
    extern 'int tpdf_editor_delete_page(void *editor, uint32_t index)'
    extern 'int tpdf_editor_move_page(void *editor, uint32_t from, uint32_t to)'
    extern 'int tpdf_editor_rotate_page(void *editor, uint32_t index, int64_t degrees)'
    extern 'int tpdf_editor_insert_page(void *editor, uint32_t index, double width, double height)'
    extern 'int tpdf_editor_set_crop_box(void *editor, uint32_t index, double x0, double y0, double x1, double y1)'
    extern 'int tpdf_editor_append_content(void *editor, uint32_t page, const uint8_t *operators, size_t len)'
    extern 'uint32_t tpdf_editor_field_count(const void *editor)'
    extern 'int tpdf_editor_field_name(const void *editor, uint32_t index, char **out)'
    extern 'int tpdf_editor_field_value(const void *editor, uint32_t index, char **out)'
    extern 'int tpdf_editor_checkpoint(const void *editor, void **out)'
    extern 'int tpdf_editor_restore(void *editor, const void *checkpoint)'
    extern 'void tpdf_checkpoint_free(void *checkpoint)'
    extern 'size_t tpdf_buffer_len(const void *buffer)'
    extern 'int tpdf_fill_report_defect(const void *report, uint32_t index, int *out)'
    extern 'int tpdf_destination_init_fit(void *out)'
    extern 'int tpdf_builder_add_embedded_font(void *builder, const uint8_t *resource, size_t resource_len, ' \
           'const uint8_t *base_font, size_t base_font_len, const uint8_t *program, size_t program_len)'
    extern 'int tpdf_builder_set_subset_fonts(void *builder, int subset)'
    extern 'int tpdf_editor_recalculate(void *editor, uint32_t policy, void **out_report)'
    extern 'void tpdf_recalculation_free(void *report)'
    extern 'uint32_t tpdf_recalculation_changed_count(const void *report)'
    extern 'int tpdf_recalculation_changed_name(const void *report, uint32_t index, char **out)'
    extern 'int tpdf_recalculation_changed_value(const void *report, uint32_t index, char **out)'
    extern 'uint32_t tpdf_recalculation_skipped_count(const void *report)'
    extern 'uint32_t tpdf_recalculation_cascades_cut_count(const void *report)'
    extern 'int tpdf_recalculation_cascades_cut_name(const void *report, uint32_t index, char **out)'
    extern 'uint32_t tpdf_recalculation_refused_count(const void *report)'
    extern 'int tpdf_recalculation_refused_name(const void *report, uint32_t index, char **out)'
    extern 'int tpdf_editor_formatted_value(const void *editor, const char *name, uint32_t policy, char **out)'
    extern 'int tpdf_editor_keystroke(const void *editor, const char *name, const char *change, int64_t sel_start, ' \
           'int64_t sel_end, int will_commit, uint32_t policy, int *out_accepted, char **out_change)'
    extern 'int tpdf_editor_validate(const void *editor, const char *name, const char *value, uint32_t policy, ' \
           'int *out_accepted, char **out_value)'
    extern 'int tpdf_page_builder_set_fill_rgb(void *page, double r, double g, double b)'
    extern 'int tpdf_page_builder_set_stroke_rgb(void *page, double r, double g, double b)'
    extern 'int tpdf_page_builder_set_crop_box(void *page, double x0, double y0, double x1, double y1)'
    extern 'int tpdf_page_builder_raw(void *page, const uint8_t *operators, size_t len)'

    extern 'int tpdf_editor_add_text_field(void *editor, const char *name, uint32_t page, double x0, double y0, ' \
           'double x1, double y1, const char *value, int has_max_len, uint32_t max_len, int64_t flags, ' \
           'double font_size, uint32_t *out_object, uint16_t *out_generation)'
    extern 'int tpdf_editor_add_checkbox(void *editor, const char *name, uint32_t page, double x0, double y0, ' \
           'double x1, double y1, const char *export_value, int checked, int64_t flags, double font_size, ' \
           'uint32_t *out_object, uint16_t *out_generation)'
    extern 'int tpdf_editor_add_radio_group(void *editor, const char *name, const void *buttons, size_t count, ' \
           'const char *selected, int64_t flags, double font_size, uint32_t *out_object, uint16_t *out_generation)'
    extern 'int tpdf_editor_add_choice_field(void *editor, const char *name, uint32_t page, double x0, double y0, ' \
           'double x1, double y1, const void *options, size_t option_count, int combo, int editable, ' \
           'const char *value, int64_t flags, double font_size, uint32_t *out_object, uint16_t *out_generation)'
    extern 'int tpdf_document_form_data(const void *doc, void **out)'
    extern 'int tpdf_form_data_read_fdf(const uint8_t *bytes, size_t len, void **out)'
    extern 'int tpdf_form_data_read_xfdf(const uint8_t *bytes, size_t len, void **out)'
    extern 'int tpdf_form_data_new(void **out)'
    extern 'int tpdf_form_data_add_field(void *handle, const char *name, int kind, const void *values, size_t count)'
    extern 'int tpdf_form_data_set_source(void *handle, const char *source)'
    extern 'int tpdf_form_data_to_fdf(const void *handle, void **out)'
    extern 'int tpdf_form_data_to_xfdf(const void *handle, void **out)'
    extern 'uint32_t tpdf_form_data_count(const void *handle)'
    extern 'int tpdf_form_data_field_name(const void *handle, uint32_t index, char **out)'
    extern 'int tpdf_form_data_field_value_kind(const void *handle, uint32_t index, int *out)'
    extern 'uint32_t tpdf_form_data_field_value_count(const void *handle, uint32_t index)'
    extern 'int tpdf_form_data_field_value(const void *handle, uint32_t index, uint32_t string, char **out)'
    extern 'int tpdf_form_data_source(const void *handle, char **out)'
    extern 'uint32_t tpdf_form_data_warning_count(const void *handle)'
    extern 'int tpdf_form_data_warning(const void *handle, uint32_t index, int *out_kind, char **out_what, ' \
           'char **out_field)'
    extern 'void tpdf_form_data_free(void *handle)'
    extern 'int tpdf_editor_apply_form_data(void *editor, const void *handle, void **out_report)'

    extern 'int tpdf_builder_new_with_version(uint32_t major, uint32_t minor, void **out)'
    extern 'int tpdf_builder_clear_image_resources(void *builder)'
    extern 'int tpdf_builder_add_named_font(void *builder, const uint8_t *resource, size_t resource_len, ' \
           'const uint8_t *base_font, size_t base_font_len, uint32_t first_code, const void *names, ' \
           'size_t name_count, const uint16_t *widths, size_t width_count)'
    extern 'int tpdf_ext_gstate_init(void *out)'
    extern 'int tpdf_builder_add_ext_gstate(void *builder, const uint8_t *resource, size_t resource_len, ' \
           'const void *state)'
    extern 'int tpdf_builder_add_form(void *builder, const uint8_t *resource, size_t resource_len, double x0, ' \
           'double y0, double x1, double y1, const double *matrix, const void *group, const uint8_t *content, ' \
           'size_t content_len)'
    extern 'int tpdf_builder_add_tiling_pattern(void *builder, const uint8_t *resource, size_t resource_len, ' \
           'double x0, double y0, double x1, double y1, double x_step, double y_step, const double *matrix, ' \
           'int tiling_type, const uint8_t *content, size_t content_len)'
    extern 'int tpdf_page_builder_set_bleed_box(void *page, double x0, double y0, double x1, double y1)'
    extern 'int tpdf_page_builder_encoded_text(void *page, const uint8_t *font, size_t font_len, double size, ' \
           'double x, double y, double character_spacing, double word_spacing, const uint8_t *codes, ' \
           'size_t codes_len, const char *characters)'
    extern 'int tpdf_page_builder_set_ext_gstate(void *page, const uint8_t *resource, size_t resource_len)'
    extern 'int tpdf_page_builder_form(void *page, const uint8_t *resource, size_t resource_len)'
    extern 'int tpdf_page_builder_set_fill_pattern(void *page, const uint8_t *resource, size_t resource_len)'
    extern 'int tpdf_page_builder_set_stroke_pattern(void *page, const uint8_t *resource, size_t resource_len)'

    extern 'int tpdf_tag_new(const uint8_t *kind, size_t kind_len, void **out)'
    extern 'int tpdf_tag_set_text(void *tag, int which, const char *text)'
    extern 'int tpdf_tag_set_id(void *tag, const uint8_t *id, size_t id_len)'
    extern 'int tpdf_tag_set_key(void *tag, uint64_t key, uint64_t order)'
    extern 'int tpdf_tag_keep_empty(void *tag)'
    extern 'void tpdf_tag_free(void *tag)'
    extern 'int tpdf_page_builder_open_tag(void *page, const void *tag)'
    extern 'int tpdf_page_builder_close_tag(void *page)'
    extern 'int tpdf_builder_set_language(void *builder, const char *language)'
    extern 'int tpdf_builder_map_role(void *builder, const uint8_t *custom, size_t custom_len, ' \
           'const uint8_t *standard, size_t standard_len)'

    extern 'int tpdf_page_command_stream(const void *doc, uint32_t index, void **out)'
    extern 'int tpdf_command_stream_parse(const uint8_t *bytes, size_t len, void **out)'
    extern 'int tpdf_command_budgets_default(void *out)'
    extern 'int tpdf_command_stream_parse_with(const uint8_t *bytes, size_t len, const void *budgets, void **out)'
    extern 'uint32_t tpdf_command_stream_count(const void *stream)'
    extern 'int tpdf_command_stream_next(void *stream, void *out)'
    extern 'int tpdf_command_stream_rewind(void *stream)'
    extern 'int tpdf_command_stream_record(const void *stream, uint32_t index, void *out)'
    extern 'int tpdf_command_stream_field(const void *stream, uint32_t index, uint32_t field, void *out)'
    extern 'int tpdf_command_stream_outline(const void *stream, uint32_t index, void *out)'
    extern 'int tpdf_command_stream_image(const void *stream, uint32_t index, void *out)'
    extern 'int tpdf_command_stream_to_bytes(const void *stream, void **out)'
    extern 'int tpdf_command_stream_version(const void *stream, uint16_t *major, uint16_t *minor)'
    extern 'uint16_t tpdf_command_stream_major()'
    extern 'uint16_t tpdf_command_stream_minor()'
    extern 'int tpdf_command_stream_page_index(const void *stream, uint32_t *out)'
    extern 'int tpdf_command_stream_size(const void *stream, double *width, double *height)'
    extern 'int tpdf_command_stream_usage(const void *stream, int *has_usage, int *usage)'
    extern 'int tpdf_command_stream_pixel_size(const void *stream, double scale, uint32_t *width, uint32_t *height)'
    extern 'int tpdf_command_stream_render(const void *stream, double scale, int format, void **out)'
    extern 'void tpdf_command_stream_free(void *stream)'
    extern 'int tpdf_command_encoder_new(void **out)'
    extern 'int tpdf_command_encoder_push(void *encoder, int kind, const void *fields, size_t count)'
    extern 'int tpdf_command_encoder_finish(const void *encoder, void **out)'
    extern 'void tpdf_command_encoder_free(void *encoder)'
  end

  # The TPDF_SCRIPT_* policy bits and TPDF_ENTROPY_LEN, transcribed.
  module Script
    CALCULATE = 1
    FORMAT = 1 << 1
    KEYSTROKE = 1 << 2
    VALIDATE = 1 << 3
    DOCUMENT = 1 << 4
    CATALOG = 1 << 5
    DEFAULT = CALCULATE | FORMAT
  end

  ENTROPY_LEN = 48

  # Byte-level helpers. Nothing here decides anything; it moves bytes.
  module Raw
    module_function

    def slot(size = 8)
      Fiddle::Pointer.malloc(size, Fiddle::RUBY_FREE)
    end

    def u16(pointer) = pointer[0, 2].unpack1('S')
    def u32(pointer) = pointer[0, 4].unpack1('L')
    def i32(pointer) = pointer[0, 4].unpack1('l')
    def u64(pointer) = pointer[0, 8].unpack1('Q')
    def i64(pointer) = pointer[0, 8].unpack1('q')
    def f64(pointer) = pointer[0, 8].unpack1('d')

    # Runs a call and raises Error on a non-Ok status, with the engine's own
    # message, read on the same thread before anything else can replace it.
    def check(status)
      return if status.zero?

      pointer = Native.tpdf_last_error_message
      message = pointer.null? ? "tinker-pdf error #{status}" : pointer.to_s.force_encoding(Encoding::UTF_8)
      raise Error.new(status, message, Values.last_error)
    end

    # A NUL-terminated UTF-8 copy for a `const char *`.
    def cstr(text)
      "#{text.encode(Encoding::UTF_8)}\0".b
    end

    # An engine-allocated string, copied and freed; nil for null.
    def take_string(slot)
      pointer = slot.ptr
      return nil if pointer.null?

      text = pointer.to_s.force_encoding(Encoding::UTF_8)
      Native.tpdf_string_free(pointer)
      text
    end

    # The same of a text whose length was written beside it: a null byte may
    # stand inside it.
    def take_text(slot, length_slot)
      pointer = slot.ptr
      return nil if pointer.null?

      text = pointer[0, u64(length_slot)].force_encoding(Encoding::UTF_8)
      Native.tpdf_string_free(pointer)
      text
    end

    # Bytes the engine lends, copied; nil for null.
    def borrowed(data_slot, length_slot)
      pointer = data_slot.ptr
      return nil if pointer.null?

      pointer[0, u64(length_slot)]
    end

    # A TpdfBuffer, copied and freed; nil for a null buffer.
    def take_buffer(buffer)
      return nil if buffer.null?

      length = slot
      data = Native.tpdf_buffer_data(buffer, length)
      bytes = data.null? ? ''.b : data[0, Native.tpdf_buffer_len(buffer)]
      Native.tpdf_buffer_free(buffer)
      bytes
    end

    # An out-pointer call: the handle the engine wrote.
    def handle
      out = slot
      check(yield(out))
      out.ptr
    end

    # A string the engine wrote, or nil for "the document does not say".
    def text
      out = slot
      check(yield(out))
      take_string(out)
    end

    # The address of a String's bytes for a struct field. The caller keeps the
    # String alive for the length of the call.
    def address(bytes)
      bytes.nil? ? 0 : Fiddle::Pointer[bytes].to_i
    end

    # A NaN-for-null number, the C ABI's spelling of `null` in a view.
    def nan_for(value)
      value.nil? ? Float::NAN : value.to_f
    end

    def nullable(value)
      value.nan? ? nil : value
    end
  end

  # The pixel formats, transcribed from TpdfPixelFormat.
  module PixelFormat
    GRAY8 = 0
    GRAY_A8 = 1
    RGB8 = 2
    RGBA8 = 3
  end

  # The destination kinds, transcribed from TpdfDestKind (12.3.2.2).
  module DestKind
    XYZ = 0
    FIT = 1
    FIT_H = 2
    FIT_V = 3
    FIT_R = 4
    FIT_B = 5
    FIT_BH = 6
    FIT_BV = 7
  end

  # The remaining enums, transcribed from the header in its order. Each is
  # the C numbering, which the C crate pins, and nothing else.
  module AuthLevel
    NONE = 0
    USER = 1
    OWNER = 2
  end

  module Coverage
    WHOLE_FILE = 0
    REVISION = 1
    SUSPICIOUS = 2
  end

  module CmsState
    READ = 0
    ABSENT = 1
    UNREADABLE = 2
  end

  module DocumentDigest
    MATCHES = 0
    DIFFERS = 1
    NOT_CHECKED = 2
  end

  module SignatureCheck
    VERIFIED = 0
    FAILED = 1
    NOT_CHECKED = 2
  end

  module Chain
    ANCHORED_TO = 0
    SELF_SIGNED = 1
    INCOMPLETE = 2
    BROKEN = 3
    NO_ANCHORS = 4
    NO_SIGNER_CERTIFICATE = 5
    NOT_CHECKED = 6
  end

  module Weakness
    SHA1_DIGEST = 0
    SHA1_SIGNATURE = 1
    SHORT_RSA_KEY = 2
    COVERS_ONLY_A_REVISION = 3
    COVERAGE_SUSPICIOUS = 4
    OUTSIDE_VALIDITY = 5
    SHORT_DSA_KEY = 6
  end

  module WidgetDefect
    RECT_MISSING = 0
  end

  module LabelStyle
    DECIMAL = 0
    ROMAN_UPPER = 1
    ROMAN_LOWER = 2
    LETTERS_UPPER = 3
    LETTERS_LOWER = 4
    NONE = 5
  end

  module InfoKey
    TITLE = 0
    AUTHOR = 1
    SUBJECT = 2
    KEYWORDS = 3
    CREATOR = 4
    PRODUCER = 5
    CREATION_DATE = 6
    MODIFICATION_DATE = 7
  end

  module MetadataSync
    ALONE = 0
    OTHER_HALF_UNCHANGED = 1
  end

  module Trapped
    ABSENT = 0
    TRUE = 1
    FALSE = 2
    UNKNOWN = 3
  end

  module PageBoundary
    MEDIA_BOX = 0
    CROP_BOX = 1
    BLEED_BOX = 2
    TRIM_BOX = 3
    ART_BOX = 4
  end

  module Removal
    JAVA_SCRIPT = 0
    DOCUMENT_JAVA_SCRIPT = 1
    CALCULATION_ORDER = 2
    XFA_FORM = 3
    ACTION = 4
    EMBEDDED_FILE_TREE = 5
    EMBEDDED_FILE = 6
    INFO = 7
    METADATA = 8
  end

  module DestinationKind
    ABSENT = 0
    EXPLICIT = 1
    NAMED = 2
    URI = 3
  end

  module ActionKind
    ABSENT = 0
    GO_TO = 1
    GO_TO_R = 2
    URI = 3
    NAMED = 4
    LAUNCH = 5
    OTHER = 6
  end

  # A view; a nil number is the file's null, "retain the current value".
  View = Struct.new(:kind, :left, :bottom, :right, :top, :zoom, keyword_init: true) do
    def pack
      [kind, Raw.nan_for(left), Raw.nan_for(bottom), Raw.nan_for(right), Raw.nan_for(top), Raw.nan_for(zoom)]
    end

    # The engine's own `/Fit` view, from tpdf_destination_init_fit.
    # TpdfDestination: kind i32 @0, then five doubles from @8; 48 bytes.
    def self.fit
      raw = Raw.slot(48)
      Raw.check(Native.tpdf_destination_init_fit(raw))
      kind, *numbers = raw[0, 48].unpack('lx4d5')
      new(kind: kind, left: Raw.nullable(numbers[0]), bottom: Raw.nullable(numbers[1]),
          right: Raw.nullable(numbers[2]), top: Raw.nullable(numbers[3]), zoom: Raw.nullable(numbers[4]))
    end
  end

  # How to encrypt on save. entropy is exactly ENTROPY_LEN caller-supplied
  # bytes; there is no default, because the engine has no opinion about
  # where randomness comes from.
  Encryption = Struct.new(:user_password, :owner_password, :permissions, :entropy, keyword_init: true)

  # How to save, field for field TpdfWriteOptions. Start from
  # TinkerPdf.write_options, the engine's defaults, and change what you mean.
  WriteOptions = Struct.new(:mode, :linearize, :version_major, :version_minor, :object_streams, :compress,
                            :garbage_collect, :encryption, keyword_init: true) do
    # TpdfWriteOptions: mode @0, linearize @4, version_major @8,
    # version_minor @12, object_streams @16, compress @20,
    # garbage_collect @24, encryption pointer @32; 40 bytes. TpdfEncryption:
    # user_password @0, owner_password @8, permissions @16, entropy @24,
    # entropy_len @32; 40 bytes. Every String packed is kept alive in the
    # block's frame for the length of the call.
    def with_raw
      kept = []
      if encryption
        kept = [encryption.user_password && Raw.cstr(encryption.user_password),
                encryption.owner_password && Raw.cstr(encryption.owner_password), encryption.entropy&.b]
        kept << [Raw.address(kept[0]), Raw.address(kept[1]), encryption.permissions || 0, Raw.address(kept[2]),
                 kept[2]&.bytesize || 0].pack('QQlx4QQ')
      end
      raw = [mode, flag(linearize), version_major, version_minor, flag(object_streams), flag(compress),
             flag(garbage_collect), encryption ? Raw.address(kept.last) : 0].pack('llLLlllx4Q')
      yield raw
    end

    private

    def flag(value) = value ? 1 : 0
  end

  def self.write_options
    raw = Raw.slot(40)
    Raw.check(Native.tpdf_write_options_init(raw))
    mode, linearize, major, minor, object_streams, compress, garbage_collect = raw[0, 28].unpack('llLLlll')
    WriteOptions.new(mode: mode, linearize: !linearize.zero?, version_major: major, version_minor: minor,
                     object_streams: !object_streams.zero?, compress: !compress.zero?,
                     garbage_collect: !garbage_collect.zero?, encryption: nil)
  end

  # Where a link or outline entry goes: a page with a view, or a URI.
  Target = Struct.new(:page, :view, :uri, keyword_init: true) do
    # TpdfTarget: kind i32 @0, page_index u32 @4, view @8 (kind i32, pad,
    # five doubles), uri pointer @56; 64 bytes.
    def with_raw
      uri_bytes = uri && Raw.cstr(uri)
      raw = [uri ? 1 : 0, page || 0, *(view || View.fit).pack, Raw.address(uri_bytes)]
            .pack('lLlx4d5Q')
      yield raw
    end
  end

  # A rendered page.
  class Bitmap
    attr_reader :pointer

    def initialize(pointer)
      @pointer = pointer
    end

    def width = Native.tpdf_bitmap_width(@pointer)
    def height = Native.tpdf_bitmap_height(@pointer)
    def stride = Native.tpdf_bitmap_stride(@pointer)

    # A copy of the pixels.
    def pixels
      length = Raw.slot
      data = Native.tpdf_bitmap_data(@pointer, length)
      data.null? ? ''.b : data[0, Raw.u64(length)]
    end

    def close
      Native.tpdf_bitmap_free(@pointer) unless @pointer.nil?
      @pointer = nil
    end
  end

  OutlineItem = Struct.new(:depth, :open, :title, :destination, keyword_init: true)
  Destination = Struct.new(:kind, :page_index, :page_ref, :view, :bytes, keyword_init: true)
  Link = Struct.new(:rect, :reference, :action, :destination, :action_bytes, keyword_init: true)
  Warning = Struct.new(:offset, :object, :kind, :message, keyword_init: true)
  SkippedWidget = Struct.new(:object, :generation, :defect, :message, keyword_init: true)
  Defect = Struct.new(:rule, :message, keyword_init: true)
  Recalculation = Struct.new(:changed, :skipped, :cascades_cut, :refused, keyword_init: true)
  Signature = Struct.new(:field_name, :sub_filter, :reason, :location, :name, :coverage,
                         :covers_whole_file, :usage_rights, :certification_level, :spans, keyword_init: true)
  Verdict = Struct.new(:cms, :document_digest, :signature, :chain, :signer_subject, :signer_issuer,
                       :signer_validity, :weaknesses, keyword_init: true)
  RemovedEntry = Struct.new(:holder, :path, :what, :action, keyword_init: true)
  DeletedObject = Struct.new(:object, :what, :action, keyword_init: true)
  SanitiseReport = Struct.new(:removed, :deleted, keyword_init: true)

  # TpdfDestinationRead: kind @0, has_page_index @4, page_index @8,
  # has_page_ref @12, page_object @16, page_generation @20, view @24; 72 bytes.
  def self.destination(raw, bytes)
    kind, has_index, index, has_ref, object, generation, view_kind, *numbers = raw.unpack('llLlLSx2lx4d5')
    return nil if kind.zero?

    Destination.new(
      kind: kind,
      page_index: has_index.zero? ? nil : index,
      page_ref: has_ref.zero? ? nil : [object, generation],
      view: View.new(kind: view_kind, left: Raw.nullable(numbers[0]), bottom: Raw.nullable(numbers[1]),
                     right: Raw.nullable(numbers[2]), top: Raw.nullable(numbers[3]),
                     zoom: Raw.nullable(numbers[4])),
      bytes: bytes
    )
  end

  # An open PDF.
  class Document
    attr_reader :pointer

    def self.open(bytes)
      new(Raw.handle { |out| Native.tpdf_document_open(bytes, bytes.bytesize, out) })
    end

    def initialize(pointer)
      @pointer = pointer
    end

    def close
      Native.tpdf_document_free(@pointer) unless @pointer.nil?
      @pointer = nil
    end

    def page_count = Native.tpdf_document_page_count(@pointer)

    def page_text(index)
      Raw.text { |out| Native.tpdf_page_text(@pointer, index, out) }
    end

    def set_fonts(regular)
      Raw.check(Native.tpdf_document_set_fonts(@pointer, regular, regular.bytesize, nil, 0, nil, 0, nil, 0))
    end

    # The system-font provider over roots, font directories or font files,
    # or, given none, over the running system's font directories. Each root
    # crosses as its UTF-8 bytes and their length, two parallel arrays.
    def use_system_fonts(*roots)
      kept = roots.map { |root| root.encode(Encoding::UTF_8).b }
      Raw.check(Native.tpdf_document_use_system_fonts(@pointer, kept.map { |root| Raw.address(root) }.pack('Q*'),
                                                      kept.map(&:bytesize).pack('Q*'), kept.size))
    end

    def render(index, scale: 1.0, format: PixelFormat::RGB8)
      Bitmap.new(Raw.handle { |out| Native.tpdf_page_render(@pointer, index, scale, format, out) })
    end

    # The strict structural validator's defects, each a rule and the
    # engine's sentence about it; empty is clean.
    def validate
      defects = Raw.handle { |out| Native.tpdf_document_validate(@pointer, out) }
      (0...Native.tpdf_defects_count(defects)).map do |i|
        Defect.new(rule: Raw.text { |out| Native.tpdf_defect_rule(defects, i, out) },
                   message: Raw.text { |out| Native.tpdf_defect_message(defects, i, out) })
      end
    ensure
      Native.tpdf_defects_free(defects) if defects
    end

    def streamed? = !Native.tpdf_document_is_streamed(@pointer).zero?
    # Whether the document answers as an open of its bytes would: always, for
    # a document this binding opens, since it opens bytes and nothing else.
    def answers_as_buffered? = !Native.tpdf_document_answers_as_buffered(@pointer).zero?
    def encrypted? = !Native.tpdf_document_is_encrypted(@pointer).zero?
    def may_print? = !Native.tpdf_document_may_print(@pointer).zero?

    # Tries a password; the AuthLevel it reached. A wrong one raises with
    # WRONG_PASSWORD, and an unencrypted document with NOT_ENCRYPTED.
    def authenticate(password)
      out = Raw.slot(4)
      Raw.check(Native.tpdf_document_authenticate(@pointer, Raw.cstr(password), out))
      Raw.i32(out)
    end

    # [width, height] in points.
    def page_size(index)
      width, height = Raw.slot, Raw.slot
      Raw.check(Native.tpdf_page_size(@pointer, index, width, height))
      [Raw.f64(width), Raw.f64(height)]
    end

    def editor
      Editor.new(Raw.handle { |out| Native.tpdf_document_editor(@pointer, out) })
    end

    # One /Info text entry; nil when absent, "" when empty.
    def info(key)
      Raw.text { |out| Native.tpdf_document_info(@pointer, key, out) }
    end

    def trapped
      out = Raw.slot(4)
      Raw.check(Native.tpdf_document_trapped(@pointer, out))
      Raw.i32(out)
    end

    def pdf_version
      Raw.text { |out| Native.tpdf_document_pdf_version(@pointer, out) }
    end

    # Every page's label, in page order, read with one walk; [] when the
    # document has none.
    def page_labels
      handle = Raw.handle { |out| Native.tpdf_document_page_labels(@pointer, out) }
      (0...Native.tpdf_page_labels_count(handle)).map do |i|
        Raw.text { |out| Native.tpdf_page_label_text(handle, i, out) }
      end
    ensure
      Native.tpdf_page_labels_free(handle) if handle
    end

    def xmp_metadata
      out = Raw.slot
      Raw.check(Native.tpdf_document_xmp_metadata(@pointer, out))
      Raw.take_buffer(out.ptr)
    end

    # The outline flattened to reading order, each item with its depth.
    def outline
      handle = Raw.handle { |out| Native.tpdf_document_outline(@pointer, out) }
      (0...Native.tpdf_outline_count(handle)).map do |i|
        depth = Raw.slot(4)
        open = Raw.slot(4)
        Raw.check(Native.tpdf_outline_item(handle, i, depth, open))
        title = Raw.text { |out| Native.tpdf_outline_title(handle, i, out) }
        raw = Raw.slot(72)
        Raw.check(Native.tpdf_outline_destination(handle, i, raw))
        data = Raw.slot
        length = Raw.slot
        Raw.check(Native.tpdf_outline_destination_bytes(handle, i, data, length))
        OutlineItem.new(depth: Raw.u32(depth), open: !Raw.i32(open).zero?, title: title,
                        destination: TinkerPdf.destination(raw[0, 72], Raw.borrowed(data, length)))
      end
    ensure
      Native.tpdf_outline_free(handle) if handle
    end

    def links(page)
      handle = Raw.handle { |out| Native.tpdf_page_links(@pointer, page, out) }
      (0...Native.tpdf_links_count(handle)).map do |i|
        x0, y0, x1, y1 = Array.new(4) { Raw.slot }
        Raw.check(Native.tpdf_link_rect(handle, i, x0, y0, x1, y1))
        present, object, generation = Raw.slot(4), Raw.slot(4), Raw.slot(2)
        Raw.check(Native.tpdf_link_reference(handle, i, present, object, generation))
        kind = Raw.slot(4)
        raw = Raw.slot(72)
        Raw.check(Native.tpdf_link_action(handle, i, kind, raw))
        action_data, action_length, dest_data, dest_length = Array.new(4) { Raw.slot }
        Raw.check(Native.tpdf_link_action_bytes(handle, i, action_data, action_length))
        Raw.check(Native.tpdf_link_destination_bytes(handle, i, dest_data, dest_length))
        Link.new(rect: [x0, y0, x1, y1].map { |p| Raw.f64(p) },
                 reference: Raw.i32(present).zero? ? nil : [Raw.u32(object), Raw.u16(generation)],
                 action: Raw.i32(kind),
                 destination: TinkerPdf.destination(raw[0, 72], Raw.borrowed(dest_data, dest_length)),
                 action_bytes: Raw.borrowed(action_data, action_length))
      end
    ensure
      Native.tpdf_links_free(handle) if handle
    end

    def attachments
      Attachments.new(Raw.handle { |out| Native.tpdf_document_attachments(@pointer, out) })
    end

    def warnings
      handle = Raw.handle { |out| Native.tpdf_document_warnings(@pointer, out) }
      (0...Native.tpdf_warnings_count(handle)).map do |i|
        offset, has, object, generation = Raw.slot, Raw.slot(4), Raw.slot(4), Raw.slot(2)
        Raw.check(Native.tpdf_warning_location(handle, i, offset, has, object, generation))
        Warning.new(offset: Raw.u64(offset),
                    object: Raw.i32(has).zero? ? nil : [Raw.u32(object), Raw.u16(generation)],
                    kind: Raw.text { |out| Native.tpdf_warning_kind(handle, i, out) },
                    message: Raw.text { |out| Native.tpdf_warning_message(handle, i, out) })
      end
    ensure
      Native.tpdf_warnings_free(handle) if handle
    end

    # One of a page's boundaries as [x0, y0, x1, y1], in the page's default
    # user space, a unit of which is a point but on a page with a /UserUnit.
    def page_box(index, boundary)
      x0, y0, x1, y1 = Array.new(4) { Raw.slot }
      Raw.check(Native.tpdf_page_boundary(@pointer, index, boundary, x0, y0, x1, y1))
      [x0, y0, x1, y1].map { |p| Raw.f64(p) }
    end

    def signatures
      handle = Raw.handle { |out| Native.tpdf_document_signatures(@pointer, out) }
      (0...Native.tpdf_signatures_count(handle)).map do |i|
        coverage = Raw.slot(4)
        Raw.check(Native.tpdf_signature_coverage(handle, i, coverage))
        spans = (0...Native.tpdf_signature_span_count(handle, i)).map do |s|
          start, length = Raw.slot, Raw.slot
          Raw.check(Native.tpdf_signature_span(handle, i, s, start, length))
          [Raw.u64(start), Raw.u64(length)]
        end
        Signature.new(
          field_name: Raw.text { |out| Native.tpdf_signature_field_name(handle, i, out) },
          sub_filter: Raw.text { |out| Native.tpdf_signature_sub_filter(handle, i, out) },
          reason: Raw.text { |out| Native.tpdf_signature_reason(handle, i, out) },
          location: Raw.text { |out| Native.tpdf_signature_location(handle, i, out) },
          name: Raw.text { |out| Native.tpdf_signature_name(handle, i, out) },
          coverage: Raw.i32(coverage),
          covers_whole_file: !Native.tpdf_signature_covers_whole_file(handle, i).zero?,
          usage_rights: !Native.tpdf_signature_is_usage_rights(handle, i).zero?,
          certification_level: Native.tpdf_signature_certification_level(handle, i),
          spans: spans
        )
      end
    ensure
      Native.tpdf_signatures_free(handle) if handle
    end

    # at: seconds since the Unix epoch to judge validity at, or nil to judge
    # nothing — "expired" is a claim about a moment the caller names.
    def verify_signatures(anchors, at = nil)
      handle = Raw.handle do |out|
        Native.tpdf_document_verify_signatures(@pointer, anchors.pointer, at.nil? ? 0 : 1, at || 0, out)
      end
      (0...Native.tpdf_verdicts_count(handle)).map do |i|
        answers = %i[tpdf_verdict_cms_state tpdf_verdict_document_digest tpdf_verdict_signature_check
                     tpdf_verdict_chain].map do |accessor|
          out = Raw.slot(4)
          Raw.check(Native.send(accessor, handle, i, out))
          Raw.i32(out)
        end
        not_before, not_after = Raw.slot, Raw.slot
        validity = Native.tpdf_verdict_signer_validity(handle, i, not_before, not_after)
        weaknesses = (0...Native.tpdf_verdict_weakness_count(handle, i)).map do |w|
          out = Raw.slot(4)
          Raw.check(Native.tpdf_verdict_weakness(handle, i, w, out))
          Raw.i32(out)
        end
        Verdict.new(cms: answers[0], document_digest: answers[1], signature: answers[2], chain: answers[3],
                    signer_subject: Raw.text { |out| Native.tpdf_verdict_signer_subject(handle, i, out) },
                    signer_issuer: Raw.text { |out| Native.tpdf_verdict_signer_issuer(handle, i, out) },
                    signer_validity: validity.zero? ? nil : [Raw.i64(not_before), Raw.i64(not_after)],
                    weaknesses: weaknesses)
      end
    ensure
      Native.tpdf_verdicts_free(handle) if handle
    end
  end

  # Every file attached to a document (7.11.4). Holds its own document.
  class Attachments
    def initialize(pointer)
      @pointer = pointer
    end

    def count = Native.tpdf_attachments_count(@pointer)
    def name(index) = Raw.text { |out| Native.tpdf_attachment_name(@pointer, index, out) }
    def filename(index) = Raw.text { |out| Native.tpdf_attachment_filename(@pointer, index, out) }
    def description(index) = Raw.text { |out| Native.tpdf_attachment_description(@pointer, index, out) }

    def size(index)
      present, size = Raw.slot(4), Raw.slot
      Raw.check(Native.tpdf_attachment_size(@pointer, index, present, size))
      Raw.i32(present).zero? ? nil : Raw.i64(size)
    end

    # The bytes, decoded; nil when no stream is named. A named stream that
    # does not read raises with STREAM_UNREADABLE.
    def data(index)
      out = Raw.slot
      Raw.check(Native.tpdf_attachment_data(@pointer, index, out))
      Raw.take_buffer(out.ptr)
    end

    def close
      Native.tpdf_attachments_free(@pointer) unless @pointer.nil?
      @pointer = nil
    end
  end

  # Certificates the caller trusts, as DER; there is no default root store.
  class TrustAnchors
    attr_reader :pointer

    def initialize
      @pointer = Native.tpdf_trust_anchors_new
    end

    def add(der) = Raw.check(Native.tpdf_trust_anchors_add(@pointer, der, der.bytesize))
    def count = Native.tpdf_trust_anchors_count(@pointer)

    def close
      Native.tpdf_trust_anchors_free(@pointer) unless @pointer.nil?
      @pointer = nil
    end
  end

  # One outline entry under construction; add_child and set_outline consume.
  class OutlineEntry
    attr_reader :pointer

    def initialize(title)
      @pointer = Raw.handle { |out| Native.tpdf_outline_entry_new(Raw.cstr(title), out) }
    end

    def target=(target)
      target.with_raw { |raw| Raw.check(Native.tpdf_outline_entry_set_target(@pointer, raw)) }
    end

    def open=(open)
      Raw.check(Native.tpdf_outline_entry_set_open(@pointer, open ? 1 : 0))
    end

    def add_child(child) = Raw.check(Native.tpdf_outline_entry_add_child(@pointer, child.pointer))

    def close
      Native.tpdf_outline_entry_free(@pointer) unless @pointer.nil?
      @pointer = nil
    end

    def self.array(entries)
      entries.map { |entry| entry.pointer.to_i }.pack('Q*')
    end
  end

  # The write modes, transcribed from TpdfWriteMode.
  module WriteMode
    REWRITE = 0
    INCREMENTAL = 1
  end

  # An editor over a document; it holds its own reference to the object store.
  class Editor
    def initialize(pointer)
      @pointer = pointer
    end

    def close
      Native.tpdf_editor_free(@pointer) unless @pointer.nil?
      @pointer = nil
    end

    # Raises when nothing was written; returns the widgets it could not draw.
    def fill_field(name, value)
      Editor.skipped(Raw.handle { |out| Native.tpdf_editor_fill_field(@pointer, Raw.cstr(name), Raw.cstr(value), out) })
    end

    # A fill report's widgets, copied; the report is freed.
    def self.skipped(report)
      (0...Native.tpdf_fill_report_count(report)).map do |i|
        number, generation = Raw.slot(4), Raw.slot(2)
        Raw.check(Native.tpdf_fill_report_widget(report, i, number, generation))
        defect = Raw.slot(4)
        Raw.check(Native.tpdf_fill_report_defect(report, i, defect))
        SkippedWidget.new(object: Raw.u32(number), generation: Raw.u16(generation), defect: Raw.i32(defect),
                          message: Raw.text { |out| Native.tpdf_fill_report_message(report, i, out) })
      end
    ensure
      Native.tpdf_fill_report_free(report) if report
    end

    def set_checkbox(name, on) = Raw.check(Native.tpdf_editor_set_checkbox(@pointer, Raw.cstr(name), on ? 1 : 0))

    def select_radio(name, option)
      Raw.check(Native.tpdf_editor_select_radio(@pointer, Raw.cstr(name), Raw.cstr(option)))
    end

    # Saves under options, which start from TinkerPdf.write_options.
    def save(options = TinkerPdf.write_options)
      options.with_raw do |raw|
        Raw.take_buffer(Raw.handle { |out| Native.tpdf_editor_save(@pointer, raw, out) })
      end
    end

    def dirty? = !Native.tpdf_editor_is_dirty(@pointer).zero?
    def page_count = Native.tpdf_editor_page_count(@pointer)
    def delete_page(index) = Raw.check(Native.tpdf_editor_delete_page(@pointer, index))
    def move_page(from, to) = Raw.check(Native.tpdf_editor_move_page(@pointer, from, to))
    def rotate_page(index, degrees) = Raw.check(Native.tpdf_editor_rotate_page(@pointer, index, degrees))
    def insert_page(index, width, height) = Raw.check(Native.tpdf_editor_insert_page(@pointer, index, width, height))

    def set_crop_box(index, x0, y0, x1, y1)
      Raw.check(Native.tpdf_editor_set_crop_box(@pointer, index, x0, y0, x1, y1))
    end

    def append_content(page, operators)
      Raw.check(Native.tpdf_editor_append_content(@pointer, page, operators, operators.bytesize))
    end

    def field_count = Native.tpdf_editor_field_count(@pointer)
    def field_name(index) = Raw.text { |out| Native.tpdf_editor_field_name(@pointer, index, out) }
    def field_value(index) = Raw.text { |out| Native.tpdf_editor_field_value(@pointer, index, out) }

    # The editor's state as a value, for #restore to put back.
    def checkpoint
      Checkpoint.new(Raw.handle { |out| Native.tpdf_editor_checkpoint(@pointer, out) })
    end

    def restore(checkpoint) = Raw.check(Native.tpdf_editor_restore(@pointer, checkpoint.pointer))

    # Runs the block as one edit, which lands together or not at all, and
    # answers with what it does: a checkpoint, Ruby's own control flow and a
    # restore, and nothing else. What the block raises finds the editor as it
    # was and goes on.
    def transaction
      mark = checkpoint
      begin
        yield(self)
      rescue Exception
        restore(mark)
        raise
      ensure
        mark.close
      end
    end

    # Runs the form's calculate actions under policy, all or nothing.
    def recalculate(policy = Script::DEFAULT)
      report = Raw.handle { |out| Native.tpdf_editor_recalculate(@pointer, policy, out) }
      names = lambda do |count, accessor|
        (0...Native.send(count, report)).map { |i| Raw.text { |out| Native.send(accessor, report, i, out) } }
      end
      changed = (0...Native.tpdf_recalculation_changed_count(report)).map do |i|
        [Raw.text { |out| Native.tpdf_recalculation_changed_name(report, i, out) },
         Raw.text { |out| Native.tpdf_recalculation_changed_value(report, i, out) }]
      end
      Recalculation.new(changed: changed, skipped: Native.tpdf_recalculation_skipped_count(report),
                        cascades_cut: names.call(:tpdf_recalculation_cascades_cut_count,
                                                 :tpdf_recalculation_cascades_cut_name),
                        refused: names.call(:tpdf_recalculation_refused_count, :tpdf_recalculation_refused_name))
    ensure
      Native.tpdf_recalculation_free(report) if report
    end

    # What the field's format action displays; nil when it has none.
    def formatted_value(name, policy = Script::DEFAULT)
      Raw.text { |out| Native.tpdf_editor_formatted_value(@pointer, Raw.cstr(name), policy, out) }
    end

    # [accepted, change]: change is nil when the action refused. A refusal
    # is the form working, not an error.
    def keystroke(name, change, sel_start, sel_end, will_commit, policy)
      accepted = Raw.slot(4)
      out = Raw.slot
      Raw.check(Native.tpdf_editor_keystroke(@pointer, Raw.cstr(name), Raw.cstr(change), sel_start, sel_end,
                                             will_commit ? 1 : 0, policy, accepted, out))
      [!Raw.i32(accepted).zero?, Raw.take_string(out)]
    end

    # [accepted, value], as #keystroke; nothing is written either way.
    def validate(name, value, policy)
      accepted = Raw.slot(4)
      out = Raw.slot
      Raw.check(Native.tpdf_editor_validate(@pointer, Raw.cstr(name), Raw.cstr(value), policy, accepted, out))
      [!Raw.i32(accepted).zero?, Raw.take_string(out)]
    end

    # ranges: [first_page, style, prefix or nil, start]; TpdfPageLabelRange is
    # first_page u32 @0, style i32 @4, prefix pointer @8, start u32 @16.
    def set_page_labels(ranges)
      prefixes = ranges.map { |range| range[2] && Raw.cstr(range[2]) }
      raw = ranges.each_with_index.map do |(first, style, _prefix, start), i|
        [first, style, Raw.address(prefixes[i]), start].pack('LlQLx4')
      end.join
      Raw.check(Native.tpdf_editor_set_page_labels(@pointer, raw, ranges.size))
    end

    # A date is [year, month, day, hour, minute, second, offset-or-nil].
    def self.date(date)
      *fields, offset = date
      (fields + [offset.nil? ? 0 : 1, offset || 0]).pack('l8')
    end

    # Returns the file specification's [object, generation].
    def attach_file(name:, filename:, data:, description: nil, mime_type: nil, created: nil, modified: nil)
      kept = [Raw.cstr(name), Raw.cstr(filename), description && Raw.cstr(description),
              mime_type && Raw.cstr(mime_type), created && Editor.date(created), modified && Editor.date(modified),
              data.empty? ? nil : data.b]
      raw = (kept.map { |field| Raw.address(field) } + [data.bytesize]).pack('Q8')
      object, generation = Raw.slot(4), Raw.slot(2)
      Raw.check(Native.tpdf_editor_attach_file(@pointer, raw, object, generation))
      [Raw.u32(object), Raw.u16(generation)]
    end

    def set_outline(entries)
      Raw.check(Native.tpdf_editor_set_outline(@pointer, OutlineEntry.array(entries), entries.size))
    end

    def sync
      out = Raw.slot(4)
      Raw.check(yield(out))
      Raw.i32(out)
    end
    private :sync

    def set_info(key, value) = sync { |out| Native.tpdf_editor_set_info(@pointer, key, Raw.cstr(value), out) }
    def set_info_date(key, date) = sync { |out| Native.tpdf_editor_set_info_date(@pointer, key, Editor.date(date), out) }
    def set_trapped(trapped) = sync { |out| Native.tpdf_editor_set_trapped(@pointer, trapped, out) }

    def set_xmp_metadata(packet)
      sync { |out| Native.tpdf_editor_set_xmp_metadata(@pointer, packet, packet.bytesize, out) }
    end

    def set_page_boundary(index, boundary, x0, y0, x1, y1)
      Raw.check(Native.tpdf_editor_set_page_boundary(@pointer, index, boundary, x0, y0, x1, y1))
    end

    def sanitise(javascript: false, actions: false, embedded_files: false, metadata: false)
      what = [javascript, actions, embedded_files, metadata].map { |flag| flag ? 1 : 0 }.pack('l4')
      report = Raw.handle { |out| Native.tpdf_editor_sanitise(@pointer, what, out) }
      lists = [0, 1].map do |list|
        (0...Native.tpdf_sanitise_report_count(report, list)).map do |i|
          what_slot, has, object, generation = Raw.slot(4), Raw.slot(4), Raw.slot(4), Raw.slot(2)
          Raw.check(Native.tpdf_sanitise_report_entry(report, list, i, what_slot, has, object, generation))
          data, length = Raw.slot, Raw.slot
          Raw.check(Native.tpdf_sanitise_report_action(report, list, i, data, length))
          ref = [Raw.u32(object), Raw.u16(generation)]
          action = Raw.borrowed(data, length)
          next DeletedObject.new(object: ref, what: Raw.i32(what_slot), action: action) if list == 1

          path = (0...Native.tpdf_sanitise_report_path_count(report, i)).map do |s|
            is_index, position, key, key_length = Raw.slot(4), Raw.slot, Raw.slot, Raw.slot
            Raw.check(Native.tpdf_sanitise_report_path_step(report, i, s, is_index, position, key, key_length))
            Raw.i32(is_index).zero? ? Raw.borrowed(key, key_length) : Raw.u64(position)
          end
          RemovedEntry.new(holder: Raw.i32(has).zero? ? nil : ref, path: path, what: Raw.i32(what_slot),
                           action: action)
        end
      end
      SanitiseReport.new(removed: lists[0], deleted: lists[1])
    ensure
      Native.tpdf_sanitise_report_free(report) if report
    end
  end

  # An editor's state, borrowed by Editor#restore as often as it is needed.
  class Checkpoint
    attr_reader :pointer

    def initialize(pointer)
      @pointer = pointer
    end

    def close
      Native.tpdf_checkpoint_free(@pointer) unless @pointer.nil?
      @pointer = nil
    end
  end

  # A page being drawn, owned until it is pushed.
  class PageBuilder
    attr_reader :pointer

    def initialize(pointer)
      @pointer = pointer
    end

    def text(font, size, x, y, text)
      Raw.check(Native.tpdf_page_builder_text(@pointer, font, font.bytesize, size, x, y, Raw.cstr(text)))
    end

    def fill_rect(x, y, w, h, grey) = Raw.check(Native.tpdf_page_builder_fill_rect(@pointer, x, y, w, h, grey))

    def image(resource, x, y, w, h)
      Raw.check(Native.tpdf_page_builder_image(@pointer, resource, resource.bytesize, x, y, w, h))
    end

    def link(x0, y0, x1, y1, target)
      target.with_raw { |raw| Raw.check(Native.tpdf_page_builder_link(@pointer, x0, y0, x1, y1, raw)) }
    end

    def set_fill_rgb(red, green, blue) = Raw.check(Native.tpdf_page_builder_set_fill_rgb(@pointer, red, green, blue))

    def set_stroke_rgb(red, green, blue)
      Raw.check(Native.tpdf_page_builder_set_stroke_rgb(@pointer, red, green, blue))
    end

    def set_crop_box(x0, y0, x1, y1) = Raw.check(Native.tpdf_page_builder_set_crop_box(@pointer, x0, y0, x1, y1))

    # Content-stream operators written as they are.
    def raw(operators) = Raw.check(Native.tpdf_page_builder_raw(@pointer, operators, operators.bytesize))

    def close
      Native.tpdf_page_builder_free(@pointer) unless @pointer.nil?
      @pointer = nil
    end
  end

  # The image kinds, transcribed from TpdfImageKind.
  module ImageKind
    JPEG = 0
    RGB8 = 1
    GRAY8 = 2
  end

  # Assembles a document from pages, fonts and images.
  class Builder
    def initialize
      @pointer = Raw.handle { |out| Native.tpdf_builder_new(out) }
    end

    def add_base_font(resource, base_font)
      Raw.check(Native.tpdf_builder_add_base_font(@pointer, resource, resource.bytesize, base_font,
                                                  base_font.bytesize))
    end

    # TpdfImage: kind i32 @0, width @4, height @8, data pointer @16, len @24.
    def add_image(resource, kind, width, height, data)
      bytes = data.b
      raw = [kind, width, height, Raw.address(bytes), bytes.bytesize].pack('lLLx4QQ')
      Raw.check(Native.tpdf_builder_add_image(@pointer, resource, resource.bytesize, raw))
    end

    # A TrueType or CFF program, embedded under a resource name.
    def add_embedded_font(resource, base_font, program)
      Raw.check(Native.tpdf_builder_add_embedded_font(@pointer, resource, resource.bytesize, base_font,
                                                      base_font.bytesize, program, program.bytesize))
    end

    def subset_fonts=(subset)
      Raw.check(Native.tpdf_builder_set_subset_fonts(@pointer, subset ? 1 : 0))
    end

    def set_info(key, value) = Raw.check(Native.tpdf_builder_set_info(@pointer, key, key.bytesize, Raw.cstr(value)))

    def begin_page(width, height)
      PageBuilder.new(Raw.handle { |out| Native.tpdf_builder_begin_page(@pointer, width, height, out) })
    end

    def push_page(page) = Raw.check(Native.tpdf_builder_push_page(@pointer, page.pointer))

    def set_outline(entries)
      Raw.check(Native.tpdf_builder_set_outline(@pointer, OutlineEntry.array(entries), entries.size))
    end

    def finish
      Raw.take_buffer(Raw.handle { |out| Native.tpdf_builder_finish(@pointer, out) })
    end

    def close
      Native.tpdf_builder_free(@pointer) unless @pointer.nil?
      @pointer = nil
    end
  end

  # The shape of a field's value, transcribed from TpdfFieldValueKind.
  module FieldValueKind
    NONE = 0
    TEXT = 1
    STATE = 2
    MANY = 3
  end

  # What a form-data reader set aside, transcribed from TpdfFormDataWarningKind.
  module FormDataWarningKind
    NOT_READ = 0
    VALUE_UNREADABLE = 1
    TREE_CUT = 2
    UNNAMED = 3
  end

  FormDataWarning = Struct.new(:kind, :what, :field, keyword_init: true)

  # What an FDF or XFDF file says, or what one will be written from: the
  # engine's own copy, so it outlives the document it came from.
  class FormData
    attr_reader :pointer

    def self.read_fdf(bytes)
      new(Raw.handle { |out| Native.tpdf_form_data_read_fdf(bytes, bytes.bytesize, out) })
    end

    def self.read_xfdf(bytes)
      new(Raw.handle { |out| Native.tpdf_form_data_read_xfdf(bytes, bytes.bytesize, out) })
    end

    def self.empty = new(Raw.handle { |out| Native.tpdf_form_data_new(out) })

    # A `const char *const *` of NUL-terminated copies, and the copies, which
    # the caller keeps alive for the call.
    def self.strings(values)
      kept = values.map { |value| Raw.cstr(value) }
      [kept.map { |value| Raw.address(value) }.pack('Q*'), kept]
    end

    def initialize(pointer)
      @pointer = pointer
    end

    def close
      Native.tpdf_form_data_free(@pointer) unless @pointer.nil?
      @pointer = nil
    end

    def add_field(name, kind, values = [])
      array, _kept = FormData.strings(values)
      Raw.check(Native.tpdf_form_data_add_field(@pointer, Raw.cstr(name), kind, array, values.size))
    end

    def source = Raw.text { |out| Native.tpdf_form_data_source(@pointer, out) }

    def source=(value)
      Raw.check(Native.tpdf_form_data_set_source(@pointer, value.nil? ? nil : Raw.cstr(value)))
    end

    def count = Native.tpdf_form_data_count(@pointer)
    def field_name(index) = Raw.text { |out| Native.tpdf_form_data_field_name(@pointer, index, out) }

    def value_kind(index)
      out = Raw.slot(4)
      Raw.check(Native.tpdf_form_data_field_value_kind(@pointer, index, out))
      Raw.i32(out)
    end

    def values(index)
      (0...Native.tpdf_form_data_field_value_count(@pointer, index)).map do |i|
        Raw.text { |out| Native.tpdf_form_data_field_value(@pointer, index, i, out) }
      end
    end

    def warnings
      (0...Native.tpdf_form_data_warning_count(@pointer)).map do |i|
        kind, what, field = Raw.slot(4), Raw.slot, Raw.slot
        Raw.check(Native.tpdf_form_data_warning(@pointer, i, kind, what, field))
        FormDataWarning.new(kind: Raw.i32(kind), what: Raw.take_string(what), field: Raw.take_string(field))
      end
    end

    def to_fdf = Raw.take_buffer(Raw.handle { |out| Native.tpdf_form_data_to_fdf(@pointer, out) })
    def to_xfdf = Raw.take_buffer(Raw.handle { |out| Native.tpdf_form_data_to_xfdf(@pointer, out) })
  end

  class Document
    def form_data = FormData.new(Raw.handle { |out| Native.tpdf_document_form_data(@pointer, out) })
  end

  # Creating fields and applying form data. Each add returns the new field's
  # [object, generation]; flags are the caller's /Ff bits and font_size the
  # /DA size, 0 for auto -- the engine's own defaults.
  class Editor
    def added
      object, generation = Raw.slot(4), Raw.slot(2)
      Raw.check(yield(object, generation))
      [Raw.u32(object), Raw.u16(generation)]
    end
    private :added

    def add_text_field(name, page, rect, value: nil, max_len: nil, flags: 0, font_size: 0.0)
      added do |object, generation|
        Native.tpdf_editor_add_text_field(@pointer, Raw.cstr(name), page, *rect, value && Raw.cstr(value),
                                          max_len.nil? ? 0 : 1, max_len || 0, flags, font_size, object, generation)
      end
    end

    def add_checkbox(name, page, rect, export, checked, flags: 0, font_size: 0.0)
      added do |object, generation|
        Native.tpdf_editor_add_checkbox(@pointer, Raw.cstr(name), page, *rect, Raw.cstr(export), checked ? 1 : 0,
                                        flags, font_size, object, generation)
      end
    end

    # buttons: [export, page, [x0, y0, x1, y1]]; TpdfRadioButton is
    # export_value pointer @0, page u32 @8, x0..y1 f64 @16..@40, 48 bytes.
    def add_radio_group(name, buttons, selected: nil, flags: 0, font_size: 0.0)
      exports = buttons.map { |export, _page, _rect| Raw.cstr(export) }
      raw = buttons.each_with_index.map do |(_export, page, rect), i|
        [Raw.address(exports[i]), page, *rect].pack('QLx4d4')
      end.join
      added do |object, generation|
        Native.tpdf_editor_add_radio_group(@pointer, Raw.cstr(name), raw, buttons.size,
                                           selected && Raw.cstr(selected), flags, font_size, object, generation)
      end
    end

    def add_choice_field(name, page, rect, options, combo, editable: false, value: nil, flags: 0, font_size: 0.0)
      array, _kept = FormData.strings(options)
      added do |object, generation|
        Native.tpdf_editor_add_choice_field(@pointer, Raw.cstr(name), page, *rect, array, options.size,
                                            combo ? 1 : 0, editable ? 1 : 0, value && Raw.cstr(value), flags,
                                            font_size, object, generation)
      end
    end

    # Raises when nothing was written; returns the widgets it could not draw.
    def apply_form_data(data)
      Editor.skipped(Raw.handle { |out| Native.tpdf_editor_apply_form_data(@pointer, data.pointer, out) })
    end
  end

  # 11.3.5's blend modes, transcribed from TpdfBlendMode.
  module BlendMode
    NORMAL = 0
    MULTIPLY = 1
    SCREEN = 2
    OVERLAY = 3
    DARKEN = 4
    LIGHTEN = 5
    COLOR_DODGE = 6
    COLOR_BURN = 7
    HARD_LIGHT = 8
    SOFT_LIGHT = 9
    DIFFERENCE = 10
    EXCLUSION = 11
    HUE = 12
    SATURATION = 13
    COLOR = 14
    LUMINOSITY = 15
  end

  # Which /SMask a graphics state writes, transcribed from TpdfSoftMask.
  module SoftMask
    ABSENT = 0
    NONE = 1
    GROUP = 2
  end

  # TpdfMaskKind, transcribed.
  module MaskKind
    ALPHA = 0
    LUMINOSITY = 1
  end

  # TpdfDeviceSpace, transcribed.
  module DeviceSpace
    GRAY = 0
    RGB = 1
    CMYK = 2
  end

  # TpdfTilingType, transcribed; counted from zero.
  module TilingType
    CONSTANT_SPACING = 0
    NO_DISTORTION = 1
    FASTER_TILING = 2
  end

  # The builder's graphics resources.
  class Builder
    def self.with_version(major, minor)
      builder = allocate
      builder.instance_variable_set(:@pointer,
                                    Raw.handle { |out| Native.tpdf_builder_new_with_version(major, minor, out) })
      builder
    end

    def clear_image_resources = Raw.check(Native.tpdf_builder_clear_image_resources(@pointer))

    def add_named_font(resource, base_font, first_code, names, widths)
      array, _kept = FormData.strings(names)
      Raw.check(Native.tpdf_builder_add_named_font(@pointer, resource, resource.bytesize, base_font,
                                                   base_font.bytesize, first_code, array, names.size,
                                                   widths.pack('S*'), widths.size))
    end

    # TpdfExtGState, from tpdf_ext_gstate_init: fill_alpha f64 @0,
    # stroke_alpha @8, has_blend_mode i32 @16, blend_mode @20, soft_mask @24,
    # mask_kind @28, mask_form pointer @32, its length @40, backdrop pointer
    # @48, its length @56; 64 bytes. A nil keyword keeps the initialised value.
    def add_ext_gstate(resource, fill_alpha: nil, stroke_alpha: nil, blend_mode: nil,
                       soft_mask: SoftMask::ABSENT, mask_kind: MaskKind::ALPHA, mask_form: nil, backdrop: nil)
      out = Raw.slot(64)
      Raw.check(Native.tpdf_ext_gstate_init(out))
      fill, stroke, has_blend, blend, = out[0, 32].unpack('ddll')
      backdrop_bytes = backdrop&.pack('d*')
      raw = [fill_alpha || fill, stroke_alpha || stroke, blend_mode.nil? ? has_blend : 1, blend_mode || blend,
             soft_mask, mask_kind, Raw.address(mask_form), mask_form&.bytesize || 0,
             Raw.address(backdrop_bytes), backdrop&.size || 0].pack('ddllllQQQQ')
      Raw.check(Native.tpdf_builder_add_ext_gstate(@pointer, resource, resource.bytesize, raw))
    end

    # bbox [x0, y0, x1, y1]; matrix six numbers or nil; group [space,
    # isolated, knockout] or nil, packed as TpdfTransparencyGroup's three
    # 32-bit integers.
    def add_form(resource, bbox, content, matrix: nil, group: nil)
      raw_group = group && [group[0], group[1] ? 1 : 0, group[2] ? 1 : 0].pack('l3')
      Raw.check(Native.tpdf_builder_add_form(@pointer, resource, resource.bytesize, *bbox, matrix&.pack('d6'),
                                             raw_group, content, content.bytesize))
    end

    def add_tiling_pattern(resource, bbox, x_step, y_step, tiling_type, content, matrix: nil)
      Raw.check(Native.tpdf_builder_add_tiling_pattern(@pointer, resource, resource.bytesize, *bbox, x_step, y_step,
                                                       matrix&.pack('d6'), tiling_type, content, content.bytesize))
    end
  end

  # The page's graphics calls.
  class PageBuilder
    def set_bleed_box(x0, y0, x1, y1) = Raw.check(Native.tpdf_page_builder_set_bleed_box(@pointer, x0, y0, x1, y1))

    def encoded_text(font, size, x, y, spacing, codes, characters)
      Raw.check(Native.tpdf_page_builder_encoded_text(@pointer, font, font.bytesize, size, x, y, *spacing, codes,
                                                      codes.bytesize, Raw.cstr(characters)))
    end

    def set_ext_gstate(name) = Raw.check(Native.tpdf_page_builder_set_ext_gstate(@pointer, name, name.bytesize))
    def form(name) = Raw.check(Native.tpdf_page_builder_form(@pointer, name, name.bytesize))
    def set_fill_pattern(name) = Raw.check(Native.tpdf_page_builder_set_fill_pattern(@pointer, name, name.bytesize))

    def set_stroke_pattern(name)
      Raw.check(Native.tpdf_page_builder_set_stroke_pattern(@pointer, name, name.bytesize))
    end
  end

  # TpdfTagText, transcribed.
  module TagText
    TITLE = 0
    LANG = 1
    ALT = 2
    ACTUAL_TEXT = 3
    EXPANSION = 4
  end

  # A structure element to open (14.7.2); the page holds its own copy.
  class Tag
    attr_reader :pointer

    def initialize(kind)
      @pointer = Raw.handle { |out| Native.tpdf_tag_new(kind, kind.bytesize, out) }
    end

    def close
      Native.tpdf_tag_free(@pointer) unless @pointer.nil?
      @pointer = nil
    end

    def set_text(which, text) = Raw.check(Native.tpdf_tag_set_text(@pointer, which, Raw.cstr(text)))
    def set_id(id) = Raw.check(Native.tpdf_tag_set_id(@pointer, id, id.bytesize))
    def set_key(key, order) = Raw.check(Native.tpdf_tag_set_key(@pointer, key, order))
    def keep_empty = Raw.check(Native.tpdf_tag_keep_empty(@pointer))
  end

  # Tagged writing on a page.
  class PageBuilder
    def open_tag(tag) = Raw.check(Native.tpdf_page_builder_open_tag(@pointer, tag.pointer))
    def close_tag = Raw.check(Native.tpdf_page_builder_close_tag(@pointer))
  end

  # The document's language and role map.
  class Builder
    def set_language(language) = Raw.check(Native.tpdf_builder_set_language(@pointer, Raw.cstr(language)))

    def map_role(custom, standard)
      Raw.check(Native.tpdf_builder_map_role(@pointer, custom, custom.bytesize, standard, standard.bytesize))
    end
  end

  # ---- the command stream (docs/design/command-stream.md) -------------------
  #
  # Over crates/tinker-pdf-ffi's src/commands.rs, call for call: the cursor and
  # a record read by its place, each field as plain values copied out of the
  # stream's storage before its handle is closed, the two tables a host draws
  # from, the encoder, the stream's own facts and its render. Replay is a loop
  # of those reads, handing each record to the device method its kind names.
  # The structs cross as packed strings at the offsets
  # crates/tinker-pdf-ffi/tests/layout.rs pins: TpdfCommand 16 bytes,
  # TpdfCommandField 48, TpdfCommandBytes 16, TpdfCommandOutline 56,
  # TpdfCommandImage 128 and TpdfCommandBudgets 32.

  # COMMAND_STREAM_MAJOR and COMMAND_STREAM_MINOR, read from the library as
  # it loads: the version of the command stream this build writes. A stream of
  # a newer major is refused, and a record of a kind a newer minor added reads
  # as a kind this build does not know.
  COMMAND_STREAM_MAJOR = Native.tpdf_command_stream_major
  COMMAND_STREAM_MINOR = Native.tpdf_command_stream_minor

  # TpdfCommandKind, transcribed: numbered from zero in the order the kinds
  # were added, which is not a kind's number on the wire. The end is END_,
  # since END is a Ruby keyword.
  module CommandKind
    END_ = 0
    FUNCTION = 1
    HALFTONE = 2
    STORED = 3
    COLORANTS = 4
    SOURCE = 5
    STATE = 6
    BEGIN_TEXT = 7
    GLYPH_RUN = 8
    END_TEXT = 9
    FILL_PATH = 10
    STROKE_PATH = 11
    CLIP_PATH = 12
    SAVE_STATE = 13
    RESTORE_STATE = 14
    DRAW_IMAGE = 15
    DRAW_SHADING = 16
    BEGIN_MARKED_CONTENT = 17
    END_MARKED_CONTENT = 18
    BEGIN_FORM = 19
    END_FORM = 20
    BEGIN_GROUP = 21
    END_GROUP = 22
    BEGIN_SOFT_MASK = 23
    END_SOFT_MASK = 24
    CLEAR_SOFT_MASK = 25
    GROUP_BUDGET_SPENT = 26
    RECURSION_REFUSED = 27
    NESTED_BUDGET_SPENT = 28
    PAGE = 29
    ANNOTATION = 30
    MISSING_FONT = 31
    REPAIRED_SPACE = 32
    SCOPE = 33
    OUTLINE = 34
    FONT_IDENTITY = 35
    PROFILE = 36
    COLOR_SPACE = 37
    IMAGE = 38
    INLINE_IMAGE = 39
    IMAGE_DECODE = 40
    SHADING_DEFINITION = 41
    SHADING = 42
    PATTERN = 43
    CELL = 44
    DEPTH_REFUSED = 45
    BEGIN_TYPE3_GLYPH = 46
    END_TYPE3_GLYPH = 47
  end

  # TpdfCommandFieldTag, transcribed: what a field holds, its tag on the wire.
  module CommandFieldTag
    NOTHING = 0
    UNSIGNED = 1
    SIGNED = 2
    REAL = 3
    BYTES = 4
    REALS = 5
    NATURALS = 6
    STRINGS = 7
  end

  # TpdfImageAnswer, transcribed: what the page's resources answered for an
  # image at one reduction.
  module ImageAnswer
    ABSENT = 0
    IMAGE = 1
    REFUSED = 2
  end

  # TpdfUsage, transcribed: how a render will be used, the event whose
  # optional-content states a stream's calls carry (ISO 32000-2 8.11.4.4).
  module Usage
    VIEW = 0
    PRINT = 1
    EXPORT = 2
  end

  # TpdfCommandBudgets: the most a stream may make a reader hold
  # (docs/design/command-stream.md, "The reader's budgets") -- records and
  # bytes, and how deep streams, functions and colour spaces nest. A stream
  # past any of them is refused naming it. CommandBudgets.default is the
  # design's, which CommandStream.parse reads under, and
  # CommandStream.parse_with reads under the ones a caller sets.
  CommandBudgets = Struct.new(:records, :bytes, :depth, :functions, :spaces, keyword_init: true) do
    # The design's budgets.
    def self.default
      out = Raw.slot(32)
      Raw.check(Native.tpdf_command_budgets_default(out))
      records, bytes, depth, functions, spaces = out[0, 32].unpack('QQLLL')
      new(records: records, bytes: bytes, depth: depth, functions: functions, spaces: spaces)
    end

    # The budgets packed as the C ABI reads them.
    def packed = [records, bytes, depth, functions, spaces].pack('QQLLLx4')
  end

  # The device method each kind names, by the kind's number: the facade's
  # kind's name in snake case, nil for the end, which no record is of.
  COMMAND_METHODS = [
    nil, :function, :halftone, :stored, :colorants, :source, :state, :begin_text, :glyph_run, :end_text,
    :fill_path, :stroke_path, :clip_path, :save_state, :restore_state, :draw_image, :draw_shading,
    :begin_marked_content, :end_marked_content, :begin_form, :end_form, :begin_group, :end_group,
    :begin_soft_mask, :end_soft_mask, :clear_soft_mask, :group_budget_spent, :recursion_refused,
    :nested_budget_spent, :page, :annotation, :missing_font, :repaired_space, :scope, :outline,
    :font_identity, :profile, :color_space, :image, :inline_image, :image_decode, :shading_definition,
    :shading, :pattern, :cell, :depth_refused, :begin_type3_glyph, :end_type3_glyph
  ].freeze

  # A method a kind, and no more: a kind added to CommandKind without its
  # method here fails as the library loads.
  raise 'COMMAND_METHODS names a method for every kind' unless COMMAND_METHODS.size == CommandKind.constants.size

  # One record as the cursor reads it: its kind, nil for a kind this build
  # does not know, which a stream of a newer minor version holds; the kind's
  # number on the wire; the record's place, from 0, which the stream's
  # accessors name it by, the end standing at the number of records; and how
  # many fields it holds.
  Command = Struct.new(:kind, :number, :index, :field_count, keyword_init: true)

  # A record and its fields, in their places. What each place holds is the
  # kind's (docs/design/command-stream.md, "The records"): a command's state
  # is its field 0, a reference to the STATE records before it in their order.
  CommandRecord = Struct.new(:kind, :number, :index, :fields, keyword_init: true)

  # A glyph's outline record: the scope it was asked in (0 the page's, n the
  # nth scope record's), its font as the glyph runs name it, its code, whether
  # the font gave it an outline, a byte a segment (0 a move, 1 a line, 2 a
  # quadratic, 3 a cubic, 4 a close) and the segments' numbers in an em.
  GlyphOutline = Struct.new(:scope, :font_id, :code, :found, :operators, :numbers, keyword_init: true)

  # An image's decode at one reduction: the image record it is of, the
  # reduction, the ImageAnswer, the size in samples, the window the samples
  # are ([x, y, width, height], its top edge counting down) or nil for all of
  # the decode, whether it is a stencil mask, its /Interpolate, a refused
  # decode's codec, three bytes a sample of RGB, a byte a sample of opacity,
  # a byte a sample choosing between colours' two, and the red, green, blue
  # and alpha of a sample of zero and then of any other.
  DecodedImage = Struct.new(:image, :reduction, :answer, :width, :height, :window, :stencil, :interpolate,
                            :codec, :rgb, :alpha, :two_colour, :colours, keyword_init: true)

  # One field of a record: its tag beside the value the tag says it holds --
  # nil, an Integer, a Float, a binary String, or an Array of Floats, of
  # Integers or of binary Strings -- each a copy. Two are equal when their
  # tags and values are, a real by its bits.
  class CommandField
    attr_reader :tag

    def initialize(tag, value)
      @tag = tag
      @value = value
    end
    private_class_method :new

    # An absent value.
    def self.nothing = new(CommandFieldTag::NOTHING, nil)
    # An unsigned integer. A reference to a record is one.
    def self.unsigned(value) = new(CommandFieldTag::UNSIGNED, Integer(value))
    # A signed integer.
    def self.signed(value) = new(CommandFieldTag::SIGNED, Integer(value))
    # A real, its bits as given.
    def self.real(value) = new(CommandFieldTag::REAL, Float(value))
    # Bytes, copied.
    def self.bytes(value) = new(CommandFieldTag::BYTES, value.b)
    # Reals, copied.
    def self.reals(values) = new(CommandFieldTag::REALS, values.map { |value| Float(value) })
    # Unsigned integers, copied.
    def self.naturals(values) = new(CommandFieldTag::NATURALS, values.map { |value| Integer(value) })
    # Byte strings, each copied.
    def self.strings(values) = new(CommandFieldTag::STRINGS, values.map(&:b))

    # The value, as the tag says it is held; a String or an Array is a copy.
    def value
      case @value
      when String then @value.dup
      when Array then @value.map { |each| each.is_a?(String) ? each.dup : each }
      else @value
      end
    end

    def ==(other)
      other.is_a?(CommandField) && other.tag == @tag && other.bits == bits
    end
    alias eql? ==

    def hash = [@tag, bits].hash

    def inspect = "#<TinkerPdf::CommandField tag=#{@tag} #{@value.inspect}>"
    alias to_s inspect

    protected

    # The value with every real as its bits, which equality compares.
    def bits
      case @tag
      when CommandFieldTag::REAL then [@value].pack('G')
      when CommandFieldTag::REALS then @value.pack('G*')
      else @value
      end
    end
  end

  # What a replay hands records to: one method a kind, each handed the
  # record, and #unknown for a kind this build does not know. A device
  # includes this, whose every method does nothing, and defines the kinds it
  # draws; a device that does not respond to a kind's method is passed over
  # for that kind as well. An exception a method raises ends the replay and is
  # raised. A record's tables, its glyphs' outlines and its images' decodes,
  # are the stream's #outline_at and #image_at, which a device that draws them
  # holds the stream for. Ruby's standard library has no 2D vector canvas, so
  # the binding ships the interface alone.
  module CommandDevice
    COMMAND_METHODS.compact.each do |name|
      define_method(name) { |_record| nil }
    end

    def unknown(_record) = nil
  end

  # A command stream read, held by the engine: a page's drawing as versioned
  # bytes, from Document#command_stream. Everything it hands back is a copy
  # that outlives it. Bytes the reader refuses raise Error with
  # Status::BAD_ARGUMENT and the reader's own sentence.
  class CommandStream
    attr_reader :pointer

    # Reads a stream's bytes, which are read and not kept.
    def self.parse(bytes)
      new(Raw.handle { |out| Native.tpdf_command_stream_parse(bytes, bytes.bytesize, out) })
    end

    # Reads a stream's bytes under `budgets`, a CommandBudgets; a stream past
    # one of them raises Error naming it.
    def self.parse_with(bytes, budgets)
      packed = budgets.packed
      new(Raw.handle { |out| Native.tpdf_command_stream_parse_with(bytes, bytes.bytesize, packed, out) })
    end

    def initialize(pointer)
      @pointer = pointer
    end

    # Releases the stream. What was read from it stays valid.
    def close
      Native.tpdf_command_stream_free(@pointer) unless @pointer.nil?
      @pointer = nil
    end

    # How many records the stream holds before its end.
    def count = Native.tpdf_command_stream_count(@pointer)

    # The cursor: the next record's command, moving past it. After the last
    # record it reads the end, at the number of records, until #rewind.
    def next
      out = Raw.slot(16)
      Raw.check(Native.tpdf_command_stream_next(@pointer, out))
      CommandStream.command(out)
    end

    # Puts the cursor back on the stream's first record.
    def rewind = Raw.check(Native.tpdf_command_stream_rewind(@pointer))

    # Record index's command, wherever the cursor stands.
    def command_at(index)
      out = Raw.slot(16)
      Raw.check(Native.tpdf_command_stream_record(@pointer, index, out))
      CommandStream.command(out)
    end

    # Field `field` of record index, copied.
    def field_at(index, field)
      out = Raw.slot(48)
      Raw.check(Native.tpdf_command_stream_field(@pointer, index, field, out))
      tag, natural, integer, real, data, count = out[0, 48].unpack('lx4QqdQQ')
      case tag
      when CommandFieldTag::NOTHING then CommandField.nothing
      when CommandFieldTag::UNSIGNED then CommandField.unsigned(natural)
      when CommandFieldTag::SIGNED then CommandField.signed(integer)
      when CommandFieldTag::REAL then CommandField.real(real)
      when CommandFieldTag::BYTES then CommandField.bytes(CommandStream.lent(data, count))
      when CommandFieldTag::REALS then CommandField.reals(CommandStream.lent(data, count * 8).unpack('d*'))
      when CommandFieldTag::NATURALS then CommandField.naturals(CommandStream.lent(data, count * 8).unpack('Q*'))
      when CommandFieldTag::STRINGS
        list = CommandStream.lent(data, count * 16).unpack('Q*').each_slice(2)
        CommandField.strings(list.map { |pointer, length| CommandStream.lent(pointer, length) })
      else raise "field #{field} of record #{index} is of tag #{tag}, which this binding does not read"
      end
    end

    # Record index: its command and every one of its fields.
    def record_at(index)
      command = command_at(index)
      CommandRecord.new(kind: command.kind, number: command.number, index: command.index,
                        fields: (0...command.field_count).map { |at| field_at(index, at) })
    end

    # Every record, in the stream's order.
    def records = (0...count).map { |index| record_at(index) }

    # Outline record index's glyph. A record of another kind is refused,
    # naming both.
    def outline_at(index)
      out = Raw.slot(56)
      Raw.check(Native.tpdf_command_stream_outline(@pointer, index, out))
      scope, font_id, code, found, operators, operator_count, numbers, number_count = out[0, 56].unpack('QQLlQQQQ')
      GlyphOutline.new(scope: scope, font_id: font_id, code: code, found: !found.zero?,
                       operators: CommandStream.lent(operators, operator_count),
                       numbers: CommandStream.lent(numbers, number_count * 8).unpack('d*'))
    end

    # Image decode record index. A record of another kind is refused, naming
    # both.
    def image_at(index)
      out = Raw.slot(128)
      Raw.check(Native.tpdf_command_stream_image(@pointer, index, out))
      image, reduction, answer, width, height, has_window, window_x, window_y, window_width, window_height,
        stencil, interpolate, codec, codec_len, rgb, rgb_len, alpha, alpha_len, two_colour, two_colour_len,
        *colours = out[0, 128].unpack('QLlLLlLLLLllx4QQQQQQQQC8')
      DecodedImage.new(
        image: image, reduction: reduction, answer: answer, width: width, height: height,
        window: has_window.zero? ? nil : [window_x, window_y, window_width, window_height],
        stencil: !stencil.zero?, interpolate: !interpolate.zero?,
        codec: CommandStream.lent(codec, codec_len).force_encoding(Encoding::UTF_8),
        rgb: CommandStream.lent(rgb, rgb_len), alpha: CommandStream.lent(alpha, alpha_len),
        two_colour: CommandStream.lent(two_colour, two_colour_len), colours: colours
      )
    end

    # The stream's bytes, written back at its own version.
    def to_bytes = Raw.take_buffer(Raw.handle { |out| Native.tpdf_command_stream_to_bytes(@pointer, out) })

    # The stream's major and minor version.
    def version
      major = Raw.slot(2)
      minor = Raw.slot(2)
      Raw.check(Native.tpdf_command_stream_version(@pointer, major, minor))
      [Raw.u16(major), Raw.u16(minor)]
    end

    # Which page of its document the stream is of.
    def page_index
      out = Raw.slot(4)
      Raw.check(Native.tpdf_command_stream_page_index(@pointer, out))
      Raw.u32(out)
    end

    # The page's size in points after rotation.
    def size
      width = Raw.slot
      height = Raw.slot
      Raw.check(Native.tpdf_command_stream_size(@pointer, width, height))
      [Raw.f64(width), Raw.f64(height)]
    end

    # The usage whose optional-content states the stream's calls carry, the
    # one it was written for -- a Usage -- or nil for none, which a page's
    # stream is written for.
    def usage
      has_usage = Raw.slot(4)
      usage = Raw.slot(4)
      Raw.check(Native.tpdf_command_stream_usage(@pointer, has_usage, usage))
      Raw.i32(has_usage).zero? ? nil : Raw.i32(usage)
    end

    # The size in pixels of the bitmap #render draws at a scale, whatever its
    # format: [width, height].
    def pixel_size(scale: 1.0)
      width = Raw.slot(4)
      height = Raw.slot(4)
      Raw.check(Native.tpdf_command_stream_pixel_size(@pointer, scale, width, height))
      [Raw.u32(width), Raw.u32(height)]
    end

    # Draws the stream as a render draws its page, through the engine's own
    # renderer; a scale of 1.0 is 72 dots per inch.
    def render(scale: 1.0, format: PixelFormat::RGB8)
      Bitmap.new(Raw.handle { |out| Native.tpdf_command_stream_render(@pointer, scale, format, out) })
    end

    # Hands every record, in the stream's order, to the method of device
    # named for its kind (COMMAND_METHODS), and a record of a kind this build
    # does not know to #unknown, each where the device responds to it. An
    # exception a method raises ends the replay and is raised.
    def replay(device)
      (0...count).each do |index|
        record = record_at(index)
        name = record.kind.nil? ? :unknown : COMMAND_METHODS[record.kind]
        device.public_send(name, record) if !name.nil? && device.respond_to?(name)
      end
      nil
    end

    # A TpdfCommand read into `out`.
    def self.command(out)
      kind, number, index, field_count = out[0, 16].unpack('lLLL')
      Command.new(kind: kind.negative? ? nil : kind, number: number, index: index, field_count: field_count)
    end

    # `length` bytes the stream lends at `address`, copied; empty for none.
    def self.lent(address, length)
      address.zero? || length.zero? ? ''.b : Fiddle::Pointer.new(address)[0, length]
    end
  end

  # TpdfCommandEncoder: records pushed by kind and fields, copied, and
  # finished into a stream's bytes at this build's version, read back as
  # CommandStream.parse reads them. A kind or a tag the C ABI does not
  # declare, the end pushed, and records whose stream the reader refuses raise
  # Error with Status::BAD_ARGUMENT naming them. The encoder keeps its
  # records, so it finishes again.
  class CommandEncoder
    # An encoder holding no records.
    def initialize
      @pointer = Raw.handle { |out| Native.tpdf_command_encoder_new(out) }
    end

    def close
      Native.tpdf_command_encoder_free(@pointer) unless @pointer.nil?
      @pointer = nil
    end

    # Appends a record of `kind` and its fields.
    def push(kind, fields)
      kept = []
      raw = fields.map { |field| CommandEncoder.lay(field, kept) }.join
      Raw.check(Native.tpdf_command_encoder_push(@pointer, kind, fields.empty? ? nil : raw, fields.size))
    end

    # Appends `record`'s kind and fields; a kind this build does not know
    # crosses as the C ABI's -1, which it refuses.
    def push_record(record) = push(record.kind.nil? ? -1 : record.kind, record.fields)

    # The records pushed so far as a stream's bytes.
    def finish = Raw.take_buffer(Raw.handle { |out| Native.tpdf_command_encoder_finish(@pointer, out) })

    # `field` as a packed TpdfCommandField, every array it points to held in
    # `kept` for the length of the push.
    def self.lay(field, kept)
      value = field.value
      natural = integer = data = count = 0
      real = 0.0
      case field.tag
      when CommandFieldTag::UNSIGNED then natural = value
      when CommandFieldTag::SIGNED then integer = value
      when CommandFieldTag::REAL then real = value
      when CommandFieldTag::BYTES then data, count = keep(kept, value), value.bytesize
      when CommandFieldTag::REALS then data, count = keep(kept, value.pack('d*')), value.size
      when CommandFieldTag::NATURALS then data, count = keep(kept, value.pack('Q*')), value.size
      when CommandFieldTag::STRINGS
        list = value.map { |string| [keep(kept, string), string.bytesize].pack('QQ') }.join
        data, count = keep(kept, list), value.size
      end
      [field.tag, natural, integer, real, data, count].pack('lx4QqdQQ')
    end

    # The address of `bytes`, held in `kept` so it outlives the call.
    def self.keep(kept, bytes)
      kept << bytes
      Raw.address(bytes)
    end
  end

  class Document
    # The page's drawing as a command stream's versioned bytes, which
    # CommandStream.parse reads.
    def command_stream(index)
      Raw.take_buffer(Raw.handle { |out| Native.tpdf_page_command_stream(@pointer, index, out) })
    end
  end

  def self.version = Native.tpdf_version.to_s
end

require_relative 'tinker_pdf/values'
require_relative 'tinker_pdf/projected'
