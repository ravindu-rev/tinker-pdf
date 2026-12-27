package io.github.ravindu_rev.tinkerpdf;

import java.lang.foreign.Arena;
import java.lang.foreign.MemorySegment;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;

/**
 * The Java binding: the Foreign Function and Memory API over the C ABI in
 * crates/tinker-pdf-ffi, whose header crates/tinker-pdf-ffi/include/tinker_pdf.h
 * every declaration in {@link Native} is transcribed from.
 *
 * <p>Ruling 11 is the whole design: the facade is the only public surface, and
 * a binding projects it and adds no logic, caching or defaults of its own.
 * Every method is one C call, or a loop of them over a list the engine hands
 * back, and nothing else. Scope and packaging: docs/features/bindings.md.
 *
 * <p>This class holds the enums, transcribed in the header's order so that an
 * ordinal is the C number (which the C crate pins), the value types the calls
 * return, and the calls that belong to no handle. Ownership is the C ABI's:
 * every handle is {@link AutoCloseable}, closing twice is safe, and every
 * string and byte array handed back is a Java copy that outlives its handle.
 *
 * <p>Written against the part of {@code java.lang.foreign} that is the same in
 * JDK 21, where it is a preview API ({@code --enable-preview --release 21}),
 * and JDK 22, where it is final and the flag goes.
 */
public final class TinkerPdf {
    private TinkerPdf() {}

    /** {@code TpdfStatus}. Append only. */
    public enum Status {
        OK, BAD_ARGUMENT, NOT_A_PDF, NEEDS_PASSWORD, WRONG_PASSWORD, NO_SUCH_PAGE, NOT_ENCRYPTED,
        UNSUPPORTED_HANDLER, NO_SUCH_SIGNATURE, NO_SUCH_FIELD, VALUE_REFUSED, FIELD_UNREADABLE, SPENT_HANDLE,
        EDIT_REFUSED, SOURCE_MISS, SCRIPT_REFUSED, STREAM_UNREADABLE, FORM_DATA_REFUSED,

