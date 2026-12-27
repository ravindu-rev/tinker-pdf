//! A page's text as JSON, XML or HTML, with fonts, sizes and boxes.
//!
//! Hand-written writers, and deliberately so: CONTRIBUTING's first rule leaves
//! no room for a serialisation crate inside the engine, and three formats of
//! one small tree are a few hundred lines, most of them escaping — which is the
//! part worth owning, because it is the part a hostile document attacks.
//!
//! # The model
//!
//! The same for all three formats, one level per [`TextPage`] level plus one:
//!
//! ```text
//! document                      format "tinker-pdf/text", version 1
//! └ page                        index, box, rotation, warnings
//!   ├ block                     bbox, align
//!   │ └ line                    bbox, wmode, rtl, size, text
//!   │   └ span                  font, size, bbox, text, lang
//!   │     └ char                c, quad, origin, flags, lang
//!   ├ image                     bbox, matrix, width, height (where asked)
//!   └ vector                    bbox, flags, after (where the model is written)
//! ```
//!
//! **Version 1 and what it gains.** [`TEXT_FORMAT_VERSION`] moves when a
//! field changes meaning or goes away, and a new field does not move it:
//! each one is appended after its object's version-1 keys, attributes or
//! markup, and one whose value is empty or none is not written
//! (`docs/design/structured-text.md`, "The format"). So a page whose
//! characters carry no flag and no language, in blocks with no alignment, is
//! written with its version-1 fields alone.
//!
//! - A character's **`flags`** name what [`TextChar::flags`] says and
//!   whether no glyph drew it ([`TextChar::inserted`]), in this order:
//!   `filled`, `stroked`, `bold`, `synthetic-bold`, `clipped`,
//!   `clip-unknown`, `underline`, `strike-out` and `inserted`. JSON writes
//!   them as an array, XML space-separated, and HTML on a run (below).
//! - A span's **`lang`** is its first character's [`TextChar::lang`], since a
//!   language does not cut a span, and a character whose language differs
//!   from its span's writes its own: JSON `lang`, XML `xml:lang` (XML 1.0
//!   §2.12) and HTML `lang`. The empty tag, 14.9.2's word that the language
//!   is unknown, is written as no language, which is what §2.12 makes
//!   `xml:lang=""` say, so a span whose language is the empty tag writes
//!   none, and a character with no language in a span that has one writes
//!   the empty tag. A tag is document text, escaped as `font` is.
//! - A block's **`align`** is [`crate::TextBlock::align`] as CSS Text's
//!   `text-align` keyword for it, `left`, `right`, `center` or `justify`: JSON
//!   `align`, XML `align` and HTML `data-align` on the block's `div`.
//! - **HTML writes characters inside a span's text**, not as elements: a span
//!   carries its first character's flags as `data-flags` and its language as
//!   `lang`, and each run of consecutive characters whose flags or language
//!   differ from those is a `span` nested in it, carrying only what differs —
//!   an empty set as `data-flags=""`, no language as `lang=""`. The span's
//!   text content is its characters', nested runs and all.
//! - **Vector blocks**, and the warning that a page painted more of them than
//!   a model keeps, are written only by a walk of the facade's text model
//!   ([`walk`]): JSON writes them as the page's `vectors`, after `blocks` and
//!   `images` and before `warnings`, each `{"bbox":[…],"flags":[…],"after":n}`;
//!   XML as a `vector` element each, after the blocks and images and before
//!   the warnings; HTML as a `vector` box each, positioned at its box in its
//!   own `style`, after the blocks and images. The warning is
//!   `too-many-vector-blocks` with how many were `drawn`, after the page's
//!   other warnings, in JSON and XML.
//!
//! An **image** is a block of its own beside the text blocks, written only by
//! a writer that keeps image blocks ([`WriterOptions::image_blocks`]) and only
//! for the [`ImageBlock`]s it is handed with the page
//! ([`TextWriter::page_with_images`]): plain numbers — the placement's
//! matrix, the box of the unit square it carries the image to, and the
//! image's size in samples — so this crate knows nothing of images. JSON
//! writes them as the page's `images` array, after `blocks` and before
//! `warnings`; XML as `image` elements after the page's blocks and before its
//! warnings; HTML as `image` boxes positioned where they stand, after the
//! page's blocks. A new field, so [`TEXT_FORMAT_VERSION`] stays 1.
//!
//! A **span** is a run of consecutive characters on one line that share a
//! font name and a size (to the thousandth of a unit the numbers are written
//! at). It is the level [`TextPage`] does not have and a consumer asking
//! "which font is this word in" needs; the font name rides on it rather than
//! on every character, which is where the row asked for it. A writer that
//! keeps spans unmerged ([`WriterOptions::unmerged_spans`]) also cuts one
//! where the text-showing operator that drew its characters changes
//! ([`TextChar::show`]), so that a span is what one operator drew. The cut is
//! [`span_ranges`], which a walk of the facade's text model reads as well.
//!
//! Every coordinate is **PDF default user space, y upward** — the space the
//! page's own boxes are in, and the one [`crate::Quad`] reports — in its
//! units, which are points but on a page with a `/UserUnit` (Table 30), and is
//! written to three decimal places, a thousandth of one. HTML shows a unit as
//! a CSS `pt`. `box` is the page's crop box in that space and `rotation` its
//! `/Rotate`, which the coordinates do **not** have applied: a consumer that
//! wants the page as a viewer shows it turns it by that much. A `bbox` is
//! `[x0, y0, x1, y1]`; a character's `quad` is its
//! four corners, upper-left, upper-right, lower-left, lower-right, which is
//! the order [`crate::Quad`] names them in. A number that is not finite —
//! which extraction does not produce, and a writer must not assume — is JSON
//! `null` and an absent XML attribute.
//!
//! `font` is `/BaseFont` as the file writes it, subset tag and all, and
//! absent where the font states none. `wmode` is `horizontal` or `vertical`
//! (9.7.4.3) and `rtl` whether the line is predominantly right-to-left, the
//! two properties [`crate::TextLine`] keeps apart.
//!
//! # Escaping, per format
//!
//! - **JSON** (RFC 8259 §7): `"` and `\` escaped, every control character
//!   below U+0020 escaped — the short forms where the RFC has them, `\u00XX`
//!   otherwise — and U+2028 and U+2029 escaped too, which the RFC does not
//!   require and a JavaScript consumer does. Everything else is written as
//!   UTF-8. A Rust `str` cannot hold a lone surrogate, so the RFC's one
//!   unrepresentable case cannot arise.
//! - **XML** (1.0, §2.2 `Char`, §2.4, §3.3.3): `&`, `<`, `>`, `"` and `'` as
//!   entities; tab, line feed and carriage return as character references,
//!   so that neither end-of-line handling nor attribute-value normalisation
//!   changes them. The characters XML 1.0 cannot carry **in any form** — C0
//!   controls other than those three, U+FFFE and U+FFFF — are written as
//!   U+FFFD, because a character reference to one is not well-formed either.
//!   That is a loss, and it is named here rather than hidden; JSON carries
//!   them exactly.
//! - **HTML**: `&`, `<`, `>`, `"` and `'` as references, and every control
//!   character other than tab and line feed, and every noncharacter, as
//!   U+FFFD — the HTML parser reports each as a parse error, and the HTML
//!   view is a picture of the page rather than an exchange format. The font
//!   name goes into a `data-font` attribute and **never into CSS**, so no
//!   second escaping context exists to get wrong.

use core::fmt::Write as _;
use std::sync::Arc;

use crate::text::{Alignment, CharFlags, Quad, TextChar, TextLine, TextPage, WritingMode};

/// Which serialisation [`TextWriter`] writes.
///
/// ```
/// # use tinker_pdf_content::{interpret, FontSource, Matrix, TextDevice, TextPage};
/// # struct Fonts;
/// # impl FontSource for Fonts {
/// #     fn decode(&self, _: &[u8], codes: &[u8]) -> Vec<(u32, String, f64)> {
/// #         codes.iter().map(|&c| (c.into(), char::from(c).to_string(), 500.0)).collect()
/// #     }
/// #     fn vertical_metrics(&self, _: &[u8], _: u32) -> (f64, f64, f64) {
/// #         (0.0, 880.0, -1000.0)
/// #     }
/// # }
/// # let mut device = TextDevice::new();
/// # let content = b"BT /F1 10 Tf 20 700 Td (Paid on) Tj ET";
/// # interpret(content, Matrix::IDENTITY, &mut device, &Fonts);
/// # let text: TextPage = device.finish();
/// use tinker_pdf_content::{PageFrame, TextFormat};
///
/// let frame = PageFrame { index: 0, bounds: (0.0, 0.0, 200.0, 800.0), rotation: 0 };
/// let html = text.serialize(TextFormat::Html, &frame);
/// // The line stands where the page has it, from the top of the page down.
/// assert!(html.contains("left:20pt;top:92pt;font-size:10pt"));
/// assert!(text.serialize(TextFormat::Xml, &frame).starts_with("<?xml"));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextFormat {
    /// RFC 8259 JSON: one object, a `pages` array inside it, one page per
    /// line.
    Json,
    /// XML 1.0: a `document` element, one `page` element per page.
    Xml,
    /// An HTML document that shows each page's lines where the page puts
    /// them, with the model in `data-` attributes.
    Html,
}

/// Where a page's text sits: what [`TextPage`] does not know about the page
/// it came from.
///
/// ```
/// # use tinker_pdf_content::{interpret, FontSource, Matrix, TextDevice, TextPage};
/// # struct Fonts;
/// # impl FontSource for Fonts {
/// #     fn decode(&self, _: &[u8], codes: &[u8]) -> Vec<(u32, String, f64)> {
/// #         codes.iter().map(|&c| (c.into(), char::from(c).to_string(), 500.0)).collect()
/// #     }
/// #     fn vertical_metrics(&self, _: &[u8], _: u32) -> (f64, f64, f64) {
/// #         (0.0, 880.0, -1000.0)
/// #     }
/// # }
/// # let mut device = TextDevice::new();
/// # let content = b"BT /F1 10 Tf 20 700 Td (Paid on) Tj ET";
/// # interpret(content, Matrix::IDENTITY, &mut device, &Fonts);
/// # let text: TextPage = device.finish();
/// use tinker_pdf_content::{PageFrame, TextFormat};
///
/// // The third page of its document, cropped and turned by a quarter.
/// let frame = PageFrame { index: 2, bounds: (0.0, 600.0, 200.0, 800.0), rotation: 90 };
/// let xml = text.serialize(TextFormat::Xml, &frame);
/// assert!(xml.contains(r#"<page index="2" box="0 600 200 800" rotation="90">"#));
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageFrame {
    /// The page's zero-based index in its document.
    pub index: u32,
    /// The visible box, `(x0, y0, x1, y1)` in default user space — the crop
    /// box — in the units the text's coordinates are in.
    pub bounds: (f64, f64, f64, f64),
    /// `/Rotate`, which the text's coordinates do not have applied.
    pub rotation: u16,
}

