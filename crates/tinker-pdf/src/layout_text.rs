//! Layout-preserving plain text: [`Page::layout_text`]
//! (`docs/design/layout-text.md`, ROADMAP row FT-19).
//!
//! The grid is `tinker_pdf_content::layout_text::grid`'s — rows from
//! baselines, columns from origins, the pitch, the width a character takes,
//! collisions and the caps. What is here is the page the grid is laid over
//! and the order each row's segments are written in, which needs
//! `tinker-pdf-shape`'s UAX #9 and so is the facade's.
//!
//! # The page
//!
//! [`LayoutMode::Grid`] reads [`Page::text_with`] with the caller's
//! [`TextOptions`], each character in its em box whatever
//! [`TextOptions::boxes`] asks: the grid places a character by its origin and
//! reads no box but the em box, whose advance is the pitch, so a box option
//! moves no column. [`LayoutMode::Raw`] reads the page with
//! [`TextOptions::content_order`] set and writes each line's text on a line of
//! its own, in the page's line order, with no grid: the order the content
//! stream drew, named.
//!
//! # Which text enters the layout
//!
//! A region is [`TextOptions::clip`], the extraction options' one rule for a
//! rectangle (`docs/design/extraction-options.md`, option 8): a character is
//! read where the centre of its box's enclosing rectangle — in the grid the
//! em box, the one box the grid reads — is inside the rectangle, edges
//! included, so the grid is laid over what is kept, its origin, its pitch
//! and its leading the kept characters', and the raw mode writes what is
//! kept of each line. With [`LayoutOptions::drop_diagonal`]
//! a line that leans five degrees or more from both of the page's axes — a
//! watermark set across the page — is left out of either mode
//! (`tinker_pdf_content::layout_text::diagonal`), and the grid is laid over
//! the lines kept; a line on the y axis, vertical or turned a quarter turn,
//! is no diagonal line, and is laid out down its column either way.
//!
//! # A segment's order
//!
//! Ruling 14 binds every output that reads `Page::text`, so a row holds each
//! line in the order the page's text reads it. A segment of a line laid out
//! along its row is taken along the line's own baseline: from its left end,
//! or from its right end where the line is turned a half turn. Where its
//! cells hold a right-to-left character it is then written in the order
//! `tinker_pdf_shape::bidi::logical_order` gives them in the direction ruling
//! 14 read the line in ([`TextLine::rtl`]) — the order whose UAX #9 drawing is
//! the segment as it stands — so a reader that draws the row shows the words
//! in their columns, and the segment's characters read in the order
//! `Page::text` reads them. A segment of a line laid out down a column, which
//! UAX #9 does not describe, and every segment of a page read with
//! [`TextOptions::content_order`], the opt-out from ruling 14, is written as
//! its cells stand.
//!
//! # Lines and pages
//!
//! Every row, a blank one included, ends with [`LayoutOptions::line_ending`]:
//! a line feed by default, or a carriage return and a line feed, or a
//! carriage return. [`Document::layout_text`] writes the pages of a range in
//! document order, each followed by [`LayoutOptions::page_break`]: a form
//! feed after each page, the last included — so a document's text splits
//! back into its pages — or nothing. A page with no text writes no row, and
//! its break.
//!
//! # Encodings
//!
//! The text is written in the encoding [`LayoutOptions::encoding`] names,
//! each held to the published table its bytes come from: UTF-8 with no
//! byte-order mark; UTF-16 in either byte order after the byte-order mark
//! U+FEFF in it, so the bytes say their own order; or one of the Encoding
//! Standard's single-byte encodings through §9's encoder over the indexes
//! `tinker-pdf-xml` vendors. A character a single-byte encoding lacks is
//! transliterated where [`LayoutOptions::transliterate`] asks, as it does by
//! default: two published tables give its replacement — the UCD's
//! decomposition mappings and CLDR's `Latin-ASCII` transform
//! (`tinker_pdf_content::transliterate`), so `ﬁ` writes `fi`, `é` in an
//! encoding with no `é` writes `e` and `Ł` writes `L` — kept only where the
//! encoding holds every character of it, and counted in
//! [`LayoutText::transliterated`]. A character with no such replacement, or
//! every character the encoding lacks where the tables are not asked, is
//! written as `?`, which every one of them maps to itself, and counted in
//! [`LayoutText::unencodable`]. A multi-byte encoding is answered
//! [`LayoutWarning::EncodingUnavailable`] and no bytes, never approximated by
//! a single-byte one. An empty text is no bytes in every encoding.
//! [`TextEncoding::for_label`] reads the standard's labels, so `iso-8859-1`,
//! `latin1`, `ascii` and `us-ascii` name windows-1252, as every reader of the
//! same bytes decodes them.