        // The facade's errors, a status an arm.
        // <projected statuses>
        /** <code>CalcError::Script</code>: A script would not run. Names the field whose action it was (12.7.3.2's fully qualified name) and what went wrong. */
        CALC_ERROR_SCRIPT,
        /** <code>CalcError::Rejected</code>: The computed values were refused by the fill layer, which named the first field to refuse and why. */
        CALC_ERROR_REJECTED,
        /** <code>CalcError::TooManyFields</code>: More fields carry a calculate action than <code>crate::limits::MAX_CALC_FIELDS</code>. Refused rather than truncated, for the same reason a failing script refuses the pass. */
        CALC_ERROR_TOO_MANY_FIELDS,
        /** <code>CalcError::NoSuchField</code>: <code>formatted_value</code> was asked about a field the form does not have. */
        CALC_ERROR_NO_SUCH_FIELD,
        /** <code>CalcError::Invalid</code>: A field's own <code>/AA /V</code> validate action refused the value the pass computed for it (12.6.4.16 table 196). */
        CALC_ERROR_INVALID,
        /** <code>CalcError::DocumentScript</code>: A document-level script (7.7.4) would not read as a name table of function definitions. Names the tree key it came under and why. */
        CALC_ERROR_DOCUMENT_SCRIPT,
        /** <code>CalcError::Refused</code>: The <code>ScriptPolicy</code> this pass ran under does not allow that trigger class, and there was a script of that class to run. A build without the feature <code>scripts</code> has nothing to run one with, and refuses each so. */
        CALC_ERROR_REFUSED,
        /** <code>DocumentError::PasswordRequired</code>: The document is encrypted and no password has been accepted yet. */
        DOCUMENT_ERROR_PASSWORD_REQUIRED,
        /** <code>DocumentError::UnsupportedEncryption</code>: The document is encrypted with a handler this build does not implement, and no handler of the host's answered for it (<code>OpenOptions::security_handler</code>). */
        DOCUMENT_ERROR_UNSUPPORTED_ENCRYPTION,
        /** <code>AuthError::NotEncrypted</code>: The document is not encrypted, so there is nothing to authenticate. */
        AUTH_ERROR_NOT_ENCRYPTED,
        /** <code>AuthError::UnsupportedHandler</code>: <code>/Filter</code> names a handler this engine does not implement — a vendor's own, for which no host's handler answered as the document was opened (<code>crate::SecurityHandler</code>), or <code>/Adobe.PubSec</code> reached through the *password* door. */
        AUTH_ERROR_UNSUPPORTED_HANDLER,
        /** <code>AuthError::WrongPassword</code>: Neither the user nor the owner password matched. */
        AUTH_ERROR_WRONG_PASSWORD,
        /** <code>CosError::NotAStream</code>: The object is not a stream (7.3.8) — including when it does not exist, since a missing object reads as null (7.3.10). */
        COS_ERROR_NOT_A_STREAM,
        /** <code>CosError::Filter</code>: <code>/DecodeParms</code> could not describe any stream, or the chain named a codec that is gated behind a capability. */
        COS_ERROR_FILTER,
        /** <code>CosOpenError::NoObjects</code>: Not one indirect object could be located, even after a full rescan. This is not a PDF by any reader's definition. */
        COS_OPEN_ERROR_NO_OBJECTS,
        /** <code>CosOpenError::SourceUnavailable</code>: The source could not supply the bytes an open must have. */
        COS_OPEN_ERROR_SOURCE_UNAVAILABLE,
        /** <code>ObjectPathError::Malformed</code>: The text is no path: what stands at byte <code>at</code> is neither a step nor a place to start. */
        OBJECT_PATH_ERROR_MALFORMED,
        /** <code>ObjectPathError::Missing</code>: Nothing stands at <code>at</code>: its dictionary has no such key, or gives it a null value, which is having none (7.3.7); its array ends before it; or there is no such object. */
        OBJECT_PATH_ERROR_MISSING,
        /** <code>ObjectPathError::NothingInside</code>: The path goes on past <code>at</code>, and what stands there holds nothing the next step can name: a number, a string or a name; a null in an array; or an array, where the step is a key. */
        OBJECT_PATH_ERROR_NOTHING_INSIDE,
        /** <code>ObjectPathError::WriterOwned</code>: <code>at</code> is the trailer itself or an entry of it that the writer works out for every save (<code>/Size</code>, <code>/Prev</code>, <code>/ID</code>, <code>/Encrypt</code> and the cross-reference stream's own), which a caller's value could only contradict (<code>DocumentEditor::set_trailer_entry</code>). */
        OBJECT_PATH_ERROR_WRITER_OWNED,
        /** <code>ObjectPathError::StreamInside</code>: The value given holds a stream, which is an object of its own (7.3.8.1) and stands in another only by reference: <code>DocumentEditor::put_stream</code> writes one. */
        OBJECT_PATH_ERROR_STREAM_INSIDE,
        /** <code>ObjectPathError::Unreadable</code>: The entry is in the dictionary of the stream <code>object</code>, whose data cannot be read and so cannot be written with it. */
        OBJECT_PATH_ERROR_UNREADABLE,
        /** <code>OpenError::NotAPdf</code>: Nothing in the bytes resembles a PDF: not one indirect object could be found, even after a full rescan. */
        OPEN_ERROR_NOT_A_PDF,
        /** <code>OpenError::Empty</code>: The bytes are empty. */
        OPEN_ERROR_EMPTY,
        /** <code>OpenError::UnsupportedArchive</code>: The bytes are a container this build recognises and cannot open as a document. */
        OPEN_ERROR_UNSUPPORTED_ARCHIVE,
        /** <code>OpenError::SourceUnavailable</code>: A <code>ByteSource</code> could not supply the bytes an open must have. */
        OPEN_ERROR_SOURCE_UNAVAILABLE,
        /** <code>OpenError::NeedsRepair</code>: The document is one that is read otherwise than it is written, and <code>OpenOptions::refuse_repair</code> asks for one that is not: the first thing that had to be repaired, and where it is. */
        OPEN_ERROR_NEEDS_REPAIR,
        /** <code>RevisionError::NoSuchRevision</code>: The file has no revision of that number: they are numbered from 1 to <code>CosDocument::revision_count</code>. */
        REVISION_ERROR_NO_SUCH_REVISION,
        /** <code>RevisionError::SourceUnavailable</code>: A streamed document's source could not supply the bytes it takes: the range is named, to be fetched before the call is made again. */
        REVISION_ERROR_SOURCE_UNAVAILABLE,
        /** <code>RevisionError::NoObjects</code>: The revision's bytes hold not one indirect object, so there is no document to open. */
        REVISION_ERROR_NO_OBJECTS,
        /** <code>RevisionError::Locked</code>: The document is encrypted and no password has opened it, or a revision states another encryption than the document's, which its password did not open: what its strings and streams say cannot be compared. */
        REVISION_ERROR_LOCKED,
        /** <code>ScriptError::TooLong</code>: Source past <code>crate::limits::MAX_SCRIPT_LEN</code>, or a <code>/JS</code> the field model already reported as <code>crate::form::Script::Oversize</code>. */
        SCRIPT_ERROR_TOO_LONG,
        /** <code>ScriptError::BadToken</code>: A character the subset's grammar has no token for. */
        SCRIPT_ERROR_BAD_TOKEN,
        /** <code>ScriptError::TooManyTokens</code>: More tokens than <code>limits::MAX_SCRIPT_TOKENS</code>. */
        SCRIPT_ERROR_TOO_MANY_TOKENS,
        /** <code>ScriptError::Syntax</code>: Syntax the subset does not accept, including every construct it deliberately excludes. */
        SCRIPT_ERROR_SYNTAX,
        /** <code>ScriptError::TooDeep</code>: Nesting past <code>limits::MAX_SCRIPT_DEPTH</code>. */
        SCRIPT_ERROR_TOO_DEEP,
        /** <code>ScriptError::OutOfSteps</code>: The step budget ran out. The script does not terminate cheaply, which for a document-supplied script is the same as not terminating. */
        SCRIPT_ERROR_OUT_OF_STEPS,
        /** <code>ScriptError::UnknownName</code>: A name the subset does not define. */
        SCRIPT_ERROR_UNKNOWN_NAME,
        /** <code>ScriptError::UnknownMember</code>: A member the subset does not define on that value. */
        SCRIPT_ERROR_UNKNOWN_MEMBER,
        /** <code>ScriptError::NotCallable</code>: A call to something that is not a function. */
        SCRIPT_ERROR_NOT_CALLABLE,
        /** <code>ScriptError::BadArgument</code>: An argument of the wrong shape, or a missing one. */
        SCRIPT_ERROR_BAD_ARGUMENT,
        /** <code>ScriptError::NoSuchField</code>: A field name that is not in the form (12.7.3.2). */
        SCRIPT_ERROR_NO_SUCH_FIELD,
        /** <code>ScriptError::FieldRefused</code>: The host refused the write — read-only, over <code>/MaxLen</code>, or not an option the field offers. */
        SCRIPT_ERROR_FIELD_REFUSED,
        /** <code>ScriptError::NotAssignable</code>: Assignment to something that is not a place a value can go. */
        SCRIPT_ERROR_NOT_ASSIGNABLE,
        /** <code>ScriptError::NotStorable</code>: A value that is not a finite number where one is required, or a value with no sensible text form to store. */
        SCRIPT_ERROR_NOT_STORABLE,
        /** <code>ScriptError::StringTooLong</code>: A string past <code>crate::limits::MAX_SCRIPT_STRING</code>. */
        SCRIPT_ERROR_STRING_TOO_LONG,
        /** <code>ScriptError::ArrayTooLong</code>: An array past <code>crate::limits::MAX_SCRIPT_ARRAY</code>. */
        SCRIPT_ERROR_ARRAY_TOO_LONG,
        /** <code>ScriptError::TooManyVars</code>: More variables than <code>crate::limits::MAX_SCRIPT_VARS</code>. */
        SCRIPT_ERROR_TOO_MANY_VARS,
        /** <code>ScriptError::NotADefinition</code>: Something at document scope that is not a function definition (7.7.4). */
        SCRIPT_ERROR_NOT_A_DEFINITION,
        /** <code>ScriptError::Recursion</code>: A function that calls itself, directly or through another. */
        SCRIPT_ERROR_RECURSION,
        /** <code>ScriptError::TooManyFunctions</code>: More document-level functions than <code>crate::limits::MAX_SCRIPT_FUNCTIONS</code>. */
        SCRIPT_ERROR_TOO_MANY_FUNCTIONS,
        /** <code>TreeWriteError::DuplicateName</code>: Two entries carry this name. 7.9.6 maps each key to one value, and a reader given two finds whichever its search happens to reach first, so which one the caller meant is a decision for the caller, not a policy to hide here. */
        TREE_WRITE_ERROR_DUPLICATE_NAME,
        /** <code>TreeWriteError::DuplicateNumber</code>: Two entries carry this number (7.9.7), for the same reason. */
        TREE_WRITE_ERROR_DUPLICATE_NUMBER,
        /** <code>TreeWriteError::TooManyEntries</code>: More entries than <code>limits::MAX_TREE_ENTRIES</code>, past which this repository's own reader stops and warns. Writing a tree that reads back truncated would be a file that looks complete and is not. */
        TREE_WRITE_ERROR_TOO_MANY_ENTRIES,
        /** <code>TreeWriteError::ReadShort</code>: The document's own tree, whose entries the new one was to hold as well, is longer or deeper than this repository's reader walks. What it does not read would be gone from the new tree. */
        TREE_WRITE_ERROR_READ_SHORT,
        /** <code>ContentTextError</code>: Why a content text makes no pages, and where in it (<code>crate::DocumentBuilder::add_content_text</code>). */
        CONTENT_TEXT_ERROR,
        /** <code>DestinationError::Profile</code>: <code>Profile::parse</code> refuses the bytes, for its reason. */
        DESTINATION_ERROR_PROFILE,
        /** <code>DestinationError::NoOutputDirection</code>: Nothing takes the connection space to the device: no <code>B2A*</code> table or <code>B2D*</code> tag, and no matrix or curve that inverts. */
        DESTINATION_ERROR_NO_OUTPUT_DIRECTION,
        /** <code>DestinationError::DataSpace</code>: A data space other than <code>GRAY</code>, <code>RGB </code> and <code>CMYK</code>, by its signature: no layout holds its components. */
        DESTINATION_ERROR_DATA_SPACE,
        /** <code>DestinationError::Class</code>: A device link, an abstract or a named-colour profile, by its class, which has no device side to render to. */
        DESTINATION_ERROR_CLASS,
        /** <code>ImagePagesError</code>: Why <code>DocumentBuilder::add_image_pages</code> added no page. */
        IMAGE_PAGES_ERROR,
        /** <code>PictureError::UnknownFormat</code>: Its first bytes are those of no format there is a reader for. */
        PICTURE_ERROR_UNKNOWN_FORMAT,
        /** <code>PictureError::NoPicture</code>: The file has no picture of that number. */
        PICTURE_ERROR_NO_PICTURE,
        /** <code>PictureError::Damaged</code>: The file ends before the picture does, or some of the picture does not read. */
        PICTURE_ERROR_DAMAGED,
        /** <code>PictureError::Refused</code>: The picture does not read, or is of a kind that no document holds. */
        PICTURE_ERROR_REFUSED,
        /** <code>PngReadError::Refused</code>: The decoder refused the file, and this is its own reason: a signature that is not PNG's, a header Table 11.1 does not permit, a critical chunk with a bad CRC or one this build does not know, no image data, or a raster past the sample budget. */
        PNG_READ_ERROR_REFUSED,
        /** <code>PngReadError::Incomplete</code>: The raster ended before the height its header declares, so the rows that never arrived would be zeroes rather than pixels. */
        PNG_READ_ERROR_INCOMPLETE,
        /** <code>ProofError::Profile</code>: <code>Profile::parse</code> refuses the bytes, for its reason. */
        PROOF_ERROR_PROFILE,
        /** <code>ProofError::NoOutputDirection</code>: Nothing takes the connection space to the device: no <code>B2A*</code> table or <code>B2D*</code> tag, and no matrix or curve that inverts — an input profile carrying <code>A2B*</code> tables alone, or a matrix with no inverse. */
        PROOF_ERROR_NO_OUTPUT_DIRECTION,
        /** <code>ProofError::NoInputDirection</code>: Nothing takes the device to the display: no <code>A2B*</code> table of the data space's channels, and no matrix/TRC or grey model. */
        PROOF_ERROR_NO_INPUT_DIRECTION,
        /** <code>ProofError::DataSpace</code>: A data space other than <code>GRAY</code>, <code>RGB </code> and <code>CMYK</code>, by its signature: no canvas holds its components. */
        PROOF_ERROR_DATA_SPACE,
        /** <code>ProofError::Class</code>: A device link, an abstract or a named-colour profile, by its class, which has no device side to proof. */
        PROOF_ERROR_CLASS,
        /** <code>TooManySpots</code>: A plates canvas asked for with more spot channels than <code>MAX_SPOT_PLATES</code>: refused by name rather than clamped, because which spots to keep is the caller's plan and not this crate's to choose. */
        TOO_MANY_SPOTS,
        /** <code>FontMetricsError::NotAFont</code>: No reader of this engine takes the bytes as a font program. */
        FONT_METRICS_ERROR_NOT_A_FONT,
        /** <code>FontMetricsError::NoSuchFace</code>: A collection has no face of the index asked for. */
        FONT_METRICS_ERROR_NO_SUCH_FACE,
        /** <code>FontMetricsError::Container</code>: A WOFF or WOFF 2.0 container that does not decode within its limit. */
        FONT_METRICS_ERROR_CONTAINER,
        /** <code>FontMetricsError::NotEmbedded</code>: The document embeds no program for the font. */
        FONT_METRICS_ERROR_NOT_EMBEDDED,
        /** <code>FontMetricsError::Undecodable</code>: The document's program stream does not decode. */
        FONT_METRICS_ERROR_UNDECODABLE,
        /** <code>ToUnicodeError::NotAFont</code>: The object is no font a content stream selects (9.5): it is no dictionary, or its <code>/Subtype</code> is not that of a simple font or of a Type 0 font. A composite font's descendant is one of these. */
        TO_UNICODE_ERROR_NOT_A_FONT,
        /** <code>ToUnicodeError::EncodingUnread</code>: The font is a composite one whose <code>/Encoding</code> is no CMap this build reads (9.7.5), so that which codes a string of it shows is not known, and neither is what a CMap over them would say. */
        TO_UNICODE_ERROR_ENCODING_UNREAD,
        /** <code>ToUnicodeError::TooLarge</code>: What the font would state is more than a <code>/ToUnicode</code> is written with: more than 65 536 codes, or a million UTF-16 units of text; or finding out what it states already is too dear. */
        TO_UNICODE_ERROR_TOO_LARGE,
        /** <code>ocr::ImportError::NotRecognised</code>: The file is none of hOCR, ALTO and PAGE XML. */
        OCR_IMPORT_ERROR_NOT_RECOGNISED,
        /** <code>ocr::ImportError::Markup</code>: Markup the reader refuses, with the reader's own refusal: an ALTO or PAGE XML file that is not well-formed, an hOCR file past the HTML parser's caps, or a document type declaration with an internal subset in a file that holds no hOCR page. */
        OCR_IMPORT_ERROR_MARKUP,
        /** <code>ocr::ImportError::PageWithoutExtent</code>: A page with no extent — an <code>ocr_page</code> with no <code>bbox</code>, an ALTO <code>Page</code> with no <code>WIDTH</code> or <code>HEIGHT</code>, a PAGE XML <code>Page</code> with no <code>imageWidth</code> or <code>imageHeight</code>, or one whose extent has no area — named by its position in the file: no layer can place a page it cannot measure. */
        OCR_IMPORT_ERROR_PAGE_WITHOUT_EXTENT,
        /** <code>ocr::ImportError::UnknownUnit</code>: An ALTO <code>MeasurementUnit</code> other than <code>pixel</code>, <code>mm10</code> and <code>inch1200</code>. */
        OCR_IMPORT_ERROR_UNKNOWN_UNIT,
        /** <code>ocr::LayerError::NoSuchPage</code>: The document the editor edits has no such page. */
        LAYER_ERROR_NO_SUCH_PAGE,
        /** <code>ocr::LayerError::NoArea</code>: The imported page's extent, the rectangle named, or the page's crop box has no area, or is not finite: nothing can be mapped onto it. */
        LAYER_ERROR_NO_AREA,
        /** <code>ocr::LayerError::TooManyCharacters</code>: The page's words hold more distinct characters than <code>MAX_LAYER_CHARACTERS</code>. */
        LAYER_ERROR_TOO_MANY_CHARACTERS,
        /** <code>ArchiveRefusal::NotAZip</code>: A container this build does not read: a RAR of version 4, or a 7z that is packed by a method there is no decoder for. Bytes that are opened as one container and are another's, or none's, are refused so too. */
        ARCHIVE_REFUSAL_NOT_A_ZIP,
        /** <code>ArchiveRefusal::Damaged</code>: The central directory could not be located and no local header was found either. */
        ARCHIVE_REFUSAL_DAMAGED,
        /** <code>ArchiveRefusal::Encrypted</code>: Every entry that could have been a page is encrypted, so there is nothing to page. Neither ZipCrypto nor the AES extensions are in scope. */
        ARCHIVE_REFUSAL_ENCRYPTED,
        /** <code>ArchiveRefusal::MultiDisk</code>: Spanned or multi-disk. The fragment that happens to be here is not the archive. */
        ARCHIVE_REFUSAL_MULTI_DISK,
        /** <code>ArchiveRefusal::Zip64OutOfBounds</code>: A Zip64 field declares a size or offset the archive cannot contain. */
        ARCHIVE_REFUSAL_ZIP64_OUT_OF_BOUNDS,
        /** <code>ArchiveRefusal::NoImages</code>: A valid archive holding not one image entry. */
        ARCHIVE_REFUSAL_NO_IMAGES,
        /** <code>ArchiveRefusal::TooLarge</code>: A bound was spent: <code>MAX_CBZ_PAGES</code>, <code>MAX_SYNTHESISED_PDF</code>, <code>crate::xps::MAX_XPS_PARTS</code>, <code>crate::xps::MAX_XPS_PAGES</code>, or one of the archive reader's own. */
        ARCHIVE_REFUSAL_TOO_LARGE,
        /** <code>ArchiveRefusal::UnreadablePackage</code>: An OPC package that claims to be an XPS and whose own structure will not read. */
        ARCHIVE_REFUSAL_UNREADABLE_PACKAGE,
        /** <code>ArchiveRefusal::Interleaved</code>: An interleaved package whose pieces (OPC 7.2.4's <code>…/[0].piece</code> items) do not assemble into a part: a piece number missing or repeated, no <code>.last</code> piece or one that is not the highest, a number with a leading zero, or a part stored both whole and in pieces. */
        ARCHIVE_REFUSAL_INTERLEAVED,
        /** <code>ArchiveRefusal::InvalidPartName</code>: A package holding an item that is not a part name (OPC 6.2.2.2) and is not the content-types item. */
        ARCHIVE_REFUSAL_INVALID_PART_NAME,
        /** <code>ArchiveRefusal::AmbiguousPartNames</code>: A package holding two part names equal under OPC 6.2.2.3's ASCII case folding, or one name derivable from another — <code>/a</code> beside <code>/A</code>, or <code>/segment1</code> beside <code>/segment1/segment2</code>. */
        ARCHIVE_REFUSAL_AMBIGUOUS_PART_NAMES,
        /** <code>ArchiveRefusal::NoFixedPages</code>: An XPS whose fixed payload names no page: a <code>FixedDocumentSequence</code> that will not read or names no document, or a document set that names no <code>PageContent</code> between them. */
        ARCHIVE_REFUSAL_NO_FIXED_PAGES,
        /** <code>ArchiveRefusal::UnreadableContainer</code>: An OCF container whose own <code>META-INF</code> will not read. */
        ARCHIVE_REFUSAL_UNREADABLE_CONTAINER,
        /** <code>ArchiveRefusal::RootfileMissing</code>: A container naming a package document the book does not hold. */
        ARCHIVE_REFUSAL_ROOTFILE_MISSING,
        /** <code>ArchiveRefusal::EncryptedResources</code>: A book that has no page to read because it is encrypted rather than obfuscated: its package document is, or content documents of its spine are and no other can be read. */
        ARCHIVE_REFUSAL_ENCRYPTED_RESOURCES,
        /** <code>ArchiveRefusal::UnpaginatedBook</code>: An EPUB: recognised, read as far as its container goes, and not laid out. */
        ARCHIVE_REFUSAL_UNPAGINATED_BOOK,
        /** <code>ArchiveRefusal::UnreadablePackageDocument</code>: A book whose package document will not read. */
        ARCHIVE_REFUSAL_UNREADABLE_PACKAGE_DOCUMENT,
        /** <code>ArchiveRefusal::UnsupportedPackageVersion</code>: A package document declaring a version this build does not read. */
        ARCHIVE_REFUSAL_UNSUPPORTED_PACKAGE_VERSION,
        /** <code>ArchiveRefusal::EmptySpine</code>: A package document whose spine holds no <code>itemref</code>. */
        ARCHIVE_REFUSAL_EMPTY_SPINE,
        /** <code>ComicInfoDefect::TooLarge</code>: Past <code>MAX_COMIC_INFO_BYTES</code>, so the parse was never attempted. */
        COMIC_INFO_DEFECT_TOO_LARGE,
        /** <code>ComicInfoDefect::EntryRefused</code>: The container would not hand the entry's bytes over: encrypted, a checksum failure, a compression method not read here, a tar entry that is not a file. */
        COMIC_INFO_DEFECT_ENTRY_REFUSED,
        /** <code>ComicInfoDefect::Unreadable</code>: Markup that is not well formed, an encoding that will not decode, a document type declaration, or one of <code>tinker-pdf-xml</code>'s four caps. */
        COMIC_INFO_DEFECT_UNREADABLE,
        /** <code>ComicInfoDefect::NotComicInfo</code>: Well-formed markup whose root element is not <code>ComicInfo</code>. */
        COMIC_INFO_DEFECT_NOT_COMIC_INFO,
        /** <code>XmlError::NotUtf8</code>: The bytes are not UTF-8, and nothing said they were anything else. */
        XML_ERROR_NOT_UTF8,
        /** <code>XmlError::NotUtf16</code>: A byte order mark said UTF-16 and the units are not valid UTF-16: an odd length, or a lone surrogate. */
        XML_ERROR_NOT_UTF16,
        /** <code>XmlError::UnsupportedEncoding</code>: An encoding this crate does not decode, named in the declaration or by a UTF-32 byte order mark. UTF-8 and UTF-16 are the two XML requires. */
        XML_ERROR_UNSUPPORTED_ENCODING,
        /** <code>XmlError::UnsupportedVersion</code>: <code>version</code> in the XML declaration is not <code>1.0</code>. XML 1.1 has a different <code>Char</code> production and different line-end rules; refusing it by name is honest where reading it as 1.0 would be a guess. */
        XML_ERROR_UNSUPPORTED_VERSION,
        /** <code>XmlError::IllegalCharacter</code>: A character §2.2's <code>Char</code> production does not admit — a NUL, a C0 control other than tab, newline and carriage return, <code>U+FFFE</code> or <code>U+FFFF</code>. */
        XML_ERROR_ILLEGAL_CHARACTER,
        /** <code>XmlError::Unterminated</code>: A construct began and the input ended before it did. */
        XML_ERROR_UNTERMINATED,
        /** <code>XmlError::DoctypeUnsupported</code>: **<code>&lt;!DOCTYPE</code>.** Refused before one byte past it is read, per ECMA-388 9.3.2 [M2.71]. This is the variant billion laughs, the quadratic-blowup variant, an external entity and an internal-subset parameter entity are each refused as — none of them reaches a cap, because none of them reaches the grammar that would expand it. */
        XML_ERROR_DOCTYPE_UNSUPPORTED,
        /** <code>XmlError::InternalSubset</code>: **<code>[</code>.** A document type declaration's internal subset, under <code>Doctype::SkipExternalId</code>, refused at the bracket with nothing inside it read. */
        XML_ERROR_INTERNAL_SUBSET,
        /** <code>XmlError::MalformedDoctype</code>: A document type declaration under <code>Doctype::SkipExternalId</code> whose shape is not <code>'&lt;!DOCTYPE' S Name (S ExternalID)? S? '&gt;'</code> — an external identifier keyword that is not exactly <code>PUBLIC</code> or <code>SYSTEM</code>, a <code>PUBLIC</code> with one literal rather than two, an unquoted literal, or anything but <code>&gt;</code> where the declaration should end. */
        XML_ERROR_MALFORMED_DOCTYPE,
        /** <code>XmlError::MisplacedDoctype</code>: A document type declaration where §2.8's prolog has no room for one: inside the root element, after it, or a second one before it. Under <code>Doctype::SkipExternalId</code> only — <code>Doctype::Refuse</code> answers <code>Error::DoctypeUnsupported</code> in all four places, since it never asks where the declaration is. */
        XML_ERROR_MISPLACED_DOCTYPE,
        /** <code>XmlError::MarkupDeclaration</code>: <code>&lt;!ENTITY</code>, <code>&lt;!ELEMENT</code>, <code>&lt;!ATTLIST</code> or <code>&lt;!NOTATION</code> outside a document type declaration, which is the only place any of them may appear. */
        XML_ERROR_MARKUP_DECLARATION,
        /** <code>XmlError::MalformedDeclaration</code>: The XML declaration is not <code>&lt;?xml version="1.0" …?&gt;</code>: a pseudo-attribute out of order, one that is not one of the three, or a missing <code>?&gt;</code> — or an <code>encoding</code> that is not an <code>EncName</code> (XML 1.0 [81]: a letter, then letters, digits, <code>.</code>, <code>_</code> and <code>-</code>), such as <code> utf-8</code> with white space in it, or the Encoding Standard's <code>866</code>. */
        XML_ERROR_MALFORMED_DECLARATION,
        /** <code>XmlError::ReservedTarget</code>: A processing instruction whose target is <code>xml</code> in any case, which XML reserves. */
        XML_ERROR_RESERVED_TARGET,
        /** <code>XmlError::MalformedName</code>: Not a <code>Name</code> (§2.3), or a qualified name with an empty half or two colons. */
        XML_ERROR_MALFORMED_NAME,
        /** <code>XmlError::MalformedTag</code>: A tag whose syntax is not <code>&lt;name (S attribute)* S? ('/')? &gt;</code> — most often two attributes with no whitespace between them. */
        XML_ERROR_MALFORMED_TAG,
        /** <code>XmlError::ExpectedEquals</code>: An attribute name with no <code>=</code> after it. */
        XML_ERROR_EXPECTED_EQUALS,
        /** <code>XmlError::UnquotedAttributeValue</code>: An attribute value that does not begin with <code>"</code> or <code>'</code>. */
        XML_ERROR_UNQUOTED_ATTRIBUTE_VALUE,
        /** <code>XmlError::LessThanInAttributeValue</code>: A literal <code>&lt;</code> inside an attribute value, which §3.1 forbids. Usually the real fault is a start tag whose <code>&gt;</code> is missing. */
        XML_ERROR_LESS_THAN_IN_ATTRIBUTE_VALUE,
        /** <code>XmlError::MismatchedEndTag</code>: <code>&lt;/b&gt;</code> where <code>&lt;/a&gt;</code> was owed, or an end tag with nothing open. */
        XML_ERROR_MISMATCHED_END_TAG,
        /** <code>XmlError::DuplicateAttribute</code>: Two attributes on one element with the same name — either the same qualified name, or two different prefixes bound to the same namespace (Namespaces §5.3, which is the half a raw-name comparison misses). */
        XML_ERROR_DUPLICATE_ATTRIBUTE,
        /** <code>XmlError::UndeclaredPrefix</code>: A prefix used and never bound in scope, or one bound and then undeclared by an enclosing element's <code>xmlns:p=""</code>. */
        XML_ERROR_UNDECLARED_PREFIX,
        /** <code>XmlError::ReservedNamespace</code>: A declaration Namespaces reserves: <code>xmlns:xmlns</code>, <code>xmlns:xml</code> bound to anything but the XML namespace, any other prefix bound to the XML or xmlns namespace, or <code>xmlns</code> used as a prefix in a name. */
        XML_ERROR_RESERVED_NAMESPACE,
        /** <code>XmlError::UnknownEntity</code>: A reference to an entity nothing declared: not one of the five predefined ones, and — in a document whose declaration names an XHTML 1.x DTD (<code>XHTML_PUBLIC_IDENTIFIERS</code>) — not one of the 253 that DTD declares either. Refused rather than guessed at, by a name that says the entity was never declared rather than that the markup is broken. */
        XML_ERROR_UNKNOWN_ENTITY,
        /** <code>XmlError::BadCharacterReference</code>: A numeric character reference naming a surrogate, a value past <code>U+10FFFF</code>, or a scalar §2.2 does not admit. */
        XML_ERROR_BAD_CHARACTER_REFERENCE,
        /** <code>XmlError::TextBeforeRoot</code>: Character data before the root element, which the prolog has no room for. */
        XML_ERROR_TEXT_BEFORE_ROOT,
        /** <code>XmlError::ContentAfterRoot</code>: Anything but whitespace, a comment or a processing instruction after the root element's end tag — a second root, most often. */
        XML_ERROR_CONTENT_AFTER_ROOT,
        /** <code>XmlError::NoRootElement</code>: The input held a prolog and no element. */
        XML_ERROR_NO_ROOT_ELEMENT,
        /** <code>XmlError::DepthCap</code>: <code>Limits::max_depth</code>. Per part, and not the total. */
        XML_ERROR_DEPTH_CAP,
        /** <code>XmlError::AttributeCap</code>: <code>Limits::max_attributes</code>. Per element, and not the total. */
        XML_ERROR_ATTRIBUTE_CAP,
        /** <code>XmlError::NameCap</code>: <code>Limits::max_name_len</code>. Per name, and not the total. */
        XML_ERROR_NAME_CAP,
        /** <code>XmlError::TokenCap</code>: <code>Limits::max_tokens</code>. **The total**, which a per-item cap is not. */
        XML_ERROR_TOKEN_CAP,
        /** <code>XmlError::FormattingCap</code>: <code>limits::MAX_HTML_ACTIVE_FORMATTING</code>: HTML's list of active formatting elements, which only <code>html</code>'s tree builder keeps. */
        XML_ERROR_FORMATTING_CAP,
        /** <code>XmlError::CloneCap</code>: <code>limits::MAX_HTML_CLONE_BYTES</code>: the attribute bytes <code>html</code>'s tree builder copies onto clones of formatting elements. A total, per parse. */
        XML_ERROR_CLONE_CAP,
        /** <code>cbz::RarEntryError::NoSuchEntry</code>: No entry with that index. A caller's bug rather than a file's. */
        RAR_ENTRY_ERROR_NO_SUCH_ENTRY,
        /** <code>cbz::RarEntryError::NotAFile</code>: A directory, or a service record. Neither holds file data. */
        RAR_ENTRY_ERROR_NOT_A_FILE,
        /** <code>cbz::RarEntryError::Compressed</code>: An entry compressed with RAR 5 methods 1 to 5. */
        RAR_ENTRY_ERROR_COMPRESSED,
        /** <code>cbz::RarEntryError::Solid</code>: An entry whose dictionary is the entry before it. */
        RAR_ENTRY_ERROR_SOLID,
        /** <code>cbz::RarEntryError::Encrypted</code>: An entry whose data is enciphered. */
        RAR_ENTRY_ERROR_ENCRYPTED,
        /** <code>cbz::RarEntryError::Truncated</code>: The archive ends before the entry's declared size. */
        RAR_ENTRY_ERROR_TRUNCATED,
        /** <code>cbz::RarEntryError::CrcMismatch</code>: The recorded CRC-32 does not match the bytes. */
        RAR_ENTRY_ERROR_CRC_MISMATCH,
        /** <code>cbz::RarError::NotARar</code>: No RAR signature at offset zero. */
        RAR_ERROR_NOT_A_RAR,
        /** <code>cbz::RarError::Rar4</code>: The RAR 4 signature, which this build recognises and does not read. */
        RAR_ERROR_RAR4,
        /** <code>cbz::RarError::MultiVolume</code>: One volume of a multi-volume set. */
        RAR_ERROR_MULTI_VOLUME,
        /** <code>cbz::RarError::Encrypted</code>: An encrypted archive: the headers themselves are enciphered, so there is nothing to walk. */
        RAR_ERROR_ENCRYPTED,
        /** <code>cbz::RarError::FirstHeaderCorrupt</code>: The first header does not checksum, so there is no chain to follow. */
        RAR_ERROR_FIRST_HEADER_CORRUPT,
        /** <code>cbz::RarError::TooManyEntries</code>: Past <code>Limits::max_entries</code>. */
        RAR_ERROR_TOO_MANY_ENTRIES,
        /** <code>cbz::SevenZipEntryError::NoSuchEntry</code>: No entry with that index. A caller's bug rather than a file's. */
        SEVEN_ZIP_ENTRY_ERROR_NO_SUCH_ENTRY,
        /** <code>cbz::SevenZipEntryError::NotAFile</code>: A directory, or an "anti-file" (a deletion marker in an incremental archive). Neither holds bytes. */
        SEVEN_ZIP_ENTRY_ERROR_NOT_A_FILE,
        /** <code>cbz::SevenZipEntryError::FolderFailed</code>: The folder this entry lives in would not decompress. */
        SEVEN_ZIP_ENTRY_ERROR_FOLDER_FAILED,
        /** <code>cbz::SevenZipEntryError::Bzip2Failed</code>: The folder's bzip2 stream would not decode — the same sentence as <code>EntryError::FolderFailed</code> for coder <code>040202</code>, carrying bzip2's own reason, which includes its block and stream CRCs failing. */
        SEVEN_ZIP_ENTRY_ERROR_BZIP2_FAILED,
        /** <code>cbz::SevenZipEntryError::PpmdFailed</code>: The folder's PPMd stream would not decode, carrying the model's reason — properties outside 7-Zip's ranges, an arena past the cap, or a stream the model cannot follow. */
        SEVEN_ZIP_ENTRY_ERROR_PPMD_FAILED,
        /** <code>cbz::SevenZipEntryError::Bcj2Failed</code>: The folder's BCJ2 streams are not ones BCJ2's encoder wrote: its decision stream does not start as a range-coded stream (its first byte is not zero, or its initial code is <code>FFFFFFFF</code>), or the header declares the streams other coders decode for it longer than its output could have read — main, call and jump past the output and three bytes between them, or the decisions past the output and five. The second is refused before any of those streams is decoded. (One of BCJ2's streams running out before its output is <code>EntryError::Truncated</code>.) */
        SEVEN_ZIP_ENTRY_ERROR_BCJ2_FAILED,
        /** <code>cbz::SevenZipEntryError::CrcMismatch</code>: The folder decompressed and this entry's CRC-32 does not match what the archive recorded. */
        SEVEN_ZIP_ENTRY_ERROR_CRC_MISMATCH,
        /** <code>cbz::SevenZipEntryError::Truncated</code>: The folder decompressed to fewer bytes than the substream table says this entry occupies. */
        SEVEN_ZIP_ENTRY_ERROR_TRUNCATED,
        /** <code>cbz::SevenZipEntryError::UnsupportedCoder</code>: The archive's coder is one this build does not implement, discovered at read rather than at open because another folder was readable. */
        SEVEN_ZIP_ENTRY_ERROR_UNSUPPORTED_CODER,
        /** <code>cbz::SevenZipEntryError::TooLarge</code>: The folder's output is past <code>Limits::max_unpacked</code>. */
        SEVEN_ZIP_ENTRY_ERROR_TOO_LARGE,
        /** <code>cbz::SevenZipError::NotA7z</code>: No <code>7z\xBC\xAF\x27\x1C</code> at offset zero, or a file too short to hold a signature header. */
        SEVEN_ZIP_ERROR_NOT_A7Z,
        /** <code>cbz::SevenZipError::StartHeaderCorrupt</code>: The start header's own CRC-32 does not match, so the offset and length of the real header cannot be trusted to point anywhere. */
        SEVEN_ZIP_ERROR_START_HEADER_CORRUPT,
        /** <code>cbz::SevenZipError::HeaderOutOfRange</code>: The header is past <code>Limits::max_unpacked</code>, or points outside the file. */
        SEVEN_ZIP_ERROR_HEADER_OUT_OF_RANGE,
        /** <code>cbz::SevenZipError::BadHeader</code>: The header decompressed but is not the grammar — a property id out of place, a count that does not match, a <code>NUMBER</code> that runs off the end. */
        SEVEN_ZIP_ERROR_BAD_HEADER,
        /** <code>cbz::SevenZipError::HeaderCrcMismatch</code>: The header's own CRC-32 does not match. */
        SEVEN_ZIP_ERROR_HEADER_CRC_MISMATCH,
        /** <code>cbz::SevenZipError::TooManyEntries</code>: Past <code>Limits::max_entries</code>, <code>Limits::max_folders</code> or <code>Limits::max_coders</code>. */
        SEVEN_ZIP_ERROR_TOO_MANY_ENTRIES,
        /** <code>cbz::SevenZipError::UnsupportedCoder</code>: A coder this build does not implement, by its 7z method id. */
        SEVEN_ZIP_ERROR_UNSUPPORTED_CODER,
        /** <code>cbz::SevenZipError::Encrypted</code>: AES-256 (<code>06F10701</code>). A named non-goal, shared with <code>tinker-pdf-zip</code>. */
        SEVEN_ZIP_ERROR_ENCRYPTED,
        /** <code>cbz::SevenZipError::NotAChain</code>: A folder whose coder graph is not a tree this build can walk: a coder with more than one output, an in-stream fed twice or by nothing, a bind pair naming a stream that does not exist, a cycle, or a coder this build reads declaring stream counts that are not its own (BCJ2 has four inputs, every other coder one). */
        SEVEN_ZIP_ERROR_NOT_A_CHAIN,
        /** <code>cbz::SevenZipError::HeaderNotDecodable</code>: The header decompressed to something, and it was not a header. */
        SEVEN_ZIP_ERROR_HEADER_NOT_DECODABLE,
        /** <code>cbz::TarEntryError::NoSuchEntry</code>: No entry with that index. A caller's bug rather than a file's. */
        TAR_ENTRY_ERROR_NO_SUCH_ENTRY,
        /** <code>cbz::TarEntryError::Sparse</code>: A sparse file (GNU type <code>S</code>, or PAX <code>GNU.sparse.*</code>). */
        TAR_ENTRY_ERROR_SPARSE,
        /** <code>cbz::TarEntryError::MultiVolume</code>: A multi-volume continuation (GNU type <code>M</code>). The fragment that happens to be here is not the file. */
        TAR_ENTRY_ERROR_MULTI_VOLUME,
        /** <code>cbz::TarEntryError::NotAFile</code>: An entry that holds no file data: a directory, a link, a device node, or a type flag this build does not know. */
        TAR_ENTRY_ERROR_NOT_A_FILE,
        /** <code>cbz::TarEntryError::Truncated</code>: The archive ends before the entry's declared size. */
        TAR_ENTRY_ERROR_TRUNCATED,
        /** <code>cbz::TarError::NotATar</code>: The first header carries no <code>ustar</code> magic, or the file is shorter than one header block. */
        TAR_ERROR_NOT_A_TAR,
        /** <code>cbz::TarError::TooManyEntries</code>: Past <code>Limits::max_entries</code>. */
        TAR_ERROR_TOO_MANY_ENTRIES,
        /** <code>cbz::ZipEntryError::NoSuchEntry</code>: No entry with that index. A caller's bug rather than a file's. */
        ZIP_ENTRY_ERROR_NO_SUCH_ENTRY,
        /** <code>cbz::ZipEntryError::Encrypted</code>: General-purpose bit 0. ZipCrypto and the AES extensions are non-goals. */
        ZIP_ENTRY_ERROR_ENCRYPTED,
        /** <code>cbz::ZipEntryError::UnsupportedMethod</code>: A compression method other than stored or deflated, named — or method 14, 12 or 93 through <code>Archive::read</code>, which carries no decoder for any of them, and 12 or 93 through <code>Archive::read_with</code>, whose decoder is LZMA's alone. */
        ZIP_ENTRY_ERROR_UNSUPPORTED_METHOD,
        /** <code>cbz::ZipEntryError::LzmaHeader</code>: A method-14 entry whose APPNOTE 5.8.8 header is not one an LZMA decoder can start from: shorter than its nine bytes, a properties size other than five, or a <code>lc</code>/<code>lp</code>/<code>pb</code> byte outside the range the format can encode (or, from the decoder, one whose <code>lc + lp</code> is past 4). */
        ZIP_ENTRY_ERROR_LZMA_HEADER,
        /** <code>cbz::ZipEntryError::NoChecksum</code>: The archive recorded no CRC for this entry that could be found, so there is nothing to check the bytes against and they are not handed back unchecked. */
        ZIP_ENTRY_ERROR_NO_CHECKSUM,
        /** <code>cbz::ZipEntryError::LocalHeaderLost</code>: The local file header the directory pointed at is not there. */
        ZIP_ENTRY_ERROR_LOCAL_HEADER_LOST,
        /** <code>cbz::ZipEntryError::Truncated</code>: The entry's data runs past the end of the archive, or its deflate stream ended in the middle of a block. */
        ZIP_ENTRY_ERROR_TRUNCATED,
        /** <code>cbz::ZipEntryError::Corrupt</code>: The deflate stream was structurally invalid. */
        ZIP_ENTRY_ERROR_CORRUPT,
        /** <code>cbz::ZipEntryError::UnsupportedFeature</code>: A method-12 or method-93 stream asking for a feature of its own format that the decoder handed to <code>Archive::read_coded</code> refuses by name — see <code>MethodFeature</code>. */
        ZIP_ENTRY_ERROR_UNSUPPORTED_FEATURE,
        /** <code>cbz::ZipEntryError::OversizedStream</code>: The stream had more to give than the entry's declared uncompressed size. The declaration is what bounded the decode, so the excess is evidence the declaration was a lie rather than a size to allocate for. */
        ZIP_ENTRY_ERROR_OVERSIZED_STREAM,
        /** <code>cbz::ZipEntryError::SizeMismatch</code>: What came out is not the length that was declared. */
        ZIP_ENTRY_ERROR_SIZE_MISMATCH,
        /** <code>cbz::ZipEntryError::ChecksumMismatch</code>: The CRC-32 of the data is not the one the archive recorded. **The entry is refused, not warned about**: this is the only check that is ever made of bytes that are passed through untouched. */
        ZIP_ENTRY_ERROR_CHECKSUM_MISMATCH,
        /** <code>cbz::ZipEntryError::EntryTooLarge</code>: The entry's declared size is at or past <code>Limits::max_entry_bytes</code>, so it was refused before anything was inflated. Per-entry, and not the archive's total. */
        ZIP_ENTRY_ERROR_ENTRY_TOO_LARGE,
        /** <code>cbz::ZipEntryError::ArchiveBudgetSpent</code>: <code>Limits::max_inflated_total</code> is spent. The archive's total, which a per-entry cap is not. */
        ZIP_ENTRY_ERROR_ARCHIVE_BUDGET_SPENT,
        /** <code>cbz::ZipError::NotAZip</code>: Not a ZIP at all: no end-of-central-directory record and no local file header anywhere in the bytes. */
        ZIP_ERROR_NOT_A_ZIP,
        /** <code>cbz::ZipError::Damaged</code>: ZIP structure is present and nothing could be recovered from it. */
        ZIP_ERROR_DAMAGED,
        /** <code>cbz::ZipError::MultiDisk</code>: Spanned or multi-disk. A disk number other than zero refuses the archive rather than reading the fragment that happens to be here. */
        ZIP_ERROR_MULTI_DISK,
        /** <code>cbz::ZipError::Zip64OutOfBounds</code>: A Zip64 locator or record declares a size or offset the archive cannot contain, or one this platform's <code>usize</code> cannot hold. */
        ZIP_ERROR_ZIP64_OUT_OF_BOUNDS,
        /** <code>cbz::ZipError::TooManyEntries</code>: More entries than <code>Limits::max_entries</code>. The archive is refused rather than truncated to the cap: a truncated entry list is a document with pages missing from the end and nothing saying so. */
        ZIP_ERROR_TOO_MANY_ENTRIES,
        /** <code>epub::obfuscation::KeyDefect::NoIdentifier</code>: The package document has no unique identifier, so §4.4.3's key has no input at all. */
        KEY_DEFECT_NO_IDENTIFIER,
        /** <code>epub::obfuscation::KeyDefect::IdentifierIsNotAUuid</code>: The unique identifier is not a UUID, which Adobe's algorithm requires and OCF's does not. */
        KEY_DEFECT_IDENTIFIER_IS_NOT_A_UUID,
        /** <code>epub::ocf::PathDefect::Empty</code>: Nothing, or nothing left after resolution. */
        PATH_DEFECT_EMPTY,
        /** <code>epub::ocf::PathDefect::TooLong</code>: Past <code>MAX_OCF_PATH_LEN</code>. */
        PATH_DEFECT_TOO_LONG,
        /** <code>epub::ocf::PathDefect::Absolute</code>: A leading <code>/</code>. §4.2.3's paths are relative to the container root and a container has no absolute one. */
        PATH_DEFECT_ABSOLUTE,
        /** <code>epub::ocf::PathDefect::Scheme</code>: The first segment carries a <code>:</code>, which is how a scheme is spelled — an <code>http:</code> or a <code>data:</code> reference names something outside the container, and this engine performs no I/O of any kind. */
        PATH_DEFECT_SCHEME,
        /** <code>epub::ocf::PathDefect::ClimbsOut</code>: A <code>..</code> that climbs above the container root. */
        PATH_DEFECT_CLIMBS_OUT,
        /** <code>epub::ocf::PathDefect::EmptySegment</code>: An empty segment: <code>a//b</code>, or a trailing <code>/</code> naming a directory. */
        PATH_DEFECT_EMPTY_SEGMENT,
        /** <code>epub::ocf::PathDefect::RestrictedCharacter</code>: One of §4.2.3's forbidden characters: <code>" * : &lt; &gt; ? \ |</code>, a C0 or C1 control, <code>DEL</code>, a <code>.</code> as a name's last character, or a <code>/</code> that arrived by percent-escape and would otherwise become a separator after the fact. */
        PATH_DEFECT_RESTRICTED_CHARACTER,
        /** <code>epub::package::FallbackDefect::NoFallback</code>: The item is not a content document and names no <code>fallback</code>. */
        FALLBACK_DEFECT_NO_FALLBACK,
        /** <code>epub::package::FallbackDefect::Unresolved</code>: A <code>fallback</code> names an <code>id</code> the manifest does not hold. */
        FALLBACK_DEFECT_UNRESOLVED,
        /** <code>epub::package::FallbackDefect::Cyclic</code>: The chain revisits an item it has already been through. */
        FALLBACK_DEFECT_CYCLIC,
        /** <code>epub::package::FallbackDefect::TooDeep</code>: The chain is longer than <code>MAX_EPUB_FALLBACK_DEPTH</code>. */
        FALLBACK_DEFECT_TOO_DEEP,
        /** <code>xps::opc::PackageDefect::Missing</code>: No part of that name — or the name was truncated by the archive reader, which makes it a different name from the one the package holds. */
        XPS_OPC_PACKAGE_DEFECT_MISSING,
        /** <code>xps::opc::PackageDefect::Entry</code>: The archive refused the entry: encrypted, a checksum failure, a truncation, a method OPC 7.3.6 forbids anyway. */
        XPS_OPC_PACKAGE_DEFECT_ENTRY,
        /** <code>xps::opc::PackageDefect::Unreadable</code>: The bytes are not the markup this part must hold. */
        XPS_OPC_PACKAGE_DEFECT_UNREADABLE,
        /** <code>xps::opc::PackageProblem::Interleaved</code>: Pieces (7.2.4) that do not assemble into a part: a piece number missing or repeated, no <code>.last</code> piece or one that is not the highest, a number with a leading zero, a piece name that is not one, or a part stored both whole and in pieces. Refused rather than half-assembled, since the package does not determine the part's bytes. An interleaved package whose pieces **do** assemble is read — see the module's header. */
        PACKAGE_PROBLEM_INTERLEAVED,
        /** <code>xps::opc::PackageProblem::InvalidPartName</code>: An item that is not a part name and is not the content-types item. */
        PACKAGE_PROBLEM_INVALID_PART_NAME,
        /** <code>xps::opc::PackageProblem::AmbiguousPartNames</code>: 6.2.2.3: two names equal under ASCII case folding, or one derivable from another. Refused rather than resolved to whichever came first, because "whichever came first" is directory order. */
        PACKAGE_PROBLEM_AMBIGUOUS_PART_NAMES,
        /** <code>xps::opc::PackageProblem::TooManyParts</code>: More parts than the cap allows. */
        PACKAGE_PROBLEM_TOO_MANY_PARTS,
        /** <code>ArticleError::NoCatalog</code>: The document has no catalog to list them. */
        ARTICLE_ERROR_NO_CATALOG,
        /** <code>ArticleError::NoBeads</code>: A thread with no bead, and Table 160 has each name its first. */
        ARTICLE_ERROR_NO_BEADS,
        /** <code>ArticleError::NoSuchPage</code>: A bead on a page that the document does not have. */
        ARTICLE_ERROR_NO_SUCH_PAGE,
        /** <code>ArticleError::NoArea</code>: A bead whose rectangle has no area, or a side that is no number. */
        ARTICLE_ERROR_NO_AREA,
        /** <code>AttachError::NoCatalog</code>: The trailer has no <code>/Root</code> naming a catalog. */
        ATTACH_ERROR_NO_CATALOG,
        /** <code>AttachError::NameTaken</code>: A file is already filed under this name. Two entries under one key is a tree a reader resolves by whichever it reaches first, so which file the caller meant is theirs to decide. */
        ATTACH_ERROR_NAME_TAKEN,
        /** <code>AttachError::NotAttached</code>: No file is filed under this name. */
        ATTACH_ERROR_NOT_ATTACHED,
        /** <code>AttachError::NameShared</code>: The document has more than one file filed under this name, and which of them is meant is not to be told by it. */
        ATTACH_ERROR_NAME_SHARED,
        /** <code>AttachError::Unreadable</code>: What is filed under this name has no bytes to read: the specification of a file that is not in the document, or a stream that is missing or that this build cannot decode. */
        ATTACH_ERROR_UNREADABLE,
        /** <code>AttachError::MimeType</code>: The MIME type is empty or carries a byte a name should not: a space, a control character or anything outside ASCII. */
        ATTACH_ERROR_MIME_TYPE,
        /** <code>AttachError::Date</code>: A date with a field out of range (7.9.4): a year outside 0 to 9999, a month outside 1 to 12, and so on. */
        ATTACH_ERROR_DATE,
        /** <code>AttachError::Tree</code>: The tree writer refused the entries: more than a reader walks, or a tree in the document that goes on past what is read of it. */
        ATTACH_ERROR_TREE,
        /** <code>CompareError::Unreadable</code>: One of them cannot be read: it is encrypted, and no password has opened it or no handler of this build does. */
        COMPARE_ERROR_UNREADABLE,
        /** <code>JournalError::NotKept</code>: The editor keeps no journal (<code>DocumentEditor::keep_journal</code>). */
        JOURNAL_ERROR_NOT_KEPT,
        /** <code>JournalError::Unfinished</code>: An operation has begun and not ended. */
        JOURNAL_ERROR_UNFINISHED,
        /** <code>JournalError::OtherBytes</code>: The journal is not one of these bytes. To write: they are neither what the editor's document was opened from nor an update of it. To read: they are not the ones the journal was written for. */
        JOURNAL_ERROR_OTHER_BYTES,
        /** <code>JournalError::WouldDecrypt</code>: It would write what came out of an encrypted document in the clear, beside a document that is not encrypted, or was not opened with its password. */
        JOURNAL_ERROR_WOULD_DECRYPT,
        /** <code>JournalError::Locked</code>: It is encrypted, and the document has not been opened with its password; or it was written of a document that had not been, and this one is. */
        JOURNAL_ERROR_LOCKED,
        /** <code>JournalError::NotAJournal</code>: It is no journal. */
        JOURNAL_ERROR_NOT_A_JOURNAL,
        /** <code>JournalError::Version</code>: It is one of another version, this one. */
        JOURNAL_ERROR_VERSION,
        /** <code>JournalError::Damaged</code>: It is not whole, or not as it was written. */
        JOURNAL_ERROR_DAMAGED,
        /** <code>JournalError::TooLarge</code>: It holds more than is read of one: an object larger than one of a document may be, or more objects than <code>limits::MAX_JOURNAL_STRUCTURE</code> lets it come to. */
        JOURNAL_ERROR_TOO_LARGE,
        /** <code>JournalError::SourceUnavailable</code>: The bytes of the document, which is streamed, cannot all be had from its source. */
        JOURNAL_ERROR_SOURCE_UNAVAILABLE,
        /** <code>MergeRefusal</code>: Which document was not put in, and why. None was. */
        MERGE_REFUSAL,
        /** <code>RepairError::Locked</code>: It is encrypted and no password has opened it: what its object streams hold cannot be found. */
        REPAIR_ERROR_LOCKED,
        /** <code>RepairError::NoObjects</code>: Not one object is found in it. */
        REPAIR_ERROR_NO_OBJECTS,
        /** <code>RepairError::SourceUnavailable</code>: The bytes of a streamed document cannot all be fetched. */
        REPAIR_ERROR_SOURCE_UNAVAILABLE,
        /** <code>SampleRefusal::NotAnImage</code>: The reference reaches no stream of <code>/Subtype /Image</code>. */
        SAMPLE_REFUSAL_NOT_AN_IMAGE,
        /** <code>SampleRefusal::Geometry</code>: The dictionary states no positive 32-bit <code>/Width</code> and <code>/Height</code>, none of the five depths 8.9.5.1 allows for an image no codec coded, or a side past the 65 536 a fax and a JBIG2 image are read to; or, for a page's thumbnail, more pixels than a page is rendered in. */
        SAMPLE_REFUSAL_GEOMETRY,
        /** <code>SampleRefusal::External</code>: The stream's bytes are in another file (7.3.8.2), which a save takes in where it is asked to (<code>crate::write::SaveOptions::external</code>). */
        SAMPLE_REFUSAL_EXTERNAL,
        /** <code>SampleRefusal::Filter</code>: The stream goes through a filter that gives no samples here: <code>Crypt</code>, a name this build does not know, an image codec another filter follows, or one past the most that are read of a stream's. */
        SAMPLE_REFUSAL_FILTER,
        /** <code>SampleRefusal::Codec</code>: The image codec's own decoder refused the stream. */
        SAMPLE_REFUSAL_CODEC,
        /** <code>SampleRefusal::Samples</code>: The filters failed, or gave fewer samples than the geometry asks for. */
        SAMPLE_REFUSAL_SAMPLES,
        /** <code>SampleRefusal::ColorSpace</code>: No colour space the samples can be read in: a <code>/ColorSpace</code> whose components cannot be counted, or none at all where the samples do not say what they are. */
        SAMPLE_REFUSAL_COLOR_SPACE,
        /** <code>SampleRefusal::Components</code>: The <code>/ColorSpace</code> has another number of components than the codec's samples. */
        SAMPLE_REFUSAL_COMPONENTS,
        /** <code>SampleRefusal::Stencil</code>: A stencil mask (8.9.6.2) stored as a JPEG, which has no one bit a pixel, or as a JPEG 2000 image, which is read for its colour alone. */
        SAMPLE_REFUSAL_STENCIL,
        /** <code>SampleRefusal::CodestreamColour</code>: A JPEG 2000 image with no <code>/ColorSpace</code> over it, whose own colour specification (7.4.9) is one no device space is. */
        SAMPLE_REFUSAL_CODESTREAM_COLOUR,
        /** <code>SourceMiss</code>: A range a source could not supply. */
        SOURCE_MISS_ERROR,
        /** <code>SpawnError::NoSuchTemplate</code>: The document has no template of this name. */
        SPAWN_ERROR_NO_SUCH_TEMPLATE,
        /** <code>SpawnError::PastTheEnd</code>: The page would stand past the end of the document. */
        SPAWN_ERROR_PAST_THE_END,
        /** <code>SpawnError::NameTaken</code>: The page's fields would be under one that is a field to fill in, which can have none under it (12.7.3.2). */
        SPAWN_ERROR_NAME_TAKEN,
        /** <code>annotate::AnnotateError::NoPage</code>: The document has no such page. */
        ANNOTATE_ERROR_NO_PAGE,
        /** <code>annotate::AnnotateError::NoAnnotation</code>: What is to be changed is no annotation: a reference to nothing, or to something without a <code>/Subtype</code>, which 12.5.2 requires of one. */
        ANNOTATE_ERROR_NO_ANNOTATION,
        /** <code>annotate::AnnotateError::Incomplete</code>: What was given was itself read incompletely (<code>Annotation::incomplete</code>), so writing it would leave out what the reader did. */
        ANNOTATE_ERROR_INCOMPLETE,
        /** <code>annotate::AnnotateError::Payload</code>: <code>Annotation::payload</code> is not that of <code>Annotation::kind</code>: the entries of another subtype. */
        ANNOTATE_ERROR_PAYLOAD,
        /** <code>annotate::AnnotateError::Invalid</code>: An entry's value is one its table does not allow. */
        ANNOTATE_ERROR_INVALID,
        /** <code>bookmarks::ImportError</code>: Why a text is no outline (<code>import</code>). */
        BOOKMARKS_IMPORT_ERROR,
        /** <code>geo::GeoError::NoMap</code>: The viewport has no map: no measure, or one of another kind. */
        GEO_ERROR_NO_MAP,
        /** <code>geo::GeoError::Scene</code>: The map is a scene's, whose positions are points of its own space. */
        GEO_ERROR_SCENE,
        /** <code>geo::GeoError::NoArea</code>: The box has no area, or a corner that is not finite. */
        GEO_ERROR_NO_AREA,
        /** <code>geo::GeoError::Unregistered</code>: The places the map states do not say where it lies: fewer than three positions have one, or those that have are all on one line, or the map's own projection does not hold them. */
        GEO_ERROR_UNREGISTERED,
        /** <code>geo::GeoError::NoSystem</code>: The map does not say which coordinate system it is in. */
        GEO_ERROR_NO_SYSTEM,
        /** <code>geo::GeoError::Code</code>: The map states its coordinate system by this code of the EPSG registry alone, and no copy of the registry is carried. */
        GEO_ERROR_CODE,
        /** <code>geo::GeoError::Definition</code>: The text that defines the map's coordinate system is not understood: what stopped it, in words. */
        GEO_ERROR_DEFINITION,
        /** <code>geo::GeoError::Geographic</code>: The map is in a geographic system, which has no eastings and northings. */
        GEO_ERROR_GEOGRAPHIC,
        /** <code>geo::GeoError::OffTheMap</code>: The point shows no place, or the place is shown at no point: it is past a pole, or where the map's projection holds nothing. */
        GEO_ERROR_OFF_THE_MAP,
        /** <code>geo::GeoError::NoTransformation</code>: The definition does not say how its datum lies about WGS 84. */
        GEO_ERROR_NO_TRANSFORMATION,
        /** <code>geometry::GeometryError::NoPage</code>: A page was named that the document does not have. */
        GEOMETRY_ERROR_NO_PAGE,
        /** <code>geometry::GeometryError::Setting</code>: A setting, which this names, is no number, or not one a page can be changed by. */
        GEOMETRY_ERROR_SETTING,
        /** <code>geometry::GeometryError::NoRoom</code>: The box would have no room on a page, or nothing would be left of one. */
        GEOMETRY_ERROR_NO_ROOM,
        /** <code>geometry::GeometryError::Unreadable</code>: The document as the editor has it could not be read. */
        GEOMETRY_ERROR_UNREADABLE,
        /** <code>geometry::GeometryError::Page</code>: What a page is could not be written. */
        GEOMETRY_ERROR_PAGE,
        /** <code>impose::ImposeError::NoPage</code>: The document has no page at a place that was given. */
        IMPOSE_ERROR_NO_PAGE,
        /** <code>impose::ImposeError::Empty</code>: A page shows nothing: its crop box has no area. */
        IMPOSE_ERROR_EMPTY,
        /** <code>impose::ImposeError::Setting</code>: A setting, which this names, is no number, or not one a sheet can be laid out or drawn with. */
        IMPOSE_ERROR_SETTING,
        /** <code>impose::ImposeError::NoRoom</code>: What stays blank of a sheet leaves no room for a page. */
        IMPOSE_ERROR_NO_ROOM,
        /** <code>impose::ImposeError::TooMany</code>: There would be more sheets than a document can have pages. */
        IMPOSE_ERROR_TOO_MANY,
        /** <code>impose::ImposeError::NoSheets</code>: There are no sheets to draw. */
        IMPOSE_ERROR_NO_SHEETS,
        /** <code>impose::ImposeError::Unreadable</code>: The new document could not be read, or something of the pages has not arrived (<code>OpenError::SourceUnavailable</code>). */
        IMPOSE_ERROR_UNREADABLE,
        /** <code>measure::CaptionError::NotADimension</code>: The annotation is no dimension (<code>Annotation::is_dimension</code>). */
        CAPTION_ERROR_NOT_A_DIMENSION,
        /** <code>measure::CaptionError::Unmeasured</code>: Nothing says what it measures. */
        CAPTION_ERROR_UNMEASURED,
        /** <code>measure::CaptionError::Annotate</code>: The annotation cannot be written with it. */
        CAPTION_ERROR_ANNOTATE,
        /** <code>measure::MeasureError::NoPage</code>: The document has no such page. */
        MEASURE_ERROR_NO_PAGE,
        /** <code>measure::MeasureError::NoViewport</code>: <code>Page::viewports</code> lists no viewport at that place. */
        MEASURE_ERROR_NO_VIEWPORT,
        /** <code>measure::MeasureError::NoObject</code>: The reference names neither a dictionary nor a stream, or a stream whose data cannot be read. */
        MEASURE_ERROR_NO_OBJECT,
        /** <code>measure::MeasureError::Incomplete</code>: What was given was itself read incompletely (<code>Viewport::incomplete</code>, <code>Measured::incomplete</code>), so writing it would take away what the reader left out. A caller that means to does so by clearing the flag. */
        MEASURE_ERROR_INCOMPLETE,
        /** <code>measure::MeasureError::Invalid</code>: An entry's value is one its table does not allow. */
        MEASURE_ERROR_INVALID,
        /** <code>measure::Unmeasured::NoMeasure</code>: Nothing says what a length there stands for: no viewport holds the first point, or the one that does has no measure. */
        UNMEASURED_NO_MEASURE,
        /** <code>measure::Unmeasured::NotAScaleDrawing</code>: The measure is not a scale drawing's but of this <code>/Subtype</code>: <code>GEO</code> for a map. */
        UNMEASURED_NOT_A_SCALE_DRAWING,
        /** <code>measure::Unmeasured::NoFormats</code>: The measure has no number formats at this entry of Table 262, <code>D</code> for a distance, or has something there that converts nothing. */
        UNMEASURED_NO_FORMATS,
        /** <code>measure::Unmeasured::AxesDiffer</code>: The measure's axes have factors of their own and no <code>/CYX</code>, so nothing says what a length along one is in the other's unit: time against temperature, say. */
        UNMEASURED_AXES_DIFFER,
        /** <code>measure::Unmeasured::NothingThere</code>: There is nothing of the kind to measure: an annotation of another subtype than <code>Line</code>, <code>PolyLine</code>, <code>Polygon</code>, <code>Square</code> and <code>Circle</code>, or one of those without its points; the area of a line; too few points. */
        UNMEASURED_NOTHING_THERE,
        /** <code>measure::Unmeasured::NoNumber</code>: It is no number: the slope of a line along <code>y</code>, or more than a number can say. */
        UNMEASURED_NO_NUMBER,
        /** <code>measure::Unmeasured::TooLong</code>: What would write it is longer than any text of a measurement. */
        UNMEASURED_TOO_LONG,
        /** <code>measure::Unmeasured::Incomplete</code>: The measure, or what is measured, was read incompletely (<code>Viewport::incomplete</code>, <code>Annotation::incomplete</code>). */
        UNMEASURED_INCOMPLETE,
        /** <code>overlay::OverlayError::Pages</code>: A list of the <code>PageMap</code> says no pages its document has. */
        OVERLAY_ERROR_PAGES,
        /** <code>overlay::OverlayError::Setting</code>: A setting is no number a page can be laid with, or outside what it may be: which one. */
        OVERLAY_ERROR_SETTING,
        /** <code>overlay::OverlayError::Refused</code>: The document claims to be PDF/A, and what was to be laid on it is not allowed in one: each reason. */
        OVERLAY_ERROR_REFUSED,
        /** <code>overlay::OverlayError::Unreadable</code>: The document as the editor has it could not be read, or something of either that a page is laid with has not arrived (<code>OpenError::SourceUnavailable</code>). */
        OVERLAY_ERROR_UNREADABLE,
        /** <code>overlay::OverlayError::Page</code>: A page could not be drawn on, or one that was to be laid not be read. */
        OVERLAY_ERROR_PAGE,
        /** <code>page_objects::EditError::OtherDocument</code>: The page was read from an editor of another document. */
        EDIT_ERROR_OTHER_DOCUMENT,
        /** <code>page_objects::EditError::PageGone</code>: The editor no longer has the page. */
        EDIT_ERROR_PAGE_GONE,
        /** <code>page_objects::EditError::Stale</code>: The page's content has changed since it was read, or that of a form it or what is to be drawn on it draws: read it again. */
        EDIT_ERROR_STALE,
        /** <code>page_objects::EditError::TooLarge</code>: The edits would write more into one stream than the 64 MiB one splice may (<code>tinker_pdf_content::splice::MAX_REPLACED_BYTES</code>), or as much into copies of forms, one for each thing the placements of a form come to but the first: a list for each few of them writes less at once. */
        EDIT_ERROR_TOO_LARGE,
        /** <code>page_objects::EditError::NoSuchObject</code>: The page draws no such object. */
        EDIT_ERROR_NO_SUCH_OBJECT,
        /** <code>page_objects::EditError::NoSuchParagraph</code>: The page has no such paragraph. */
        EDIT_ERROR_NO_SUCH_PARAGRAPH,
        /** <code>page_objects::EditError::NotOneParagraph</code>: A text is to name the one paragraph of the page that holds it (<code>WhichParagraph::Holding</code>), and none does or more than one. */
        EDIT_ERROR_NOT_ONE_PARAGRAPH,
        /** <code>page_objects::EditError::Overflow</code>: There is no room for the text in the paragraph's own box, nor in the area given for more of it (<code>ParagraphEdit::area</code>). */
        EDIT_ERROR_OVERFLOW,
        /** <code>page_objects::EditError::Removed</code>: An edit names an object an edit before it in the list removed, or one drawn by a form that was. */
        EDIT_ERROR_REMOVED,
        /** <code>page_objects::EditError::AnotherStream</code>: An object is to be moved to a place in another stream than it is drawn by, out of its form or into one: a copy drawn there and the object removed do that. */
        EDIT_ERROR_ANOTHER_STREAM,
        /** <code>page_objects::EditError::Entangled</code>: The object cannot be taken apart from what is drawn around it, its content written as 8.2 does not admit: another object's operators stand inside its path, or what follows takes from it the point its own path begins at, or a clip it left waiting. Of a form, what is drawn inside it cannot be changed there: it is drawn inside a path, or it or a form it is drawn with draws itself again (8.10.1), which a copy would not. */
        EDIT_ERROR_ENTANGLED,
        /** <code>page_objects::EditError::ClippingText</code>: The run cannot be drawn so but in a text object of its own, and the one it stands in clips by all its outlines together (9.3.6), so that ending it for the run would clip what follows by less. */
        EDIT_ERROR_CLIPPING_TEXT,
        /** <code>page_objects::EditError::SplitsSequence</code>: The run cannot be drawn so but in a text object of its own, and it stands in a marked-content sequence opened inside the one it is in, which 14.6.1 has end before the text object does. */
        EDIT_ERROR_SPLITS_SEQUENCE,
        /** <code>page_objects::EditError::Singular</code>: The object is drawn under a matrix that cannot be undone, or is asked to be drawn under one that draws nothing. */
        EDIT_ERROR_SINGULAR,
        /** <code>page_objects::EditError::NotText</code>: The object shows no text, which an edit of a run's text or font asks it to. */
        EDIT_ERROR_NOT_TEXT,
        /** <code>page_objects::EditError::NoCode</code>: The font has no code that stands for a character of the text. */
        EDIT_ERROR_NO_CODE,
        /** <code>page_objects::EditError::NoGlyph</code>: The font's own program has no glyph for a character of the text: its face never had one, or a subset left it out. */
        EDIT_ERROR_NO_GLYPH,
        /** <code>page_objects::EditError::NoText</code>: The run shows a glyph nothing says the text of, so that what it says cannot be shown in another font. */
        EDIT_ERROR_NO_TEXT,
        /** <code>page_objects::EditError::PartlyRead</code>: The run is written with more operands than the interpreter reads of one operator, so that all it shows is not known to show again. */
        EDIT_ERROR_PARTLY_READ,
        /** <code>page_objects::EditError::BadNumber</code>: A number asked for is not one its operator admits: one that is not finite, or a dash below zero or of nothing but zeros. */
        EDIT_ERROR_BAD_NUMBER,
        /** <code>page_objects::EditError::BadColor</code>: A colour asked for gives its space another number of components than the space has. */
        EDIT_ERROR_BAD_COLOR,
        /** <code>page_objects::EditError::NoSuchResource</code>: An edit names a resource the object's stream does not have. */
        EDIT_ERROR_NO_SUCH_RESOURCE,
        /** <code>page_objects::EditError::NoSuchLayer</code>: What an object is to be put in is no layer of the document: neither a group that it lists as one nor what several of them decide about (8.11.2). */
        EDIT_ERROR_NO_SUCH_LAYER,
        /** <code>page_objects::EditError::TooDeep</code>: The object is drawn where as many graphics states are saved as the interpreter holds, 64, so that no <code>q</code> can be opened round it; or what is to be drawn there draws forms one inside another past the depth it goes to (<code>tinker_pdf_content::MAX_FORM_DEPTH</code>). */
        EDIT_ERROR_TOO_DEEP,
        /** <code>page_objects::EditError::Clipped</code>: The place is under a clip that what is to be drawn there is not, and no operator draws outside it (8.5.4): one that is no shape of three or four straight sides holding the page, or all that the object paints. */
        EDIT_ERROR_CLIPPED,
        /** <code>page_objects::EditError::CutByClip</code>: What the run shows of a paragraph is to stand where a clip the run is drawn under would cut it, and no operator draws outside of one (8.5.4). */
        EDIT_ERROR_CUT_BY_CLIP,
        /** <code>page_objects::EditError::Hidden</code>: The place is inside a hidden layer (8.11) that what is to be drawn there is not in, and would never show. */
        EDIT_ERROR_HIDDEN,
        /** <code>page_objects::EditError::SharedSequence</code>: The object shares a marked-content sequence with others that do not go with it, and the sequence says which one it is or what it all stands for — an <code>/MCID</code> (14.7.4.2), an <code>/ActualText</code>, an <code>/Alt</code> or an <code>/E</code> — so that it can be neither written twice nor parted. */
        EDIT_ERROR_SHARED_SEQUENCE,
        /** <code>page_objects::EditError::NotWhole</code>: The operators to be drawn do not read as whole objects: an operator stands where 8.2 does not admit it or has other operands than Annex A gives it, something is opened and not closed, or closed and not opened, or nothing is drawn. */
        EDIT_ERROR_NOT_WHOLE,
        /** <code>page_objects::EditError::TiedToPlace</code>: The object was drawn by something the place does not have and no operator gives it there. */
        EDIT_ERROR_TIED_TO_PLACE,
        /** <code>page_objects::ReadError::NoSuchPage</code>: The document has no such page. */
        READ_ERROR_NO_SUCH_PAGE,
        /** <code>page_objects::ReadError::Unreadable</code>: The editor's document could not be read back with its edits. */
        READ_ERROR_UNREADABLE,
        /** <code>page_ranges::PageRangeError</code>: Why a list of pages could not be read, or is not one for a document. */
        PAGE_RANGE_ERROR,
        /** <code>page_ranges::UnevenSides</code>: Sides that are not the two of one stack: there is neither a back to every front nor one to every front but the last. */
        UNEVEN_SIDES,
        /** <code>portfolio::PortfolioError::NoCatalog</code>: The trailer has no <code>/Root</code> naming a catalog. */
        PORTFOLIO_ERROR_NO_CATALOG,
        /** <code>portfolio::PortfolioError::File</code>: The file that is asked for is not one of the document's, or its files cannot be written anew. */
        PORTFOLIO_ERROR_FILE,
        /** <code>portfolio::PortfolioError::FieldKey</code>: A field has no key, or one that another has or that the document needs for itself (<code>Type</code>). */
        PORTFOLIO_ERROR_FIELD_KEY,
        /** <code>portfolio::PortfolioError::NoSuchField</code>: What is sorted by, or listed of a file or a folder, is under a field that the portfolio does not have. */
        PORTFOLIO_ERROR_NO_SUCH_FIELD,
        /** <code>portfolio::PortfolioError::WrongKind</code>: What is listed under the field of this key is not of its kind: a text, a date or a finite number where it lists that, and nothing where it lists what is known of the file itself. */
        PORTFOLIO_ERROR_WRONG_KIND,
        /** <code>portfolio::PortfolioError::NoNavigator</code>: The files are to be shown by a navigator of the document's own, and it has none. */
        PORTFOLIO_ERROR_NO_NAVIGATOR,
        /** <code>portfolio::PortfolioError::NoSuchFolder</code>: No folder has this number. */
        PORTFOLIO_ERROR_NO_SUCH_FOLDER,
        /** <code>portfolio::PortfolioError::FolderNumber</code>: Two folders have this number. */
        PORTFOLIO_ERROR_FOLDER_NUMBER,
        /** <code>portfolio::PortfolioError::FolderName</code>: A folder's name is none that a file can have: nothing, more than 255 characters, a control character or one of <code>/ \ : * ? " &lt; &gt; |</code> in it, or a full stop at its end. */
        PORTFOLIO_ERROR_FOLDER_NAME,
        /** <code>portfolio::PortfolioError::FolderTwice</code>: Two folders that are in one folder have this name, whether its letters are capitals or not. */
        PORTFOLIO_ERROR_FOLDER_TWICE,
        /** <code>portfolio::PortfolioError::FolderInUse</code>: The folder of this number is not among those the portfolio is to have, and this file is in it. */
        PORTFOLIO_ERROR_FOLDER_IN_USE,
        /** <code>portfolio::PortfolioError::TooManyFolders</code>: More folders than are read of a document, or one that is further down than is read. */
        PORTFOLIO_ERROR_TOO_MANY_FOLDERS,
        /** <code>portfolio::PortfolioError::Date</code>: A date with a part out of range (7.9.4). */
        PORTFOLIO_ERROR_DATE,
        /** <code>split::SplitError::Setting</code>: No document can be split by the setting named. */
        SPLIT_ERROR_SETTING,
        /** <code>split::SplitError::NoItems</code>: The document has no outline, or none of its items goes to a page. */
        SPLIT_ERROR_NO_ITEMS,
        /** <code>split::SplitError::Empty</code>: The piece has no pages. */
        SPLIT_ERROR_EMPTY,
        /** <code>split::SplitError::NoPage</code>: The document has no such page. */
        SPLIT_ERROR_NO_PAGE,
        /** <code>three_d::ArtworkError::NoStream</code>: The annotation names no stream. */
        ARTWORK_ERROR_NO_STREAM,
        /** <code>three_d::ArtworkError::Unreadable</code>: The stream's data cannot be read. */
        ARTWORK_ERROR_UNREADABLE,
        /** <code>three_d::ArtworkError::Format</code>: It is in a format that is not read here. */
        ARTWORK_ERROR_FORMAT,
        /** <code>three_d::ArtworkError::Scene</code>: Its bytes are not what they should be. */
        ARTWORK_ERROR_SCENE,
        /** <code>three_d::scene::Refused::CutOff</code>: Its data breaks off. */
        REFUSED_CUT_OFF,
        /** <code>three_d::scene::Refused::Broken</code>: Its data contradicts itself or points outside its own lists. */
        REFUSED_BROKEN,
        /** <code>three_d::scene::Refused::TooLarge</code>: It holds more than its <code>Budget</code> has left, which is <code>MAX_DECODED_BYTES</code> at the most. */
        REFUSED_TOO_LARGE,
        /** <code>three_d::scene::Refused::TooLong</code>: It takes more steps than its <code>Budget</code> has left, which is <code>MAX_DECODE_STEPS</code> at the most, or a picture more samples, which is <code>MAX_DRAWN_SAMPLES</code>. */
        REFUSED_TOO_LONG,
        /** <code>three_d::scene::Refused::Elsewhere</code>: It is in another file, which is not opened. */
        REFUSED_ELSEWHERE,
        /** <code>three_d::scene::Refused::Undecoded</code>: It is in a format that nothing here decodes. See <code>Scene::with_decoder</code>. */
        REFUSED_UNDECODED,
        /** <code>three_d::scene::SceneError::NoHeader</code>: They do not begin with the header of a U3D file (ECMA-363 9.4.1). */
        SCENE_ERROR_NO_HEADER,
        /** <code>thumbnails::ThumbnailError::NoSuchPage</code>: A page was asked for that the document does not have. */
        THUMBNAIL_ERROR_NO_SUCH_PAGE,
        /** <code>thumbnails::ThumbnailError::Unreadable</code>: The document as it is edited does not open. */
        THUMBNAIL_ERROR_UNREADABLE,
        /** <code>AddFieldError::NameMalformed</code>: The name is empty, or one of its partial names is — a leading, trailing or doubled period (12.7.3.2). */
        ADD_FIELD_ERROR_NAME_MALFORMED,
        /** <code>AddFieldError::NameTaken</code>: A field of that fully qualified name exists already, or a group of them; two fields answering to one name are one field a filler cannot address. */
        ADD_FIELD_ERROR_NAME_TAKEN,
        /** <code>AddFieldError::AncestorIsTerminal</code>: A field on the way down the name is a terminal field, which has widgets rather than kids (12.7.3.1). */
        ADD_FIELD_ERROR_ANCESTOR_IS_TERMINAL,
        /** <code>AddFieldError::NoSuchPage</code>: There is no page at that index. */
        ADD_FIELD_ERROR_NO_SUCH_PAGE,
        /** <code>AddFieldError::RectUnusable</code>: A rectangle with no area, or with a coordinate that is not a number: 12.5.2 Table 164 requires a real box to draw in. */
        ADD_FIELD_ERROR_RECT_UNUSABLE,
        /** <code>AddFieldError::ExportUnusable</code>: A button's export value is empty, is <code>Off</code>, repeats another button's, or cannot be a name (7.3.5: no NUL byte, and Annex C's 127 bytes). */
        ADD_FIELD_ERROR_EXPORT_UNUSABLE,
        /** <code>AddFieldError::NoButtons</code>: A radio group with no buttons. */
        ADD_FIELD_ERROR_NO_BUTTONS,
        /** <code>AddFieldError::ValueRefused</code>: An initial value the field would refuse from a user: longer than <code>/MaxLen</code>, not among a list's options, or not one of the radio group's export values. */
        ADD_FIELD_ERROR_VALUE_REFUSED,
        /** <code>AddFieldError::SelectionUnusable</code>: An option that is to start selected or be shown first and that a list box does not have, or several to start selected in one that takes one. */
        ADD_FIELD_ERROR_SELECTION_UNUSABLE,
        /** <code>AddFieldError::FlagsContradictKind</code>: Flags that contradict the kind: one of the four bits the kind decides, Edit on a list box, or Comb on a text field that has no greatest length or is multiline, a password or a file's name (12.7.4.3 Table 228). */
        ADD_FIELD_ERROR_FLAGS_CONTRADICT_KIND,
        /** <code>AddFieldError::FontSizeUnusable</code>: A font size that is negative or not a number. */
        ADD_FIELD_ERROR_FONT_SIZE_UNUSABLE,
        /** <code>AddFieldError::ColourUnusable</code>: A colour that is not one, three or four numbers from zero to one. */
        ADD_FIELD_ERROR_COLOUR_UNUSABLE,
        /** <code>AddFieldError::BorderUnusable</code>: A border with a width that is negative or not a number, or with dashes that are none, or negative, or all of no length (8.4.3.6). */
        ADD_FIELD_ERROR_BORDER_UNUSABLE,
        /** <code>AddFieldError::RotationUnusable</code>: A look that is turned by what is not 0, 90, 180 or 270 degrees (12.5.6.19 Table 189). */
        ADD_FIELD_ERROR_ROTATION_UNUSABLE,
        /** <code>AddFieldError::IconUnusable</code>: A push button's icon that is no form XObject with a box of some size, and no image XObject. */
        ADD_FIELD_ERROR_ICON_UNUSABLE,
        /** <code>AddFieldError::NoCatalog</code>: The document has no catalog to hang a form on. */
        ADD_FIELD_ERROR_NO_CATALOG,
        /** <code>AddFieldRejection</code>: Which of several fields was refused, and why (<code>DocumentEditor::add_fields</code>). */
        ADD_FIELD_REJECTION,
        /** <code>AppendError::NotThisDocument</code>: The editor edits another document than the one handed in: an update's offsets count from its own document's start, and its trailer chains to that document's last section, so read after another document's bytes it names nothing that is there. "The same" is the same object layer — <code>Document::editor</code>, or a <code>DocumentEditor</code> over <code>Document::cos</code>'s own handle — and not equal bytes opened again. */
        APPEND_ERROR_NOT_THIS_DOCUMENT,
        /** <code>AppendError::Reopen</code>: The document and its update did not reopen: only a reopen that opens the whole document again can fail, as <code>crate::Document::open</code> fails, and a streamed document whose bytes cannot all be fetched for it is <code>crate::OpenError::SourceUnavailable</code>, naming the range. */
        APPEND_ERROR_REOPEN,
        /** <code>CjkFontError::Name</code>: The font's name is empty. */
        CJK_FONT_ERROR_NAME,
        /** <code>CjkFontError::Collection</code>: The registry and ordering are of no collection a predefined CMap of Unicode codes is over: Adobe's GB1, CNS1, Japan1 and Korea1 (9.7.5.2 Table 118). */
        CJK_FONT_ERROR_COLLECTION,
        /** <code>CjkFontError::Supplement</code>: No supplement is given, or one the collection does not have. */
        CJK_FONT_ERROR_SUPPLEMENT,
        /** <code>CjkFontError::NoTables</code>: This build carries no CMap tables (the font crate's <code>cmap-predefined</code> feature is off), so it cannot tell which glyph a character has. */
        CJK_FONT_ERROR_NO_TABLES,
        /** <code>FillError::NoSuchField</code>: No field carries that fully qualified name (12.7.3.2). */
        FILL_ERROR_NO_SUCH_FIELD,
        /** <code>FillError::ValueRefused</code>: The field will not take this value: it is read-only (Table 227), the value is longer than <code>/MaxLen</code>, or a non-editable list does not offer it. Refusing beats truncating, which hides a data error inside a file that then looks correctly filled. */
        FILL_ERROR_VALUE_REFUSED,
        /** <code>FillError::FieldUnreadable</code>: The field's own object is not a dictionary, so there is nowhere to put <code>/V</code>. */
        FILL_ERROR_FIELD_UNREADABLE,
        /** <code>FillRejection</code>: Which field refused, and why (ruling 10: a warning names its object). */
        FILL_REJECTION,
        /** <code>HtmlBoxError::Setting</code>: A setting is no number a box can be laid out or drawn with, is outside what it may be, or, for <code>layer</code>, is no layer of the document's: which one. */
        HTML_BOX_ERROR_SETTING,
        /** <code>HtmlBoxError::Html</code>: The markup or its stylesheet was refused. */
        HTML_BOX_ERROR_HTML,
        /** <code>HtmlBoxError::Refused</code>: The document claims to be PDF/A, and what was to be put on its pages is not allowed in one: each reason. */
        HTML_BOX_ERROR_REFUSED,
        /** <code>HtmlBoxError::Claim</code>: The document claims to keep to a standard that does not allow this on its pages: a link that the document's structure says nothing of. */
        HTML_BOX_ERROR_CLAIM,
        /** <code>HtmlBoxError::Unreadable</code>: The document as the editor has it could not be read. */
        HTML_BOX_ERROR_UNREADABLE,
        /** <code>HtmlBoxError::Page</code>: A page is not there, or could not be drawn on. */
        HTML_BOX_ERROR_PAGE,
        /** <code>HtmlError::StyleRefused</code>: The cascade refused the document: one of <code>tinker-pdf-css</code>'s caps — elements, rules, declarations, selector matches, a sheet's length — was spent, by the markup and its own sheets or by the stylesheet the caller handed over, which is never dropped silently. */
        HTML_ERROR_STYLE_REFUSED,
        /** <code>HtmlError::LayoutRefused</code>: Layout or fragmentation refused it: one of <code>tinker-pdf-layout</code>'s caps was spent. */
        HTML_ERROR_LAYOUT_REFUSED,
        /** <code>HtmlTreeError::NoSuchNode</code>: The tree has no such node: it is another tree's. */
        HTML_TREE_ERROR_NO_SUCH_NODE,
        /** <code>HtmlTreeError::NotAnElement</code>: Only an element has an attribute, or something in it, and the node is a text. */
        HTML_TREE_ERROR_NOT_AN_ELEMENT,
        /** <code>HtmlTreeError::InsideItself</code>: An element is not put inside itself, or inside something that is in it. */
        HTML_TREE_ERROR_INSIDE_ITSELF,
        /** <code>HtmlTreeError::NoParent</code>: Nothing can be put beside a node that is in no element: the document element, or one that is in no place. */
        HTML_TREE_ERROR_NO_PARENT,
        /** <code>HtmlTreeError::Name</code>: No markup can spell the name of the element, or of the attribute. */
        HTML_TREE_ERROR_NAME,
        /** <code>HtmlTreeError::Selector</code>: The selector is not one of CSS's, or is of a kind that is not read here. */
        HTML_TREE_ERROR_SELECTOR,
        /** <code>HtmlTreeError::TooManyMatches</code>: Trying the selector on every element takes more than <code>tinker_pdf_css::limits::MAX_SELECTOR_MATCHES</code> comparisons. */
        HTML_TREE_ERROR_TOO_MANY_MATCHES,
        /** <code>PageLabelError::NoCatalog</code>: The trailer has no <code>/Root</code> naming a catalog to hang the tree on. */
        PAGE_LABEL_ERROR_NO_CATALOG,
        /** <code>PageLabelError::NoFirstPage</code>: No range starts at page 0. 12.4.2: "the tree shall include a value for page index 0", because a page before the first range has no label and a reader shows it as nothing at all. */
        PAGE_LABEL_ERROR_NO_FIRST_PAGE,
        /** <code>PageLabelError::PastLastPage</code>: A range starts at a page the document does not have. */
        PAGE_LABEL_ERROR_PAST_LAST_PAGE,
        /** <code>PageLabelError::StartBelowOne</code>: A range numbers from 0 (Table 159: <code>/St</code> shall be at least 1). */
        PAGE_LABEL_ERROR_START_BELOW_ONE,
        /** <code>PageLabelError::Tree</code>: The tree writer refused the ranges: two starting at one page, or more than a reader walks. */
        PAGE_LABEL_ERROR_TREE,
        /** <code>SaveRefusal::WouldDecrypt</code>: The save would write an encrypted document's plaintext — or what was copied in from one — with no encryption, without being asked to decrypt. */
        SAVE_REFUSAL_WOULD_DECRYPT,
        /** <code>SaveRefusal::OwnerAuthorityNeeded</code>: The save would replace or remove the encryption of a document opened with the user's authority, from whom the owner withholds permissions: <code>permissions</code> is what the user holds, and <code>SaveRefusal::withheld</code> names the rest. */
        SAVE_REFUSAL_OWNER_AUTHORITY_NEEDED,
        /** <code>SaveRefusal::NotEncrypted</code>: <code>DocumentEditor::check_decrypt</code> on a document that is not encrypted. */
        SAVE_REFUSAL_NOT_ENCRYPTED,
        /** <code>content_filter::FilterError::NoSuchPage</code>: The document has no such page. */
        CONTENT_FILTER_FILTER_ERROR_NO_SUCH_PAGE,
        /** <code>content_filter::FilterError::NoSuchStream</code>: The document has no stream there that decodes. */
        CONTENT_FILTER_FILTER_ERROR_NO_SUCH_STREAM,
        /** <code>content_filter::FilterError::Unreadable</code>: The editor's document could not be read back with its edits, which a filter that asks for the graphics state needs. */
        CONTENT_FILTER_FILTER_ERROR_UNREADABLE,
        /** <code>content_filter::FilterError::TooLarge</code>: The filter writes more than 64 MiB beyond what it takes the place of (<code>tinker_pdf_content::splice::MAX_REPLACED_BYTES</code>), or more than <code>MAX_DRAWN_BYTES</code> with what the <code>Pass</code> wrote before. Or a rewriting of the whole document would have more than that to copy before it begins, or more than as much again for what stays as it was to draw what it drew. */
        CONTENT_FILTER_FILTER_ERROR_TOO_LARGE,
        /** <code>content_filter::FilterError::TooMany</code>: The filter changes one stream in more places than are told apart (<code>tinker_pdf_content::filter::MAX_PLACES</code>). */
        CONTENT_FILTER_FILTER_ERROR_TOO_MANY,
        /** <code>content_filter::FilterError::NoArea</code>: What is to be kept of the pages, or taken out of them, has no area. */
        CONTENT_FILTER_FILTER_ERROR_NO_AREA,
        /** <code>form_actions::SubmitError::NoUrl</code>: The action does not say where to. */
        SUBMIT_ERROR_NO_URL,
        /** <code>form_actions::SubmitError::FileUnread</code>: A field is for a file, and the contents of the one it names are not to be had of <code>Sender::read</code>. */
        SUBMIT_ERROR_FILE_UNREAD,
        /** <code>form_actions::SubmitError::Data</code>: The data cannot be written in the format that is asked for, there are more of them than <code>MAX_FORM_DATA_BYTES</code>, or no password has opened the document that has them. */
        SUBMIT_ERROR_DATA,
        /** <code>form_actions::SubmitError::DocumentUnread</code>: The document goes along, and its bytes are not all to be had. */
        SUBMIT_ERROR_DOCUMENT_UNREAD,
        /** <code>form_actions::SubmitError::Save</code>: The document goes along, and may not be written. */
        SUBMIT_ERROR_SAVE,
        /** <code>form_actions::SubmitError::Flag</code>: What the flag at this position asks for (Table 237, counted from 1) is not to be told of the document: 11, the markup annotations that the user made, where it has any and <code>Sender::user</code> does not say who that is. */
        SUBMIT_ERROR_FLAG,
        /** <code>form_batch::ExportError::NotRepresentable</code>: What the field of this name has, or the name itself, has a character that XML has none for: a control character other than a tab and the ends of a line. The other formats have it. */
        EXPORT_ERROR_NOT_REPRESENTABLE,
        /** <code>form_batch::ExportError::TooLarge</code>: They are more than 2^28 bytes of text. */
        EXPORT_ERROR_TOO_LARGE,
        /** <code>form_batch::ImportError</code>: Why a text could not be read (<code>FormTable::from_csv</code>, <code>FormTable::from_json</code>, <code>fields_from_json</code>, <code>import</code>). */
        FORM_BATCH_IMPORT_ERROR,
        /** <code>form_batch::JoinError::NoCopies</code>: There are none, and a document of nothing is no document. */
        JOIN_ERROR_NO_COPIES,
        /** <code>form_batch::JoinError::Refused</code>: One could not be put in. */
        JOIN_ERROR_REFUSED,
        /** <code>form_batch::JoinError::Unreadable</code>: One is no document once it is saved. */
        JOIN_ERROR_UNREADABLE,
        /** <code>form_data::FdfRejection::Field</code>: A field does not take its value, or there is no such field. */
        FDF_REJECTION_FIELD,
        /** <code>form_data::FdfRejection::Page</code>: A page of the file cannot be made as it has it. */
        FDF_REJECTION_PAGE,
        /** <code>form_data::FdfRejection::Scripts</code>: The scripts of the file cannot be added to those of the document. */
        FDF_REJECTION_SCRIPTS,
        /** <code>form_data::FdfRejection::Annotations</code>: The annotations of the file cannot be put beside those of the document, and why, as <code>import_annotations</code> has it. */
        FDF_REJECTION_ANNOTATIONS,
        /** <code>form_data::FormDataError::NotFdf</code>: The bytes do not parse as a PDF-syntax file at all. */
        FORM_DATA_ERROR_NOT_FDF,
        /** <code>form_data::FormDataError::NoFdfDictionary</code>: The file parses, but its root has no <code>/FDF</code> dictionary (12.7.7.3.1). */
        FORM_DATA_ERROR_NO_FDF_DICTIONARY,
        /** <code>form_data::FormDataError::Encrypted</code>: The FDF is encrypted and does not open without its password (<code>FdfFile::read_with_password</code>, <code>read_fdf_annotations_with_password</code>). */
        FORM_DATA_ERROR_ENCRYPTED,
        /** <code>form_data::FormDataError::WrongPassword</code>: The FDF is encrypted, and this is not its password. <code>FdfData::read_with_password</code> says which damage to a file looks the same. */
        FORM_DATA_ERROR_WRONG_PASSWORD,
        /** <code>form_data::FormDataError::UnsupportedEncryption</code>: The FDF is encrypted, and not in a way that a password of it opens here: for the holders of certificates, by a handler of its own, or by a revision of the encryption of forms data that is not known (12.7.7.3.1 Table 244). */
        FORM_DATA_ERROR_UNSUPPORTED_ENCRYPTION,
        /** <code>form_data::FormDataError::Xml</code>: The XML is not well formed, or refused under the reader's bounds. */
        FORM_DATA_ERROR_XML,
        /** <code>form_data::FormDataError::NotXfdf</code>: Well-formed XML whose root is not <code>&lt;xfdf&gt;</code>. */
        FORM_DATA_ERROR_NOT_XFDF,
        /** <code>form_data::FormDataError::NotRepresentable</code>: A name or value XML 1.0 cannot carry — a control character other than tab, line feed and carriage return — so no XFDF can hold it. The field is named. */
        FORM_DATA_ERROR_NOT_REPRESENTABLE,
        /** <code>form_data::FormDataError::TooLarge</code>: Reading the file would hand back more than <code>MAX_FORM_DATA_BYTES</code> of names, values and warnings. Refused whole, because part of a form's data imports as a different form. So is what is said of annotations that comes to more, in a file or in a document. */
        FORM_DATA_ERROR_TOO_LARGE,
        /** <code>form_data::FormDataError::Locked</code>: The document that annotations are taken out of, or put into, or whose form is to be submitted, is encrypted and no password has opened it. */
        FORM_DATA_ERROR_LOCKED,
        /** <code>form_data::FormDataError::Unreadable</code>: Bytes of the document that annotations are taken out of, or put into, have not arrived or cannot be read. */
        FORM_DATA_ERROR_UNREADABLE,
        /** <code>form_data::FormDataError::NoSuchRevision</code>: The document that annotations are taken out of has no revision of the number that they are to be new since. */
        FORM_DATA_ERROR_NO_SUCH_REVISION,
        /** <code>layout_api::LayoutError::Style</code>: A <code>Style</code> declares what CSS has no such thing as: a property it does not have, or a value that the property does not take. */
        LAYOUT_ERROR_STYLE,
        /** <code>layout_api::LayoutError::Html</code>: The cascade or the layout refused it at one of its caps. */
        LAYOUT_ERROR_HTML,
        /** <code>layout_api::LayoutError::Box</code>: The box it was to be laid out in is none that anything can be. */
        LAYOUT_ERROR_BOX,
        /** <code>layout_api::LayoutError::Table</code>: A table that is written as its rows come cannot be (<code>Layout::stream_table</code>). */
        LAYOUT_ERROR_TABLE,
        /** <code>layout_api::LayoutError::Sink</code>: What the document goes to as it is made took no more of it (<code>DocumentBuilder::sink_error</code>). */
        LAYOUT_ERROR_SINK,
        /** <code>media::SoundError::External</code>: It is in a file of its own (<code>Sound::file</code>), which says itself how its samples are written. */
        SOUND_ERROR_EXTERNAL,
        /** <code>media::SoundError::Internal</code>: It is in the document, and no other file has it. */
        SOUND_ERROR_INTERNAL,
        /** <code>media::SoundError::Compressed</code>: Its samples are compressed by something that no table has: its name. */
        SOUND_ERROR_COMPRESSED,
        /** <code>media::SoundError::Encoding</code>: Its samples are written in no way that a table has: its name. */
        SOUND_ERROR_ENCODING,
        /** <code>media::SoundError::Bits</code>: No sample has so many bits as it says that its samples have: from 1 to 32 are read. */
        SOUND_ERROR_BITS,
        /** <code>media::SoundError::Channels</code>: No sound has so many channels, or no WAVE file has. */
        SOUND_ERROR_CHANNELS,
        /** <code>media::SoundError::Rate</code>: It does not say how many samples there are to a second, or it says what no WAVE file does. */
        SOUND_ERROR_RATE,
        /** <code>media::SoundError::Unreadable</code>: Its stream does not decode. */
        SOUND_ERROR_UNREADABLE,
        /** <code>media::SoundError::TooLong</code>: The WAVE file would be longer than the longest stream that is decoded (<code>limits::MAX_DECODED_STREAM</code>). */
        SOUND_ERROR_TOO_LONG,
        /** <code>media::SoundError::File</code>: The file it is in is not to be had. */
        SOUND_ERROR_FILE,
        /** <code>pagination::PaginationError::Token</code>: A token in one of the texts stands for nothing. */
        PAGINATION_ERROR_TOKEN,
        /** <code>pagination::PaginationError::NoNumber</code>: None of the texts of a Bates numbering has the token <code>{bates}</code>. */
        PAGINATION_ERROR_NO_NUMBER,
        /** <code>pagination::PaginationError::Style</code>: The style's size or its leading is none text can be set with, or a document cannot embed one of its fonts. */
        PAGINATION_ERROR_STYLE,
        /** <code>pagination::PaginationError::Refused</code>: The document claims to be PDF/A, and what was to be drawn is not allowed in one: what the builder refused. */
        PAGINATION_ERROR_REFUSED,
        /** <code>pagination::PaginationError::Unreadable</code>: The document as the editor has it could not be read. */
        PAGINATION_ERROR_UNREADABLE,
        /** <code>pagination::PaginationError::Page</code>: A page could not be drawn on. */
        PAGINATION_ERROR_PAGE,
        /** <code>pagination::TokenError</code>: A token that stands for nothing. */
        TOKEN_ERROR,
        /** <code>review::MigrateError::Compare</code>: The two versions cannot be compared. */
        MIGRATE_ERROR_COMPARE,
        /** <code>review::MigrateError::Unreadable</code>: The new version as the editor has it cannot be read, or something of either has not arrived (<code>OpenError::SourceUnavailable</code>). */
        MIGRATE_ERROR_UNREADABLE,
        /** <code>review::SummaryError::NoComments</code>: The document has no comment, or none that is asked for. */
        SUMMARY_ERROR_NO_COMMENTS,
        /** <code>review::SummaryError::NoSuchPlace</code>: The document has no such place: it is past its last page. */
        SUMMARY_ERROR_NO_SUCH_PLACE,
        /** <code>review::SummaryError::NoRoom</code>: The margins, or the size of the pages or of the text, leave no room for a line of a comment. */
        SUMMARY_ERROR_NO_ROOM,
        /** <code>review::SummaryError::Refused</code>: The document claims to be PDF/A, and what was to be drawn is not allowed in one: what the builder refused. */
        SUMMARY_ERROR_REFUSED,
        /** <code>review::SummaryError::Unreadable</code>: The document as the editor has it could not be read. */
        SUMMARY_ERROR_UNREADABLE,
        /** <code>review::SummaryError::Labels</code>: The document's page labels could not be written. */
        SUMMARY_ERROR_LABELS,
        /** <code>rich_text::RichTextError::Empty</code>: There is nothing in it. */
        RICH_TEXT_ERROR_EMPTY,
        /** <code>rich_text::RichTextError::TooLarge</code>: Its elements or their styles are more than are read of one text. */
        RICH_TEXT_ERROR_TOO_LARGE,
        /** <code>toc::TocError::NoOutline</code>: The document has no outline, or one with no title in it. */
        TOC_ERROR_NO_OUTLINE,
        /** <code>toc::TocError::NoSuchPlace</code>: The document has no such place: it is past its last page. */
        TOC_ERROR_NO_SUCH_PLACE,
        /** <code>toc::TocError::NoRoom</code>: The margins, or the size of the pages or of the text, leave no room for a line of an entry. */
        TOC_ERROR_NO_ROOM,
        /** <code>toc::TocError::Refused</code>: The document claims to be PDF/A, and what was to be drawn is not allowed in one: what the builder refused. */
        TOC_ERROR_REFUSED,
        /** <code>toc::TocError::Unreadable</code>: The document as the editor has it could not be read. */
        TOC_ERROR_UNREADABLE,
        /** <code>toc::TocError::Labels</code>: The document's page labels could not be written. */
        TOC_ERROR_LABELS,
        /** <code>typeset::TextFontError::NotAFont</code>: No reader of this engine takes the bytes as a font program. */
        TEXT_FONT_ERROR_NOT_A_FONT,
        /** <code>typeset::TextFontError::NoSuchFace</code>: A collection has no face of the index asked for. */
        TEXT_FONT_ERROR_NO_SUCH_FACE,
        /** <code>typeset::TextFontError::Container</code>: A WOFF or WOFF 2.0 container that does not decode within its limit. */
        TEXT_FONT_ERROR_CONTAINER,
        /** <code>typeset::TextFontError::NotOpenType</code>: A bare CFF or a Type 1 program, which carries no <code>cmap</code> to find a character's glyph in and no layout tables to shape a run by. */
        TEXT_FONT_ERROR_NOT_OPEN_TYPE,
        /** <code>typeset::TextFontError::NoOutlines</code>: A face with no <code>glyf</code>, <code>CFF </code> or <code>CFF2</code> outlines, as one of bitmaps alone: a document has no way to embed it. */
        TEXT_FONT_ERROR_NO_OUTLINES,
        /** <code>typeset::TextFontError::Instance</code>: The face does not have the instance asked for, or its variation tables do not give one. */
        TEXT_FONT_ERROR_INSTANCE,
        /** <code>watermark::WatermarkError::Setting</code>: A setting is no number a watermark can be drawn with, or outside what it may be: which one. */
        WATERMARK_ERROR_SETTING,
        /** <code>watermark::WatermarkError::Source</code>: There is nothing to draw: a text without a letter, a size nothing can be set at, an image that is not what it says it is, or a record that no longer has what it showed. */
        WATERMARK_ERROR_SOURCE,
        /** <code>watermark::WatermarkError::Refused</code>: The document claims to be PDF/A, and what was to be drawn is not allowed in one: what the builder refuses. */
        WATERMARK_ERROR_REFUSED,
        /** <code>watermark::WatermarkError::Claim</code>: The document claims to keep to a standard that does not allow a watermark by this <code>Carrier</code>, or on this <code>Occasion</code>. */
        WATERMARK_ERROR_CLAIM,
        /** <code>watermark::WatermarkError::Unreadable</code>: The document as the editor has it could not be read, or something of the artwork has not arrived (<code>OpenError::SourceUnavailable</code>). */
        WATERMARK_ERROR_UNREADABLE,
        /** <code>watermark::WatermarkError::Page</code>: A page could not be drawn on. */
        WATERMARK_ERROR_PAGE,
        /** <code>write::InternaliseError::NotExternal</code>: The object is no stream whose bytes are in another file. */
        INTERNALISE_ERROR_NOT_EXTERNAL,
        /** <code>write::InternaliseError::Encrypted</code>: Its <code>/FFilter</code> has a <code>/Crypt</code> filter other than <code>/Identity</code> (7.4.10): the file is ciphertext under one of the document's crypt filters, which what is written here need not be. */
        INTERNALISE_ERROR_ENCRYPTED,
        /** <code>ArchivalRefusal::UnembeddedFont</code>: A font with no embedded program: the standard 14, or a named-encoding font over one. */
        ARCHIVAL_REFUSAL_UNEMBEDDED_FONT,
        /** <code>ArchivalRefusal::Transparency</code>: Transparency in a part 1 document, which forbids it outright. */
        ARCHIVAL_REFUSAL_TRANSPARENCY,
        /** <code>ArchivalRefusal::DeviceColour</code>: A device colour space the destination profile does not admit. */
        ARCHIVAL_REFUSAL_DEVICE_COLOUR,
        /** <code>ArchivalRefusal::InfoEntry</code>: An <code>/Info</code> entry part 4 does not admit. */
        ARCHIVAL_REFUSAL_INFO_ENTRY,
        /** <code>ArchivalRefusal::LevelNotInPart</code>: A conformance level the part does not define. */
        ARCHIVAL_REFUSAL_LEVEL_NOT_IN_PART,
        /** <code>ArchivalRefusal::LevelMissing</code>: A part 1-to-3 profile with no conformance level. */
        ARCHIVAL_REFUSAL_LEVEL_MISSING,
        /** <code>ArchivalRefusal::UntaggedPage</code>: Level A with a page that tagged nothing. */
        ARCHIVAL_REFUSAL_UNTAGGED_PAGE,
        /** <code>ArchivalRefusal::LanguageMissing</code>: Level A with no natural language. */
        ARCHIVAL_REFUSAL_LANGUAGE_MISSING,
        /** <code>ArchivalRefusal::DestinationProfileMissing</code>: A profile with no destination profile bytes. */
        ARCHIVAL_REFUSAL_DESTINATION_PROFILE_MISSING,
        /** <code>ArchivalRefusal::OptionalContent</code>: Optional content in a part 1 document, which forbids it outright: the catalog of such a file may not carry <code>/OCProperties</code>. */
        ARCHIVAL_REFUSAL_OPTIONAL_CONTENT,
        /** <code>ArchivalRefusal::LayerConfigurationName</code>: A way of showing the document's layers that is to have the name of another (<code>DocumentBuilder::add_layer_configuration</code>), under parts 2 to 4: ISO 19005-2 6.9 requires each to have one that no other has. */
        ARCHIVAL_REFUSAL_LAYER_CONFIGURATION_NAME,
        /** <code>ArchivalRefusal::LayerOrder</code>: An order of the document's layers that leaves one of them out (<code>DocumentBuilder::set_layer_order</code>), under parts 2 to 4: ISO 19005-2 6.9 requires one that is there to name every layer. */
        ARCHIVAL_REFUSAL_LAYER_ORDER,
        /** <code>ArchivalRefusal::UndescribedColorant</code>: A <code>/DeviceN</code> naming a spot colour its <code>/Colorants</code> does not describe, under parts 2 to 4: ISO 19005-2 6.2.4.4 requires an entry for every spot colour a <code>/DeviceN</code> uses. */
        ARCHIVAL_REFUSAL_UNDESCRIBED_COLORANT,
        /** <code>ArchivalRefusal::InconsistentSeparation</code>: A <code>/Separation</code> for a colorant an earlier one already names, with a different alternate or tint transform, under parts 2 to 4: ISO 19005-2 6.2.4.4 requires every <code>/Separation</code> array of one name in a file to agree on both. */
        ARCHIVAL_REFUSAL_INCONSISTENT_SEPARATION,
        /** <code>ArchivalRefusal::AssociatedFile</code>: An associated file (ISO 32000-2 14.13) under a part that admits no embedded file this writer can vouch for. Part 1 forbids embedded files outright; part 2, and part 4 without level F, require the embedded file itself to conform (veraPDF's published rules 6.8-5 and 6.9-3), which nothing here can check of a caller's bytes; and part 4 level F requires an <code>/EmbeddedFiles</code> name tree (6.9-5) this writer does not keep. Part 3 admits them, and they are written. */
        ARCHIVAL_REFUSAL_ASSOCIATED_FILE,
        /** <code>ArchivalRefusal::SampleDepth</code>: An image of more than eight bits a sample in a part 1 document: its <code>/BitsPerComponent</code> may be 1, 2, 4 or 8 (ISO 19005-1 6.2.4), PDF 1.4 having no other. */
        ARCHIVAL_REFUSAL_SAMPLE_DEPTH,
        /** <code>ArchivalRefusal::ImageColour</code>: A JPEG 2000 image whose colours its own file alone can state, where the part does not take the file: one that has to go in by its samples, which the file says are luminance and colour differences (sYCC), say, and one of another number of colours than one, three or four (ISO 19005-2 6.2.8.3). */
        ARCHIVAL_REFUSAL_IMAGE_COLOUR,
        /** <code>ImageFileRefusal::NoSuchImage</code>: There is no image at this position of <code>Page::images</code>'s list. */
        IMAGE_FILE_REFUSAL_NO_SUCH_IMAGE,
        /** <code>ImageFileRefusal::Undecoded</code>: The listing could not decode the image: <code>PageImage::refused</code>'s reason. */
        IMAGE_FILE_REFUSAL_UNDECODED,
        /** <code>ImageFileRefusal::Fax</code>: A fax whose <code>/DecodeParms</code> a TIFF's directory cannot state: why. */
        IMAGE_FILE_REFUSAL_FAX,
        /** <code>ImageFileRefusal::Jbig2</code>: A JBIG2 stream and its globals that no file in Annex D's organisation frames: why. */
        IMAGE_FILE_REFUSAL_JBIG2,
        /** <code>ImageFileRefusal::Space</code>: An image no codec coded in a space a PNG cannot carry unconverted — <code>DeviceCMYK</code>, <code>Lab</code>, an <code>ICCBased</code> space of neither one nor three components, <code>Separation</code>, <code>DeviceN</code>, an <code>/Indexed</code> space over one of them, or one the listing could not read: the family's name. */
        IMAGE_FILE_REFUSAL_SPACE,
        /** <code>ImageFileRefusal::Png</code>: An image no codec coded whose samples no PNG describes: the encoder's reason, such as samples fewer than the geometry asks for, which the listing keeps as the stream gave them. */
        IMAGE_FILE_REFUSAL_PNG,
        /** <code>IndexError::Unreadable</code>: It cannot be read, for the reason a document search names: no password has opened it, or its encryption is a handler this build does not implement. */
        INDEX_ERROR_UNREADABLE,
        /** <code>IndexError::TooManyWords</code>: It holds more than <code>MAX_DOCUMENT_WORDS</code> words. */
        INDEX_ERROR_TOO_MANY_WORDS,
        /** <code>PatternError</code>: Why a pattern is refused, and where. */
        PATTERN_ERROR,
        /** <code>QueryError::NotOneWord</code>: A string the query holds folds to no word or to more than one: the string as the query gives it. */
        QUERY_ERROR_NOT_ONE_WORD,
        /** <code>QueryError::OverCap</code>: A number the query states is past its cap: a <code>Near</code>'s <code>within</code> past <code>MAX_PROXIMITY</code>, or a <code>Fuzzy</code> term's distance past <code>MAX_EDIT_DISTANCE</code>. */
        QUERY_ERROR_OVER_CAP,
        /** <code>QueryError::Empty</code>: An <code>And</code>, an <code>Or</code> or a <code>Phrase</code> holds nothing. */
        QUERY_ERROR_EMPTY,
        /** <code>RenderPartError::NoSuchXObject</code>: The page's <code>/Resources</code> have no <code>/XObject</code> of this name. */
        RENDER_PART_ERROR_NO_SUCH_X_OBJECT,
        /** <code>RenderPartError::NotAForm</code>: The XObject is not a form: an image, a PostScript XObject, or a stream with no <code>/Subtype</code> (8.8, Table 87). */
        RENDER_PART_ERROR_NOT_A_FORM,
        /** <code>RenderPartError::UnreadableForm</code>: A form whose stream could not be read. */
        RENDER_PART_ERROR_UNREADABLE_FORM,
        /** <code>RenderPartError::NoSuchAnnotation</code>: There is no entry at this index of <code>/Annots</code>. */
        RENDER_PART_ERROR_NO_SUCH_ANNOTATION,
        /** <code>RenderPartError::AnnotationNotDrawn</code>: The annotation exists and has nothing to draw. */
        RENDER_PART_ERROR_ANNOTATION_NOT_DRAWN,
        /** <code>SinkRefusal::Update</code>: <code>WriteMode::Incremental</code>: an update follows the file it is of. */
        SINK_REFUSAL_UPDATE,
        /** <code>SinkRefusal::Linearized</code>: <code>WriteOptions::linearize</code>: the first page, and where every other one is, stand before the rest of the file. */
        SINK_REFUSAL_LINEARIZED,
        /** <code>SinkRefusal::ObjectStreams</code>: <code>WriteOptions::object_streams</code>: every object that is no stream would be held until the last is there to pack it with. */
        SINK_REFUSAL_OBJECT_STREAMS,
        /** <code>SinkRefusal::GarbageCollection</code>: <code>WriteOptions::garbage_collect</code>: the last object may refer to the first. */
        SINK_REFUSAL_GARBAGE_COLLECTION,
        /** <code>SinkRefusal::Deduplication</code>: <code>WriteOptions::deduplicate_streams</code>: what refers to a stream is written before one like it comes. */
        SINK_REFUSAL_DEDUPLICATION,
        /** <code>SinkRefusal::Roles</code>: <code>WriteOptions::roles</code>: what refers to a stream says what it is for. */
        SINK_REFUSAL_ROLES,
        /** <code>SinkRefusal::Brotli</code>: <code>StreamCoding::Brotli</code>: a file with a stream of it says so in its header, which is written before any stream is coded. */
        SINK_REFUSAL_BROTLI,
        /** <code>SinkRefusal::UndoneFilters</code>: <code>WriteOptions::undo_filters</code>: what is built has the filters it is given. */
        SINK_REFUSAL_UNDONE_FILTERS,
        /** <code>SinkRefusal::VerbatimMetadata</code>: <code>WriteOptions::verbatim_metadata</code>: what is built came from no file. */
        SINK_REFUSAL_VERBATIM_METADATA,
        /** <code>SinkRefusal::Streamed</code>: Another sink has the document already (<code>crate::DocumentBuilder::stream_to</code>). */
        SINK_REFUSAL_STREAMED,
        /** <code>barcode::BarcodeError::Character</code>: A character its field cannot hold there, <code>position</code> characters in. */
        BARCODE_ERROR_CHARACTER,
        /** <code>barcode::BarcodeError::Length</code>: A field of a length it does not take. */
        BARCODE_ERROR_LENGTH,
        /** <code>barcode::BarcodeError::TooLong</code>: A field that comes to more bars than the format has for it. */
        BARCODE_ERROR_TOO_LONG,
        /** <code>barcode::BarcodeError::Code</code>: Words the error-correction code refused. */
        BARCODE_ERROR_CODE,
        /** <code>redact::FlattenError::NoSuchPage</code>: A page was asked for that the document does not have. */
        FLATTEN_ERROR_NO_SUCH_PAGE,
        /** <code>redact::FlattenError::NoResolution</code>: The resolution is no number above zero. */
        FLATTEN_ERROR_NO_RESOLUTION,
        /** <code>redact::FlattenError::Unreadable</code>: The document as it is edited does not open, or something of the pages, or of what the document says of them, has not arrived (<code>OpenError::SourceUnavailable</code>). */
        FLATTEN_ERROR_UNREADABLE,
        /** <code>subset::ExtendError::NoProgram</code>: The object is no font dictionary whose descriptor — its descendant's, for a composite font — embeds a program. */
        EXTEND_ERROR_NO_PROGRAM,
        /** <code>subset::ExtendError::Unreadable</code>: The program's stream does not decode. */
        EXTEND_ERROR_UNREADABLE,
        /** <code>subset::ExtendError::Refused</code>: <code>tinker_pdf_font::extend_subset</code> refused, by name: most often the face is not the one the subset was cut from. */
        EXTEND_ERROR_REFUSED,
        /** <code>OpenError::Gzip</code>: The bytes are a gzip file (RFC 1952) that does not read, or that wraps more than one open takes out of it. What a whole one wraps is opened as any other bytes are, and refused by that one's error. */
        OPEN_ERROR_GZIP,
        /** <code>ArchivalRefusal::Encrypted</code>: A save that is to encrypt the file, which no part has (<code>tinker_pdf::write::save_archival</code>). The builder encrypts nothing. */
        ARCHIVAL_REFUSAL_ENCRYPTED,
        /** <code>ArchivalRefusal::LaterVersion</code>: A document that is there already and says that it is of a later version of PDF than a file of the part may be of: of 2.0, under parts 1 to 3. What the version brought is in it still, and saying an earlier one would not take it out. */
        ARCHIVAL_REFUSAL_LATER_VERSION,
        /** <code>ArchivalRefusal::UnreadableMetadata</code>: A document that is there already, whose metadata cannot be read, so that what it says cannot be kept beside what the file says under the profile. */
        ARCHIVAL_REFUSAL_UNREADABLE_METADATA,
        /** <code>write::NotArchival</code>: Why <code>save_archival</code> wrote no file: every reason there is, those of the standard's each with its clause. */
        NOT_ARCHIVAL,
        /** <code>ArchiveRefusal::NotAMail</code>: Bytes opened as a mail that are none: what they begin with is no field of a message's header (RFC 5322 2.2), a name and a colon. */
        ARCHIVE_REFUSAL_NOT_A_MAIL,
        /** <code>FileKeyError::NotEncrypted</code>: The document is not encrypted, so there is nothing to open. */
        FILE_KEY_ERROR_NOT_ENCRYPTED,
        /** <code>FileKeyError::UnsupportedAlgorithm</code>: <code>/V</code> names no algorithm that ISO 32000 describes, so there is no saying what the key is for. */
        FILE_KEY_ERROR_UNSUPPORTED_ALGORITHM,
        /** <code>FileKeyError::WrongLength</code>: The key is not as long as the document's. */
        FILE_KEY_ERROR_WRONG_LENGTH,
        /** <code>FileKeyError::WrongKey</code>: It is not the document's file key: <code>/U</code>, or from revision 5 on <code>/Perms</code>, does not decrypt under it to what every document has there. */
        FILE_KEY_ERROR_WRONG_KEY,
        /** <code>LegacyPasswordError::User</code>: The user password has one. */
        LEGACY_PASSWORD_ERROR_USER,
        /** <code>LegacyPasswordError::Owner</code>: The owner password has one. */
        LEGACY_PASSWORD_ERROR_OWNER,
        /** <code>SinkRefusal::LegacyEncryption</code>: <code>WriteOptions::legacy_encryption</code>: before revision 6 the key is made of the file's identifier too, and that of every object. */
        SINK_REFUSAL_LEGACY_ENCRYPTION,
        /** <code>mobi::MobiError::Truncated</code>: The bytes end inside the header of a database or its list of records. */
        MOBI_ERROR_TRUNCATED,
        /** <code>mobi::MobiError::RecordOutOfPlace</code>: A record, by its number, that begins before the one in front of it ends, inside the list of the records, or past the end of the file. */
        MOBI_ERROR_RECORD_OUT_OF_PLACE,
        /** <code>mobi::MobiError::NotABook</code>: The database is none of a book's: its type and its creator are neither <code>BOOK</code> and <code>MOBI</code> nor those of a PalmDOC, <code>TEXt</code> and <code>REAd</code> or <code>TlDc</code>. */
        MOBI_ERROR_NOT_A_BOOK,
        /** <code>mobi::MobiError::NoSuchRecord</code>: There is no such record in the database, or, asked for one of the text, none in that. */
        MOBI_ERROR_NO_SUCH_RECORD,
        /** <code>mobi::MobiError::HeaderCut</code>: The first record ends inside a header that is in it, or the header says that it is shorter than what says so. */
        MOBI_ERROR_HEADER_CUT,
        /** <code>mobi::MobiError::TooFewRecords</code>: The first record says that there are more records of text than there are records. */
        MOBI_ERROR_TOO_FEW_RECORDS,
        /** <code>mobi::MobiError::UnknownCompression</code>: The text is compressed in a way that none of the format's numbers, which this is, stands for. */
        MOBI_ERROR_UNKNOWN_COMPRESSION,
        /** <code>mobi::MobiError::HuffmanCompressed</code>: The text is compressed by *HUFF/CDIC*, which is not read here. */
        MOBI_ERROR_HUFFMAN_COMPRESSED,
        /** <code>mobi::MobiError::Encrypted</code>: The text is encrypted, by the scheme of this number. */
        MOBI_ERROR_ENCRYPTED,
        /** <code>mobi::MobiError::UnknownEncoding</code>: The header names an encoding, by this number, that is neither windows-1252 (1252) nor UTF-8 (65001). */
        MOBI_ERROR_UNKNOWN_ENCODING,
        /** <code>mobi::MobiError::MetadataMalformed</code>: The header says that it has records of metadata and they do not stand behind it, or one of them is not in them whole. */
        MOBI_ERROR_METADATA_MALFORMED,
        /** <code>mobi::MobiError::TitleOutOfPlace</code>: The name of the book is not inside the first record. */
        MOBI_ERROR_TITLE_OUT_OF_PLACE,
        /** <code>mobi::MobiError::TrailerMalformed</code>: What stands behind the text in one of its records, by its number, is longer than the record is. */
        MOBI_ERROR_TRAILER_MALFORMED,
        /** <code>mobi::MobiError::TextMalformed</code>: A compressed record of the text, by its number, ends inside a pair or a run of literals, or copies from before its beginning. */
        MOBI_ERROR_TEXT_MALFORMED,
        /** <code>ofd::OfdError::Archive</code>: The bytes are no archive that opens, for this reason. */
        OFD_ERROR_ARCHIVE,
        /** <code>ofd::OfdError::NotAnOfd</code>: The archive has no <code>OFD.xml</code> at its root (6.2). */
        OFD_ERROR_NOT_AN_OFD,
        /** <code>ofd::OfdError::NoSuchFile</code>: The package has no file of this path. */
        OFD_ERROR_NO_SUCH_FILE,
        /** <code>ofd::OfdError::Unreadable</code>: The file of this path does not come out of the archive: it is encrypted, or compressed by another method than Deflate, the only one the draft has (6.1), or damaged, or past what one archive may inflate to in all, in which a file counts each time that it is read. */
        OFD_ERROR_UNREADABLE,
        /** <code>ofd::OfdError::Malformed</code>: The file of this path is no well-formed XML, or more of it than is read. */
        OFD_ERROR_MALFORMED,
        /** <code>ofd::OfdError::WrongRoot</code>: The root of a file is not the element of the draft's that it has to be. */
        OFD_ERROR_WRONG_ROOT,
        /** <code>OpenError::SecurityHandler</code>: What <code>OpenOptions::security_handler</code> answered for the document cannot be used, and which way: a fault of the host's, not of the file's. */
        OPEN_ERROR_SECURITY_HANDLER,
        /** <code>wrapper::WrapError::CoverEncrypted</code>: The cover is encrypted itself, and would open to nobody the wrapper is for. */
        WRAP_ERROR_COVER_ENCRYPTED,
        /** <code>wrapper::WrapError::NotEncrypted</code>: What was to be carried is not an encrypted PDF: it does not open as one, or it opens to anybody. */
        WRAP_ERROR_NOT_ENCRYPTED,
        /** <code>wrapper::WrapError::Name</code>: <code>/Subtype</code> or <code>/Version</code> cannot be a name: it is empty, or has a NUL. */
        WRAP_ERROR_NAME,
        /** <code>wrapper::WrapError::File</code>: The file could not be attached. */
        WRAP_ERROR_FILE,
        /** <code>wrapper::WrapError::Portfolio</code>: The document's collection could not be written. */
        WRAP_ERROR_PORTFOLIO,
        /** <code>HandlerFault::KeyLength</code>: The key is of a length that its cipher does not take. */
        HANDLER_FAULT_KEY_LENGTH,
        /** <code>HandlerFault::PrivateCipher</code>: The cipher is <code>EncryptionCipher::Private</code>, which is no cipher a key can be given for: the host has it, and decrypts by <code>Unlocked::PerObject</code>. */
        HANDLER_FAULT_PRIVATE_CIPHER,
        /** <code>print_marks::PrintMarksError::Setting</code>: A setting, which this names, is no number a mark can be drawn by. */
        PRINT_MARKS_ERROR_SETTING,
        /** <code>print_marks::PrintMarksError::Token</code>: A token in the information stands for nothing. */
        PRINT_MARKS_ERROR_TOKEN,
        /** <code>print_marks::PrintMarksError::Style</code>: The size of the information's style or its leading is none text can be set with, or a document cannot embed one of its fonts. */
        PRINT_MARKS_ERROR_STYLE,
        /** <code>print_marks::PrintMarksError::Refused</code>: The document claims to be PDF/A, and a mark is not allowed in one: colour bars where nothing says what its inks look like. */
        PRINT_MARKS_ERROR_REFUSED,
        /** <code>print_marks::PrintMarksError::Unreadable</code>: The document as the editor has it could not be read. */
        PRINT_MARKS_ERROR_UNREADABLE,
        /** <code>print_marks::PrintMarksError::Page</code>: A page could not be changed. */
        PRINT_MARKS_ERROR_PAGE,
        /** <code>PwgError::Type</code>: The standard has no such type of samples (Table 12). */
        PWG_ERROR_TYPE,
        /** <code>PwgError::Picture</code>: The page has no pixels, or fewer than it says, or lines longer than a header can say. */
        PWG_ERROR_PICTURE,
        /** <code>PwgError::Samples</code>: The page's samples aren't of the type its header has, and aren't made into it: a bitmap of eight bits for one of sixteen, a destination's values for a space they aren't values of, plates of other colorants. */
        PWG_ERROR_SAMPLES,
        /** <code>PwgError::Resolution</code>: A resolution of nothing. */
        PWG_ERROR_RESOLUTION,
        /** <code>PwgError::PageSize</code>: The size that is stated, in points or by a media name, isn't the bitmap's at its resolution, which is <code>bitmap</code>. */
        PWG_ERROR_PAGE_SIZE,
        /** <code>PwgError::LeadingEdge</code>: The edge that is stated isn't the one the bitmap's rows lie along. */
        PWG_ERROR_LEADING_EDGE,
        /** <code>PwgError::ImageBox</code>: The image box that is stated has nothing in it, or isn't inside the bitmap. */
        PWG_ERROR_IMAGE_BOX,
        /** <code>PwgError::AlternatePrimary</code>: A colour to print in place of black, for a page of several colours. */
        PWG_ERROR_ALTERNATE_PRIMARY,
        /** <code>PwgError::Text</code>: A text longer than 63 characters, or with one that isn't ASCII's or is NUL: which field. */
        PWG_ERROR_TEXT,
        /** <code>PwgError::MediaPosition</code>: A tray or a roll of a number the standard has no value for. */
        PWG_ERROR_MEDIA_POSITION,
        /** <code>PwgError::VendorData</code>: More vendor data than a header has room for: how many octets. */
        PWG_ERROR_VENDOR_DATA,
        /** <code>PwgError::Pages</code>: The stream has another number of pages than its headers say. */
        PWG_ERROR_PAGES,
        /** <code>signature::ClearSignatureError::NoSuchField</code>: The document has no field of this name. */
        CLEAR_SIGNATURE_ERROR_NO_SUCH_FIELD,
        /** <code>signature::ClearSignatureError::NotASignatureField</code>: The field of this name is no signature field. */
        CLEAR_SIGNATURE_ERROR_NOT_A_SIGNATURE_FIELD,
        /** <code>signature::ClearSignatureError::NotSigned</code>: The signature field of this name has no signature. */
        CLEAR_SIGNATURE_ERROR_NOT_SIGNED,
        /** <code>signature::ClearSignatureError::IsCertification</code>: The signature is the document's certification (12.8.2.2), at this level: <code>clear</code> does not take that away, and <code>clear_certification</code> does. */
        CLEAR_SIGNATURE_ERROR_IS_CERTIFICATION,
        /** <code>signature::ClearSignatureError::IsNoCertification</code>: The signature in the field of this name certifies nothing, so <code>clear_certification</code> leaves it to <code>clear</code>. */
        CLEAR_SIGNATURE_ERROR_IS_NO_CERTIFICATION,
        /** <code>signature::ClearSignatureError::Certified</code>: Another signature certifies the document and permits no change (12.8.2.2). */
        CLEAR_SIGNATURE_ERROR_CERTIFIED,
        /** <code>signature::ClearSignatureError::Locked</code>: Another signature locks the field (12.8.2.4), or has a lock that is not read whole since the document's signatures say too much (<code>super::CoverageDefect::Unread</code>). */
        CLEAR_SIGNATURE_ERROR_LOCKED,
        /** <code>form_actions::ActionError::NoCatalog</code>: The document has no catalog to say it in. */
        ACTION_ERROR_NO_CATALOG,
        /** <code>form_actions::ActionError::NoSuchPage</code>: It has no page at this place. */
        ACTION_ERROR_NO_SUCH_PAGE,
        /** <code>form_actions::ActionError::NoSuchField</code>: It has no field of this name. */
        ACTION_ERROR_NO_SUCH_FIELD,
        /** <code>form_actions::ActionError::NotThere</code>: The object is no annotation, or one of a type that has no action of the kind. */
        ACTION_ERROR_NOT_THERE,
        /** <code>form_actions::ActionError::LinkToNothing</code>: The link would do nothing (12.5.6.5): one that is to do nothing is taken out. */
        ACTION_ERROR_LINK_TO_NOTHING,
        /** <code>form_actions::ActionError::OfAField</code>: An annotation has no action for this: it is done to a field. */
        ACTION_ERROR_OF_A_FIELD,
        /** <code>form_actions::ActionError::NotAScript</code>: What is done to the document, and what a field is formatted, changed, validated and calculated by, can be a script alone (Tables 196 and 197), and this is the type of an action that is none. */
        ACTION_ERROR_NOT_A_SCRIPT,
        /** <code>form_actions::ActionError::Unwritable</code>: An action says less than its type asks for, or what no reader would find. */
        ACTION_ERROR_UNWRITABLE,
        /** <code>form_actions::ActionError::Scripts</code>: The scripts of the document cannot be written again as a tree (7.9.6): there would be more than are read, or not all that there are can be, and those would be lost. */
        ACTION_ERROR_SCRIPTS,
        /** <code>json_form::JsonFormError::Unreadable</code>: It cannot be read: its strings and its streams would be said to be what they are not. */
        JSON_FORM_ERROR_UNREADABLE,
        /** <code>json_form::JsonFormError::TooLarge</code>: It would have more than <code>MAX_JSON_MULTIPLE</code> bytes for each byte of the file. */
        JSON_FORM_ERROR_TOO_LARGE,
        /** <code>xmp::XmpError::NoNamespace</code>: The name is in no namespace (6.2). */
        XMP_ERROR_NO_NAMESPACE,
        /** <code>xmp::XmpError::BadName</code>: The name is none that XML has: it is empty, or has a character such as a space or a colon that no name has. */
        XMP_ERROR_BAD_NAME,
        /** <code>xmp::XmpError::ReservedName</code>: The name is one of RDF's or of XML's own, of which XMP has <code>rdf:type</code> and no other (6.2). The language of a value is <code>XmpValue::language</code>. */
        XMP_ERROR_RESERVED_NAME,
        /** <code>xmp::XmpError::Repeated</code>: Two fields of a structure, or two qualifiers of a value, have one name. */
        XMP_ERROR_REPEATED,
        /** <code>xmp::XmpError::BadCharacter</code>: A text has a character that XML does not have, not by a reference either: a control character but for the tab and the two that end a line, or U+FFFE or U+FFFF. */
        XMP_ERROR_BAD_CHARACTER,
        /** <code>xmp::XmpError::BadLanguage</code>: The language of a value is no language tag. */
        XMP_ERROR_BAD_LANGUAGE,
        /** <code>xmp::XmpError::TooDeep</code>: The values stand deeper in one another than are read of a packet, of which there are sixty at the most. */
        XMP_ERROR_TOO_DEEP,
        /** <code>AssociateError::Version</code>: The document declares this version. Associated files came with 2.0, and before it with PDF/A-3, which a document says that it is in its metadata. */
        ASSOCIATE_ERROR_VERSION,
        /** <code>AssociateError::NoSuchHolder</code>: The document has no such page, no structure tree, or no such object; or the object is none that has files. */
        ASSOCIATE_ERROR_NO_SUCH_HOLDER,
        /** <code>AssociateError::Unwritable</code>: <code>NewAssociatedFile::is_writable</code> refuses the file. */
        ASSOCIATE_ERROR_UNWRITABLE,
        /** <code>AssociateError::TooMany</code>: The holder would have more files than are read of one. */
        ASSOCIATE_ERROR_TOO_MANY,
        /** <code>AssociateError::NoSuchFile</code>: The holder has no file at this place. */
        ASSOCIATE_ERROR_NO_SUCH_FILE,
        /** <code>AccessibleHtmlError::NotTagged</code>: It has no structure tree: nothing says what its text is, so there is nothing to write. <code>Document::export</code> infers what it can of such a document. */
        ACCESSIBLE_HTML_ERROR_NOT_TAGGED,
        /** <code>structure_edit::StructureEditError::NoStructure</code>: The document has no structure tree, or one whose root is no object of its own, which no element could name (14.7.2). */
        STRUCTURE_EDIT_ERROR_NO_STRUCTURE,
        /** <code>structure_edit::StructureEditError::NotInTree</code>: This is no element of the tree: it is nothing of the kind, or what it says that it is in does not have it, which <code>crate::structure::repair</code> mends. */
        STRUCTURE_EDIT_ERROR_NOT_IN_TREE,
        /** <code>structure_edit::StructureEditError::Cycle</code>: The element would be in itself. */
        STRUCTURE_EDIT_ERROR_CYCLE,
        /** <code>structure_edit::StructureEditError::TooDeep</code>: Elements would be deeper in one another than are read. */
        STRUCTURE_EDIT_ERROR_TOO_DEEP,
        /** <code>structure_edit::StructureEditError::TooMany</code>: An element would have more kids than are read of one, or has more in it than is read. */
        STRUCTURE_EDIT_ERROR_TOO_MANY,
        /** <code>structure_edit::StructureEditError::NoNamespace</code>: The document has no namespace of this URI. */
        STRUCTURE_EDIT_ERROR_NO_NAMESPACE,
        /** <code>structure_edit::StructureEditError::NoRole</code>: Nothing says what an element of this type is: it is none that the standard has, and the document maps it to none. */
        STRUCTURE_EDIT_ERROR_NO_ROLE,
        /** <code>structure_edit::StructureEditError::NotAdmitted</code>: The tree would have an element where its type does not belong, or without one that it belongs with: what <code>crate::Document::validate_pdfua</code> would find. */
        STRUCTURE_EDIT_ERROR_NOT_ADMITTED,
        /** <code>structure_edit::StructureEditError::ContentNotAdmitted</code>: Content would be in the root of the tree, or in an element of this standard type, which has elements in it and nothing else. */
        STRUCTURE_EDIT_ERROR_CONTENT_NOT_ADMITTED,
        /** <code>structure_edit::StructureEditError::HasContent</code>: Something in the element is content. */
        STRUCTURE_EDIT_ERROR_HAS_CONTENT,
        /** <code>OutputError::UnknownFormat</code>: No format is called so (<code>OutputFormat::all</code>). */
        OUTPUT_ERROR_UNKNOWN_FORMAT,
        /** <code>OutputError::NoSuchPage</code>: The document has no such page. */
        OUTPUT_ERROR_NO_SUCH_PAGE,
        /** <code>OutputError::NotAPicture</code>: The page is no picture that the format has. */
        OUTPUT_ERROR_NOT_A_PICTURE,
        /** <code>OutputError::PageAgain</code>: The page was written before, and each page of the file is told from the others by its number in the document. */
        OUTPUT_ERROR_PAGE_AGAIN,
        /** <code>OutputError::NoPages</code>: No page was written, and a file of the format has one. */
        OUTPUT_ERROR_NO_PAGES,
        /** <code>OutputError::NotTheWhole</code>: The format is of a whole document, and other pages were written than all that there are, in their order. */
        OUTPUT_ERROR_NOT_THE_WHOLE,
        /** <code>OutputError::AccessibleHtml</code>: The document has no semantic HTML. */
        OUTPUT_ERROR_ACCESSIBLE_HTML,
        /** <code>OutputError::NotArchival</code>: The document is not the PDF/A that was asked for. */
        OUTPUT_ERROR_NOT_ARCHIVAL,
        /** <code>OutputError::Pwg</code>: A stream of PWG Raster has no such page. */
        OUTPUT_ERROR_PWG,
        /** <code>OutputError::Resolutions</code>: A page is drawn in square pixels, and <code>OutputOptions::pwg</code> says that they are not. */
        OUTPUT_ERROR_RESOLUTIONS,
        /** <code>OpenError::Limit</code>: One of <code>OpenOptions::limits</code> is past the most that it may be: which one, what was asked and what may be. Nothing was read. */
        OPEN_ERROR_LIMIT,
        /** <code>OpenError::NotInThisBuild</code>: The bytes are of a format that this build was made without what opens it: a build with this part of the engine opens them, or says what is wrong with them. */
        OPEN_ERROR_NOT_IN_THIS_BUILD,
        // </projected statuses>
    }