/// The version of the model above. It changes when a field changes meaning or
/// goes away; a new field does not change it.
///
/// ```
/// # use tinker_pdf_content::{interpret, FontSource, Matrix, TextDevice, TextPage};
/// # struct Fonts;
/// # impl FontSource for Fonts {
/// #     fn decode(&self, _: &[u8], codes: &[u8]) -> Vec<(u32, String, f64)> {
/// #         codes.iter().map(|&c| (c.into(), char::from(c).to_string(), 500.0)).collect()
/// #     }
/// #     fn vertical_metrics(&self, _: &[u8], _: u32) -> (f64, f64, f64) {
/// #         (0.0, 880.0, -1000.0)
/// #     }
/// # }
/// # let mut device = TextDevice::new();
/// # let content = b"BT /F1 10 Tf 20 700 Td (Paid on) Tj ET";
/// # interpret(content, Matrix::IDENTITY, &mut device, &Fonts);
/// # let text: TextPage = device.finish();
/// use tinker_pdf_content::{PageFrame, TextFormat, TEXT_FORMAT_VERSION};
///
/// let frame = PageFrame { index: 0, bounds: (0.0, 0.0, 200.0, 800.0), rotation: 0 };
/// let json = text.serialize(TextFormat::Json, &frame);
/// // What a reader asks of a file before it reads any more of it.
/// let head = r#"{"format":"tinker-pdf/text","version":"#;
/// assert!(json.starts_with(&(head.to_owned() + &TEXT_FORMAT_VERSION.to_string())));
/// ```
pub const TEXT_FORMAT_VERSION: u32 = 1;

/// How [`TextWriter`] writes a page (`docs/design/extraction-options.md`,
/// the writer's options). [`WriterOptions::default`] writes every page as it
/// has always been written.
///
/// ```
/// # use tinker_pdf_content::{interpret, FontSource, Matrix, TextDevice, TextPage};
/// # struct Fonts;
/// # impl FontSource for Fonts {
/// #     fn decode(&self, _: &[u8], codes: &[u8]) -> Vec<(u32, String, f64)> {
/// #         codes.iter().map(|&c| (c.into(), char::from(c).to_string(), 500.0)).collect()
/// #     }
/// #     fn vertical_metrics(&self, _: &[u8], _: u32) -> (f64, f64, f64) {
/// #         (0.0, 880.0, -1000.0)
/// #     }
/// # }
/// # let mut device = TextDevice::new();
/// # let content = b"BT /F1 10 Tf 20 700 Td (Paid) Tj ( on) Tj ET";
/// # interpret(content, Matrix::IDENTITY, &mut device, &Fonts);
/// # let text: TextPage = device.finish();
/// use tinker_pdf_content::{PageFrame, TextFormat, TextWriter, WriterOptions};
///
/// // A line that two operators draw, "Paid" and " on", in how many spans it is written.
/// let spans = |options: WriterOptions| {
///     let frame = PageFrame { index: 0, bounds: (0.0, 0.0, 200.0, 800.0), rotation: 0 };
///     let mut writer = TextWriter::with_options(TextFormat::Xml, options);
///     writer.page(&frame, &text);
///     writer.finish().matches("<span ").count()
/// };
/// assert_eq!(spans(WriterOptions::default()), 1);
/// assert_eq!(spans(WriterOptions { unmerged_spans: true, ..WriterOptions::default() }), 2);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct WriterOptions {
    /// Whether a span is also cut where the text-showing operator that drew
    /// its characters changes ([`TextChar::show`]), a character no operator
    /// drew continuing the span before it, so that a span is what one
    /// operator drew (option 11). `false` cuts a span at a font or a size
    /// change alone.
    pub unmerged_spans: bool,
    /// Whether [`TextWriter::page_with_images`] writes the images it is
    /// handed as blocks of their own beside the text blocks (option 10).
    /// `false` writes text alone, the images handed over or not.
    pub image_blocks: bool,
}

/// One image a page draws, as a block of the structured text
/// (`docs/design/extraction-options.md`, option 10): plain numbers, so the
/// writer stays free of image types.
///
/// ```
/// use tinker_pdf_content::ImageBlock;
///
/// // `200 0 0 150 72 500 cm /Photo Do`, of a photograph of 800 samples by 600.
/// let photo = ImageBlock::placed([200.0, 0.0, 0.0, 150.0, 72.0, 500.0], 800, 600);
/// assert_eq!(photo.bbox, (72.0, 500.0, 272.0, 650.0));
/// // Its resolution there, in samples to an inch.
/// assert_eq!(f64::from(photo.width) / (photo.bbox.2 - photo.bbox.0) * 72.0, 288.0);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImageBlock {
    /// The enclosing rectangle of the unit square [`Self::matrix`] carries
    /// the image to (8.9.5.2), `(x0, y0, x1, y1)` in default user space.
    pub bbox: (f64, f64, f64, f64),
    /// The placement, `[a b c d e f]`: the current transformation matrix at
    /// the `Do` or the `BI` that drew the image.
    pub matrix: [f64; 6],
    /// The image's width in samples.
    pub width: u32,
    /// The image's height in samples.
    pub height: u32,
}

impl ImageBlock {
    /// The block of an image `width` by `height` samples drawn under
    /// `matrix`: its box the enclosing rectangle of the unit square's four
    /// corners through the matrix (8.9.5.2), or four NaNs where a corner is
    /// not a finite point, which the writers write as no box.
    #[must_use]
    pub fn placed(matrix: [f64; 6], width: u32, height: u32) -> ImageBlock {
        let [a, b, c, d, e, f] = matrix;
        let corners = [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)]
            .map(|(u, v): (f64, f64)| (a * u + c * v + e, b * u + d * v + f));
        let bbox = if corners.iter().all(|(x, y)| x.is_finite() && y.is_finite()) {
            corners.iter().fold(
                (
                    f64::INFINITY,
                    f64::INFINITY,
                    f64::NEG_INFINITY,
                    f64::NEG_INFINITY,
                ),
                |(x0, y0, x1, y1), &(x, y)| (x0.min(x), y0.min(y), x1.max(x), y1.max(y)),
            )
        } else {
            (f64::NAN, f64::NAN, f64::NAN, f64::NAN)
        };
        ImageBlock {
            bbox,
            matrix,
            width,
            height,
        }
    }

    /// The box, where each of its coordinates is a finite number.
    fn finite_bbox(&self) -> Option<(f64, f64, f64, f64)> {
        let (x0, y0, x1, y1) = self.bbox;
        [x0, y0, x1, y1]
            .iter()
            .all(|v| v.is_finite())
            .then_some(self.bbox)
    }
}

/// Writes pages of text in one [`TextFormat`], a page at a time.
///
/// A document's worth of pages need not be held at once: [`TextWriter::take`]
/// hands back what has been written so far, and [`TextWriter::finish`] the
/// rest with the closing markup.
///
/// ```
/// # use tinker_pdf_content::{interpret, FontSource, Matrix, TextDevice, TextPage};
/// # struct Fonts;
/// # impl FontSource for Fonts {
/// #     fn decode(&self, _: &[u8], codes: &[u8]) -> Vec<(u32, String, f64)> {
/// #         codes.iter().map(|&c| (c.into(), char::from(c).to_string(), 500.0)).collect()
/// #     }
/// #     fn vertical_metrics(&self, _: &[u8], _: u32) -> (f64, f64, f64) {
/// #         (0.0, 880.0, -1000.0)
/// #     }
/// # }
/// # let mut device = TextDevice::new();
/// # let content = b"BT /F1 10 Tf 20 700 Td (Paid on) Tj ET";
/// # interpret(content, Matrix::IDENTITY, &mut device, &Fonts);
/// # let text: TextPage = device.finish();
/// use tinker_pdf_content::{PageFrame, TextFormat, TextWriter};
///
/// let mut writer = TextWriter::new(TextFormat::Json);
/// let mut json = String::new();
/// for index in 0..2 {
///     let frame = PageFrame { index, bounds: (0.0, 0.0, 200.0, 800.0), rotation: 0 };
///     writer.page(&frame, &text);
///     // To where the file goes, before the next page is read.
///     json += &writer.take();
/// }
/// json += &writer.finish();
/// assert_eq!(json.matches(r#""text":"Paid on","spans""#).count(), 2);
/// ```
#[derive(Debug)]
pub struct TextWriter {
    format: TextFormat,
    options: WriterOptions,
    out: String,
    pages: usize,
    /// Where the writer stands in the page it is writing ([`walk`]).
    at: Place,
}

/// Where a writer stands in the page it is writing: how many of each level
/// the open nodes hold so far, for the commas JSON puts between them, and
/// what the open nodes' children are written against.
#[derive(Debug, Default)]
struct Place {
    /// The page's box, `(x0, y0, x1, y1)`: HTML places lines and boxes in it.
    bounds: (f64, f64, f64, f64),
    /// The blocks the page holds so far.
    blocks: usize,
    /// The open block's alignment, which JSON writes after its lines.
    align: Option<Alignment>,
    /// The lines the open block holds so far.
    lines: usize,
    /// The spans the open line holds so far.
    spans: usize,
    /// The characters the open span holds so far.
    chars: usize,
    /// The open span's flags, its first character's, which HTML writes a
    /// character's run against.
    marks: Marks,
    /// The open span's language, its first character's, which a character's
    /// is written against.
    lang: Option<Arc<str>>,
    /// The run open inside an HTML span: its flags and its language.
    run: Option<(Marks, Option<Arc<str>>)>,
    /// The vector blocks handed so far, written, held until the page's
    /// blocks and images are.
    vectors: String,
    /// How many those are.
    vector_count: usize,
}

/// What a character's `flags` say: its [`CharFlags`], and whether no glyph
/// drew it ([`TextChar::inserted`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Marks {
    flags: CharFlags,
    inserted: bool,
}

/// The names a character's flags are written by, in the order they are
/// written (`docs/design/structured-text.md`, "The format"); `inserted`, for
/// [`TextChar::inserted`], follows them.
const CHAR_FLAG_NAMES: [(CharFlags, &str); 8] = [
    (CharFlags::FILLED, "filled"),
    (CharFlags::STROKED, "stroked"),
    (CharFlags::BOLD, "bold"),
    (CharFlags::SYNTHETIC_BOLD, "synthetic-bold"),
    (CharFlags::CLIPPED, "clipped"),
    (CharFlags::CLIP_UNKNOWN, "clip-unknown"),
    (CharFlags::UNDERLINE, "underline"),
    (CharFlags::STRIKE_OUT, "strike-out"),
];

impl Marks {
    fn of(c: &TextChar) -> Marks {
        Marks {
            flags: c.flags,
            inserted: c.inserted,
        }
    }