use core::ops::Range;

use tinker_pdf_xml::encoding::{lookup, Label, MultiByte, SingleByte};

use tinker_pdf_content::layout_text::{diagonal, grid, GridOptions, GridSegment};
use tinker_pdf_content::transliterate::replacement;
use tinker_pdf_content::{CharBoxes, TextLine};
use tinker_pdf_shape::bidi::{logical_order, BaseDirection};

use crate::text_order::right_to_left;
use crate::{Document, Page, TextOptions};

/// Which text [`Page::layout_text`] writes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LayoutMode {
    /// The page as a grid of fixed-width cells: each line's characters in
    /// the columns their origins fall in, each line in the row its baseline
    /// falls in, the gaps spaces.
    #[default]
    Grid,
    /// The order the content stream drew: each line's text on a line of its
    /// own, in the page's line order, as [`Page::text_with`] with
    /// [`TextOptions::content_order`] reads it, with no grid.
    Raw,
}

/// How [`Page::layout_text`] lays a page out (`docs/design/layout-text.md`).
///
/// `Default` is the grid, the page read as [`Page::text`] reads it, the pitch
/// and the leading computed from the page, a line feed after each row, a form
/// feed after each page, UTF-8 and the transliteration tables tried.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayoutOptions {
    /// The grid, or the stream's order.
    pub mode: LayoutMode,
    /// How the page's text is read. The grid reads each character in its em
    /// box whatever [`TextOptions::boxes`] says, and the raw mode in the
    /// content stream's order whatever [`TextOptions::content_order`] says.
    pub text: TextOptions,
    /// A column's width in points, or `None` for the median em-box advance
    /// of the page's characters that are not white space on lines within
    /// five degrees of the page's x axis. A value that is not a finite
    /// positive number is `None`, and a pitch is at least one point.
    pub pitch: Option<f64>,
    /// A row's height in points, or `None` for the median distance between
    /// consecutive baselines of one block on the x axis, or 1.2 times the
    /// median size where no block has two. A value that is not a finite
    /// positive number is `None`, and a leading is at least one point.
    pub leading: Option<f64>,
    /// Whether a line that leans five degrees or more from both of the
    /// page's axes — a watermark at 45 degrees — is left out, in the grid and
    /// in the raw mode, rather than laid out on the axis it leans nearer to.
    /// A vertical line is no diagonal one, and is laid out either way.
    pub drop_diagonal: bool,
    /// What ends each row, a blank one included: a line feed by default.
    pub line_ending: LineEnding,
    /// What follows each page [`Document::layout_text`] writes: a form feed
    /// by default. [`Page::layout_text`] writes one page and no break.
    pub page_break: PageBreak,
    /// The bytes the text is written in: UTF-8 by default.
    pub encoding: TextEncoding,
    /// Whether a character [`Self::encoding`] lacks is first given the
    /// replacement the transliteration tables give it, where the encoding
    /// holds every character of one, before it is written as `?`: `true` by
    /// default.
    pub transliterate: bool,
}

impl Default for LayoutOptions {
    fn default() -> LayoutOptions {
        LayoutOptions {
            mode: LayoutMode::default(),
            text: TextOptions::default(),
            pitch: None,
            leading: None,
            drop_diagonal: false,
            line_ending: LineEnding::default(),
            page_break: PageBreak::default(),
            encoding: TextEncoding::default(),
            transliterate: true,
        }
    }
}