    /** {@code TpdfAuthLevel}. */
    public enum AuthLevel { NONE, USER, OWNER }

    /** {@code TpdfPixelFormat}. */
    public enum PixelFormat { GRAY8, GRAY_A8, RGB8, RGBA8 }

    /** {@code TpdfCoverage}. */
    public enum Coverage { WHOLE_FILE, REVISION, SUSPICIOUS }

    /** {@code TpdfCmsState}. */
    public enum CmsState { READ, ABSENT, UNREADABLE }

    /** {@code TpdfDocumentDigest}. {@code NOT_CHECKED} is not a failure. */
    public enum DocumentDigest { MATCHES, DIFFERS, NOT_CHECKED }

    /** {@code TpdfSignatureCheck}. {@code NOT_CHECKED} is not a failure. */
    public enum SignatureCheck { VERIFIED, FAILED, NOT_CHECKED }

    /** {@code TpdfChain}. */
    public enum Chain {
        ANCHORED_TO, SELF_SIGNED, INCOMPLETE, BROKEN, NO_ANCHORS, NO_SIGNER_CERTIFICATE, NOT_CHECKED
    }

    /** {@code TpdfWeakness}. */
    public enum Weakness {
        SHA1_DIGEST, SHA1_SIGNATURE, SHORT_RSA_KEY, COVERS_ONLY_A_REVISION, COVERAGE_SUSPICIOUS, OUTSIDE_VALIDITY,
        SHORT_DSA_KEY
    }