    /// The names of the flags set, in the order written.
    fn names(self) -> impl Iterator<Item = &'static str> {
        CHAR_FLAG_NAMES
            .iter()
            .filter(move |(flag, _)| self.flags.contains(*flag))
            .map(|(_, name)| *name)
            .chain(self.inserted.then_some("inserted"))
    }

    /// Whether no flag is set that has a name: what writes no `flags`.
    fn is_empty(self) -> bool {
        self.names().next().is_none()
    }
}

/// A language as the writers write it: a tag that states one, or `None`. The
/// empty tag, 14.9.2's statement that the language is unknown, is written as
/// none, which is what XML 1.0 §2.12 makes `xml:lang=""` say: no language
/// information, as if none were stated.
fn stated(lang: Option<&Arc<str>>) -> Option<&str> {
    lang.map(|tag| &**tag).filter(|tag| !tag.is_empty())
}

/// A block's alignment as the writers write it: CSS Text's `text-align`
/// keyword for it.
fn alignment(align: Alignment) -> &'static str {
    match align {
        Alignment::Left => "left",
        Alignment::Right => "right",
        Alignment::Center => "center",
        Alignment::Justify => "justify",
    }
}

impl TextWriter {
    /// A writer with the format's opening markup already written, writing
    /// as [`WriterOptions::default`] asks.
    #[must_use]
    pub fn new(format: TextFormat) -> TextWriter {
        TextWriter::with_options(format, WriterOptions::default())
    }

    /// A writer with the format's opening markup already written, writing
    /// as `options` asks.
    #[must_use]
    pub fn with_options(format: TextFormat, options: WriterOptions) -> TextWriter {
        let mut out = String::new();
        match format {
            TextFormat::Json => {
                let _ = write!(
                    out,
                    "{{\"format\":\"tinker-pdf/text\",\"version\":{TEXT_FORMAT_VERSION},\"pages\":["
                );
            }
            TextFormat::Xml => {
                let _ = writeln!(
                    out,
                    "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
                     <document format=\"tinker-pdf/text\" version=\"{TEXT_FORMAT_VERSION}\">"
                );
            }
            TextFormat::Html => {
                out.push_str(
                    "<!DOCTYPE html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n\
                     <title>tinker-pdf text</title>\n<style>\n\
                     .page{position:relative;margin:1em auto;border:1px solid #999;overflow:hidden}\n\
                     .line{position:absolute;white-space:pre;line-height:1}\n",
                );
                // Only a writer that keeps image blocks positions them, so a
                // writer that does not writes the head it always wrote.
                if options.image_blocks {
                    out.push_str(".image{position:absolute;outline:1px dashed #999}\n");
                }
                out.push_str("</style>\n</head>\n<body>\n");
                let _ = writeln!(
                    out,
                    "<main data-format=\"tinker-pdf/text\" data-version=\"{TEXT_FORMAT_VERSION}\">"
                );
            }
        }
        TextWriter {
            format,
            options,
            out,
            pages: 0,
            at: Place::default(),
        }
    }

    /// Writes one page: [`TextWriter::page_with_images`] with no image.
    pub fn page(&mut self, frame: &PageFrame, page: &TextPage) {
        self.page_with_images(frame, page, &[]);
    }

    /// Writes one page and, where the writer keeps image blocks
    /// ([`WriterOptions::image_blocks`]), each of `images` as a block of its
    /// own beside the page's text blocks, in the order given. A writer that
    /// does not keep them writes what [`TextWriter::page`] writes, to the
    /// byte.
    ///
    /// The page is written a node at a time ([`walk`]), its spans cut as
    /// [`span_ranges`] cuts them under the writer's options: the calls a walk
    /// of the facade's text model makes, so the two write a page alike.
    ///
    /// ```
    /// # use tinker_pdf_content::{interpret, FontSource, Matrix, TextDevice, TextPage};
    /// # struct Fonts;
    /// # impl FontSource for Fonts {
    /// #     fn decode(&self, _: &[u8], codes: &[u8]) -> Vec<(u32, String, f64)> {
    /// #         codes.iter().map(|&c| (c.into(), char::from(c).to_string(), 500.0)).collect()
    /// #     }
    /// #     fn vertical_metrics(&self, _: &[u8], _: u32) -> (f64, f64, f64) {
    /// #         (0.0, 880.0, -1000.0)
    /// #     }
    /// # }
    /// # let mut device = TextDevice::new();
    /// # let content = b"BT /F1 10 Tf 20 700 Td (Paid on) Tj ET";
    /// # interpret(content, Matrix::IDENTITY, &mut device, &Fonts);
    /// # let text: TextPage = device.finish();
    /// use tinker_pdf_content::{ImageBlock, PageFrame, TextFormat, TextWriter, WriterOptions};
    ///
    /// let frame = PageFrame { index: 0, bounds: (0.0, 0.0, 612.0, 792.0), rotation: 0 };
    /// let photo = ImageBlock::placed([200.0, 0.0, 0.0, 150.0, 72.0, 500.0], 800, 600);
    /// let options = WriterOptions { image_blocks: true, ..WriterOptions::default() };
    /// let mut writer = TextWriter::with_options(TextFormat::Xml, options);
    /// writer.page_with_images(&frame, &text, &[photo]);
    /// assert!(writer.finish().contains(r#"<image bbox="72 500 272 650""#));
    /// ```
    pub fn page_with_images(&mut self, frame: &PageFrame, page: &TextPage, images: &[ImageBlock]) {
        walk::begin_page(self, frame);
        for block in page.blocks() {
            walk::begin_block(self, block);
            for line in &block.lines {
                walk::begin_line(self, line);
                for range in span_ranges(line, &self.options) {
                    let Some(chars) = line.chars.get(range) else {
                        continue;
                    };
                    walk::begin_span(self, chars);
                    for c in chars {
                        walk::character(self, c);
                    }
                    walk::end_span(self);
                }
                walk::end_line(self);
            }
            walk::end_block(self);
        }
        // `None` where the writer keeps none: no `images` is written at all.
        let images = self.options.image_blocks.then_some(images);
        walk::end_page(self, &page.warnings, images, None);
    }

    /// What has been written since the last call, leaving the writer ready
    /// for the next page.
    pub fn take(&mut self) -> String {
        core::mem::take(&mut self.out)
    }

    /// The rest of the document, closing markup included.
    #[must_use]
    pub fn finish(mut self) -> String {
        match self.format {
            TextFormat::Json => self.out.push_str("\n]}\n"),
            TextFormat::Xml => self.out.push_str("</document>\n"),
            TextFormat::Html => self.out.push_str("</main>\n</body>\n</html>\n"),
        }
        self.out
    }
}

impl TextPage {
    /// This page alone, as a whole document in `format`.
    ///
    /// ```
    /// # use tinker_pdf_content::{interpret, FontSource, Matrix, TextDevice, TextPage};
    /// # struct Fonts;
    /// # impl FontSource for Fonts {
    /// #     fn decode(&self, _: &[u8], codes: &[u8]) -> Vec<(u32, String, f64)> {
    /// #         codes.iter().map(|&c| (c.into(), char::from(c).to_string(), 500.0)).collect()
    /// #     }
    /// #     fn vertical_metrics(&self, _: &[u8], _: u32) -> (f64, f64, f64) {
    /// #         (0.0, 880.0, -1000.0)
    /// #     }
    /// # }
    /// # let mut device = TextDevice::new();
    /// # let content = b"BT /F1 10 Tf 20 700 Td (Paid on) Tj ET";
    /// # interpret(content, Matrix::IDENTITY, &mut device, &Fonts);
    /// # let text: TextPage = device.finish();
    /// use tinker_pdf_content::{PageFrame, TextFormat};
    ///
    /// let frame = PageFrame { index: 0, bounds: (0.0, 0.0, 200.0, 800.0), rotation: 0 };
    /// let json = text.serialize(TextFormat::Json, &frame);
    /// assert!(json.contains(r#""bbox":[20,698,55,708],"text":"Paid on""#));
    /// ```
    #[must_use]
    pub fn serialize(&self, format: TextFormat, frame: &PageFrame) -> String {
        let mut writer = TextWriter::new(format);
        writer.page(frame, self);
        writer.finish()
    }
}

/// The spans every writer cuts `line` into, in the line's own order, each as
/// the range of its characters: cut where the font or the size changes, and,
/// where `options` keeps spans unmerged, where the operator that drew the
/// span's characters changes — the last a character of the span carries
/// ([`TextChar::show`]), a character with none continuing it. A walk of the
/// facade's text model cuts its spans here, so it visits the spans the
/// writers write.
#[must_use]
pub fn span_ranges(line: &TextLine, options: &WriterOptions) -> Vec<core::ops::Range<usize>> {
    let mut out = Vec::new();
    let mut start = 0usize;
    // The operator that drew the span so far, where one did.
    let mut drawn_by: Option<u32> = None;
    let chars = &line.chars;
    for i in 1..=chars.len() {
        if let Some(show) = chars.get(i - 1).and_then(|c| c.show) {
            drawn_by = Some(show);
        }
        let breaks = match (chars.get(i - 1), chars.get(i)) {
            (Some(a), Some(b)) => {
                a.font != b.font
                    || !same_number(a.size, b.size)
                    || (options.unmerged_spans
                        && matches!((drawn_by, b.show), (Some(span), Some(next)) if span != next))
            }
            _ => true,
        };
        if breaks {
            if start < i {
                out.push(start..i);
            }
            start = i;
            drawn_by = None;
        }
    }
    out
}

/// Whether two numbers print the same at the precision they are written at:
/// the same to a thousandth, as the writers say two sizes are one.
///
/// Two values whose thousandths [`thousandths`] decides print alike exactly
/// when those are equal, `-0` with `0`; any other pair is written, each into a
/// buffer of its own, and the text compared. Nothing is allocated.
#[must_use]
pub fn same_number(a: f64, b: f64) -> bool {
    if let (Some(a), Some(b)) = (signed_thousandths(a), signed_thousandths(b)) {
        return a == b;
    }
    let (mut one, mut other) = (OneNumber::new(), OneNumber::new());
    write_number(&mut one, a) == write_number(&mut other, b) && one.written() == other.written()
}

/// Where [`write_number`] writes: the output itself, which grows as it always
/// does, or a [`OneNumber`] on the stack to compare a number in. Neither
/// makes a `String` for a number.
trait Digits: core::fmt::Write {
    /// Everything written so far.
    fn written(&self) -> &[u8];
    /// Drops what was written past `len`, a length this writer had.
    fn cut(&mut self, len: usize);
}

impl Digits for String {
    fn written(&self) -> &[u8] {
        self.as_bytes()
    }

    fn cut(&mut self, len: usize) {
        // Only ever called inside text `write_number` wrote, which is ASCII,
        // so `len` is a character boundary.
        self.truncate(len);
    }
}