/// The bytes layout text is written in (`docs/design/layout-text.md`,
/// *Encodings*).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextEncoding {
    /// UTF-8 (the Unicode Standard §3.9, D92), with no byte-order mark, which
    /// the standard neither requires nor recommends for UTF-8.
    #[default]
    Utf8,
    /// UTF-16 little-endian, after the byte-order mark U+FEFF in that order
    /// (§3.9, D91, and §3.10's encoding scheme with its mark).
    Utf16Le,
    /// UTF-16 big-endian, after the byte-order mark U+FEFF in that order.
    Utf16Be,
    /// One of the Encoding Standard's single-byte encodings, through §9's
    /// encoder over its vendored index.
    SingleByte(SingleByte),
    /// One of the Encoding Standard's multi-byte encodings, whose indexes
    /// this build does not carry: answered
    /// [`LayoutWarning::EncodingUnavailable`] and no bytes.
    MultiByte(MultiByte),
}

impl TextEncoding {
    /// The encoding `label` names, by the Encoding Standard's §4.2 (*get an
    /// encoding*: ASCII white space trimmed, case ignored), so `latin1`,
    /// `iso-8859-1`, `ascii` and `us-ascii` name windows-1252 and `utf-16`
    /// UTF-16LE; `None` for a label the standard does not give, and for
    /// `replacement` and `x-user-defined`, which no text is written in.
    #[must_use]
    pub fn for_label(label: &str) -> Option<TextEncoding> {
        Some(match lookup(label)? {
            Label::Utf8 => TextEncoding::Utf8,
            Label::Utf16LittleEndian => TextEncoding::Utf16Le,
            Label::Utf16BigEndian => TextEncoding::Utf16Be,
            Label::SingleByte(single) => TextEncoding::SingleByte(single),
            Label::Unsupported(name) => TextEncoding::MultiByte(MultiByte::named(name)?),
            _ => return None,
        })
    }

    /// The name the Encoding Standard gives the encoding.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            TextEncoding::Utf8 => "UTF-8",
            TextEncoding::Utf16Le => "UTF-16LE",
            TextEncoding::Utf16Be => "UTF-16BE",
            TextEncoding::SingleByte(single) => single.name(),
            TextEncoding::MultiByte(multi) => multi.name(),
        }
    }

    /// `text` in this encoding, how many of its characters the encoding
    /// lacks and were written as the transliteration tables' replacement,
    /// tried where `transliterate` asks, and how many were written as `?`;
    /// `None` for a multi-byte encoding. An empty text is no bytes.
    fn encode(self, text: &str, transliterate: bool) -> Option<(Vec<u8>, usize, usize)> {
        if let TextEncoding::MultiByte(_) = self {
            return None;
        }
        if text.is_empty() {
            return Some((Vec::new(), 0, 0));
        }
        let utf16 = |order: fn(u16) -> [u8; 2]| {
            let mut out = Vec::with_capacity(2 * text.len() + 2);
            out.extend_from_slice(&order(0xFEFF));
            for unit in text.encode_utf16() {
                out.extend_from_slice(&order(unit));
            }
            out
        };
        Some(match self {
            TextEncoding::Utf8 => (text.as_bytes().to_vec(), 0, 0),
            TextEncoding::Utf16Le => (utf16(u16::to_le_bytes), 0, 0),
            TextEncoding::Utf16Be => (utf16(u16::to_be_bytes), 0, 0),
            TextEncoding::SingleByte(single) => {
                let mut out = Vec::with_capacity(text.len());
                let (mut replaced, mut lacked) = (0, 0);
                let holds = |c: char| single.encode(c).is_some();
                for c in text.chars() {
                    if let Some(byte) = single.encode(c) {
                        out.push(byte);
                        continue;
                    }
                    // Every character of a replacement is one the encoding
                    // holds, which is what makes it one.
                    let written: Option<Vec<u8>> = if transliterate {
                        replacement(c, holds)
                            .map(|to| to.chars().filter_map(|r| single.encode(r)).collect())
                    } else {
                        None
                    };
                    match written {
                        Some(bytes) => {
                            out.extend(bytes);
                            replaced += 1;
                        }
                        None => {
                            out.push(b'?');
                            lacked += 1;
                        }
                    }
                }
                (out, replaced, lacked)
            }
            TextEncoding::MultiByte(_) => return None,
        })
    }
}

/// What ends each row of layout text (`docs/design/layout-text.md`, *Lines
/// and pages*).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LineEnding {
    /// U+000A LINE FEED.
    #[default]
    Lf,
    /// U+000D CARRIAGE RETURN, then U+000A LINE FEED.
    CrLf,
    /// U+000D CARRIAGE RETURN.
    Cr,
}