    /** {@code TpdfWriteMode}. */
    public enum WriteMode { REWRITE, INCREMENTAL }

    /** {@code TpdfWidgetDefect}. */
    public enum WidgetDefect { RECT_MISSING }

    /** {@code TpdfDestKind}: how a destination positions its page (12.3.2.2). */
    public enum DestKind { XYZ, FIT, FIT_H, FIT_V, FIT_R, FIT_B, FIT_BH, FIT_BV }

    /** {@code TpdfImageKind}. */
    public enum ImageKind { JPEG, RGB8, GRAY8 }

    /** {@code TpdfLabelStyle}. */
    public enum LabelStyle { DECIMAL, ROMAN_UPPER, ROMAN_LOWER, LETTERS_UPPER, LETTERS_LOWER, NONE }

    /** {@code TpdfInfoKey}. */
    public enum InfoKey { TITLE, AUTHOR, SUBJECT, KEYWORDS, CREATOR, PRODUCER, CREATION_DATE, MODIFICATION_DATE }

    /** {@code TpdfMetadataSync}. */
    public enum MetadataSync { ALONE, OTHER_HALF_UNCHANGED }

    /** {@code TpdfTrapped}. */
    public enum Trapped { ABSENT, TRUE, FALSE, UNKNOWN }

    /** {@code TpdfPageBoundary}. */
    public enum PageBoundary { MEDIA_BOX, CROP_BOX, BLEED_BOX, TRIM_BOX, ART_BOX }