/// The longest a finite `f64` writes at three places: the largest has 309
/// digits before the point, and a sign, the point and three places beside.
const NUMBER_BYTES: usize = 320;

/// One number's text, held on the stack.
struct OneNumber {
    bytes: [u8; NUMBER_BYTES],
    len: usize,
}

impl OneNumber {
    fn new() -> OneNumber {
        OneNumber {
            bytes: [0; NUMBER_BYTES],
            len: 0,
        }
    }
}

impl core::fmt::Write for OneNumber {
    fn write_str(&mut self, text: &str) -> core::fmt::Result {
        let end = self.len.checked_add(text.len()).ok_or(core::fmt::Error)?;
        let room = self.bytes.get_mut(self.len..end).ok_or(core::fmt::Error)?;
        room.copy_from_slice(text.as_bytes());
        self.len = end;
        Ok(())
    }
}

impl Digits for OneNumber {
    fn written(&self) -> &[u8] {
        self.bytes.get(..self.len).unwrap_or_default()
    }

    fn cut(&mut self, len: usize) {
        self.len = self.len.min(len);
    }
}

/// Writes `value` at three decimal places with trailing zeros dropped — the
/// bytes `format!("{value:.3}")` and that trim give — and says whether it was
/// finite; a value that is not writes nothing.
///
/// `-0` is written `0`: a coordinate that rounds to zero from below is not a
/// different place from one that rounds to it from above.
///
/// The digits are written from integer arithmetic wherever it decides the
/// rounding to a thousandth exactly ([`thousandths`]), so a character's ten
/// numbers cost no `String` apiece; a tie at the fourth decimal and a
/// magnitude of 2^52 or more are written by the formatter itself, into `out`,
/// and trimmed there.
fn write_number<D: Digits>(out: &mut D, value: f64) -> bool {
    if !value.is_finite() {
        return false;
    }
    match thousandths(value.abs()) {
        Some(0) => {
            let _ = out.write_char('0');
        }
        Some(thousandths) => {
            if value < 0.0 {
                let _ = out.write_char('-');
            }
            let _ = write!(out, "{}", thousandths / 1000);
            let places = thousandths % 1000;
            if places != 0 {
                let digits = [places / 100, places / 10 % 10, places % 10];
                let kept = if digits[2] != 0 {
                    3
                } else if digits[1] != 0 {
                    2
                } else {
                    1
                };
                let _ = out.write_char('.');
                for digit in digits.iter().take(kept) {
                    let _ = out.write_char(char::from(b'0' + *digit as u8));
                }
            }
        }
        None => {
            let start = out.written().len();
            let _ = write!(out, "{value:.3}");
            let text = out.written().get(start..).unwrap_or_default();
            let mut kept = text;
            if kept.contains(&b'.') {
                while let Some(rest) = kept.strip_suffix(b"0") {
                    kept = rest;
                }
                kept = kept.strip_suffix(b".").unwrap_or(kept);
            }
            let (len, negative_zero) = (kept.len(), kept == b"-0");
            out.cut(start + len);
            if negative_zero {
                out.cut(start);
                let _ = out.write_char('0');
            }
        }
    }
    true
}

/// `magnitude`, finite and not negative, in thousandths, rounded to the
/// nearest as `{:.3}` rounds it, wherever that is decided exactly; `None` for
/// a tie at the fourth decimal, which the formatter settles, and for a
/// magnitude of 2^52 or more.
///
/// A double is its significand over a power of two, so a thousand times it,
/// shifted down by that power, is its whole number of thousandths, and the
/// bits shifted out, against half of what the last place is worth, say which
/// way it rounds, with no rounding of its own.
fn thousandths(magnitude: f64) -> Option<u64> {
    let bits = magnitude.to_bits();
    let exponent = (bits >> 52) & 0x7ff;
    let fraction = bits & ((1 << 52) - 1);
    // `magnitude` is `significand / 2^shift`; a shift of 0 or less is a
    // magnitude of 2^52 or more.
    let (significand, shift) = match exponent {
        0 => (fraction, 1074),
        _ => (
            fraction | 1 << 52,
            1075u64.checked_sub(exponent).filter(|shift| *shift > 0)?,
        ),
    };
    // Under 2^53 a thousand times, so under 2^63: it cannot overflow.
    let scaled = significand * 1000;
    if shift >= 64 {
        // Under 2^63 against a half of 2^63 or more: it rounds to nothing.
        return Some(0);
    }
    let whole = scaled >> shift;
    let rest = scaled & ((1 << shift) - 1);
    let half = 1 << (shift - 1);
    match rest.cmp(&half) {
        core::cmp::Ordering::Less => Some(whole),
        core::cmp::Ordering::Greater => Some(whole + 1),
        core::cmp::Ordering::Equal => None,
    }
}

/// `value`'s thousandths with its sign, where [`thousandths`] decides them,
/// `-0` and `0` alike: the one integer the text written for it pictures.
fn signed_thousandths(value: f64) -> Option<i64> {
    if !value.is_finite() {
        return None;
    }
    let magnitude = i64::try_from(thousandths(value.abs())?).ok()?;
    Some(if value < 0.0 { -magnitude } else { magnitude })
}

/// The axis-aligned box around some characters' quads, as `[x0, y0, x1, y1]`.
fn bbox(chars: &[TextChar]) -> Option<(f64, f64, f64, f64)> {
    let mut out: Option<(f64, f64, f64, f64)> = None;
    for c in chars {
        if !c.quad.is_finite() {
            continue;
        }
        let (x0, y0, x1, y1) = c.quad.bounds();
        out = Some(match out {
            None => (x0, y0, x1, y1),
            Some((a0, b0, a1, b1)) => (a0.min(x0), b0.min(y0), a1.max(x1), b1.max(y1)),
        });
    }
    out
}

fn wmode(mode: WritingMode) -> &'static str {
    match mode {
        WritingMode::Horizontal => "horizontal",
        WritingMode::Vertical => "vertical",
    }
}

// ---------------------------------------------------------------------------
// JSON
// ---------------------------------------------------------------------------

/// A JSON string literal (RFC 8259 §7), escaped as the module documentation
/// says: also the exported tables' (`tinker_pdf::tables`).
pub fn json_string(out: &mut String, text: &str) {
    out.push('"');
    json_escape(out, text);
    out.push('"');
}

/// `text` escaped for the inside of a JSON string literal, a character at a
/// time, so the text of several pieces is written by escaping each.
fn json_escape(out: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if u32::from(c) < 0x20 || c == '\u{2028}' || c == '\u{2029}' => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
}

fn json_number(out: &mut String, value: f64) {
    if !write_number(out, value) {
        out.push_str("null");
    }
}

fn json_numbers(out: &mut String, values: &[f64]) {
    out.push('[');
    for (i, value) in values.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        json_number(out, *value);
    }
    out.push(']');
}

/// A box as a JSON array of its four numbers, each at the three places every
/// number is written at, or `null` for none: also the exported tables'.
pub fn json_bbox(out: &mut String, bounds: Option<(f64, f64, f64, f64)>) {
    match bounds {
        Some((x0, y0, x1, y1)) => json_numbers(out, &[x0, y0, x1, y1]),
        None => out.push_str("null"),
    }
}

/// A quad as a JSON array of its corners' eight numbers, each at the three
/// places every number is written at: upper left, upper right, lower left,
/// lower right. Also a comparison's (`tinker_pdf::compare`) and an exported
/// chunk's (`tinker_pdf::export`).
pub fn json_quad(out: &mut String, quad: &Quad) {
    json_numbers(
        out,
        &[
            quad.ul.0, quad.ul.1, quad.ur.0, quad.ur.1, quad.ll.0, quad.ll.1, quad.lr.0, quad.lr.1,
        ],
    );
}

// ---------------------------------------------------------------------------
// XML
// ---------------------------------------------------------------------------

/// Whether XML 1.0 can carry a character at all (§2.2, production 2).
fn xml_char(c: char) -> bool {
    matches!(u32::from(c),
        0x9 | 0xA | 0xD | 0x20..=0xD7FF | 0xE000..=0xFFFD | 0x1_0000..=0x10_FFFF)
}

/// Text escaped for XML content or a double-quoted attribute value: also the
/// word-box formats' XML escaping (`crate::word_boxes`).
pub(crate) fn xml_escape(out: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            // §2.11's end-of-line handling and §3.3.3's attribute-value
            // normalisation would both rewrite these if they were written raw.
            '\t' => out.push_str("&#x9;"),
            '\n' => out.push_str("&#xA;"),
            '\r' => out.push_str("&#xD;"),
            c if !xml_char(c) => out.push('\u{FFFD}'),
            c => out.push(c),
        }
    }
}

fn xml_numbers(out: &mut String, name: &str, values: &[f64]) {
    // One unwritable number makes the whole list unwritable: a bbox with
    // three coordinates is not a bbox.
    if !values.iter().all(|value| value.is_finite()) {
        return;
    }
    out.push(' ');
    out.push_str(name);
    out.push_str("=\"");
    for (i, value) in values.iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        write_number(out, *value);
    }
    out.push('"');
}

// ---------------------------------------------------------------------------
// HTML
// ---------------------------------------------------------------------------

/// Whether the HTML parser takes a character without a parse error: not a
/// control other than tab and line feed, and not a noncharacter. Also the
/// exported Markdown's, which is read as HTML (`tinker_pdf::export`).
pub fn html_char(c: char) -> bool {
    let code = u32::from(c);
    let noncharacter = (0xFDD0..=0xFDEF).contains(&code) || (code & 0xFFFE) == 0xFFFE;
    (!c.is_control() || c == '\t' || c == '\n') && !noncharacter
}

/// Text escaped for HTML content or a double-quoted attribute value: also
/// the word-box formats' HTML escaping (`crate::word_boxes`), and the exported
/// tables' (`tinker_pdf::tables`).
pub fn html_escape(out: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c if !html_char(c) => out.push('\u{FFFD}'),
            c => out.push(c),
        }
    }
}

/// A length for a `style` attribute, a unit of the page's default user space
/// a `pt`: digits, a point and a sign only, so it needs no escaping in either
/// of the contexts it sits in.
fn css_points(out: &mut String, value: f64) {
    if !write_number(out, value) {
        out.push('0');
    }
    out.push_str("pt");
}

// ---------------------------------------------------------------------------
// A page a node at a time
// ---------------------------------------------------------------------------

/// A page written a node at a time, as a walk of the facade's text model
/// visits it (`docs/design/structured-text.md`, "The model and its walker"):
/// a begun call for each page, block, line and span, one for each character
/// and each vector block, and an ended call for each page, block, line and
/// span, each writing in the writer's format what its node holds.
///
/// [`TextWriter::page_with_images`] is these calls over a [`TextPage`], so a
/// walk of a page with no vector block writes what it writes, to the byte.
/// The output is well formed where the calls nest as a walk makes them: a
/// page's blocks begun and ended inside it, a block's lines inside the
/// block, a line's spans inside the line and a span's characters inside the
/// span. A vector block may be handed anywhere inside its page, and is
/// written after the page's blocks and images, in the order handed.
pub mod walk {
    use core::fmt::Write as _;

