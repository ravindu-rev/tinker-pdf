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
        /** <code>CalcError::TooManyFields</code>: More fields carry a calculate action than <code>limits::MAX_CALC_FIELDS</code>. Refused rather than truncated, for the same reason a failing script refuses the pass. */
        CALC_ERROR_TOO_MANY_FIELDS,
        /** <code>CalcError::NoSuchField</code>: <code>formatted_value</code> was asked about a field the form does not have. */
        CALC_ERROR_NO_SUCH_FIELD,
        /** <code>CalcError::Invalid</code>: A field's own <code>/AA /V</code> validate action refused the value the pass computed for it (12.6.4.16 table 196). */
        CALC_ERROR_INVALID,
        /** <code>CalcError::DocumentScript</code>: A document-level script (7.7.4) would not read as a name table of function definitions. Names the tree key it came under and why. */
        CALC_ERROR_DOCUMENT_SCRIPT,
        /** <code>CalcError::Refused</code>: The <code>ScriptPolicy</code> this pass ran under does not allow that trigger class, and there was a script of that class to run. */
        CALC_ERROR_REFUSED,
        /** <code>DocumentError::PasswordRequired</code>: The document is encrypted and no password has been accepted yet. */
        DOCUMENT_ERROR_PASSWORD_REQUIRED,
        /** <code>DocumentError::UnsupportedEncryption</code>: The document is encrypted with a handler this build does not implement. */
        DOCUMENT_ERROR_UNSUPPORTED_ENCRYPTION,
        /** <code>AuthError::NotEncrypted</code>: The document is not encrypted, so there is nothing to authenticate. */
        AUTH_ERROR_NOT_ENCRYPTED,
        /** <code>AuthError::UnsupportedHandler</code>: <code>/Filter</code> names a handler this engine does not implement — a vendor's own, or <code>/Adobe.PubSec</code> reached through the *password* door. */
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
        /** <code>ScriptError::TooLong</code>: Source past <code>limits::MAX_SCRIPT_LEN</code>, or a <code>/JS</code> the field model already reported as <code>crate::form::Script::Oversize</code>. */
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
        /** <code>ScriptError::StringTooLong</code>: A string past <code>limits::MAX_SCRIPT_STRING</code>. */
        SCRIPT_ERROR_STRING_TOO_LONG,
        /** <code>ScriptError::ArrayTooLong</code>: An array past <code>limits::MAX_SCRIPT_ARRAY</code>. */
        SCRIPT_ERROR_ARRAY_TOO_LONG,
        /** <code>ScriptError::TooManyVars</code>: More variables than <code>limits::MAX_SCRIPT_VARS</code>. */
        SCRIPT_ERROR_TOO_MANY_VARS,
        /** <code>ScriptError::NotADefinition</code>: Something at document scope that is not a function definition (7.7.4). */
        SCRIPT_ERROR_NOT_A_DEFINITION,
        /** <code>ScriptError::Recursion</code>: A function that calls itself, directly or through another. */
        SCRIPT_ERROR_RECURSION,
        /** <code>ScriptError::TooManyFunctions</code>: More document-level functions than <code>limits::MAX_SCRIPT_FUNCTIONS</code>. */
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
        /** <code>ArchiveRefusal::NotAZip</code>: A container this build does not read: RAR, 7z, tar. */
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
        /** <code>ArchiveRefusal::UnreadablePackage</code>: An OPC package that claims to be an XPS and whose own structure will not read (gap 30, milestone 3). */
        ARCHIVE_REFUSAL_UNREADABLE_PACKAGE,
        /** <code>ArchiveRefusal::Interleaved</code>: An interleaved package whose pieces (OPC 7.2.4's <code>…/[0].piece</code> items) do not assemble into a part: a piece number missing or repeated, no <code>.last</code> piece or one that is not the highest, a number with a leading zero, or a part stored both whole and in pieces. */
        ARCHIVE_REFUSAL_INTERLEAVED,
        /** <code>ArchiveRefusal::InvalidPartName</code>: A package holding an item that is not a part name (OPC 6.2.2.2) and is not the content-types item. */
        ARCHIVE_REFUSAL_INVALID_PART_NAME,
        /** <code>ArchiveRefusal::AmbiguousPartNames</code>: A package holding two part names equal under OPC 6.2.2.3's ASCII case folding, or one name derivable from another — <code>/a</code> beside <code>/A</code>, or <code>/segment1</code> beside <code>/segment1/segment2</code>. */
        ARCHIVE_REFUSAL_AMBIGUOUS_PART_NAMES,
        /** <code>ArchiveRefusal::NoFixedPages</code>: An XPS whose fixed payload names no page: a <code>FixedDocumentSequence</code> that will not read or names no document, or a document set that names no <code>PageContent</code> between them. */
        ARCHIVE_REFUSAL_NO_FIXED_PAGES,
        /** <code>ArchiveRefusal::UnreadableContainer</code>: An OCF container whose own <code>META-INF</code> will not read (gap 31, milestone 3). */
        ARCHIVE_REFUSAL_UNREADABLE_CONTAINER,
        /** <code>ArchiveRefusal::RootfileMissing</code>: A container naming a package document the book does not hold (gap 31, milestone 3). */
        ARCHIVE_REFUSAL_ROOTFILE_MISSING,
        /** <code>ArchiveRefusal::EncryptedResources</code>: A book whose resources are encrypted rather than obfuscated (gap 31, milestone 3). */
        ARCHIVE_REFUSAL_ENCRYPTED_RESOURCES,
        /** <code>ArchiveRefusal::UnpaginatedBook</code>: An EPUB: recognised, read as far as its container goes, and not laid out (gap 31, milestone 3). */
        ARCHIVE_REFUSAL_UNPAGINATED_BOOK,
        /** <code>ArchiveRefusal::UnreadablePackageDocument</code>: A book whose package document will not read (gap 31, milestone 4). */
        ARCHIVE_REFUSAL_UNREADABLE_PACKAGE_DOCUMENT,
        /** <code>ArchiveRefusal::UnsupportedPackageVersion</code>: A package document declaring a version this build does not read (gap 31, milestone 4). */
        ARCHIVE_REFUSAL_UNSUPPORTED_PACKAGE_VERSION,
        /** <code>ArchiveRefusal::EmptySpine</code>: A package document whose spine holds no <code>itemref</code> (gap 31, milestone 4). */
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
        /** <code>cbz::ZipEntryError::ChecksumMismatch</code>: The CRC-32 of the data is not the one the archive recorded. **The entry is refused, not warned about**: this is the only check that will ever be made on bytes gap 29's design passes through untouched. */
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
        /** <code>epub::ocf::PathDefect::TooLong</code>: Past <code>super::MAX_OCF_PATH_LEN</code>. */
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
    public enum Chain { ANCHORED_TO, SELF_SIGNED, INCOMPLETE, BROKEN, NO_ANCHORS, NO_SIGNER_CERTIFICATE }

    /** {@code TpdfWeakness}. */
    public enum Weakness {
        SHA1_DIGEST, SHA1_SIGNATURE, SHORT_RSA_KEY, COVERS_ONLY_A_REVISION, COVERAGE_SUSPICIOUS, OUTSIDE_VALIDITY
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