    /** {@code TpdfRemoval}. */
    public enum Removal {
        JAVA_SCRIPT, DOCUMENT_JAVA_SCRIPT, CALCULATION_ORDER, XFA_FORM, ACTION, EMBEDDED_FILE_TREE, EMBEDDED_FILE,
        INFO, METADATA
    }

    /** {@code TpdfDestinationKind}. */
    public enum DestinationKind { ABSENT, EXPLICIT, NAMED, URI }

    /** {@code TpdfActionKind}. */
    public enum ActionKind { ABSENT, GO_TO, GO_TO_R, URI, NAMED, LAUNCH, OTHER }

    /** {@code TpdfFieldValueKind}: the shape of a field's value. */
    public enum FieldValueKind { NONE, TEXT, STATE, MANY }

    /** {@code TpdfFormDataWarningKind}: what a form-data reader set aside. */
    public enum FormDataWarningKind { NOT_READ, VALUE_UNREADABLE, TREE_CUT, UNNAMED }

    /** One button of a radio group: its export value, page and rectangle. */
    public record RadioButton(String exportValue, int page, double x0, double y0, double x1, double y1) {}

    /** {@code TpdfBlendMode}: 11.3.5's sixteen. */
    public enum BlendMode {
        NORMAL, MULTIPLY, SCREEN, OVERLAY, DARKEN, LIGHTEN, COLOR_DODGE, COLOR_BURN, HARD_LIGHT, SOFT_LIGHT,
        DIFFERENCE, EXCLUSION, HUE, SATURATION, COLOR, LUMINOSITY
    }