impl LineEnding {
    /// The characters it writes.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            LineEnding::Lf => "\n",
            LineEnding::CrLf => "\r\n",
            LineEnding::Cr => "\r",
        }
    }
}

/// What follows each page of a document's layout text
/// (`docs/design/layout-text.md`, *Lines and pages*).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PageBreak {
    /// U+000C FORM FEED after each page, the last included: the convention
    /// `tpdf text` writes, so a document's text splits back into its pages.
    #[default]
    FormFeed,
    /// Nothing: one page's rows run straight on into the next's.
    None,
}

impl PageBreak {
    /// The characters it writes.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            PageBreak::FormFeed => "\u{c}",
            PageBreak::None => "",
        }
    }
}

/// A page's or a document's layout text: its bytes and what laying it out
/// had to do.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct LayoutText {
    /// The text in [`LayoutOptions::encoding`], each row ended by
    /// [`LayoutOptions::line_ending`], and each page of a document's followed
    /// by its [`LayoutOptions::page_break`].
    pub bytes: Vec<u8>,
    /// How many characters the encoding lacks were written as the
    /// replacement the transliteration tables give them
    /// ([`LayoutOptions::transliterate`]).
    pub transliterated: usize,
    /// How many characters the encoding lacks, each written as `?`.
    pub unencodable: usize,
    /// What the layout could not write exactly.
    pub warnings: Vec<LayoutWarning>,
}

/// Something [`Page::layout_text`] could not write exactly (ruling 10).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum LayoutWarning {
    /// A gap that would have carried a row past
    /// [`MAX_LAYOUT_COLUMNS`](crate::MAX_LAYOUT_COLUMNS) columns was written
    /// as one space, or one that would have carried the page past
    /// [`MAX_LAYOUT_ROWS`](crate::MAX_LAYOUT_ROWS) rows as one blank line.
    Compressed {
        /// The page, from 0.
        page: u32,
    },
    /// The encoding asked for is one of the Encoding Standard's multi-byte
    /// encodings, whose indexes this build does not carry: no bytes were
    /// written, rather than the text in another encoding.
    EncodingUnavailable {
        /// The standard's name for it.
        name: &'static str,
    },
}

impl LayoutText {
    /// `text` in the encoding `options` names, transliterated where they
    /// ask, with `warnings`: or no bytes and the warning that the encoding is
    /// unavailable.
    fn encoded(text: &str, options: &LayoutOptions, warnings: Vec<LayoutWarning>) -> LayoutText {
        let encoding = options.encoding;
        match encoding.encode(text, options.transliterate) {
            Some((bytes, transliterated, unencodable)) => LayoutText {
                bytes,
                transliterated,
                unencodable,
                warnings,
            },
            None => LayoutText {
                warnings: vec![LayoutWarning::EncodingUnavailable {
                    name: encoding.name(),
                }],
                ..LayoutText::default()
            },
        }
    }
}

impl Page {
    /// The page's text laid out as `options` asks (`docs/design/layout-text.md`):
    /// by default a grid of fixed-width cells whose columns and tables line up
    /// again in a monospace face, each row ended by
    /// [`LayoutOptions::line_ending`], or the order the content stream drew
    /// ([`LayoutMode::Raw`]). One page writes no page break; that is
    /// [`Document::layout_text`]'s.
    ///
    /// The grid reads [`Page::text_with`]; a row holds each line in the order
    /// the page's text reads it (ruling 14), a right-to-left line's segment in
    /// logical order (see the module documentation of `layout_text`). The
    /// text is written in [`LayoutOptions::encoding`]. A page with no text is
    /// no bytes. A gap past the caps is written short and named,
    /// [`LayoutWarning::Compressed`].
    #[must_use]
    pub fn layout_text(&self, options: &LayoutOptions) -> LayoutText {
        if let TextEncoding::MultiByte(_) = options.encoding {
            return LayoutText::encoded("", options, Vec::new());
        }
        let (text, warnings) = self.layout_string(options);
        LayoutText::encoded(&text, options, warnings)
    }