    use super::{
        alignment, bbox, css_points, html_escape, json_bbox, json_escape, json_number,
        json_numbers, json_quad, json_string, stated, wmode, write_number, xml_escape, xml_numbers,
        ImageBlock, Marks, PageFrame, Place, TextFormat, TextWriter,
    };
    use crate::text::{TextBlock, TextChar, TextLine, TextWarning};

    /// A page begins: its frame, and the opening of its blocks.
    pub fn begin_page(writer: &mut TextWriter, frame: &PageFrame) {
        let vectors = core::mem::take(&mut writer.at.vectors);
        writer.at = Place {
            bounds: frame.bounds,
            vectors,
            ..Place::default()
        };
        writer.at.vectors.clear();
        let out = &mut writer.out;
        let (x0, y0, x1, y1) = frame.bounds;
        match writer.format {
            TextFormat::Json => {
                if writer.pages > 0 {
                    out.push(',');
                }
                out.push('\n');
                let _ = write!(out, "{{\"index\":{},\"box\":", frame.index);
                json_numbers(out, &[x0, y0, x1, y1]);
                let _ = write!(out, ",\"rotation\":{},\"blocks\":[", frame.rotation);
            }
            TextFormat::Xml => {
                let _ = write!(out, "<page index=\"{}\"", frame.index);
                xml_numbers(out, "box", &[x0, y0, x1, y1]);
                let _ = writeln!(out, " rotation=\"{}\">", frame.rotation);
            }
            TextFormat::Html => {
                let _ = write!(
                    out,
                    "<div class=\"page\" data-index=\"{}\" data-rotation=\"{}\" style=\"width:",
                    frame.index, frame.rotation,
                );
                css_points(out, x1 - x0);
                out.push_str(";height:");
                css_points(out, y1 - y0);
                out.push_str("\">\n");
            }
        }
        writer.pages += 1;
    }

    /// A text block begins: its box, and its alignment where it has one.
    pub fn begin_block(writer: &mut TextWriter, block: &TextBlock) {
        let TextWriter {
            format, out, at, ..
        } = writer;
        let bounds = block.quad.is_finite().then(|| block.quad.bounds());
        match format {
            TextFormat::Json => {
                if at.blocks > 0 {
                    out.push(',');
                }
                out.push_str("{\"bbox\":");
                json_bbox(out, bounds);
                out.push_str(",\"lines\":[");
            }
            TextFormat::Xml => {
                out.push_str("<block");
                if let Some((a, b, c, d)) = bounds {
                    xml_numbers(out, "bbox", &[a, b, c, d]);
                }
                if let Some(align) = block.align {
                    let _ = write!(out, " align=\"{}\"", alignment(align));
                }
                out.push_str(">\n");
            }
            TextFormat::Html => {
                out.push_str("<div class=\"block\"");
                if let Some(align) = block.align {
                    let _ = write!(out, " data-align=\"{}\"", alignment(align));
                }
                out.push_str(">\n");
            }
        }
        at.blocks += 1;
        at.align = block.align;
        at.lines = 0;
    }

    /// The open text block ends.
    pub fn end_block(writer: &mut TextWriter) {
        let TextWriter {
            format, out, at, ..
        } = writer;
        match format {
            TextFormat::Json => {
                out.push(']');
                if let Some(align) = at.align {
                    let _ = write!(out, ",\"align\":\"{}\"", alignment(align));
                }
                out.push('}');
            }
            TextFormat::Xml => out.push_str("</block>\n"),
            TextFormat::Html => out.push_str("</div>\n"),
        }
    }

    /// A line begins: its box, direction, size and text.
    pub fn begin_line(writer: &mut TextWriter, line: &TextLine) {
        let TextWriter {
            format, out, at, ..
        } = writer;
        let bounds = line.quad.is_finite().then(|| line.quad.bounds());
        match format {
            TextFormat::Json => {
                if at.lines > 0 {
                    out.push(',');
                }
                out.push_str("{\"bbox\":");
                json_bbox(out, bounds);
                let _ = write!(
                    out,
                    ",\"wmode\":\"{}\",\"rtl\":{},\"size\":",
                    wmode(line.wmode),
                    line.rtl
                );
                json_number(out, line.size);
                out.push_str(",\"text\":");
                json_string(out, &line.text);
                out.push_str(",\"spans\":[");
            }
            TextFormat::Xml => {
                out.push_str("<line");
                if let Some((a, b, c, d)) = bounds {
                    xml_numbers(out, "bbox", &[a, b, c, d]);
                }
                let _ = write!(out, " wmode=\"{}\" rtl=\"{}\"", wmode(line.wmode), line.rtl);
                xml_numbers(out, "size", &[line.size]);
                out.push_str(" text=\"");
                xml_escape(out, &line.text);
                out.push_str("\">\n");
            }
            TextFormat::Html => {
                let (x0, _, _, y1) = at.bounds;
                let (lx0, _, _, ly1) = bounds.unwrap_or((x0, y1, x0, y1));
                // User space is y upward from the box's corner; a page in
                // HTML is y downward from its top-left.
                let _ = write!(
                    out,
                    "<div class=\"line\" data-wmode=\"{}\" data-rtl=\"{}\" style=\"left:",
                    wmode(line.wmode),
                    line.rtl,
                );
                css_points(out, lx0 - x0);
                out.push_str(";top:");
                css_points(out, y1 - ly1);
                out.push_str(";font-size:");
                css_points(out, line.size);
                out.push_str("\">");
            }
        }
        at.lines += 1;
        at.spans = 0;
    }

    /// The open line ends.
    pub fn end_line(writer: &mut TextWriter) {
        match writer.format {
            TextFormat::Json => writer.out.push_str("]}"),
            TextFormat::Xml => writer.out.push_str("</line>\n"),
            TextFormat::Html => writer.out.push_str("</div>\n"),
        }
    }

    /// A span of `chars`, consecutive on their line, begins: its font and
    /// size, its first character's, its box and its text, and its language
    /// and, in HTML, its flags, its first character's too.
    pub fn begin_span(writer: &mut TextWriter, chars: &[TextChar]) {
        let TextWriter {
            format, out, at, ..
        } = writer;
        let first = chars.first();
        let font = first.and_then(|c| c.font.as_ref());
        let size = first.map_or(f64::NAN, |c| c.size);
        at.marks = first.map(Marks::of).unwrap_or_default();
        at.lang = first
            .and_then(|c| c.lang.clone())
            .filter(|tag| !tag.is_empty());
        at.run = None;
        at.chars = 0;
        match format {
            TextFormat::Json => {
                if at.spans > 0 {
                    out.push(',');
                }
                out.push_str("{\"font\":");
                match font {
                    Some(font) => json_string(out, font),
                    None => out.push_str("null"),
                }
                out.push_str(",\"size\":");
                json_number(out, size);
                out.push_str(",\"bbox\":");
                json_bbox(out, bbox(chars));
                out.push_str(",\"text\":\"");
                for c in chars {
                    json_escape(out, &c.text);
                }
                out.push_str("\",\"chars\":[");
            }
            TextFormat::Xml => {
                out.push_str("<span");
                if let Some(font) = font {
                    out.push_str(" font=\"");
                    xml_escape(out, font);
                    out.push('"');
                }
                xml_numbers(out, "size", &[size]);
                if let Some((a, b, c, d)) = bbox(chars) {
                    xml_numbers(out, "bbox", &[a, b, c, d]);
                }
                out.push_str(" text=\"");
                for c in chars {
                    xml_escape(out, &c.text);
                }
                out.push('"');
                if let Some(lang) = &at.lang {
                    out.push_str(" xml:lang=\"");
                    xml_escape(out, lang);
                    out.push('"');
                }
                out.push_str(">\n");
            }
            TextFormat::Html => {
                out.push_str("<span");
                if let Some(font) = font {
                    out.push_str(" data-font=\"");
                    html_escape(out, font);
                    out.push('"');
                }
                if size.is_finite() {
                    out.push_str(" data-size=\"");
                    write_number(out, size);
                    out.push('"');
                }
                if !at.marks.is_empty() {
                    out.push_str(" data-flags=\"");
                    spaced(out, at.marks.names());
                    out.push('"');
                }
                if let Some(lang) = &at.lang {
                    out.push_str(" lang=\"");
                    html_escape(out, lang);
                    out.push('"');
                }
                out.push('>');
            }
        }
        at.spans += 1;
    }

    /// A character of the open span: in JSON and XML its text, box and
    /// origin, its flags and, where it differs from its span's, its
    /// language; in HTML its text, in a run of its own where its flags or
    /// its language differ from its span's.
    pub fn character(writer: &mut TextWriter, c: &TextChar) {
        let TextWriter {
            format, out, at, ..
        } = writer;
        let marks = Marks::of(c);
        let lang = stated(c.lang.as_ref());
        // The language a character writes where its span's is not its own:
        // the empty tag where it has none.
        let own_lang = (lang != at.lang.as_deref()).then_some(lang.unwrap_or(""));
        match format {
            TextFormat::Json => {
                if at.chars > 0 {
                    out.push(',');
                }
                out.push_str("{\"c\":");
                json_string(out, &c.text);
                out.push_str(",\"quad\":");
                json_quad(out, &c.quad);
                out.push_str(",\"origin\":");
                json_numbers(out, &[c.origin.0, c.origin.1]);
                if !marks.is_empty() {
                    out.push_str(",\"flags\":[");
                    for (i, name) in marks.names().enumerate() {
                        if i > 0 {
                            out.push(',');
                        }
                        json_string(out, name);
                    }
                    out.push(']');
                }
                if let Some(lang) = own_lang {
                    out.push_str(",\"lang\":");
                    json_string(out, lang);
                }
                out.push('}');
            }
            TextFormat::Xml => {
                out.push_str("<char c=\"");
                xml_escape(out, &c.text);
                out.push('"');
                let q = &c.quad;
                xml_numbers(
                    out,
                    "quad",
                    &[
                        q.ul.0, q.ul.1, q.ur.0, q.ur.1, q.ll.0, q.ll.1, q.lr.0, q.lr.1,
                    ],
                );
                xml_numbers(out, "origin", &[c.origin.0, c.origin.1]);
                if !marks.is_empty() {
                    out.push_str(" flags=\"");
                    spaced(out, marks.names());
                    out.push('"');
                }
                if let Some(lang) = own_lang {
                    out.push_str(" xml:lang=\"");
                    xml_escape(out, lang);
                    out.push('"');
                }
                out.push_str("/>\n");
            }
            TextFormat::Html => {
                // A run this character does not continue ends before it.
                if at
                    .run
                    .as_ref()
                    .is_some_and(|(flags, tag)| (*flags, tag.as_deref()) != (marks, lang))
                {
                    out.push_str("</span>");
                    at.run = None;
                }
                if at.run.is_none() && (marks != at.marks || own_lang.is_some()) {
                    out.push_str("<span");
                    if marks != at.marks {
                        out.push_str(" data-flags=\"");
                        spaced(out, marks.names());
                        out.push('"');
                    }
                    if let Some(lang) = own_lang {
                        out.push_str(" lang=\"");
                        html_escape(out, lang);
                        out.push('"');
                    }
                    out.push('>');
                    at.run = Some((marks, c.lang.clone().filter(|tag| !tag.is_empty())));
                }
                html_escape(out, &c.text);
            }
        }
        at.chars += 1;
    }