    /** {@code TpdfSoftMask}: which /SMask a graphics state writes. */
    public enum SoftMask { ABSENT, NONE, GROUP }

    /** {@code TpdfMaskKind}. */
    public enum MaskKind { ALPHA, LUMINOSITY }

    /** {@code TpdfDeviceSpace}. */
    public enum DeviceSpace { GRAY, RGB, CMYK }

    /** {@code TpdfTagText}: which text property a tag sets. */
    public enum TagText { TITLE, LANG, ALT, ACTUAL_TEXT, EXPANSION }

    /** {@code TpdfTilingType}, counted from zero. */
    public enum TilingType { CONSTANT_SPACING, NO_DISTORTION, FASTER_TILING }

    /**
     * A graphics state's overrides (Table 58); a null field writes no entry.
     * {@code maskForm} and {@code backdrop} belong to a {@code GROUP} mask.
     */
    public record ExtGState(Double fillAlpha, Double strokeAlpha, BlendMode blendMode, SoftMask softMask,
            MaskKind maskKind, String maskForm, double[] backdrop) {}

    /** A form's /Group (11.6.6). */
    public record TransparencyGroup(DeviceSpace colorSpace, boolean isolated, boolean knockout) {}

    /** One form-data warning: the key or element (null unless NOT_READ) and the field. */
    public record FormDataWarning(FormDataWarningKind kind, String what, String field) {}