    /// The page's layout text before it is encoded, and its warnings.
    fn layout_string(&self, options: &LayoutOptions) -> (String, Vec<LayoutWarning>) {
        let mut text = String::new();
        let mut warnings = Vec::new();
        let ending = options.line_ending.as_str();
        match options.mode {
            LayoutMode::Raw => {
                let page = self.text_with(&TextOptions {
                    content_order: true,
                    ..options.text
                });
                for line in page.lines() {
                    if options.drop_diagonal && diagonal(line) {
                        continue;
                    }
                    text.push_str(&line.text);
                    text.push_str(ending);
                }
            }
            LayoutMode::Grid => {
                let page = self.text_with(&TextOptions {
                    boxes: CharBoxes::EmBox,
                    ..options.text
                });
                let laid = grid(
                    &page,
                    &GridOptions {
                        pitch: options.pitch,
                        leading: options.leading,
                        drop_diagonal: options.drop_diagonal,
                    },
                );
                let lines = page.lines();
                let as_drawn = options.text.content_order;
                for row in &laid.rows {
                    text.push_str(&row.text_ordered(|segment| {
                        if as_drawn {
                            None
                        } else {
                            reading_order(segment, &lines)
                        }
                    }));
                    text.push_str(ending);
                }
                if laid.compressed {
                    warnings.push(LayoutWarning::Compressed { page: self.index() });
                }
            }
        }
        (text, warnings)
    }
}

impl Document {
    /// The layout text of the pages `pages` names (`docs/design/layout-text.md`,
    /// *Lines and pages*): each page's [`Page::layout_text`] under `options`,
    /// in document order, each followed by [`LayoutOptions::page_break`] — the
    /// last included. A range past the last page is cut to it; a page with no
    /// text, or one that does not open, writes no row, and its break. The
    /// whole is written in [`LayoutOptions::encoding`], a UTF-16 byte-order
    /// mark once at its start. The warnings are each page's, in the pages'
    /// order.
    #[must_use]
    pub fn layout_text(&self, pages: Range<u32>, options: &LayoutOptions) -> LayoutText {
        self.layout_text_ranges(core::slice::from_ref(&pages), options)
    }

    /// [`Document::layout_text`] over several ranges of pages, one after
    /// another in the order given, as one text: each range cut to the last
    /// page, each page followed by its break, and the whole written in
    /// [`LayoutOptions::encoding`] — so a UTF-16 byte-order mark stands once,
    /// at the start, however many ranges there are. A list of one range is
    /// `layout_text` of it.
    #[must_use]
    pub fn layout_text_ranges(&self, ranges: &[Range<u32>], options: &LayoutOptions) -> LayoutText {
        if let TextEncoding::MultiByte(_) = options.encoding {
            return LayoutText::encoded("", options, Vec::new());
        }
        let count = self.page_count();
        let mut text = String::new();
        let mut warnings = Vec::new();
        for range in ranges {
            for index in range.start..range.end.min(count) {
                if let Some(page) = self.page(index) {
                    let (laid, said) = page.layout_string(options);
                    text.push_str(&laid);
                    warnings.extend(said);
                }
                text.push_str(options.page_break.as_str());
            }
        }
        LayoutText::encoded(&text, options, warnings)
    }
}

/// The order a segment's units are written in, as the module documentation
/// states, or `None` to write them as they stand.
fn reading_order(segment: &GridSegment, lines: &[&TextLine]) -> Option<Vec<usize>> {
    if segment.vertical {
        return None;
    }
    let first = segment.lines.first().and_then(|&at| lines.get(at))?;
    let mut order: Vec<usize> = (0..segment.units.len()).collect();
    if segment.leftward {
        order.reverse();
    }
    let holds_rtl = segment
        .units
        .iter()
        .any(|unit| unit.chars().any(right_to_left));
    if holds_rtl {
        let drawn: Vec<&str> = order
            .iter()
            .filter_map(|&at| segment.units.get(at).map(String::as_str))
            .collect();
        let direction = if first.rtl {
            BaseDirection::RightToLeft
        } else {
            BaseDirection::LeftToRight
        };
        order = logical_order(&drawn, direction)
            .into_iter()
            .filter_map(|at| order.get(at).copied())
            .collect();
    }
    (segment.leftward || holds_rtl).then_some(order)
}
