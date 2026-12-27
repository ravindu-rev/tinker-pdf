//! Content-stream tokenizer and interpreter, the `Device` trait seam, the
//! text-extraction device (which needs no rasterizer), the recording device
//! every later consumer of a page's content starts from, the filtering
//! device that drops classes of content or forces them black, the codec
//! that writes a recording as a command stream and reads it back
//! (`docs/design/command-stream.md`), the parser and matcher of search
//! patterns (`docs/design/regex-search.md`), the grid layout-preserving
//! plain text is laid out on and the tables it transliterates a character an
//! encoding lacks by (`docs/design/layout-text.md`), selection between two
//! points (`docs/design/selection.md`), and what an editor of a page's content
//! works with (`docs/design/page-objects.md`): the objects a stream draws, each
//! with its operators, the token writer operators are written back through, the
//! splice that replaces some of a stream's spans and copies the rest, the filter
//! that says of each operator what stands in its place, and the check that
//! operators somebody hands it read as whole objects by themselves.
//!
//! Feature documentation: `docs/features/content-and-text.md`.

#![forbid(unsafe_code)]

pub mod clean;
pub mod commands;
pub mod cull;
pub mod device;
pub mod emit;
pub mod filter;
pub mod interpret;
pub mod layout_text;
pub mod minify;
pub mod names;
pub mod objects;
pub mod plain;
pub mod record;
pub mod regex;
pub mod replay;
pub mod search;
pub mod select;
pub mod serialize;
pub mod splice;
pub mod state;
pub mod text;
mod text_objects;
pub mod tokenizer;
pub mod transliterate;
pub mod whole;
pub mod word_boxes;
pub mod words;

pub use cull::{Black, Class, Cull, CullState, Culled};
pub use device::{
    Device, Glyph, GlyphExtent, GlyphQueries, ImageRef, MarkedProps, Operation, OutlineMatch,
    PathSegment,
};
pub use emit::{write_number, write_operation, write_token};
pub use interpret::{
    interpret, interpret_appearance, interpret_counted, interpret_from, is_colour_operator,
    state_after, AppearanceForm, Composition, ContentLimits, DeviceDefaults, FontSource, Form,
    FormDrawn, FormInvocation, FormRecording, Group, GroupSpace, Layer, MaskGroup, NestedSpending,
    SoftMask, StateParameters, Type3Glyph, MAX_FORM_DEPTH, MAX_GROUP_RUNS, MAX_OPERANDS,
    MAX_PATH_SEGMENTS, MAX_SAVED_STATES, NESTED_RUN_COST, NESTED_WORK_FLOOR, NESTED_WORK_RATE,
};
pub use layout_text::{
    Grid, GridOptions, GridRow, GridSegment, MAX_LAYOUT_COLUMNS, MAX_LAYOUT_ROWS,
};
pub use names::{inline_color_space, is_device_space, named_by, named_resource, resources_named};
pub use plain::{hyphen_join, HyphenCounts, HyphenJoin, PlainText, PlainTextOptions};
pub use record::{Answers, Capture, Event, EventKind, MarkedScope, RecordingDevice};
pub use regex::{
    Assertion, ClassMember, PatternError, PatternErrorKind, SearchPattern, Shorthand, Syntax,
    MAX_PATTERN_BYTES, MAX_PATTERN_NESTING, MAX_PATTERN_REPETITION, MAX_PATTERN_STATES,
};
pub use replay::{replay, Cursor, Replayed};
pub use search::{fold_diacritics, FoldedLine, Needle, SearchOptions};
pub use select::{Selection, SelectionQuad, Snap, TextPosition};
pub use serialize::ImageBlock;
pub use serialize::WriterOptions;
pub use serialize::{PageFrame, TextFormat, TextWriter, TEXT_FORMAT_VERSION};
pub use state::{
    BlackPointCompensation, BlendMode, ColorFamily, ColorSource, ColorantKind, ColorantTint,
    ColorantTints, GraphicsState, Halftone, LineCap, LineJoin, Matrix, RenderingIntent, Rgb, Rgb16,
    SpotFunction, StoredParameters, TextRenderMode, TextState, Transfer,
};
pub use text::{
    block_alignment, Alignment, CharBoxes, CharFlags, Clip, ClipStack, ExtractionOptions,
    HeldBoxes, Quad, TextBlock, TextChar, TextDevice, TextLine, TextPage, TextWarning, Unmapped,
    WritingMode, FLUSH_EMS,
};
pub use text_objects::TextObjects;
pub use tokenizer::{Token, Tokenizer};
pub use word_boxes::{
    LineDirection, WordBlock, WordBox, WordBoxes, WordLine, WordPage, WordParagraph, TSV_HEADER,
};
pub use words::{is_word, sentence_boundaries, word_boundaries, TextWord};