    /// The open span ends: in JSON, its language after its characters.
    pub fn end_span(writer: &mut TextWriter) {
        let TextWriter {
            format, out, at, ..
        } = writer;
        match format {
            TextFormat::Json => {
                out.push(']');
                if let Some(lang) = &at.lang {
                    out.push_str(",\"lang\":");
                    json_string(out, lang);
                }
                out.push('}');
            }
            TextFormat::Xml => out.push_str("</span>\n"),
            TextFormat::Html => {
                if at.run.take().is_some() {
                    out.push_str("</span>");
                }
                out.push_str("</span>");
            }
        }
    }

    /// A vector block of the open page: its box, `(x0, y0, x1, y1)` in user
    /// space, the names of its flags, and the index of the text block it
    /// stands after, where it stands after one. Written after the page's
    /// blocks and images, in the order handed: in JSON an object of the
    /// page's `vectors`, in XML a `vector` element and in HTML a `vector`
    /// box positioned at its box. A box with a coordinate that is not a
    /// finite number is written as none.
    pub fn vector<'a>(
        writer: &mut TextWriter,
        bounds: (f64, f64, f64, f64),
        flags: impl IntoIterator<Item = &'a str>,
        after: Option<usize>,
    ) {
        let TextWriter { format, at, .. } = writer;
        let (x0, y0, x1, y1) = bounds;
        let finite = [x0, y0, x1, y1]
            .iter()
            .all(|v| v.is_finite())
            .then_some(bounds);
        let mut flags = flags.into_iter().peekable();
        let named = flags.peek().is_some();
        let out = &mut at.vectors;
        match format {
            TextFormat::Json => {
                if at.vector_count > 0 {
                    out.push(',');
                }
                out.push_str("{\"bbox\":");
                json_bbox(out, finite);
                if named {
                    out.push_str(",\"flags\":[");
                    for (i, name) in flags.enumerate() {
                        if i > 0 {
                            out.push(',');
                        }
                        json_string(out, name);
                    }
                    out.push(']');
                }
                if let Some(after) = after {
                    let _ = write!(out, ",\"after\":{after}");
                }
                out.push('}');
            }
            TextFormat::Xml => {
                out.push_str("<vector");
                if let Some((a, b, c, d)) = finite {
                    xml_numbers(out, "bbox", &[a, b, c, d]);
                }
                if named {
                    out.push_str(" flags=\"");
                    for (i, name) in flags.enumerate() {
                        if i > 0 {
                            out.push(' ');
                        }
                        xml_escape(out, name);
                    }
                    out.push('"');
                }
                if let Some(after) = after {
                    let _ = write!(out, " after=\"{after}\"");
                }
                out.push_str("/>\n");
            }
            TextFormat::Html => {
                out.push_str("<div class=\"vector\"");
                if named {
                    out.push_str(" data-flags=\"");
                    for (i, name) in flags.enumerate() {
                        if i > 0 {
                            out.push(' ');
                        }
                        html_escape(out, name);
                    }
                    out.push('"');
                }
                if let Some(after) = after {
                    let _ = write!(out, " data-after=\"{after}\"");
                }
                // Positioned in its own style, as the head positions no
                // vector: the head a writer writes is the one it always
                // wrote.
                if let Some((vx0, vy0, vx1, vy1)) = finite {
                    let (px0, _, _, py1) = at.bounds;
                    out.push_str(" style=\"position:absolute;left:");
                    css_points(out, vx0 - px0);
                    out.push_str(";top:");
                    css_points(out, py1 - vy1);
                    out.push_str(";width:");
                    css_points(out, vx1 - vx0);
                    out.push_str(";height:");
                    css_points(out, vy1 - vy0);
                    out.push('"');
                }
                out.push_str("></div>\n");
            }
        }
        at.vector_count += 1;
    }

    /// The page ends: after its blocks, `images` where the writer writes
    /// them, the vector blocks handed, and the page's `warnings` — and, where
    /// the page painted more vector blocks than a model keeps, how many it
    /// painted, `vectors_drawn`, as the `too-many-vector-blocks` warning. HTML
    /// writes no warning.
    pub fn end_page(
        writer: &mut TextWriter,
        warnings: &[TextWarning],
        images: Option<&[ImageBlock]>,
        vectors_drawn: Option<usize>,
    ) {
        let TextWriter {
            format, out, at, ..
        } = writer;
        match format {
            TextFormat::Json => {
                out.push(']');
                if let Some(images) = images {
                    out.push_str(",\"images\":[");
                    for (i, image) in images.iter().enumerate() {
                        if i > 0 {
                            out.push(',');
                        }
                        out.push_str("{\"bbox\":");
                        json_bbox(out, image.finite_bbox());
                        out.push_str(",\"matrix\":");
                        json_numbers(out, &image.matrix);
                        let _ = write!(
                            out,
                            ",\"width\":{},\"height\":{}}}",
                            image.width, image.height
                        );
                    }
                    out.push(']');
                }
                if at.vector_count > 0 {
                    out.push_str(",\"vectors\":[");
                    out.push_str(&at.vectors);
                    out.push(']');
                }
                out.push_str(",\"warnings\":[");
                for (i, warning) in warnings.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    match warning {
                        TextWarning::UnknownFont { name } => {
                            out.push_str("{\"kind\":\"unknown-font\",\"name\":");
                            json_string(out, name);
                            out.push('}');
                        }
                        TextWarning::UnmappedCode { code } => {
                            let _ = write!(out, "{{\"kind\":\"unmapped-code\",\"code\":{code}}}");
                        }
                        TextWarning::MatchedByOutline { code, text } => {
                            let _ = write!(
                                out,
                                "{{\"kind\":\"matched-by-outline\",\"code\":{code},\"text\":"
                            );
                            json_string(out, text);
                            out.push('}');
                        }
                        TextWarning::OutlineAmbiguous { code } => {
                            let _ =
                                write!(out, "{{\"kind\":\"outline-ambiguous\",\"code\":{code}}}");
                        }
                        TextWarning::OutlineSearchCapped { code } => {
                            let _ = write!(
                                out,
                                "{{\"kind\":\"outline-search-capped\",\"code\":{code}}}"
                            );
                        }
                    }
                }
                if let Some(drawn) = vectors_drawn {
                    if !warnings.is_empty() {
                        out.push(',');
                    }
                    let _ = write!(
                        out,
                        "{{\"kind\":\"too-many-vector-blocks\",\"drawn\":{drawn}}}"
                    );
                }
                out.push_str("]}");
            }
            TextFormat::Xml => {
                for image in images.unwrap_or_default() {
                    out.push_str("<image");
                    if let Some((a, b, c, d)) = image.finite_bbox() {
                        xml_numbers(out, "bbox", &[a, b, c, d]);
                    }
                    xml_numbers(out, "matrix", &image.matrix);
                    let _ = writeln!(
                        out,
                        " width=\"{}\" height=\"{}\"/>",
                        image.width, image.height
                    );
                }
                out.push_str(&at.vectors);
                for warning in warnings {
                    match warning {
                        TextWarning::UnknownFont { name } => {
                            out.push_str("<warning kind=\"unknown-font\" name=\"");
                            xml_escape(out, name);
                            out.push_str("\"/>\n");
                        }
                        TextWarning::UnmappedCode { code } => {
                            let _ =
                                writeln!(out, "<warning kind=\"unmapped-code\" code=\"{code}\"/>");
                        }
                        TextWarning::MatchedByOutline { code, text } => {
                            let _ = write!(
                                out,
                                "<warning kind=\"matched-by-outline\" code=\"{code}\" text=\""
                            );
                            xml_escape(out, text);
                            out.push_str("\"/>\n");
                        }
                        TextWarning::OutlineAmbiguous { code } => {
                            let _ = writeln!(
                                out,
                                "<warning kind=\"outline-ambiguous\" code=\"{code}\"/>"
                            );
                        }
                        TextWarning::OutlineSearchCapped { code } => {
                            let _ = writeln!(
                                out,
                                "<warning kind=\"outline-search-capped\" code=\"{code}\"/>"
                            );
                        }
                    }
                }
                if let Some(drawn) = vectors_drawn {
                    let _ = writeln!(
                        out,
                        "<warning kind=\"too-many-vector-blocks\" drawn=\"{drawn}\"/>"
                    );
                }
                out.push_str("</page>\n");
            }
            TextFormat::Html => {
                let (x0, _, _, y1) = at.bounds;
                // Each image a box where it stands, in the page's downward y
                // as a line is; one with no box is written unplaced.
                for image in images.unwrap_or_default() {
                    let _ = write!(
                        out,
                        "<div class=\"image\" data-width=\"{}\" data-height=\"{}\"",
                        image.width, image.height
                    );
                    if let Some((ix0, iy0, ix1, iy1)) = image.finite_bbox() {
                        out.push_str(" style=\"left:");
                        css_points(out, ix0 - x0);
                        out.push_str(";top:");
                        css_points(out, y1 - iy1);
                        out.push_str(";width:");
                        css_points(out, ix1 - ix0);
                        out.push_str(";height:");
                        css_points(out, iy1 - iy0);
                        out.push('"');
                    }
                    out.push_str("></div>\n");
                }
                out.push_str(&at.vectors);
                out.push_str("</div>\n");
            }
        }
        at.vectors.clear();
        at.vector_count = 0;
    }

    /// Names, space-separated: fixed ASCII, which no format escapes.
    fn spaced(out: &mut String, names: impl Iterator<Item = &'static str>) {
        for (i, name) in names.enumerate() {
            if i > 0 {
                out.push(' ');
            }
            out.push_str(name);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::TextWarning;

    /// A run of characters on one line sharing a font and a size.
    struct Span<'a> {
        font: Option<&'a Arc<str>>,
        chars: &'a [TextChar],
    }

    /// A line's spans, in the line's own order, as [`span_ranges`] cuts them.
    fn spans<'a>(line: &'a TextLine, options: &WriterOptions) -> Vec<Span<'a>> {
        span_ranges(line, options)
            .into_iter()
            .filter_map(|range| {
                let run = line.chars.get(range)?;
                let first = run.first()?;
                Some(Span {
                    font: first.font.as_ref(),
                    chars: run,
                })
            })
            .collect()
    }

    const HOSTILE: &str = "q\"b\\s/\u{0}\u{1}\u{8}\u{c}\n\r\t\u{1f}\u{7f}\u{85}\u{2028}\u{2029}<&>'\u{fffe}\u{ffff}\u{fdd0}é\u{1F600}";

    fn escaped(f: fn(&mut String, &str), text: &str) -> String {
        let mut out = String::new();
        f(&mut out, text);
        out
    }

    #[test]
    fn json_escapes_what_rfc_8259_requires() {
        assert_eq!(
            escaped(json_string, HOSTILE),
            "\"q\\\"b\\\\s/\\u0000\\u0001\\b\\f\\n\\r\\t\\u001f\u{7f}\u{85}\\u2028\\u2029<&>'\u{fffe}\u{ffff}\u{fdd0}é\u{1F600}\""
        );
        // Nothing below U+0020 survives unescaped, whatever it is.
        let all: String = (0u8..0x20).map(char::from).collect();
        let out = escaped(json_string, &all);
        assert!(out.chars().all(|c| u32::from(c) >= 0x20), "{out:?}");
    }

    #[test]
    fn xml_escapes_markup_and_replaces_what_it_cannot_carry() {
        assert_eq!(
            escaped(xml_escape, HOSTILE),
            "q&quot;b\\s/\u{fffd}\u{fffd}\u{fffd}\u{fffd}&#xA;&#xD;&#x9;\u{fffd}\u{7f}\u{85}\u{2028}\u{2029}&lt;&amp;&gt;&apos;\u{fffd}\u{fffd}\u{fdd0}é\u{1F600}"
        );
        // Every character the output holds is one XML 1.0 can carry, and no
        // markup character is left raw.
        let out = escaped(xml_escape, HOSTILE);
        assert!(out.chars().all(xml_char));
        assert!(!out.contains(['<', '>', '"', '\'']));
    }

    #[test]
    fn html_escapes_markup_and_replaces_controls() {
        assert_eq!(
            escaped(html_escape, "<script>alert('x')</script>&"),
            "&lt;script&gt;alert(&#39;x&#39;)&lt;/script&gt;&amp;"
        );
        let out = escaped(html_escape, HOSTILE);
        assert!(!out.contains(['<', '>', '"', '\'']));
        assert!(out.chars().all(html_char), "{out:?}");
        assert!(
            out.contains("\n\u{fffd}\t"),
            "tab and line feed are kept, and the carriage return between them is not"
        );
    }

    /// What [`write_number`] writes for `value` into a `String` of its own,
    /// or `None` where it writes nothing.
    fn written(value: f64) -> Option<String> {
        let mut out = String::new();
        write_number(&mut out, value).then_some(out)
    }

    #[test]
    fn numbers_are_three_places_trimmed_and_never_negative_zero() {
        assert_eq!(written(12.0).as_deref(), Some("12"));
        assert_eq!(written(0.1 + 0.2).as_deref(), Some("0.3"));
        assert_eq!(written(-0.0001).as_deref(), Some("0"));
        assert_eq!(written(-2.5).as_deref(), Some("-2.5"));
        assert_eq!(written(1234.5678).as_deref(), Some("1234.568"));
        assert_eq!(written(f64::NAN), None);
        assert_eq!(written(f64::INFINITY), None);
    }

    /// The number this writer replaced, kept to hold [`write_number`] to:
    /// `format!` at three places and a trim, a `String` a number.
    fn number(value: f64) -> Option<String> {
        if !value.is_finite() {
            return None;
        }
        let mut text = format!("{value:.3}");
        if text.contains('.') {
            while text.ends_with('0') {
                text.pop();
            }
            if text.ends_with('.') {
                text.pop();
            }
        }
        if text == "-0" {
            text = "0".to_string();
        }
        Some(text)
    }

    /// `value`, finite and not negative, and the two doubles on either side
    /// of it that are finite.
    fn around(value: f64) -> Vec<f64> {
        let bits = value.to_bits();
        [
            bits.checked_sub(2),
            bits.checked_sub(1),
            Some(bits),
            bits.checked_add(1),
            bits.checked_add(2),
        ]
        .into_iter()
        .flatten()
        .map(f64::from_bits)
        .filter(|v| v.is_finite() && *v >= 0.0)
        .collect()
    }

    /// **P-02.6**: every number writes the bytes `format!` and the trim wrote
    /// — over every thousandth to 5 and the midpoints between them, the ties at
    /// the fourth decimal (an odd number of sixteenths, the only doubles a
    /// thousand times which ends in exactly a half) near zero and far out,
    /// every power of two from the smallest subnormal to the largest, the
    /// edge of the integer path at 2^52, the largest finite value, and seeded
    /// values, the doubles beside each of them, each signed both ways — and
    /// the ties are the formatter's to write.
    #[test]
    fn numbers_write_what_format_and_trim_wrote() {
        let mut values = Vec::new();
        for k in 0..5_000u32 {
            values.extend(around(f64::from(k) / 1000.0));
            values.extend(around(f64::from(2 * k + 1) / 2000.0));
        }
        let mut ties = Vec::new();
        for odd in (1..2_000u32).step_by(2) {
            ties.push(f64::from(odd) / 16.0);
        }
        for base in [1.0e3, 1.0e6, 1.0e9, 1.0e12, (1u64 << 40) as f64] {
            for odd in [1.0, 3.0, 5.0, 15.0] {
                ties.push(base + odd / 16.0);
            }
        }
        for tie in &ties {
            assert_eq!(
                thousandths(*tie),
                None,
                "{tie} is a tie at the fourth decimal, the formatter's to round"
            );
            values.extend(around(*tie));
        }
        for exponent in 1..2047u64 {
            values.extend(around(f64::from_bits(exponent << 52)));
        }
        for shift in 0..52 {
            values.extend(around(f64::from_bits(1 << shift)));
        }
        for edge in [(1u64 << 52) as f64, (1u64 << 53) as f64, f64::MAX] {
            values.extend(around(edge));
        }
        values.extend([0.0, f64::MIN_POSITIVE, 5e-324, 4.9e-4, 5e-4, 5.1e-4]);
        let mut seed = 0x2545_f491_4f6c_dd1d_u64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..50_000 {
            let any = f64::from_bits(next());
            if any.is_finite() {
                values.push(any.abs());
            }
            // A coordinate on a page, to a millionth of a point and past it.
            values.push((next() % 2_000_000_000) as f64 / 1.0e6);
        }
        let mut formatted = 0usize;
        for value in &values {
            for value in [*value, -*value] {
                assert_eq!(
                    written(value),
                    number(value),
                    "{value:e} ({:#018x})",
                    value.to_bits()
                );
                formatted += usize::from(thousandths(value.abs()).is_none());
            }
        }
        assert!(
            formatted > 2 * ties.len(),
            "the ties and the large magnitudes reach the formatter: {formatted}"
        );
        assert_eq!(written(-0.0).as_deref(), Some("0"));
        for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!((written(value), number(value)), (None, None));
        }
    }

    /// Two numbers are the same where they print the same, whichever way
    /// each is written: a tie the formatter rounds beside the two thousandths
    /// it may round to, `-0` and `0`, magnitudes past the integer path, and
    /// values that are not finite.
    #[test]
    fn same_number_is_what_prints_the_same() {
        let pairs = [
            (-0.0, 0.0, true),
            (-0.0004, 0.0004, true),
            (-0.0006, 0.0006, false),
            (1.0005e15, 1.0005e15, true),
            (1.0e300, 1.0e300, true),
            (1.0e300, 2.0e300, false),
            (12.0, 12.0001, true),
            (12.0, 12.001, false),
            (f64::NAN, f64::INFINITY, true),
            (f64::NAN, 0.0, false),
        ];
        for (a, b, same) in pairs {
            assert_eq!(same_number(a, b), same, "{a} against {b}");
            assert_eq!(same_number(b, a), same, "{b} against {a}");
            assert_eq!(same, number(a) == number(b), "{a} against {b}");
        }
        // A tie prints as one of the thousandths beside it, whichever the
        // formatter rounds it to, and is the same as that one alone.
        let tie = 0.0625;
        let beside = [0.062, 0.063].map(|other| same_number(tie, other));
        assert_eq!(beside.iter().filter(|same| **same).count(), 1, "{beside:?}");
        for other in [0.062, 0.063] {
            assert_eq!(same_number(tie, other), number(tie) == number(other));
        }
    }

    fn quad(x: f64, width: f64) -> Quad {
        Quad {
            ul: (x, 8.0),
            ur: (x + width, 8.0),
            ll: (x, -2.0),
            lr: (x + width, -2.0),
        }
    }

    fn ch(text: &str, x: f64, size: f64, font: Option<&Arc<str>>) -> TextChar {
        TextChar {
            flags: Default::default(),
            inserted: false,
            show: None,
            text: text.to_string(),
            quad: quad(x, 5.0),
            size,
            origin: (x, 0.0),
            mcid: None,
            stream: 0,
            font: font.cloned(),
            stated: None,
            artifact: false,
            glyph: None,
            lang: None,
        }
    }

    fn line(chars: Vec<TextChar>) -> TextLine {
        TextLine {
            text: chars.iter().map(|c| c.text.as_str()).collect(),
            quad: quad(0.0, chars.len() as f64 * 5.0),
            chars,
            wmode: WritingMode::Horizontal,
            rtl: false,
            size: 12.0,
        }
    }

    /// A span changes where the font or the size does, and not otherwise.
    #[test]
    fn spans_split_at_a_font_or_a_size_change() {
        let regular: Arc<str> = Arc::from("Times-Roman");
        let bold: Arc<str> = Arc::from("Times-Bold");
        let l = line(vec![
            ch("a", 0.0, 12.0, Some(&regular)),
            ch("b", 5.0, 12.0 + 1e-9, Some(&regular)),
            ch("c", 10.0, 12.0, Some(&bold)),
            ch("d", 15.0, 9.0, Some(&bold)),
            ch("e", 20.0, 9.0, None),
        ]);
        let found: Vec<(Option<&str>, String)> = spans(&l, &WriterOptions::default())
            .iter()
            .map(|s| {
                (
                    s.font.map(|f| &**f),
                    s.chars.iter().map(|c| c.text.as_str()).collect(),
                )
            })
            .collect();
        assert_eq!(
            found,
            vec![
                (Some("Times-Roman"), "ab".to_string()),
                (Some("Times-Bold"), "c".to_string()),
                (Some("Times-Bold"), "d".to_string()),
                (None, "e".to_string()),
            ]
        );
    }

    /// **Unmerged, a span is what one operator drew** (option 11): a line in
    /// one font and size drawn by three operators, a space inserted between
    /// the first two and a stated character after the last, is one span by
    /// default and three unmerged — the inserted space with the operator
    /// before it, the stated character with the last — and a font change
    /// inside one operator still cuts.
    #[test]
    fn unmerged_spans_are_cut_where_the_operator_changes() {
        let regular: Arc<str> = Arc::from("Times-Roman");
        let bold: Arc<str> = Arc::from("Times-Bold");
        let drawn = |text: &str, x: f64, show: Option<u32>, font: &Arc<str>| TextChar {
            show,
            ..ch(text, x, 12.0, Some(font))
        };
        let l = line(vec![
            drawn("a", 0.0, Some(0), &regular),
            drawn("b", 5.0, Some(0), &regular),
            drawn(" ", 10.0, None, &regular),
            drawn("c", 15.0, Some(1), &regular),
            drawn("d", 20.0, Some(2), &regular),
            drawn("e", 25.0, Some(2), &regular),
            drawn("f", 30.0, None, &regular),
            drawn("g", 35.0, Some(2), &bold),
        ]);
        let texts = |options: &WriterOptions| -> Vec<String> {
            spans(&l, options)
                .iter()
                .map(|s| s.chars.iter().map(|c| c.text.as_str()).collect())
                .collect()
        };
        assert_eq!(texts(&WriterOptions::default()), ["ab cdef", "g"]);
        let unmerged = WriterOptions {
            unmerged_spans: true,
            image_blocks: false,
        };
        assert_eq!(texts(&unmerged), ["ab ", "c", "def", "g"]);

        // A span that opens with a character no operator drew takes the
        // operator of the first character after it that one did.
        let opening = line(vec![
            drawn("x", 0.0, None, &regular),
            drawn("y", 5.0, Some(4), &regular),
            drawn("z", 10.0, Some(5), &regular),
        ]);
        let found: Vec<String> = spans(&opening, &unmerged)
            .iter()
            .map(|s| s.chars.iter().map(|c| c.text.as_str()).collect())
            .collect();
        assert_eq!(found, ["xy", "z"]);
    }

    fn hostile_page() -> TextPage {
        let font: Arc<str> = Arc::from("Evil\"<Font>&\u{1}");
        TextPage::new(
            vec![crate::text::TextBlock {
                quad: quad(0.0, 10.0),
                lines: vec![line(vec![
                    ch(HOSTILE, 0.0, 12.0, Some(&font)),
                    ch("x", 5.0, 12.0, None),
                ])],
                align: None,
            }],
            Default::default(),
            Vec::new(),
            vec![
                TextWarning::UnknownFont {
                    name: "F<1>\"".to_string(),
                },
                TextWarning::UnmappedCode { code: 7 },
                TextWarning::MatchedByOutline {
                    code: 8,
                    text: "<\"&\u{1}".to_string(),
                },
                TextWarning::OutlineAmbiguous { code: 9 },
                TextWarning::OutlineSearchCapped { code: 10 },
            ],
        )
    }

    const FRAME: PageFrame = PageFrame {
        index: 3,
        bounds: (0.0, 0.0, 612.0, 792.0),
        rotation: 90,
    };

    /// Whole documents in each format, over a page whose text and font name
    /// are hostile: nothing raw escapes into the markup.
    #[test]
    fn a_hostile_page_stays_inside_its_quotes_in_every_format() {
        let page = hostile_page();

        let json = page.serialize(TextFormat::Json, &FRAME);
        assert!(json.starts_with("{\"format\":\"tinker-pdf/text\",\"version\":1,\"pages\":["));
        assert!(
            json.contains("\"font\":\"Evil\\\"<Font>&\\u0001\""),
            "{json}"
        );
        assert!(
            json.contains(
                "{\"kind\":\"unmapped-code\",\"code\":7},\
                 {\"kind\":\"matched-by-outline\",\"code\":8,\"text\":\"<\\\"&\\u0001\"},\
                 {\"kind\":\"outline-ambiguous\",\"code\":9},\
                 {\"kind\":\"outline-search-capped\",\"code\":10}]"
            ),
            "{json}"
        );
        assert!(!json.chars().any(|c| u32::from(c) < 0x20 && c != '\n'));

        let xml = page.serialize(TextFormat::Xml, &FRAME);
        assert!(
            xml.contains(" font=\"Evil&quot;&lt;Font&gt;&amp;\u{fffd}\""),
            "{xml}"
        );
        assert!(xml.contains("<page index=\"3\" box=\"0 0 612 792\" rotation=\"90\">"));
        assert!(
            xml.contains(
                "<warning kind=\"unmapped-code\" code=\"7\"/>\n\
                 <warning kind=\"matched-by-outline\" code=\"8\" text=\"&lt;&quot;&amp;\u{fffd}\"/>\n\
                 <warning kind=\"outline-ambiguous\" code=\"9\"/>\n\
                 <warning kind=\"outline-search-capped\" code=\"10\"/>\n"
            ),
            "{xml}"
        );
        assert!(xml.chars().all(xml_char));
        assert!(xml.ends_with("</document>\n"));

        let html = page.serialize(TextFormat::Html, &FRAME);
        assert!(
            html.contains(" data-font=\"Evil&quot;&lt;Font&gt;&amp;\u{fffd}\""),
            "{html}"
        );
        assert!(!html.contains("<Font>"));
        assert!(html.contains("style=\"width:612pt;height:792pt\""));
    }

    #[test]
    fn a_writer_streams_pages_and_closes_once() {
        let page = hostile_page();
        let mut writer = TextWriter::new(TextFormat::Json);
        writer.page(&FRAME, &page);
        let first = writer.take();
        writer.page(&PageFrame { index: 4, ..FRAME }, &page);
        let rest = writer.finish();
        let whole = format!("{first}{rest}");
        assert_eq!(whole.matches("\"index\":").count(), 2);
        assert!(rest.starts_with(",\n{\"index\":4"), "{rest}");
        assert!(whole.ends_with("\n]}\n"));
    }

    #[test]
    fn an_empty_page_is_a_page_with_nothing_in_it() {
        let empty = TextPage::default();
        assert_eq!(
            empty.serialize(TextFormat::Json, &FRAME),
            "{\"format\":\"tinker-pdf/text\",\"version\":1,\"pages\":[\n\
             {\"index\":3,\"box\":[0,0,612,792],\"rotation\":90,\"blocks\":[],\"warnings\":[]}\n]}\n"
        );
    }

    /// An image block's box is the enclosing rectangle of the unit square
    /// through its matrix, turned or skewed, and none where a corner is not
    /// a finite point.
    #[test]
    fn an_image_blocks_box_is_its_unit_square_through_the_matrix() {
        let upright = ImageBlock::placed([200.0, 0.0, 0.0, 100.0, 72.0, 500.0], 40, 20);
        assert_eq!(upright.bbox, (72.0, 500.0, 272.0, 600.0));
        assert_eq!((upright.width, upright.height), (40, 20));
        // A quarter turn: the unit square's corners at (300, 400), (300, 500),
        // (250, 400) and (250, 500).
        let turned = ImageBlock::placed([0.0, 100.0, -50.0, 0.0, 300.0, 400.0], 1, 1);
        assert_eq!(turned.bbox, (250.0, 400.0, 300.0, 500.0));
        // A skew: (10, 20), (40, 20), (15, 30) and (45, 30).
        let skewed = ImageBlock::placed([30.0, 0.0, 5.0, 10.0, 10.0, 20.0], 1, 1);
        assert_eq!(skewed.bbox, (10.0, 20.0, 45.0, 30.0));
        for matrix in [
            [f64::NAN, 0.0, 0.0, 1.0, 0.0, 0.0],
            [1.0, 0.0, 0.0, 1.0, f64::INFINITY, 0.0],
            [f64::MAX, 0.0, 0.0, 1.0, f64::MAX, 0.0],
        ] {
            let none = ImageBlock::placed(matrix, 1, 1);
            assert!(none.finite_bbox().is_none(), "{matrix:?}");
        }
    }

    /// **Image blocks are written only where kept**: a writer that does not
    /// keep them writes a page handed images as it writes the page alone, to
    /// the byte, its HTML head included; one that does writes each image
    /// after the blocks and before the warnings, in the order handed, its
    /// box `null` in JSON and absent in XML and HTML where it has none.
    #[test]
    fn image_blocks_are_written_only_where_kept() {
        let page = hostile_page();
        let images = [
            ImageBlock::placed([20.0, 0.0, 0.0, 10.0, 5.0, 7.0], 4, 2),
            ImageBlock::placed([f64::NAN, 0.0, 0.0, 1.0, 0.0, 0.0], 1, 1),
        ];
        let write = |format: TextFormat, options: WriterOptions, images: &[ImageBlock]| {
            let mut writer = TextWriter::with_options(format, options);
            writer.page_with_images(&FRAME, &page, images);
            writer.finish()
        };
        let kept = WriterOptions {
            image_blocks: true,
            ..WriterOptions::default()
        };
        for format in [TextFormat::Json, TextFormat::Xml, TextFormat::Html] {
            assert_eq!(
                write(format, WriterOptions::default(), &images),
                page.serialize(format, &FRAME),
                "{format:?}"
            );
        }

        let json = write(TextFormat::Json, kept, &images);
        assert!(
            json.contains(
                "],\"images\":[{\"bbox\":[5,7,25,17],\"matrix\":[20,0,0,10,5,7],\"width\":4,\"height\":2},\
                 {\"bbox\":null,\"matrix\":[null,0,0,1,0,0],\"width\":1,\"height\":1}],\"warnings\":["
            ),
            "{json}"
        );
        // Kept with none handed, the page says it has none.
        let none = write(TextFormat::Json, kept, &[]);
        assert!(none.contains("],\"images\":[],\"warnings\":["), "{none}");

        let xml = write(TextFormat::Xml, kept, &images);
        let at = |needle: &str| xml.find(needle).unwrap_or(usize::MAX);
        assert!(
            xml.contains(
                "<image bbox=\"5 7 25 17\" matrix=\"20 0 0 10 5 7\" width=\"4\" height=\"2\"/>\n\
                 <image width=\"1\" height=\"1\"/>\n<warning "
            ),
            "{xml}"
        );
        assert!(at("</block>") < at("<image "), "{xml}");
        assert!(xml.chars().all(xml_char));

        // HTML: the box in the page's downward y, 792 - 17 = 775 from the
        // top, and the class the head positions.
        let html = write(TextFormat::Html, kept, &images);
        assert!(
            html.contains(
                "<div class=\"image\" data-width=\"4\" data-height=\"2\" \
                 style=\"left:5pt;top:775pt;width:20pt;height:10pt\"></div>\n\
                 <div class=\"image\" data-width=\"1\" data-height=\"1\"></div>\n</div>\n"
            ),
            "{html}"
        );
        assert!(html.contains(".image{position:absolute;"), "{html}");
        assert!(!page.serialize(TextFormat::Html, &FRAME).contains(".image{"));
    }
}
