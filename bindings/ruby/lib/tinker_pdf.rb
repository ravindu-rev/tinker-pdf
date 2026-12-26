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
    # `limits::MAX_CALC_FIELDS`. Refused rather than truncated, for the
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
    # class, and there was a script of that class to run.
    CALC_ERROR_REFUSED = 24
    # `DocumentError::PasswordRequired`: The document is encrypted and no password has been accepted yet.
    DOCUMENT_ERROR_PASSWORD_REQUIRED = 25
    # `DocumentError::UnsupportedEncryption`: The document is encrypted with a handler this build does not implement.
    DOCUMENT_ERROR_UNSUPPORTED_ENCRYPTION = 26
    # `AuthError::NotEncrypted`: The document is not encrypted, so there is nothing to authenticate.
    AUTH_ERROR_NOT_ENCRYPTED = 27
    # `AuthError::UnsupportedHandler`: `/Filter` names a handler this engine does not implement — a vendor's
    # own, or `/Adobe.PubSec` reached through the *password* door.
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
    # `ScriptError::TooLong`: Source past `limits::MAX_SCRIPT_LEN`, or a `/JS` the field model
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
    # `ScriptError::StringTooLong`: A string past `limits::MAX_SCRIPT_STRING`.
    SCRIPT_ERROR_STRING_TOO_LONG = 63
    # `ScriptError::ArrayTooLong`: An array past `limits::MAX_SCRIPT_ARRAY`.
    SCRIPT_ERROR_ARRAY_TOO_LONG = 64
    # `ScriptError::TooManyVars`: More variables than `limits::MAX_SCRIPT_VARS`.
    SCRIPT_ERROR_TOO_MANY_VARS = 65
    # `ScriptError::NotADefinition`: Something at document scope that is not a function definition
    # (7.7.4).
    SCRIPT_ERROR_NOT_A_DEFINITION = 66
    # `ScriptError::Recursion`: A function that calls itself, directly or through another.
    SCRIPT_ERROR_RECURSION = 67
    # `ScriptError::TooManyFunctions`: More document-level functions than `limits::MAX_SCRIPT_FUNCTIONS`.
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
  end

  module Weakness
    SHA1_DIGEST = 0
    SHA1_SIGNATURE = 1
    SHORT_RSA_KEY = 2
    COVERS_ONLY_A_REVISION = 3
    COVERAGE_SUSPICIOUS = 4
    OUTSIDE_VALIDITY = 5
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