    /**
     * {@code TpdfCommandKind}: every kind of record a command stream holds, as
     * the facade's {@code CommandKind} lists them. A kind's number on the wire
     * is another number, which {@link Command#number()} carries.
     */
    public enum CommandKind {
        END, FUNCTION, HALFTONE, STORED, COLORANTS, SOURCE, STATE, BEGIN_TEXT, GLYPH_RUN, END_TEXT, FILL_PATH,
        STROKE_PATH, CLIP_PATH, SAVE_STATE, RESTORE_STATE, DRAW_IMAGE, DRAW_SHADING, BEGIN_MARKED_CONTENT,
        END_MARKED_CONTENT, BEGIN_FORM, END_FORM, BEGIN_GROUP, END_GROUP, BEGIN_SOFT_MASK, END_SOFT_MASK,
        CLEAR_SOFT_MASK, GROUP_BUDGET_SPENT, RECURSION_REFUSED, NESTED_BUDGET_SPENT, PAGE, ANNOTATION,
        MISSING_FONT, REPAIRED_SPACE, SCOPE, OUTLINE, FONT_IDENTITY, PROFILE, COLOR_SPACE, IMAGE, INLINE_IMAGE,
        IMAGE_DECODE, SHADING_DEFINITION, SHADING, PATTERN, CELL, DEPTH_REFUSED, BEGIN_TYPE3_GLYPH,
        END_TYPE3_GLYPH
    }

    /** {@code TpdfCommandFieldTag}: what a command-stream field holds. */
    public enum CommandFieldTag { NOTHING, UNSIGNED, SIGNED, REAL, BYTES, REALS, NATURALS, STRINGS }

    /** {@code TpdfImageAnswer}: what a page's resources answered for an image. */
    public enum ImageAnswer { ABSENT, IMAGE, REFUSED }

    /**
     * {@code TpdfUsage}: how a render will be used, the event whose
     * optional-content states a command stream's calls carry (ISO 32000-2
     * 8.11.4.4).
     */
    public enum Usage { VIEW, PRINT, EXPORT }

    /**
     * {@code TpdfCommandBudgets}: the most a command stream may make a reader
     * hold (docs/design/command-stream.md, "The reader's budgets"), each
     * unsigned and held in its Java type's bits -- records and bytes in a
     * {@code long}, how deep streams, functions and colour spaces nest in an
     * {@code int}. A stream past any of them is refused naming it.
     * {@link #defaults()} is the design's, which
     * {@link CommandStream#parse(byte[])} reads under, and
     * {@link CommandStream#parseWith(byte[], CommandBudgets)} reads under the
     * ones a caller sets.
     */
    public record CommandBudgets(long records, long bytes, int depth, int functions, int spaces) {
        /** Records @0, bytes @8, depth @16, functions @20, spaces @24, padded to 32. */
        static final long SIZE = 32;

        /** The design's budgets. */
        public static CommandBudgets defaults() {
            try (Arena arena = Arena.ofConfined()) {
                MemorySegment out = Native.slot(arena, SIZE);
                Native.check(Native.tpdf_command_budgets_default, out);
                return new CommandBudgets(out.get(Native.LONG, 0), out.get(Native.LONG, 8), out.get(Native.INT, 16),
                        out.get(Native.INT, 20), out.get(Native.INT, 24));
            }
        }

        /** The budgets as the C ABI reads them, in {@code arena}. */
        MemorySegment laid(Arena arena) {
            MemorySegment out = Native.slot(arena, SIZE);
            out.set(Native.LONG, 0, records);
            out.set(Native.LONG, 8, bytes);
            out.set(Native.INT, 16, depth);
            out.set(Native.INT, 20, functions);
            out.set(Native.INT, 24, spaces);
            return out;
        }
    }

    /**
     * {@code COMMAND_STREAM_MAJOR}: the major version of the command stream
     * this build writes and reads. A stream of a newer major is refused.
     */
    public static int commandStreamMajor() {
        return Short.toUnsignedInt((short) Native.call(Native.tpdf_command_stream_major));
    }

    /**
     * {@code COMMAND_STREAM_MINOR}: the minor version this build writes, and
     * the newest whose every kind it knows. A record of a kind a newer minor
     * added reads as a kind this build does not know.
     */
    public static int commandStreamMinor() {
        return Short.toUnsignedInt((short) Native.call(Native.tpdf_command_stream_minor));
    }

    /**
     * {@code TpdfCommand}: one record as the cursor reads it. {@code kind} is
     * null for a kind this build does not know, which a stream of a newer
     * minor version holds, and {@code number} is the kind's number on the
     * wire, known or not; {@code index} is the record's place, from 0, which
     * the stream's accessors name it by. The end stands at the number of
     * records, with no fields.
     */
    public record Command(CommandKind kind, int number, int index, int fieldCount) {}

    /**
     * A record and its fields, in their places: a command's state is its
     * field 0, a reference to the {@code STATE} records before it in their
     * order (docs/design/command-stream.md, "The records").
     */
    public record CommandRecord(CommandKind kind, int number, int index, List<CommandField> fields) {}

    /**
     * {@code TpdfCommandOutline}: a glyph's outline record. {@code operators}
     * is a byte a segment (0 a move, 1 a line, 2 a quadratic, 3 a cubic, 4 a
     * close), and {@code numbers} their numbers in order, in a space where a
     * unit is an em; both are empty where {@code found} is false.
     */
    public record CommandOutline(long scope, long fontId, int code, boolean found, byte[] operators,
            double[] numbers) {}

    /**
     * {@code TpdfCommandImage}: an image's decode at one reduction.
     * {@code window} is {x, y, width, height} where the samples are a window
     * of the decode, and null where they are all of it; {@code codec} names a
     * refused decode's codec, and is empty otherwise. {@code rgb} holds three
     * bytes a sample, row-major from the top, and is empty where
     * {@code twoColour} holds a byte a sample choosing between
     * {@code colours}' two: red, green, blue and alpha of a zero, then of any
     * other.
     */
    public record CommandImage(long image, int reduction, ImageAnswer answer, int width, int height, int[] window,
            boolean stencil, boolean interpolate, String codec, byte[] rgb, byte[] alpha, byte[] twoColour,
            byte[] colours) {}

    /**
     * {@code TpdfCommandField}: one field, its tag beside the value the tag
     * says it holds. {@link #value()} is null for {@code NOTHING}, a
     * {@link Long} for {@code UNSIGNED} (its 64 bits, read with
     * {@link Long#toUnsignedString(long)}) and {@code SIGNED}, a {@link Double}
     * for {@code REAL}, and a {@code byte[]}, {@code double[]}, {@code long[]}
     * or {@code List<byte[]>} for {@code BYTES}, {@code REALS},
     * {@code NATURALS} and {@code STRINGS}, each a copy. Two fields are equal
     * when their tags and values are, a real by its bits.
     */
    public static final class CommandField {
        private final CommandFieldTag tag;
        private final Object value;

        private CommandField(CommandFieldTag tag, Object value) {
            this.tag = tag;
            this.value = value;
        }

        public static CommandField nothing() {
            return new CommandField(CommandFieldTag.NOTHING, null);
        }

        /** An unsigned integer, its 64 bits in a long. A reference to a record is one. */
        public static CommandField unsigned(long value) {
            return new CommandField(CommandFieldTag.UNSIGNED, value);
        }

        public static CommandField signed(long value) {
            return new CommandField(CommandFieldTag.SIGNED, value);
        }

        public static CommandField real(double value) {
            return new CommandField(CommandFieldTag.REAL, value);
        }

        public static CommandField bytes(byte[] value) {
            return new CommandField(CommandFieldTag.BYTES, value.clone());
        }

        public static CommandField reals(double[] value) {
            return new CommandField(CommandFieldTag.REALS, value.clone());
        }

        public static CommandField naturals(long[] value) {
            return new CommandField(CommandFieldTag.NATURALS, value.clone());
        }

        public static CommandField strings(List<byte[]> value) {
            return new CommandField(CommandFieldTag.STRINGS, copies(value));
        }

        public CommandFieldTag tag() {
            return tag;
        }

        public Object value() {
            return switch (tag) {
                case BYTES -> ((byte[]) value).clone();
                case REALS -> ((double[]) value).clone();
                case NATURALS -> ((long[]) value).clone();
                case STRINGS -> copies(strings());
                default -> value;
            };
        }

        @SuppressWarnings("unchecked")
        private List<byte[]> strings() {
            return (List<byte[]>) value;
        }

        private static List<byte[]> copies(List<byte[]> strings) {
            List<byte[]> out = new ArrayList<>(strings.size());
            for (byte[] string : strings) {
                out.add(string.clone());
            }
            return out;
        }

        @Override
        public boolean equals(Object other) {
            if (!(other instanceof CommandField that) || that.tag != tag) {
                return false;
            }
            return switch (tag) {
                case NOTHING -> true;
                case UNSIGNED, SIGNED -> value.equals(that.value);
                case REAL -> Double.doubleToRawLongBits((Double) value) == Double.doubleToRawLongBits((Double) that.value);
                case BYTES -> Arrays.equals((byte[]) value, (byte[]) that.value);
                case REALS -> Arrays.equals(bits((double[]) value), bits((double[]) that.value));
                case NATURALS -> Arrays.equals((long[]) value, (long[]) that.value);
                case STRINGS -> {
                    List<byte[]> ours = strings();
                    List<byte[]> theirs = that.strings();
                    boolean same = ours.size() == theirs.size();
                    for (int at = 0; same && at < ours.size(); at++) {
                        same = Arrays.equals(ours.get(at), theirs.get(at));
                    }
                    yield same;
                }
            };
        }

        @Override
        public int hashCode() {
            int hash = switch (tag) {
                case NOTHING -> 0;
                case UNSIGNED, SIGNED -> value.hashCode();
                case REAL -> Long.hashCode(Double.doubleToRawLongBits((Double) value));
                case BYTES -> Arrays.hashCode((byte[]) value);
                case REALS -> Arrays.hashCode(bits((double[]) value));
                case NATURALS -> Arrays.hashCode((long[]) value);
                case STRINGS -> {
                    int combined = 1;
                    for (byte[] string : strings()) {
                        combined = 31 * combined + Arrays.hashCode(string);
                    }
                    yield combined;
                }
            };
            return hash * 31 + tag.ordinal();
        }

        @Override
        public String toString() {
            return switch (tag) {
                case NOTHING -> "NOTHING";
                case UNSIGNED -> "UNSIGNED " + Long.toUnsignedString((Long) value);
                case SIGNED, REAL -> tag + " " + value;
                case BYTES -> "BYTES " + Arrays.toString((byte[]) value);
                case REALS -> "REALS " + Arrays.toString((double[]) value);
                case NATURALS -> "NATURALS " + Arrays.toString((long[]) value);
                case STRINGS -> "STRINGS " + strings().size();
            };
        }

        private static long[] bits(double[] reals) {
            long[] out = new long[reals.length];
            for (int at = 0; at < reals.length; at++) {
                out[at] = Double.doubleToRawLongBits(reals[at]);
            }
            return out;
        }
    }

    /** The {@code TPDF_SCRIPT_*} policy bits. */
    public static final int SCRIPT_CALCULATE = 1;
    public static final int SCRIPT_FORMAT = 1 << 1;
    public static final int SCRIPT_KEYSTROKE = 1 << 2;
    public static final int SCRIPT_VALIDATE = 1 << 3;
    public static final int SCRIPT_DOCUMENT = 1 << 4;
    public static final int SCRIPT_CATALOG = 1 << 5;
    public static final int SCRIPT_DEFAULT = SCRIPT_CALCULATE | SCRIPT_FORMAT;

    /** {@code TPDF_ENTROPY_LEN}: the random bytes an encrypted save takes. */
    public static final int ENTROPY_LEN = 48;

    /** The engine's version. */
    public static String version() {
        return Native.readCString(Native.callAddress(Native.tpdf_version));
    }

    /** A destination's view; a null number is the file's null, "retain the current value". */
    public record View(DestKind kind, Double left, Double bottom, Double right, Double top, Double zoom) {
        public static View of(DestKind kind) {
            return new View(kind, null, null, null, null, null);
        }

        /** {@code TpdfDestination}: kind @0, then five doubles from @8; 48 bytes. */
        void write(MemorySegment segment, long offset) {
            segment.set(Native.INT, offset, kind.ordinal());
            segment.set(Native.DOUBLE, offset + 8, Native.nanFor(left));
            segment.set(Native.DOUBLE, offset + 16, Native.nanFor(bottom));
            segment.set(Native.DOUBLE, offset + 24, Native.nanFor(right));
            segment.set(Native.DOUBLE, offset + 32, Native.nanFor(top));
            segment.set(Native.DOUBLE, offset + 40, Native.nanFor(zoom));
        }

        static View read(MemorySegment segment, long offset) {
            return new View(DestKind.values()[segment.get(Native.INT, offset)],
                    Native.nullable(segment.get(Native.DOUBLE, offset + 8)),
                    Native.nullable(segment.get(Native.DOUBLE, offset + 16)),
                    Native.nullable(segment.get(Native.DOUBLE, offset + 24)),
                    Native.nullable(segment.get(Native.DOUBLE, offset + 32)),
                    Native.nullable(segment.get(Native.DOUBLE, offset + 40)));
        }
    }

    /** The engine's own {@code /Fit} view, from {@code tpdf_destination_init_fit}. */
    public static View fitView() {
        try (Arena arena = Arena.ofConfined()) {
            MemorySegment raw = Native.slot(arena, 48);
            Native.check(Native.tpdf_destination_init_fit, raw);
            return View.read(raw, 0);
        }
    }

    /** Where a link or an outline entry goes: a page with a view, or a URI. */
    public record Target(Integer page, View view, String uri) {
        public static Target page(int index, View view) {
            return new Target(index, view, null);
        }

        public static Target uri(String uri) {
            return new Target(null, null, uri);
        }

        /** {@code TpdfTarget}: kind @0, page_index @4, view @8, uri @56; 64 bytes. */
        MemorySegment write(Arena arena) {
            MemorySegment raw = Native.slot(arena, 64);
            raw.set(Native.INT, 0, uri != null ? 1 : 0);
            raw.set(Native.INT, 4, page == null ? 0 : page);
            (view == null ? fitView() : view).write(raw, 8);
            raw.set(Native.ADDRESS, 56, Native.cStringOrNull(arena, uri));
            return raw;
        }
    }

    /** An indirect reference. */
    public record Ref(int object, int generation) {}

    /** A destination as read: a page and a view, a name, or a URI. */
    public record Destination(DestinationKind kind, Integer pageIndex, Ref pageRef, View view, byte[] bytes) {
        /**
         * {@code TpdfDestinationRead}: kind @0, has_page_index @4, page_index @8,
         * has_page_ref @12, page_object @16, page_generation @20, view @24; 72 bytes.
         */
        static Destination read(MemorySegment raw, byte[] bytes) {
            DestinationKind kind = DestinationKind.values()[raw.get(Native.INT, 0)];
            if (kind == DestinationKind.ABSENT) {
                return null;
            }
            return new Destination(kind,
                    raw.get(Native.INT, 4) == 0 ? null : raw.get(Native.INT, 8),
                    raw.get(Native.INT, 12) == 0 ? null
                            : new Ref(raw.get(Native.INT, 16), Short.toUnsignedInt(raw.get(Native.SHORT, 20))),
                    View.read(raw, 24), bytes);
        }
    }

    public record OutlineItem(int depth, boolean open, String title, Destination destination) {}

    public record Link(double x0, double y0, double x1, double y1, Ref reference, ActionKind action,
            Destination destination, byte[] actionBytes) {}

    public record Warning(long offset, Ref object, String kind, String message) {}

    public record Defect(String rule, String message) {}

    public record SkippedWidget(int object, int generation, WidgetDefect defect, String message) {}

    public record Span(long start, long length) {}

    public record Signature(String fieldName, String subFilter, String reason, String location, String name,
            Coverage coverage, boolean coversWholeFile, boolean usageRights, int certificationLevel,
            List<Span> spans) {}

    /** {@code signerValidity} is {notBefore, notAfter}, or null with no signer. */
    public record Verdict(CmsState cms, DocumentDigest documentDigest, SignatureCheck signature, Chain chain,
            String signerSubject, String signerIssuer, long[] signerValidity, List<Weakness> weaknesses) {}

    public record PageLabelRange(int firstPage, LabelStyle style, String prefix, int start) {}

    /** A date; a null offset is a date that names no zone. */
    public record Date(int year, int month, int day, int hour, int minute, int second, Integer utcOffsetMinutes) {
        /** {@code TpdfDate}: eight int32s; 32 bytes. */
        MemorySegment write(Arena arena) {
            MemorySegment raw = Native.slot(arena, 32);
            int[] fields = {year, month, day, hour, minute, second, utcOffsetMinutes == null ? 0 : 1,
                utcOffsetMinutes == null ? 0 : utcOffsetMinutes};
            for (int i = 0; i < fields.length; i++) {
                raw.set(Native.INT, i * 4L, fields[i]);
            }
            return raw;
        }
    }

    public record EmbeddedFile(String name, String filename, String description, String mimeType, Date created,
            Date modified, byte[] data) {}

    public record Sanitise(boolean javascript, boolean actions, boolean embeddedFiles, boolean metadata) {}

    /** One step of a path: a dictionary key, or an array index. */
    public record PathStep(byte[] key, Long index) {}

    public record RemovedEntry(Ref holder, List<PathStep> path, Removal what, byte[] action) {}

    public record DeletedObject(Ref object, Removal what, byte[] action) {}

    public record SanitiseReport(List<RemovedEntry> removed, List<DeletedObject> deleted) {}

    public record ChangedField(String name, String value) {}

    public record Recalculation(List<ChangedField> changed, int skipped, List<String> cascadesCut,
            List<String> refused) {}

    /** What a keystroke or validate action answered; a refusal is the form working, not an error. */
    public record ScriptAnswer(boolean accepted, String value) {}

    public record Rect(double x0, double y0, double x1, double y1) {}

    /**
     * How to encrypt on save. {@code entropy} is exactly {@link #ENTROPY_LEN}
     * caller-supplied bytes; there is no default, because the engine has no
     * opinion about where randomness comes from.
     */
    public record Encryption(String userPassword, String ownerPassword, int permissions, byte[] entropy) {}

    /**
     * {@code TpdfWriteOptions}, field for field. Start from {@link #writeOptions()},
     * the engine's own defaults, and change what you mean.
     */
    public static final class WriteOptions {
        public WriteMode mode;
        public boolean linearize;
        public int versionMajor;
        public int versionMinor;
        public boolean objectStreams;
        public boolean compress;
        public boolean garbageCollect;
        public Encryption encryption;

        WriteOptions() {}

        /**
         * mode @0, linearize @4, version_major @8, version_minor @12,
         * object_streams @16, compress @20, garbage_collect @24, encryption @32;
         * 40 bytes. {@code TpdfEncryption}: user_password @0, owner_password @8,
         * permissions @16, entropy @24, entropy_len @32; 40 bytes.
         */
        MemorySegment write(Arena arena) {
            MemorySegment raw = Native.slot(arena, 40);
            raw.set(Native.INT, 0, mode.ordinal());
            raw.set(Native.INT, 4, Native.flag(linearize));
            raw.set(Native.INT, 8, versionMajor);
            raw.set(Native.INT, 12, versionMinor);
            raw.set(Native.INT, 16, Native.flag(objectStreams));
            raw.set(Native.INT, 20, Native.flag(compress));
            raw.set(Native.INT, 24, Native.flag(garbageCollect));
            if (encryption != null) {
                MemorySegment lock = Native.slot(arena, 40);
                lock.set(Native.ADDRESS, 0, Native.cStringOrNull(arena, encryption.userPassword()));
                lock.set(Native.ADDRESS, 8, Native.cStringOrNull(arena, encryption.ownerPassword()));
                lock.set(Native.INT, 16, encryption.permissions());
                byte[] entropy = encryption.entropy() == null ? new byte[0] : encryption.entropy();
                lock.set(Native.ADDRESS, 24, Native.bytes(arena, entropy));
                lock.set(Native.LONG, 32, entropy.length);
                raw.set(Native.ADDRESS, 32, lock);
            }
            return raw;
        }
    }

    /** What {@code tpdf_write_options_init} fills in. */
    public static WriteOptions writeOptions() {
        try (Arena arena = Arena.ofConfined()) {
            MemorySegment raw = Native.slot(arena, 40);
            Native.check(Native.tpdf_write_options_init, raw);
            WriteOptions options = new WriteOptions();
            options.mode = WriteMode.values()[raw.get(Native.INT, 0)];
            options.linearize = raw.get(Native.INT, 4) != 0;
            options.versionMajor = raw.get(Native.INT, 8);
            options.versionMinor = raw.get(Native.INT, 12);
            options.objectStreams = raw.get(Native.INT, 16) != 0;
            options.compress = raw.get(Native.INT, 20) != 0;
            options.garbageCollect = raw.get(Native.INT, 24) != 0;
            return options;
        }
    }
}
