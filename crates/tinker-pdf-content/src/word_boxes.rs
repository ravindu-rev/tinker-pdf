//! A page's words with their boxes, and the formats that write them.
//!
//! The model, the frame and every format's mapping are
//! `docs/design/word-boxes.md`'s. Born-digital text fills the model through
//! the facade, which alone can reach a page's view transform; a recogniser
//! fills it with no page at all, from the public fields.
//!
//! # The model
//!
//! ```text
//! WordBoxes                     created, modified
//! └ WordPage                    index, width, height, resolution, image
//!   └ WordBlock                 quad
//!     └ WordParagraph           quad
//!       └ WordLine              quad, direction
//!         └ WordBox             text, quad, confidence
//! ```
//!
//! # The frame
//!
//! Every quad is in the page **as displayed** — crop box and `/Rotate`
//! applied — with the origin at its top-left corner, `x` running right and `y`
//! running down, in pixels of `1 / resolution` inch: the frame of a render at
//! that resolution. [`crate::Quad`]'s corners keep their names as the text
//! reads, so [`Quad::bounds`] in this frame is `(left, top, right, bottom)`,
//! and [`upright`] is the quad of a recogniser's rectangle.
//!
//! # The words and the lines
//!
//! [`box_line`] makes a line's quad, the union of its characters' quads along
//! its own baseline, so a turned line's box is turned with it. [`box_words`]
//! makes a line's words: each of [`TextLine::words`] with the
//! punctuation and symbols it touches, as the published TSV's words carry
//! theirs (`(quick)`, `jumps!`), and a run of them between white space a word
//! of its own — so every character but white space is in a word.
//!
//! # TSV
//!
//! [`WordBoxes::tsv`] writes the OCR TSV the design transcribes: [`TSV_HEADER`],
//! then one row a page, block, paragraph, line and word, depth first, each
//! numbered from 1 within its parent and 0 at the levels above it, each box in
//! whole pixels, `conf` `-1` on every row but a word's and on a word with no
//! confidence, and `text` empty on every row but a word's. Every record has
//! twelve fields, so a row that is not a word's ends in a tab. A word's
//! characters that would end a field or a record are written as spaces: a
//! `text/tab-separated-values` field holds no tab, and a record is a line.
//!
//! # bbox HTML
//!
//! [`WordBoxes::bbox_html`] writes the bbox HTML the design transcribes: an
//! XHTML 1.0 Transitional document — the XML declaration, the document type,
//! `html` in XHTML's namespace, a `head` of an empty `title` and a
//! `Content-Type` `meta` naming UTF-8 — whose `body` holds a `page` element a
//! page, its `width` and `height` the page's size, and in it a `block` a
//! block, a `line` a line and a `word` a word, the word's text its content.
//! `block`, `line` and `word` carry `xMin`, `yMin`, `xMax` and `yMax`: the
//! quad's enclosing rectangle clipped to the page and not rounded. Every
//! number has six decimals. The format has no paragraph, so a block's lines
//! are its paragraphs' lines in order, and no confidence.
//!
//! # hOCR
//!
//! [`WordBoxes::hocr`] writes hOCR 1.2 in the same XHTML document, its head
//! adding exactly one `ocr-system`, `tinker-pdf word-boxes/1`, exactly one
//! `ocr-capabilities`, `ocr_page ocr_carea ocr_par ocr_line ocrx_word ocrp_dir
//! ocrp_wconf`, and `ocr-number-of-pages`. A page is a `div` of class
//! `ocr_page`, a block a `div` of class `ocr_carea`, a paragraph a `p` of
//! class `ocr_par`, a line a `span` of class `ocr_line` and a word a `span` of
//! class `ocrx_word`, each with an `id` built from the TSV numbering —
//! `page_1`, `block_1_1`, `par_1_1_1`, `line_1_1_1_1`, `word_1_1_1_1_1` — and
//! its properties in its `title`: every element's `bbox`, in whole pixels; a
//! page's `ppageno`, its index, and its `image` where the model names one; a
//! turned line's `textangle`; a word's `x_wconf`, its confidence to two
//! decimals, where it has one. A right-to-left line carries `dir="rtl"`. Words
//! in a line are one space apart and lines a line feed, so the document's
//! text reads as the page's.
//!
//! A line is turned when its baseline, the quad's lower-left to lower-right
//! edge, is not horizontal in the frame to two decimals of a degree;
//! `textangle` is that edge's angle counter-clockwise as the page is seen,
//! from 0 up to 360, two decimals, by `tinker_pdf_math`'s `atan2` (ruling 4).
//! A vertical line carries none. hOCR's `image` is a delimited string of
//! printable ASCII without a double quote (4.6, 2.4), so every byte of the
//! name's UTF-8 that one cannot hold, and `%`, is written percent-encoded, as
//! a URL reference writes it; an empty name names no image.
//!
//! # ALTO v4
//!
//! [`WordBoxes::alto`] writes one ALTO 4.4 document, in the namespace
//! [`ALTO_NAMESPACE`], its `xsi:schemaLocation` naming [`ALTO_SCHEMA`]: an
//! `alto` of `SCHEMAVERSION` 4.4, a `Description` whose `MeasurementUnit` is
//! `pixel`, and a `Layout` of a `Page` a page — `ID` `page_n`,
//! `PHYSICAL_IMG_NR` the index plus one, its `WIDTH` and `HEIGHT` — each
//! holding a `PrintSpace` of the whole page. A block of one paragraph is that
//! paragraph's `TextBlock` in the print space, and any other block a
//! `ComposedBlock` holding a `TextBlock` for each of its paragraphs; ALTO has
//! no paragraph element, and its `TextBlock` is a block of text. A
//! `TextBlock` holds a `TextLine` a line, `BASEDIRECTION` `rtl` or `ttb` where
//! the line does not read left to right, holding a `String` a word — its
//! `CONTENT` the word, and `WC`, its confidence over 100 to four decimals,
//! where it has one — and an `SP` between each two. Every block, line and word
//! carries `HPOS`, `VPOS`, `WIDTH` and `HEIGHT`, its box in whole pixels; a
//! turned line, and each of its words, also a `Shape` holding a `Polygon` of
//! its quad. Ids are the TSV numbering's, as hOCR's are: `block_…` on a
//! `ComposedBlock`, `par_…` on a `TextBlock`, `line_…` and `word_…`.
//!
//! The schema asks for a page in a `Layout` and a `String` in a `TextLine`,
//! so a model of no pages is no ALTO document — [`WordBoxes::alto`] answers
//! `None` — and a line of no words is not written, the lines after it keeping
//! their numbers.
//!
//! # PAGE XML
//!
//! [`WordBoxes::page_xml`] writes one PAGE XML 2019-07-15 document a page, a
//! `PcGts` holding exactly one `Page`, in the namespace [`PAGE_NAMESPACE`],
//! its `xsi:schemaLocation` naming [`PAGE_SCHEMA`]. Its `Metadata` is its
//! `Creator`, [`WORD_BOX_SYSTEM`], and the model's `created` and `modified` as
//! `Created` and `LastChange`, each standing for the other where only one is a
//! `dateTime`, and `1970-01-01T00:00:00Z` for both where neither is: the
//! schema requires both, and a time read off a clock would differ on every
//! run (ruling 4). The `Page` carries `imageFilename`, the page's image or the
//! empty string, `imageWidth` and `imageHeight` — the page's size, at most the
//! largest `int` — and, for a resolution that is a finite positive number,
//! `imageXResolution` and `imageYResolution` with `imageResolutionUnit`
//! `PPI`. A block of one paragraph is that paragraph's `TextRegion`, and any
//! other block a `TextRegion` holding a `TextRegion` for each paragraph. A
//! region holds its `Coords` and a `TextLine` a line, `readingDirection`
//! `right-to-left` or `top-to-bottom` where the line does not read left to
//! right, holding its `Coords`, a `Word` a word — its `Coords` and a
//! `TextEquiv` whose `Unicode` is the word, `conf` its confidence over 100 to
//! four decimals where it has one — and a `TextEquiv` whose `Unicode` is the
//! line's words joined by spaces. Every `Coords`' `points` is its quad's
//! polygon. Ids are the TSV numbering's.
//!
//! A polygon is the quad's corners in the order upper-left, upper-right,
//! lower-right, lower-left, each rounded to the nearest whole number and
//! clamped into the page, written `x,y` and parted by single spaces: PAGE
//! XML's points grammar, and the form ALTO's `PointsType` recommends.
//!
//! # Escaping
//!
//! bbox HTML and hOCR escape text and attribute values as `serialize.rs`
//! escapes its HTML: `&`, `<`, `>`, `"` and `'` as references, and every
//! control character but tab and line feed, and every noncharacter, as
//! U+FFFD — so each document is both well-formed XML and one an HTML parser
//! reads. ALTO and PAGE XML escape them as `serialize.rs` escapes its XML:
//! markup as references, tab, line feed and carriage return as character
//! references, and every character XML 1.0 cannot carry as U+FFFD.
//!
//! # A box in whole pixels
//!
//! The quad's enclosing rectangle, clipped to the page, rounded outward — left
//! and top down, right and bottom up — so the box written holds the word and,
//! the page's edges being whole numbers, stays on the page.

use core::fmt::Write as _;

use crate::serialize::{html_escape, xml_escape};
use crate::text::{Quad, TextLine};
use crate::words::{is_word, oriented_union, word_boundaries, TextWord};

/// A document's word boxes: its pages, and the two dates PAGE XML's metadata
/// requires.
///
/// ```
/// use tinker_pdf_content::{
///     LineDirection, Quad, WordBlock, WordBox, WordBoxes, WordLine, WordPage, WordParagraph,
/// };
///
/// // One word that a recogniser read on a picture of 200 pixels by 100.
/// let quad = Quad { ul: (20.0, 10.0), ur: (60.0, 10.0), ll: (20.0, 22.0), lr: (60.0, 22.0) };
/// let word = WordBox { text: "Paid".into(), quad, confidence: Some(96.0) };
/// let line = WordLine { quad, direction: LineDirection::LeftToRight, words: vec![word] };
/// let block = WordBlock { quad, paragraphs: vec![WordParagraph { quad, lines: vec![line] }] };
/// let page = WordPage {
///     index: 0, width: 200, height: 100, resolution: 72.0, image: None, blocks: vec![block],
/// };
/// let boxes = WordBoxes { pages: vec![page], ..WordBoxes::default() };
/// assert!(boxes.tsv().ends_with("\t20\t10\t40\t12\t96.000000\tPaid\n"));
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WordBoxes {
    /// The pages, in document order.
    pub pages: Vec<WordPage>,
    /// When the document was made, as an XML Schema `dateTime`, or `None`
    /// where nothing says.
    pub created: Option<String>,
    /// When it last changed, likewise.
    pub modified: Option<String>,
}

/// One page's word boxes, in the page's frame (see the module documentation).
///
/// ```
/// # use tinker_pdf_content::{Quad, WordBlock, WordBox, WordBoxes, WordLine, WordParagraph};
/// # let (ul, ur, ll, lr) = ((20.0, 10.0), (60.0, 10.0), (20.0, 22.0), (60.0, 22.0));
/// # let quad = Quad { ul, ur, ll, lr };
/// # let words = vec![WordBox { text: "Paid".into(), quad, confidence: Some(96.0) }];
/// # let lines = vec![WordLine { quad, direction: Default::default(), words }];
/// # let paragraphs = vec![WordParagraph { quad, lines }];
/// # let blocks = vec![WordBlock { quad, paragraphs }];
/// # let (width, height, resolution) = (200, 100, 72.0);
/// # let page = WordPage { index: 0, width, height, resolution, image: None, blocks };
/// # let boxes = WordBoxes { pages: vec![page], ..Default::default() };
/// use tinker_pdf_content::WordPage;
///
/// let page: &WordPage = &boxes.pages[0];
/// // 200 pixels at 72 to an inch, in millimetres.
/// assert_eq!((f64::from(page.width) / page.resolution * 25.4).round(), 71.0);
/// let lines = page.blocks.iter().flat_map(|block| &block.paragraphs).flat_map(|own| &own.lines);
/// assert_eq!(lines.count(), 1);
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct WordPage {
    /// The page's zero-based index in its document.
    pub index: u32,
    /// The page's width in the frame's pixels.
    pub width: u32,
    /// The page's height in the frame's pixels.
    pub height: u32,
    /// The frame's pixels per inch.
    pub resolution: f64,
    /// The name of the image the boxes stand on, or `None` for a page that is
    /// not an image.
    pub image: Option<String>,
    /// The blocks, in reading order.
    pub blocks: Vec<WordBlock>,
}

/// A block of paragraphs.
///
/// ```
/// # use tinker_pdf_content::{Quad, WordBox, WordBoxes, WordLine, WordPage, WordParagraph};
/// # let (ul, ur, ll, lr) = ((20.0, 10.0), (60.0, 10.0), (20.0, 22.0), (60.0, 22.0));
/// # let quad = Quad { ul, ur, ll, lr };
/// # let words = vec![WordBox { text: "Paid".into(), quad, confidence: Some(96.0) }];
/// # let lines = vec![WordLine { quad, direction: Default::default(), words }];
/// # let paragraphs = vec![WordParagraph { quad, lines }];
/// # let blocks = vec![WordBlock { quad, paragraphs }];
/// # let (width, height, resolution) = (200, 100, 72.0);
/// # let page = WordPage { index: 0, width, height, resolution, image: None, blocks };
/// # let boxes = WordBoxes { pages: vec![page], ..Default::default() };
/// use tinker_pdf_content::WordBlock;
///
/// let WordBlock { quad, paragraphs } = &boxes.pages[0].blocks[0];
/// assert_eq!(quad.bounds(), (20.0, 10.0, 60.0, 22.0));
/// assert_eq!(paragraphs[0].lines[0].words[0].text, "Paid");
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct WordBlock {
    /// The block's box, in the page's frame.
    pub quad: Quad,
    /// Its paragraphs, in reading order. A born-digital block holds one, whose
    /// box is the block's.
    pub paragraphs: Vec<WordParagraph>,
}

/// A paragraph of lines.
///
/// ```
/// # use tinker_pdf_content::{Quad, WordBlock, WordBox, WordBoxes, WordLine, WordPage};
/// # let (ul, ur, ll, lr) = ((20.0, 10.0), (60.0, 10.0), (20.0, 22.0), (60.0, 22.0));
/// # let quad = Quad { ul, ur, ll, lr };
/// # let words = vec![WordBox { text: "Paid".into(), quad, confidence: Some(96.0) }];
/// # let lines = vec![WordLine { quad, direction: Default::default(), words }];
/// # let paragraphs = vec![WordParagraph { quad, lines }];
/// # let blocks = vec![WordBlock { quad, paragraphs }];
/// # let (width, height, resolution) = (200, 100, 72.0);
/// # let page = WordPage { index: 0, width, height, resolution, image: None, blocks };
/// # let boxes = WordBoxes { pages: vec![page], ..Default::default() };
/// use tinker_pdf_content::WordParagraph;
///
/// // What a paragraph says, a line of it to a line.
/// let said = |paragraph: &WordParagraph| {
///     let mut said = String::new();
///     for line in &paragraph.lines {
///         let words: Vec<&str> = line.words.iter().map(|word| word.text.as_str()).collect();
///         said += &(words.join(" ") + "\n");
///     }
///     said
/// };
/// assert_eq!(said(&boxes.pages[0].blocks[0].paragraphs[0]), "Paid\n");
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct WordParagraph {
    /// The paragraph's box, in the page's frame.
    pub quad: Quad,
    /// Its lines, in reading order.
    pub lines: Vec<WordLine>,
}

/// A line of words.
///
/// ```
/// # use tinker_pdf_content::{Quad, WordBlock, WordBox, WordBoxes, WordPage, WordParagraph};
/// # let (ul, ur, ll, lr) = ((20.0, 10.0), (60.0, 10.0), (20.0, 22.0), (60.0, 22.0));
/// # let quad = Quad { ul, ur, ll, lr };
/// # let words = vec![WordBox { text: "Paid".into(), quad, confidence: Some(96.0) }];
/// # let lines = vec![WordLine { quad, direction: Default::default(), words }];
/// # let paragraphs = vec![WordParagraph { quad, lines }];
/// # let blocks = vec![WordBlock { quad, paragraphs }];
/// # let (width, height, resolution) = (200, 100, 72.0);
/// # let page = WordPage { index: 0, width, height, resolution, image: None, blocks };
/// # let boxes = WordBoxes { pages: vec![page], ..Default::default() };
/// use tinker_pdf_content::{LineDirection, WordLine};
///
/// let WordLine { direction, words, quad } = &boxes.pages[0].blocks[0].paragraphs[0].lines[0];
/// assert_eq!(*direction, LineDirection::LeftToRight);
/// // Its one word is as long as it is.
/// assert_eq!((words.len(), words[0].quad), (1, *quad));
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct WordLine {
    /// The line's box, in the page's frame, turned with a turned line.
    pub quad: Quad,
    /// Which way the line reads.
    pub direction: LineDirection,
    /// Its words, in reading order.
    pub words: Vec<WordBox>,
}

/// Which way a line reads.
///
/// ```
/// # use tinker_pdf_content::{Quad, WordBlock, WordBox, WordBoxes, WordLine, WordPage, WordParagraph};
/// # let (ul, ur, ll, lr) = ((20.0, 10.0), (60.0, 10.0), (20.0, 22.0), (60.0, 22.0));
/// # let quad = Quad { ul, ur, ll, lr };
/// # let words = vec![WordBox { text: "Paid".into(), quad, confidence: Some(96.0) }];
/// # let lines = vec![WordLine { quad, direction: Default::default(), words }];
/// # let paragraphs = vec![WordParagraph { quad, lines }];
/// # let blocks = vec![WordBlock { quad, paragraphs }];
/// # let (width, height, resolution) = (200, 100, 72.0);
/// # let page = WordPage { index: 0, width, height, resolution, image: None, blocks };
/// # let boxes = WordBoxes { pages: vec![page], ..Default::default() };
/// # let mut boxes = boxes;
/// use tinker_pdf_content::LineDirection;
///
/// let line = &mut boxes.pages[0].blocks[0].paragraphs[0].lines[0];
/// line.direction = LineDirection::RightToLeft;
/// // hOCR says so of the line.
/// assert!(boxes.hocr().contains(r#"dir="rtl""#));
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LineDirection {
    /// Left to right.
    #[default]
    LeftToRight,
    /// Right to left.
    RightToLeft,
    /// Top to bottom: a vertical line.
    TopToBottom,
}

/// One word and its box.
///
/// ```
/// # use tinker_pdf_content::{Quad, WordBlock, WordBoxes, WordLine, WordPage, WordParagraph};
/// # let (ul, ur, ll, lr) = ((20.0, 10.0), (60.0, 10.0), (20.0, 22.0), (60.0, 22.0));
/// # let quad = Quad { ul, ur, ll, lr };
/// # let words = vec![WordBox { text: "Paid".into(), quad, confidence: Some(96.0) }];
/// # let lines = vec![WordLine { quad, direction: Default::default(), words }];
/// # let paragraphs = vec![WordParagraph { quad, lines }];
/// # let blocks = vec![WordBlock { quad, paragraphs }];
/// # let (width, height, resolution) = (200, 100, 72.0);
/// # let page = WordPage { index: 0, width, height, resolution, image: None, blocks };
/// # let boxes = WordBoxes { pages: vec![page], ..Default::default() };
/// use tinker_pdf_content::WordBox;
///
/// // The words of a page that whoever read it was sure of.
/// let mut words = boxes.pages[0].blocks[0].paragraphs[0].lines[0].words.clone();
/// words.push(WordBox { text: "0n".into(), quad: words[0].quad, confidence: Some(41.0) });
/// words.retain(|word| word.confidence.is_none_or(|sure| sure >= 60.0));
/// assert_eq!(words.len(), 1);
/// assert_eq!(words[0].text, "Paid");
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct WordBox {
    /// What the word says.
    pub text: String,
    /// Its box, in the page's frame, turned with a turned word.
    pub quad: Quad,
    /// How sure a recogniser is of the text, a percentage from 0 to 100, or
    /// `None` for text that is no recognition result — every word of a
    /// born-digital page. A writer clamps a value outside 0 to 100 into it and
    /// writes one that is not a number as `None`.
    pub confidence: Option<f32>,
}

/// The quad of an upright rectangle in the word-box frame, where `y` runs
/// down: `top` is the smaller `y`.
#[must_use]
pub fn upright(left: f64, top: f64, right: f64, bottom: f64) -> Quad {
    Quad {
        ul: (left, top),
        ur: (right, top),
        ll: (left, bottom),
        lr: (right, bottom),
    }
}

/// What a UAX #29 segment of a line is to [`box_words`].
#[derive(Clone, Copy, PartialEq, Eq)]
enum Segment {
    /// A word of [`TextLine::words`].
    Word,
    /// White space, which separates words.
    Space,
    /// Punctuation or a symbol, which joins the word it touches.
    Mark,
}

/// The words of `line` as the word-box formats write them, each with the
/// union of its characters' quads in the frame of the line's own baseline —
/// the box [`TextLine::words`] gives a word — in the line's space.
///
/// Each of [`TextLine::words`] is a word, and the characters between them
/// that are not white space — punctuation and symbols — join the word before
/// them where no white space stands between, and otherwise the word after
/// them where none does; a run of them with white space or a line's end on
/// both sides is a word of its own. So `(quick)` and `jumps!` are one word
/// each, `Hello, world.` is `Hello,` and `world.`, and a run of ideographs is
/// a word an ideograph, as UAX #29 breaks it.
#[must_use]
pub fn box_words(line: &TextLine) -> Vec<TextWord> {
    let boundaries = word_boundaries(&line.text);
    let mut runs: Vec<(usize, usize)> = Vec::new();
    // The word being built, open to the marks after it until white space.
    let mut current: Option<(usize, usize)> = None;
    // Marks no word has taken: after white space, waiting for a word.
    let mut pending: Option<(usize, usize)> = None;
    for pair in boundaries.windows(2) {
        let &[start, end] = pair else {
            continue;
        };
        let Some(text) = line.text.get(start..end) else {
            continue;
        };
        let segment = if text.chars().all(char::is_whitespace) {
            Segment::Space
        } else if is_word(text) {
            Segment::Word
        } else {
            Segment::Mark
        };
        match segment {
            Segment::Word => {
                runs.extend(current.take());
                let from = pending.take().map_or(start, |(at, _)| at);
                current = Some((from, end));
            }
            Segment::Mark => {
                if let Some(run) = current.as_mut() {
                    run.1 = end;
                } else if let Some(run) = pending.as_mut() {
                    run.1 = end;
                } else {
                    pending = Some((start, end));
                }
            }
            Segment::Space => {
                runs.extend(current.take());
                runs.extend(pending.take());
            }
        }
    }
    runs.extend(current);
    runs.extend(pending);

    // Where each character's text starts and ends in the line's text, which
    // is their concatenation (`TextDevice::finish`).
    let mut spans = Vec::with_capacity(line.chars.len());
    let mut at = 0usize;
    for c in &line.chars {
        spans.push((at, at + c.text.len()));
        at += c.text.len();
    }

    let mut words = Vec::with_capacity(runs.len());
    // The runs are in order and apart, so the characters are walked once. A
    // character whose text two runs share — a ligature UAX #29 parts — is in
    // both, as `TextLine::words` puts it.
    let mut next = 0usize;
    for (start, end) in runs {
        while spans.get(next).is_some_and(|&(_, e)| e <= start) {
            next += 1;
        }
        let first = next;
        if !spans.get(first).is_some_and(|&(s, _)| s < end) {
            continue;
        }
        let mut last = first;
        while spans.get(last + 1).is_some_and(|&(s, _)| s < end) {
            last += 1;
        }
        let (Some(text), Some(covered)) = (line.text.get(start..end), line.chars.get(first..=last))
        else {
            continue;
        };
        let Some(quad) = oriented_union(covered.iter().map(|c| c.quad)) else {
            continue;
        };
        words.push(TextWord {
            text: text.to_string(),
            quad,
            chars: first..last + 1,
        });
    }
    words
}

/// The quad of `line` as the word-box formats write it: the union of its
/// characters' quads in the frame of the line's own baseline — the union
/// [`box_words`] gives each word — in the line's space, so a turned line keeps
/// a turned box and its baseline is the text's. `None` for a line with no
/// character whose quad is a number.
#[must_use]
pub fn box_line(line: &TextLine) -> Option<Quad> {
    oriented_union(line.chars.iter().map(|c| c.quad))
}

/// TSV's header line: its twelve field names, a tab between each two.
///
/// ```
/// # use tinker_pdf_content::{Quad, WordBlock, WordBox, WordBoxes, WordLine, WordPage, WordParagraph};
/// # let (ul, ur, ll, lr) = ((20.0, 10.0), (60.0, 10.0), (20.0, 22.0), (60.0, 22.0));
/// # let quad = Quad { ul, ur, ll, lr };
/// # let words = vec![WordBox { text: "Paid".into(), quad, confidence: Some(96.0) }];
/// # let lines = vec![WordLine { quad, direction: Default::default(), words }];
/// # let paragraphs = vec![WordParagraph { quad, lines }];
/// # let blocks = vec![WordBlock { quad, paragraphs }];
/// # let (width, height, resolution) = (200, 100, 72.0);
/// # let page = WordPage { index: 0, width, height, resolution, image: None, blocks };
/// # let boxes = WordBoxes { pages: vec![page], ..Default::default() };
/// use tinker_pdf_content::TSV_HEADER;
///
/// let tsv = boxes.tsv();
/// let mut rows = tsv.lines();
/// assert_eq!(rows.next(), Some(TSV_HEADER));
/// // The field called "conf" of the last row, the word's.
/// let at = TSV_HEADER.split('\t').position(|name| name == "conf").ok_or("no such field")?;
/// assert_eq!(rows.last().and_then(|row| row.split('\t').nth(at)), Some("96.000000"));
/// # Ok::<(), &str>(())
/// ```
pub const TSV_HEADER: &str =
    "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext";

impl WordBoxes {
    /// The document as TSV: [`TSV_HEADER`], then a row a page, block,
    /// paragraph, line and word, as the module documentation says.
    #[must_use]
    pub fn tsv(&self) -> String {
        let mut out = String::new();
        out.push_str(TSV_HEADER);
        out.push('\n');
        for page in &self.pages {
            let (width, height) = (page.width, page.height);
            let p = u64::from(page.index) + 1;
            tsv_row(&mut out, 1, [p, 0, 0, 0, 0], (0, 0, width, height), None);
            for (b, block) in (1u64..).zip(&page.blocks) {
                let edges = whole_box(&block.quad, width, height);
                tsv_row(&mut out, 2, [p, b, 0, 0, 0], edges, None);
                for (par, paragraph) in (1u64..).zip(&block.paragraphs) {
                    let edges = whole_box(&paragraph.quad, width, height);
                    tsv_row(&mut out, 3, [p, b, par, 0, 0], edges, None);
                    for (l, line) in (1u64..).zip(&paragraph.lines) {
                        let edges = whole_box(&line.quad, width, height);
                        tsv_row(&mut out, 4, [p, b, par, l, 0], edges, None);
                        for (w, word) in (1u64..).zip(&line.words) {
                            let edges = whole_box(&word.quad, width, height);
                            tsv_row(&mut out, 5, [p, b, par, l, w], edges, Some(word));
                        }
                    }
                }
            }
        }
        out
    }
}

/// One TSV record: the level, its five numbers, its box as whole-pixel edges
/// `(left, top, right, bottom)`, and the word on a word's row.
fn tsv_row(
    out: &mut String,
    level: u8,
    numbers: [u64; 5],
    (left, top, right, bottom): (u32, u32, u32, u32),
    word: Option<&WordBox>,
) {
    let [p, b, par, l, w] = numbers;
    let _ = write!(
        out,
        "{level}\t{p}\t{b}\t{par}\t{l}\t{w}\t{left}\t{top}\t{}\t{}\t",
        right.saturating_sub(left),
        bottom.saturating_sub(top),
    );
    match word.and_then(|word| confidence(word.confidence)) {
        Some(conf) => {
            let _ = write!(out, "{conf:.6}");
        }
        None => out.push_str("-1"),
    }
    out.push('\t');
    if let Some(word) = word {
        for c in word.text.chars() {
            out.push(if ends_a_field_or_record(c) { ' ' } else { c });
        }
    }
    out.push('\n');
}

/// The characters a TSV field cannot hold: the tab that separates fields, and
/// every character that ends a line — line feed, vertical tab, form feed,
/// carriage return, U+0085, U+2028 and U+2029.
fn ends_a_field_or_record(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | '\u{85}' | '\u{2028}' | '\u{2029}'
    )
}

/// A confidence as a writer takes it: clamped into 0 to 100, and `None` for
/// one that is not a number.
fn confidence(value: Option<f32>) -> Option<f64> {
    let value = f64::from(value?);
    (!value.is_nan()).then(|| value.clamp(0.0, 100.0))
}

/// A box in whole pixels: `quad`'s enclosing rectangle, clipped to a page of
/// `width` by `height` and rounded outward, as `(left, top, right, bottom)`.
fn whole_box(quad: &Quad, width: u32, height: u32) -> (u32, u32, u32, u32) {
    let (left, top, right, bottom) = clipped_box(quad, width, height);
    // The page's edges are whole, so rounding outward stays on the page.
    let down = |v: f64| v.floor() as u32;
    let up = |v: f64| v.ceil() as u32;
    (down(left), down(top), up(right), up(bottom))
}

/// `quad`'s enclosing rectangle clipped to a page of `width` by `height`, not
/// rounded, as `(left, top, right, bottom)`.
fn clipped_box(quad: &Quad, width: u32, height: u32) -> (f64, f64, f64, f64) {
    let (x0, y0, x1, y1) = quad.bounds();
    // `Quad::bounds` passes over a corner that is not a number, so a quad with
    // no corner left comes back with its edges crossed: a box with no extent,
    // at the page's corner.
    if !(x0 <= x1 && y0 <= y1) {
        return (0.0, 0.0, 0.0, 0.0);
    }
    let (w, h) = (f64::from(width), f64::from(height));
    // Adding zero turns a clipped -0 into 0, which no format writes signed.
    let clip = |v: f64, max: f64| v.clamp(0.0, max) + 0.0;
    (clip(x0, w), clip(y0, h), clip(x1, w), clip(y1, h))
}

/// The head both HTML formats open with: XHTML 1.0 Transitional's XML
/// declaration and document type, `html` in XHTML's namespace, an empty
/// `title` and a `Content-Type` naming UTF-8. hOCR adds its `meta`s before the
/// head closes.
const XHTML_HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<!DOCTYPE html PUBLIC \"-//W3C//DTD XHTML 1.0 Transitional//EN\" \
\"http://www.w3.org/TR/xhtml1/DTD/xhtml1-transitional.dtd\">\n\
<html xmlns=\"http://www.w3.org/1999/xhtml\">\n\
<head>\n\
<title></title>\n\
<meta http-equiv=\"Content-Type\" content=\"text/html; charset=UTF-8\" />\n";

/// The producer and the version of this mapping, which a release does not
/// move: hOCR's `ocr-system` and PAGE XML's `Creator`.
pub const WORD_BOX_SYSTEM: &str = "tinker-pdf word-boxes/1";

/// hOCR's `ocr-system`.
const HOCR_SYSTEM: &str = WORD_BOX_SYSTEM;

/// hOCR's `ocr-capabilities`: every class and property this writer can write
/// (6.2), whether or not one document holds it.
const HOCR_CAPABILITIES: &str = "ocr_page ocr_carea ocr_par ocr_line ocrx_word ocrp_dir ocrp_wconf";

impl WordBoxes {
    /// The document as bbox HTML: a `page` element a page, holding a `block`
    /// a block, a `line` a line and a `word` a word, each box clipped to the
    /// page to six decimals, as the module documentation says.
    ///
    /// ```
    /// # use tinker_pdf_content::{Quad, WordBlock, WordBox, WordBoxes, WordLine, WordPage, WordParagraph};
    /// # let (ul, ur, ll, lr) = ((20.0, 10.0), (60.0, 10.0), (20.0, 22.0), (60.0, 22.0));
    /// # let quad = Quad { ul, ur, ll, lr };
    /// # let words = vec![WordBox { text: "Paid".into(), quad, confidence: Some(96.0) }];
    /// # let lines = vec![WordLine { quad, direction: Default::default(), words }];
    /// # let paragraphs = vec![WordParagraph { quad, lines }];
    /// # let blocks = vec![WordBlock { quad, paragraphs }];
    /// # let (width, height, resolution) = (200, 100, 72.0);
    /// # let page = WordPage { index: 0, width, height, resolution, image: None, blocks };
    /// # let boxes = WordBoxes { pages: vec![page], ..Default::default() };
    /// // The word "Paid", from (20, 10) to (60, 22).
    /// let word = r#"xMin="20.000000" yMin="10.000000" xMax="60.000000" yMax="22.000000">Paid"#;
    /// assert!(boxes.bbox_html().contains(word));
    /// ```
    #[must_use]
    pub fn bbox_html(&self) -> String {
        let mut out = String::from(XHTML_HEAD);
        out.push_str("</head>\n<body>\n");
        for page in &self.pages {
            let (width, height) = (page.width, page.height);
            let _ = writeln!(
                out,
                "<page width=\"{:.6}\" height=\"{:.6}\">",
                f64::from(width),
                f64::from(height)
            );
            for block in &page.blocks {
                bbox_open(&mut out, "block", &block.quad, width, height);
                out.push('\n');
                for line in block.paragraphs.iter().flat_map(|p| &p.lines) {
                    bbox_open(&mut out, "line", &line.quad, width, height);
                    out.push('\n');
                    for word in &line.words {
                        bbox_open(&mut out, "word", &word.quad, width, height);
                        html_escape(&mut out, &word.text);
                        out.push_str("</word>\n");
                    }
                    out.push_str("</line>\n");
                }
                out.push_str("</block>\n");
            }
            out.push_str("</page>\n");
        }
        out.push_str("</body>\n</html>\n");
        out
    }

    /// The document as hOCR 1.2: an `ocr_page` a page, holding an
    /// `ocr_carea` a block, an `ocr_par` a paragraph, an `ocr_line` a line and
    /// an `ocrx_word` a word, each with its `id` and its properties, as the
    /// module documentation says.
    ///
    /// ```
    /// # use tinker_pdf_content::{Quad, WordBlock, WordBox, WordBoxes, WordLine, WordPage, WordParagraph};
    /// # let (ul, ur, ll, lr) = ((20.0, 10.0), (60.0, 10.0), (20.0, 22.0), (60.0, 22.0));
    /// # let quad = Quad { ul, ur, ll, lr };
    /// # let words = vec![WordBox { text: "Paid".into(), quad, confidence: Some(96.0) }];
    /// # let lines = vec![WordLine { quad, direction: Default::default(), words }];
    /// # let paragraphs = vec![WordParagraph { quad, lines }];
    /// # let blocks = vec![WordBlock { quad, paragraphs }];
    /// # let (width, height, resolution) = (200, 100, 72.0);
    /// # let page = WordPage { index: 0, width, height, resolution, image: None, blocks };
    /// # let boxes = WordBoxes { pages: vec![page], ..Default::default() };
    /// // The word "Paid", from (20, 10) to (60, 22), that a recogniser is 96 % sure of.
    /// let hocr = boxes.hocr();
    /// assert!(hocr.contains(r#"title="bbox 20 10 60 22; x_wconf 96.00">Paid</span>"#));
    /// ```
    #[must_use]
    pub fn hocr(&self) -> String {
        let mut out = String::from(XHTML_HEAD);
        let _ = write!(
            out,
            "<meta name=\"ocr-system\" content=\"{HOCR_SYSTEM}\" />\n\
             <meta name=\"ocr-capabilities\" content=\"{HOCR_CAPABILITIES}\" />\n\
             <meta name=\"ocr-number-of-pages\" content=\"{}\" />\n\
             </head>\n<body>\n",
            self.pages.len()
        );
        let mut title = String::new();
        for page in &self.pages {
            let (width, height) = (page.width, page.height);
            let p = u64::from(page.index) + 1;
            title.clear();
            let _ = write!(title, "bbox 0 0 {width} {height}; ppageno {}", page.index);
            if let Some(image) = page.image.as_deref().filter(|name| !name.is_empty()) {
                title.push_str("; image \"");
                percent_encoded(&mut title, image);
                title.push('"');
            }
            hocr_open(
                &mut out,
                "div",
                "ocr_page",
                &format!("page_{p}"),
                &title,
                None,
            );
            out.push('\n');
            for (b, block) in (1u64..).zip(&page.blocks) {
                bbox_property(&mut title, &block.quad, width, height);
                let id = format!("block_{p}_{b}");
                hocr_open(&mut out, "div", "ocr_carea", &id, &title, None);
                out.push('\n');
                for (par, paragraph) in (1u64..).zip(&block.paragraphs) {
                    bbox_property(&mut title, &paragraph.quad, width, height);
                    let id = format!("par_{p}_{b}_{par}");
                    hocr_open(&mut out, "p", "ocr_par", &id, &title, None);
                    out.push('\n');
                    for (l, line) in (1u64..).zip(&paragraph.lines) {
                        bbox_property(&mut title, &line.quad, width, height);
                        if let Some(hundredths) = text_angle(line) {
                            let _ = write!(
                                title,
                                "; textangle {}.{:02}",
                                hundredths / 100,
                                hundredths % 100
                            );
                        }
                        let dir = (line.direction == LineDirection::RightToLeft).then_some("rtl");
                        let id = format!("line_{p}_{b}_{par}_{l}");
                        hocr_open(&mut out, "span", "ocr_line", &id, &title, dir);
                        for (w, word) in (1u64..).zip(&line.words) {
                            if w > 1 {
                                out.push(' ');
                            }
                            bbox_property(&mut title, &word.quad, width, height);
                            if let Some(conf) = confidence(word.confidence) {
                                let _ = write!(title, "; x_wconf {conf:.2}");
                            }
                            let id = format!("word_{p}_{b}_{par}_{l}_{w}");
                            hocr_open(&mut out, "span", "ocrx_word", &id, &title, None);
                            html_escape(&mut out, &word.text);
                            out.push_str("</span>");
                        }
                        out.push_str("</span>\n");
                    }
                    out.push_str("</p>\n");
                }
                out.push_str("</div>\n");
            }
            out.push_str("</div>\n");
        }
        out.push_str("</body>\n</html>\n");
        out
    }
}

/// bbox HTML's start tag for `name`, carrying `quad`'s clipped box.
fn bbox_open(out: &mut String, name: &str, quad: &Quad, width: u32, height: u32) {
    let (left, top, right, bottom) = clipped_box(quad, width, height);
    let _ = write!(
        out,
        "<{name} xMin=\"{left:.6}\" yMin=\"{top:.6}\" xMax=\"{right:.6}\" yMax=\"{bottom:.6}\">"
    );
}

/// `title` reset to hOCR's `bbox` property of `quad` in whole pixels.
fn bbox_property(title: &mut String, quad: &Quad, width: u32, height: u32) {
    let (left, top, right, bottom) = whole_box(quad, width, height);
    title.clear();
    let _ = write!(title, "bbox {left} {top} {right} {bottom}");
}

/// hOCR's start tag: an element of one `ocr_` or `ocrx_` class, its `id`, its
/// properties in its `title`, and a writing direction where there is one.
fn hocr_open(
    out: &mut String,
    element: &str,
    class: &str,
    id: &str,
    title: &str,
    dir: Option<&str>,
) {
    let _ = write!(out, "<{element} class=\"{class}\" id=\"");
    html_escape(out, id);
    out.push_str("\" title=\"");
    html_escape(out, title);
    out.push('"');
    if let Some(dir) = dir {
        let _ = write!(out, " dir=\"{dir}\"");
    }
    out.push('>');
}

/// `name` as an hOCR delimited string's characters: printable ASCII but `"`
/// as it stands, and every other byte of its UTF-8, `%` among them,
/// percent-encoded.
fn percent_encoded(out: &mut String, name: &str) {
    for byte in name.bytes() {
        if (0x20..=0x7E).contains(&byte) && byte != b'"' && byte != b'%' {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
}

/// A line's `textangle` in hundredths of a degree, from 1 to 35 999: its
/// baseline's angle counter-clockwise as the page is seen, or `None` for a
/// line horizontal to two decimals, a vertical line, or one whose baseline is
/// not a number.
fn text_angle(line: &WordLine) -> Option<u32> {
    if line.direction == LineDirection::TopToBottom {
        return None;
    }
    let (dx, dy) = (
        line.quad.lr.0 - line.quad.ll.0,
        line.quad.lr.1 - line.quad.ll.1,
    );
    // `y` runs down the frame, so a baseline rising to the right is turned
    // counter-clockwise.
    let mut degrees = tinker_pdf_math::to_degrees(tinker_pdf_math::atan2(-dy, dx));
    if degrees < 0.0 {
        degrees += 360.0;
    }
    let hundredths = (degrees * 100.0).round();
    if !hundredths.is_finite() {
        return None;
    }
    // In 0 to 36 000, so the cast is exact; 360.00 is 0.00.
    let hundredths = hundredths as u32 % 36_000;
    (hundredths != 0).then_some(hundredths)
}

/// ALTO v4's namespace.
pub const ALTO_NAMESPACE: &str = "http://www.loc.gov/standards/alto/ns-v4#";

/// ALTO 4.4's schema, which an ALTO document's `xsi:schemaLocation` names.
pub const ALTO_SCHEMA: &str = "https://www.loc.gov/standards/alto/v4/alto-4-4.xsd";

/// PAGE XML 2019-07-15's namespace.
pub const PAGE_NAMESPACE: &str = "http://schema.primaresearch.org/PAGE/gts/pagecontent/2019-07-15";

/// PAGE XML 2019-07-15's schema, which a PAGE XML document's
/// `xsi:schemaLocation` names.
pub const PAGE_SCHEMA: &str =
    "https://www.primaresearch.org/schema/PAGE/gts/pagecontent/2019-07-15/pagecontent.xsd";

/// XML Schema's instance namespace, whose `schemaLocation` both XML formats
/// write.
const XSI_NAMESPACE: &str = "http://www.w3.org/2001/XMLSchema-instance";

/// PAGE XML's `Created` and `LastChange` where the model states no date.
const NO_DATE: &str = "1970-01-01T00:00:00Z";

impl WordBoxes {
    /// The document as ALTO 4.4, as the module documentation says: `None` for
    /// a model of no pages, since ALTO's `Layout` holds a page at least.
    ///
    /// ```
    /// # use tinker_pdf_content::{Quad, WordBlock, WordBox, WordLine, WordPage, WordParagraph};
    /// # let (ul, ur, ll, lr) = ((20.0, 10.0), (60.0, 10.0), (20.0, 22.0), (60.0, 22.0));
    /// # let quad = Quad { ul, ur, ll, lr };
    /// # let words = vec![WordBox { text: "Paid".into(), quad, confidence: Some(96.0) }];
    /// # let lines = vec![WordLine { quad, direction: Default::default(), words }];
    /// # let paragraphs = vec![WordParagraph { quad, lines }];
    /// # let blocks = vec![WordBlock { quad, paragraphs }];
    /// # let (width, height, resolution) = (200, 100, 72.0);
    /// # let page = WordPage { index: 0, width, height, resolution, image: None, blocks };
    /// # let boxes = WordBoxes { pages: vec![page], ..Default::default() };
    /// use tinker_pdf_content::WordBoxes;
    ///
    /// let alto = boxes.alto().ok_or("it has a page")?;
    /// assert!(alto.contains(r#"CONTENT="Paid" HPOS="20" VPOS="10" WIDTH="40" HEIGHT="12""#));
    /// // There is no ALTO of no page.
    /// assert!(WordBoxes::default().alto().is_none());
    /// # Ok::<(), &str>(())
    /// ```
    #[must_use]
    pub fn alto(&self) -> Option<String> {
        if self.pages.is_empty() {
            return None;
        }
        let mut out = String::new();
        let _ = write!(
            out,
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <alto xmlns=\"{ALTO_NAMESPACE}\" xmlns:xsi=\"{XSI_NAMESPACE}\" \
             xsi:schemaLocation=\"{ALTO_NAMESPACE} {ALTO_SCHEMA}\" SCHEMAVERSION=\"4.4\">\n\
             <Description>\n<MeasurementUnit>pixel</MeasurementUnit>\n</Description>\n\
             <Layout>\n"
        );
        for page in &self.pages {
            alto_page(&mut out, page);
        }
        out.push_str("</Layout>\n</alto>\n");
        Some(out)
    }

    /// The document as PAGE XML 2019-07-15, one document a page, as the module
    /// documentation says.
    ///
    /// ```
    /// # use tinker_pdf_content::{Quad, WordBlock, WordBox, WordBoxes, WordLine, WordPage, WordParagraph};
    /// # let (ul, ur, ll, lr) = ((20.0, 10.0), (60.0, 10.0), (20.0, 22.0), (60.0, 22.0));
    /// # let quad = Quad { ul, ur, ll, lr };
    /// # let words = vec![WordBox { text: "Paid".into(), quad, confidence: Some(96.0) }];
    /// # let lines = vec![WordLine { quad, direction: Default::default(), words }];
    /// # let paragraphs = vec![WordParagraph { quad, lines }];
    /// # let blocks = vec![WordBlock { quad, paragraphs }];
    /// # let (width, height, resolution) = (200, 100, 72.0);
    /// # let page = WordPage { index: 0, width, height, resolution, image: None, blocks };
    /// # let boxes = WordBoxes { pages: vec![page], ..Default::default() };
    /// let documents = boxes.page_xml();
    /// assert_eq!(documents.len(), boxes.pages.len());
    /// assert!(documents[0].contains(r#"<TextEquiv conf="0.9600"><Unicode>Paid</Unicode>"#));
    /// ```
    #[must_use]
    pub fn page_xml(&self) -> Vec<String> {
        let created = self.created.as_deref().filter(|date| is_date_time(date));
        let modified = self.modified.as_deref().filter(|date| is_date_time(date));
        let dates = (
            created.or(modified).unwrap_or(NO_DATE),
            modified.or(created).unwrap_or(NO_DATE),
        );
        self.pages
            .iter()
            .map(|page| page_xml_page(page, dates))
            .collect()
    }
}

/// One `Page` of ALTO.
fn alto_page(out: &mut String, page: &WordPage) {
    let (width, height) = (page.width, page.height);
    let p = u64::from(page.index) + 1;
    let _ = write!(
        out,
        "<Page ID=\"page_{p}\" PHYSICAL_IMG_NR=\"{p}\" WIDTH=\"{width}\" HEIGHT=\"{height}\">\n\
         <PrintSpace HPOS=\"0\" VPOS=\"0\" WIDTH=\"{width}\" HEIGHT=\"{height}\">\n"
    );
    for (b, block) in (1u64..).zip(&page.blocks) {
        let composed = block.paragraphs.len() != 1;
        if composed {
            let _ = write!(out, "<ComposedBlock ID=\"block_{p}_{b}\"");
            alto_box(out, &block.quad, width, height);
            out.push_str(">\n");
        }
        for (par, paragraph) in (1u64..).zip(&block.paragraphs) {
            let _ = write!(out, "<TextBlock ID=\"par_{p}_{b}_{par}\"");
            alto_box(out, &paragraph.quad, width, height);
            out.push_str(">\n");
            for (l, line) in (1u64..).zip(&paragraph.lines) {
                // A `TextLine` holds a `String` at least.
                if line.words.is_empty() {
                    continue;
                }
                let _ = write!(out, "<TextLine ID=\"line_{p}_{b}_{par}_{l}\"");
                alto_box(out, &line.quad, width, height);
                match line.direction {
                    LineDirection::LeftToRight => {}
                    LineDirection::RightToLeft => out.push_str(" BASEDIRECTION=\"rtl\""),
                    LineDirection::TopToBottom => out.push_str(" BASEDIRECTION=\"ttb\""),
                }
                out.push('>');
                let turned = text_angle(line).is_some();
                if turned {
                    alto_shape(out, &line.quad, width, height);
                }
                for (w, word) in (1u64..).zip(&line.words) {
                    if w > 1 {
                        out.push_str("<SP/>");
                    }
                    let _ = write!(out, "<String ID=\"word_{p}_{b}_{par}_{l}_{w}\" CONTENT=\"");
                    xml_escape(out, &word.text);
                    out.push('"');
                    alto_box(out, &word.quad, width, height);
                    if let Some(conf) = confidence(word.confidence) {
                        let _ = write!(out, " WC=\"{:.4}\"", conf / 100.0);
                    }
                    if turned {
                        out.push('>');
                        alto_shape(out, &word.quad, width, height);
                        out.push_str("</String>");
                    } else {
                        out.push_str("/>");
                    }
                }
                out.push_str("</TextLine>\n");
            }
            out.push_str("</TextBlock>\n");
        }
        if composed {
            out.push_str("</ComposedBlock>\n");
        }
    }
    out.push_str("</PrintSpace>\n</Page>\n");
}

/// ALTO's four box attributes of `quad`, in whole pixels.
fn alto_box(out: &mut String, quad: &Quad, width: u32, height: u32) {
    let (left, top, right, bottom) = whole_box(quad, width, height);
    let _ = write!(
        out,
        " HPOS=\"{left}\" VPOS=\"{top}\" WIDTH=\"{}\" HEIGHT=\"{}\"",
        right.saturating_sub(left),
        bottom.saturating_sub(top)
    );
}

/// ALTO's `Shape` of `quad`: a `Polygon` of its corners.
fn alto_shape(out: &mut String, quad: &Quad, width: u32, height: u32) {
    out.push_str("<Shape><Polygon POINTS=\"");
    polygon(out, quad, width, height);
    out.push_str("\"/></Shape>");
}

/// `quad`'s polygon, as the module documentation says: its corners
/// upper-left, upper-right, lower-right and lower-left, each rounded to the
/// nearest whole number and clamped into the page.
fn polygon(out: &mut String, quad: &Quad, width: u32, height: u32) {
    let (w, h) = (f64::from(width), f64::from(height));
    for (at, (x, y)) in [quad.ul, quad.ur, quad.lr, quad.ll].into_iter().enumerate() {
        if at > 0 {
            out.push(' ');
        }
        // Clamped into the page, whose edges are whole, so each cast is
        // exact; a corner that is not a number is the page's edge, 0.
        let x = x.round().clamp(0.0, w) as u32;
        let y = y.round().clamp(0.0, h) as u32;
        let _ = write!(out, "{x},{y}");
    }
}

/// One page's PAGE XML document, `dates` its `Created` and `LastChange`.
fn page_xml_page(page: &WordPage, (created, modified): (&str, &str)) -> String {
    let (width, height) = (page.width, page.height);
    let p = u64::from(page.index) + 1;
    let mut out = String::new();
    let _ = write!(
        out,
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <PcGts xmlns=\"{PAGE_NAMESPACE}\" xmlns:xsi=\"{XSI_NAMESPACE}\" \
         xsi:schemaLocation=\"{PAGE_NAMESPACE} {PAGE_SCHEMA}\">\n\
         <Metadata>\n<Creator>{WORD_BOX_SYSTEM}</Creator>\n<Created>{created}</Created>\n\
         <LastChange>{modified}</LastChange>\n</Metadata>\n<Page imageFilename=\""
    );
    xml_escape(&mut out, page.image.as_deref().unwrap_or(""));
    // `int` is 32 bits, signed.
    let int = |value: u32| value.min(i32::MAX.unsigned_abs());
    let _ = write!(
        out,
        "\" imageWidth=\"{}\" imageHeight=\"{}\"",
        int(width),
        int(height)
    );
    if page.resolution.is_finite() && page.resolution > 0.0 {
        let _ = write!(
            out,
            " imageXResolution=\"{0}\" imageYResolution=\"{0}\" imageResolutionUnit=\"PPI\"",
            page.resolution
        );
    }
    out.push_str(">\n");
    for (b, block) in (1u64..).zip(&page.blocks) {
        let composed = block.paragraphs.len() != 1;
        if composed {
            let _ = write!(out, "<TextRegion id=\"block_{p}_{b}\">");
            page_coords(&mut out, &block.quad, width, height);
            out.push('\n');
        }
        for (par, paragraph) in (1u64..).zip(&block.paragraphs) {
            let _ = write!(out, "<TextRegion id=\"par_{p}_{b}_{par}\">");
            page_coords(&mut out, &paragraph.quad, width, height);
            out.push('\n');
            for (l, line) in (1u64..).zip(&paragraph.lines) {
                let _ = write!(out, "<TextLine id=\"line_{p}_{b}_{par}_{l}\"");
                match line.direction {
                    LineDirection::LeftToRight => {}
                    LineDirection::RightToLeft => {
                        out.push_str(" readingDirection=\"right-to-left\"");
                    }
                    LineDirection::TopToBottom => {
                        out.push_str(" readingDirection=\"top-to-bottom\"");
                    }
                }
                out.push('>');
                page_coords(&mut out, &line.quad, width, height);
                for (w, word) in (1u64..).zip(&line.words) {
                    let _ = write!(out, "<Word id=\"word_{p}_{b}_{par}_{l}_{w}\">");
                    page_coords(&mut out, &word.quad, width, height);
                    out.push_str("<TextEquiv");
                    if let Some(conf) = confidence(word.confidence) {
                        let _ = write!(out, " conf=\"{:.4}\"", conf / 100.0);
                    }
                    out.push_str("><Unicode>");
                    xml_escape(&mut out, &word.text);
                    out.push_str("</Unicode></TextEquiv></Word>");
                }
                out.push_str("<TextEquiv><Unicode>");
                for (w, word) in line.words.iter().enumerate() {
                    if w > 0 {
                        out.push(' ');
                    }
                    xml_escape(&mut out, &word.text);
                }
                out.push_str("</Unicode></TextEquiv></TextLine>\n");
            }
            out.push_str("</TextRegion>\n");
        }
        if composed {
            out.push_str("</TextRegion>\n");
        }
    }
    out.push_str("</Page>\n</PcGts>\n");
    out
}

/// PAGE XML's `Coords` of `quad`: its polygon.
fn page_coords(out: &mut String, quad: &Quad, width: u32, height: u32) {
    out.push_str("<Coords points=\"");
    polygon(out, quad, width, height);
    out.push_str("\"/>");
}

/// Whether `text` is an XML Schema 1.0 `dateTime` (Part 2, 3.2.7): a year of
/// four digits or more, none leading past four and not 0000, a month, a day
/// its month has, `T`, hours, minutes and seconds — `24:00:00` the only time
/// past 23 — an optional fraction, and an optional zone, `Z` or a sign, hours
/// and minutes no further than 14 hours.
fn is_date_time(text: &str) -> bool {
    let Some(rest) = date(text).and_then(|rest| rest.strip_prefix('T')) else {
        return false;
    };
    let Some((hours, rest)) = two_digits(rest) else {
        return false;
    };
    let Some((minutes, rest)) = rest.strip_prefix(':').and_then(two_digits) else {
        return false;
    };
    let Some((seconds, mut rest)) = rest.strip_prefix(':').and_then(two_digits) else {
        return false;
    };
    let mut fraction_zero = true;
    if let Some(after) = rest.strip_prefix('.') {
        let digits = after.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            return false;
        }
        fraction_zero = after.bytes().take(digits).all(|b| b == b'0');
        rest = after.get(digits..).unwrap_or("");
    }
    let midnight = hours == 24 && minutes == 0 && seconds == 0 && fraction_zero;
    if !((hours < 24 || midnight) && minutes < 60 && seconds < 60) {
        return false;
    }
    // The zone.
    if rest.is_empty() || rest == "Z" {
        return true;
    }
    let Some((zone_hours, zone)) = rest.strip_prefix(['+', '-']).and_then(two_digits) else {
        return false;
    };
    let Some((zone_minutes, zone)) = zone.strip_prefix(':').and_then(two_digits) else {
        return false;
    };
    zone.is_empty()
        && zone_minutes < 60
        && (zone_hours < 14 || (zone_hours, zone_minutes) == (14, 0))
}

/// The text after a `dateTime`'s date, where `text` opens with one: a year,
/// a month and a day its month has.
fn date(text: &str) -> Option<&str> {
    let unsigned = text.strip_prefix('-').unwrap_or(text);
    let digits = unsigned.bytes().take_while(u8::is_ascii_digit).count();
    let year = unsigned.get(..digits)?;
    if digits < 4 || (digits > 4 && year.starts_with('0')) || year.bytes().all(|b| b == b'0') {
        return None;
    }
    let (month, rest) = two_digits(unsigned.get(digits..)?.strip_prefix('-')?)?;
    let (day, rest) = two_digits(rest.strip_prefix('-')?)?;
    // Whether a year leaps is its remainder by 400, which its last four
    // digits decide, 10 000 being a multiple of 400: so a year too long for
    // any integer is still read.
    let last_four: u32 = year.get(digits - 4..)?.parse().ok()?;
    let leap = last_four % 4 == 0 && (last_four % 100 != 0 || last_four % 400 == 0);
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    (1..=days).contains(&day).then_some(rest)
}

/// Two ASCII digits opening `text`, read as a number, and the text after
/// them.
fn two_digits(text: &str) -> Option<(u32, &str)> {
    let digits = text.get(..2)?;
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((digits.parse().ok()?, text.get(2..)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::{TextChar, WritingMode};

    /// A line built by hand, so the geometry is exactly what the test says.
    fn line(chars: Vec<TextChar>) -> TextLine {
        let text = chars.iter().map(|c| c.text.as_str()).collect();
        let quad = chars.first().map(|c| c.quad).expect("a character");
        TextLine {
            chars,
            text,
            quad,
            wmode: WritingMode::Horizontal,
            rtl: false,
            size: 10.0,
        }
    }

    /// `text`, one character a glyph five units wide and ten tall, from 0 along
    /// an upright baseline.
    fn upright_line(text: &str) -> TextLine {
        line(
            text.chars()
                .enumerate()
                .map(|(i, c)| {
                    let x = i as f64 * 5.0;
                    TextChar {
                        flags: Default::default(),
                        inserted: false,
                        show: None,
                        text: c.to_string(),
                        quad: Quad {
                            ll: (x, -2.0),
                            lr: (x + 5.0, -2.0),
                            ul: (x, 8.0),
                            ur: (x + 5.0, 8.0),
                        },
                        size: 10.0,
                        origin: (x, 0.0),
                        mcid: None,
                        stream: 0,
                        font: None,
                        stated: None,
                        artifact: false,
                        glyph: None,
                        lang: None,
                    }
                })
                .collect(),
        )
    }

    fn texts(line: &TextLine) -> Vec<String> {
        box_words(line).into_iter().map(|w| w.text).collect()
    }

    /// Punctuation joins the word it touches, the word before it first.
    #[test]
    fn punctuation_joins_the_word_it_touches() {
        assert_eq!(texts(&upright_line("Hello, world.")), ["Hello,", "world."]);
        assert_eq!(
            texts(&upright_line("The (quick) [brown] {fox} jumps!")),
            ["The", "(quick)", "[brown]", "{fox}", "jumps!"]
        );
        assert_eq!(
            texts(&upright_line("$43,456.78 #90")),
            ["$43,456.78", "#90"]
        );
        // A mark between two words with no white space joins the first.
        assert_eq!(texts(&upright_line("a/b")), ["a/", "b"]);
    }

    /// A run of marks with white space on both sides is a word of its own, so
    /// nothing but white space goes missing.
    #[test]
    fn marks_alone_between_spaces_are_a_word() {
        assert_eq!(
            texts(&upright_line("one \u{2014} two \u{2022}")),
            ["one", "\u{2014}", "two", "\u{2022}"]
        );
        assert_eq!(texts(&upright_line("  ")), Vec::<String>::new());
        assert_eq!(texts(&upright_line("?!")), ["?!"]);
    }

    /// Ideographs stay a word each, as `TextLine::words` breaks them, with
    /// the marks around them joined.
    #[test]
    fn ideographs_stay_a_word_each() {
        assert_eq!(
            texts(&upright_line("(6)\u{7DA0}\u{7DDA}")),
            ["(6)", "\u{7DA0}", "\u{7DDA}"]
        );
    }

    /// A word's box is the union of its characters' quads, its characters the
    /// range it covers.
    #[test]
    fn a_word_is_boxed_by_its_characters() {
        let l = upright_line("ab, cd");
        let words = box_words(&l);
        let first = words.first().expect("a first word");
        assert_eq!(first.chars, 0..3);
        assert_eq!(first.quad.bounds(), (0.0, -2.0, 15.0, 8.0));
        let second = words.get(1).expect("a second word");
        assert_eq!(second.chars, 4..6);
        assert_eq!(second.quad.bounds(), (20.0, -2.0, 30.0, 8.0));
    }

    /// The whole-pixel box is the enclosing rectangle clipped to the page and
    /// rounded outward, and a box that is not a number stays on the page.
    #[test]
    fn a_whole_box_is_clipped_and_rounded_outward() {
        let quad = upright(1.2, 3.7, 10.1, 12.0);
        assert_eq!(whole_box(&quad, 100, 100), (1, 3, 11, 12));
        assert_eq!(
            whole_box(&upright(-5.5, -1.0, 120.5, 50.5), 100, 40),
            (0, 0, 100, 40)
        );
        let lost = upright(f64::NAN, f64::NAN, f64::NAN, f64::NAN);
        assert_eq!(whole_box(&lost, 100, 100), (0, 0, 0, 0));
    }

    /// A confidence is clamped into 0 to 100 and one that is not a number is
    /// none.
    #[test]
    fn a_confidence_is_clamped_and_a_nan_is_none() {
        assert_eq!(confidence(Some(96.5)), Some(96.5));
        assert_eq!(confidence(Some(140.0)), Some(100.0));
        assert_eq!(confidence(Some(-3.0)), Some(0.0));
        assert_eq!(confidence(Some(f32::NAN)), None);
        assert_eq!(confidence(None), None);
    }

    /// Every TSV record has twelve fields, whatever its level.
    #[test]
    fn every_tsv_record_has_twelve_fields() {
        let word = WordBox {
            text: "a\tb\nc".to_string(),
            quad: upright(1.0, 1.0, 9.0, 9.0),
            confidence: Some(50.0),
        };
        let boxes = WordBoxes {
            pages: vec![WordPage {
                index: 0,
                width: 20,
                height: 20,
                resolution: 72.0,
                image: None,
                blocks: vec![WordBlock {
                    quad: upright(1.0, 1.0, 9.0, 9.0),
                    paragraphs: vec![WordParagraph {
                        quad: upright(1.0, 1.0, 9.0, 9.0),
                        lines: vec![WordLine {
                            quad: upright(1.0, 1.0, 9.0, 9.0),
                            direction: LineDirection::LeftToRight,
                            words: vec![word],
                        }],
                    }],
                }],
            }],
            ..WordBoxes::default()
        };
        let tsv = boxes.tsv();
        let records: Vec<&str> = tsv.lines().collect();
        assert_eq!(records.len(), 6, "{tsv}");
        for record in &records {
            assert_eq!(record.split('\t').count(), 12, "{record:?}");
        }
        assert_eq!(
            records.last(),
            Some(&"5\t1\t1\t1\t1\t1\t1\t1\t8\t8\t50.000000\ta b c")
        );
    }

    /// A line of the given direction whose baseline runs from `from` to `to`.
    fn baseline(from: (f64, f64), to: (f64, f64), direction: LineDirection) -> WordLine {
        WordLine {
            quad: Quad {
                ll: from,
                lr: to,
                ul: (from.0, from.1 - 10.0),
                ur: (to.0, to.1 - 10.0),
            },
            direction,
            words: Vec::new(),
        }
    }

    /// `textangle` is the baseline's angle counter-clockwise as the page is
    /// seen, `y` running down, in hundredths from 0 up to 360; a line
    /// horizontal to two decimals, a vertical one and one that is not a
    /// number carry none.
    #[test]
    fn a_turned_line_has_its_angle_in_hundredths() {
        let ltr = LineDirection::LeftToRight;
        let angle = |to: (f64, f64)| text_angle(&baseline((0.0, 0.0), to, ltr));
        assert_eq!(angle((10.0, 0.0)), None);
        assert_eq!(angle((10.0, -0.0)), None);
        assert_eq!(angle((10.0, -10.0)), Some(4_500));
        assert_eq!(angle((0.0, -10.0)), Some(9_000));
        assert_eq!(angle((-10.0, 0.0)), Some(18_000));
        assert_eq!(angle((0.0, 10.0)), Some(27_000));
        assert_eq!(angle((10.0, 10.0)), Some(31_500));
        // Thirty degrees counter-clockwise: the baseline rises half its length.
        let (cos, sin) = (0.75f64.sqrt(), 0.5);
        assert_eq!(angle((cos * 10.0, -sin * 10.0)), Some(3_000));
        // Under a two-hundredths turn either way is horizontal.
        assert_eq!(angle((1000.0, 0.01)), None);
        assert_eq!(angle((1000.0, -0.01)), None);
        assert_eq!(angle((1000.0, -0.2)), Some(1));
        assert_eq!(angle((1000.0, 0.2)), Some(35_999));
        let rtl = baseline((0.0, 0.0), (0.0, -10.0), LineDirection::RightToLeft);
        assert_eq!(text_angle(&rtl), Some(9_000));
        let vertical = baseline((0.0, 0.0), (0.0, -10.0), LineDirection::TopToBottom);
        assert_eq!(text_angle(&vertical), None);
        assert_eq!(angle((f64::NAN, 0.0)), None);
    }

    /// An hOCR image name keeps its printable ASCII but `"` and `%`, and
    /// writes every other byte of its UTF-8 percent-encoded.
    #[test]
    fn an_image_name_is_a_delimited_string() {
        let encoded = |name: &str| {
            let mut out = String::new();
            percent_encoded(&mut out, name);
            out
        };
        assert_eq!(encoded("scans/page 1.png"), "scans/page 1.png");
        assert_eq!(encoded("a\"b%c"), "a%22b%25c");
        assert_eq!(encoded("\u{e9}t\u{e9}.png"), "%C3%A9t%C3%A9.png");
        assert_eq!(encoded("tab\there"), "tab%09here");
    }

    /// The clipped box is not rounded, holds no signed zero, and a box that is
    /// not a number is the page's corner.
    #[test]
    fn a_clipped_box_is_not_rounded() {
        assert_eq!(
            clipped_box(&upright(1.25, -3.0, 120.5, 7.125), 100, 50),
            (1.25, 0.0, 100.0, 7.125)
        );
        let (left, top, _, _) = clipped_box(&upright(-0.0, -0.0, 1.0, 1.0), 10, 10);
        assert!(left.is_sign_positive() && top.is_sign_positive());
        let lost = upright(f64::NAN, f64::NAN, f64::NAN, f64::NAN);
        assert_eq!(clipped_box(&lost, 10, 10), (0.0, 0.0, 0.0, 0.0));
    }

    /// The model the two XML formats' tests write: a block of two paragraphs,
    /// the first with a line of no words, a right-to-left line, a word with a
    /// confidence and one holding markup, and a block of one paragraph whose
    /// line is turned forty-five degrees.
    fn xml_model() -> WordBoxes {
        let word = |text: &str, quad: Quad, confidence: Option<f32>| WordBox {
            text: text.to_string(),
            quad,
            confidence,
        };
        let line = |quad: Quad, direction: LineDirection, words: Vec<WordBox>| WordLine {
            quad,
            direction,
            words,
        };
        let ltr = LineDirection::LeftToRight;
        let turned = Quad {
            ul: (0.0, 20.0),
            ur: (20.0, 0.0),
            ll: (5.0, 25.0),
            lr: (25.0, 5.0),
        };
        WordBoxes {
            pages: vec![WordPage {
                index: 0,
                width: 100,
                height: 50,
                resolution: 72.0,
                image: None,
                blocks: vec![
                    WordBlock {
                        quad: upright(10.0, 5.0, 90.0, 45.0),
                        paragraphs: vec![
                            WordParagraph {
                                quad: upright(10.0, 5.0, 90.0, 20.0),
                                lines: vec![
                                    line(
                                        upright(10.0, 5.0, 60.0, 15.0),
                                        ltr,
                                        vec![
                                            word("Hi", upright(10.0, 5.0, 20.0, 15.0), Some(96.5)),
                                            word("&<", upright(25.0, 5.0, 40.0, 15.0), None),
                                        ],
                                    ),
                                    line(upright(10.0, 16.0, 20.0, 20.0), ltr, Vec::new()),
                                ],
                            },
                            WordParagraph {
                                quad: upright(10.0, 25.0, 90.0, 45.0),
                                lines: vec![line(
                                    upright(50.0, 25.0, 90.0, 35.0),
                                    LineDirection::RightToLeft,
                                    vec![word(
                                        "\u{5E9}\u{5DC}\u{5D5}\u{5DD}",
                                        upright(50.0, 25.0, 90.0, 35.0),
                                        None,
                                    )],
                                )],
                            },
                        ],
                    },
                    WordBlock {
                        quad: upright(0.0, 0.0, 30.0, 30.0),
                        paragraphs: vec![WordParagraph {
                            quad: upright(0.0, 0.0, 30.0, 30.0),
                            lines: vec![line(turned, ltr, vec![word("up", turned, None)])],
                        }],
                    },
                ],
            }],
            ..WordBoxes::default()
        }
    }

    /// ALTO is the mapping, to the byte: a block of two paragraphs a
    /// `ComposedBlock` of two `TextBlock`s, one of one paragraph that
    /// `TextBlock` alone, a line of no words not written, a word's confidence
    /// over 100, a right-to-left line's direction, and a turned line and its
    /// word each with its polygon.
    #[test]
    fn alto_writes_the_mapping() {
        let expected = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<alto xmlns=\"http://www.loc.gov/standards/alto/ns-v4#\" \
xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" \
xsi:schemaLocation=\"http://www.loc.gov/standards/alto/ns-v4# \
https://www.loc.gov/standards/alto/v4/alto-4-4.xsd\" SCHEMAVERSION=\"4.4\">\n\
<Description>\n<MeasurementUnit>pixel</MeasurementUnit>\n</Description>\n<Layout>\n\
<Page ID=\"page_1\" PHYSICAL_IMG_NR=\"1\" WIDTH=\"100\" HEIGHT=\"50\">\n\
<PrintSpace HPOS=\"0\" VPOS=\"0\" WIDTH=\"100\" HEIGHT=\"50\">\n\
<ComposedBlock ID=\"block_1_1\" HPOS=\"10\" VPOS=\"5\" WIDTH=\"80\" HEIGHT=\"40\">\n\
<TextBlock ID=\"par_1_1_1\" HPOS=\"10\" VPOS=\"5\" WIDTH=\"80\" HEIGHT=\"15\">\n\
<TextLine ID=\"line_1_1_1_1\" HPOS=\"10\" VPOS=\"5\" WIDTH=\"50\" HEIGHT=\"10\">\
<String ID=\"word_1_1_1_1_1\" CONTENT=\"Hi\" HPOS=\"10\" VPOS=\"5\" WIDTH=\"10\" HEIGHT=\"10\" \
WC=\"0.9650\"/><SP/><String ID=\"word_1_1_1_1_2\" CONTENT=\"&amp;&lt;\" HPOS=\"25\" VPOS=\"5\" \
WIDTH=\"15\" HEIGHT=\"10\"/></TextLine>\n\
</TextBlock>\n\
<TextBlock ID=\"par_1_1_2\" HPOS=\"10\" VPOS=\"25\" WIDTH=\"80\" HEIGHT=\"20\">\n\
<TextLine ID=\"line_1_1_2_1\" HPOS=\"50\" VPOS=\"25\" WIDTH=\"40\" HEIGHT=\"10\" \
BASEDIRECTION=\"rtl\"><String ID=\"word_1_1_2_1_1\" CONTENT=\"\u{5E9}\u{5DC}\u{5D5}\u{5DD}\" \
HPOS=\"50\" VPOS=\"25\" WIDTH=\"40\" HEIGHT=\"10\"/></TextLine>\n\
</TextBlock>\n\
</ComposedBlock>\n\
<TextBlock ID=\"par_1_2_1\" HPOS=\"0\" VPOS=\"0\" WIDTH=\"30\" HEIGHT=\"30\">\n\
<TextLine ID=\"line_1_2_1_1\" HPOS=\"0\" VPOS=\"0\" WIDTH=\"25\" HEIGHT=\"25\">\
<Shape><Polygon POINTS=\"0,20 20,0 25,5 5,25\"/></Shape>\
<String ID=\"word_1_2_1_1_1\" CONTENT=\"up\" HPOS=\"0\" VPOS=\"0\" WIDTH=\"25\" HEIGHT=\"25\">\
<Shape><Polygon POINTS=\"0,20 20,0 25,5 5,25\"/></Shape></String></TextLine>\n\
</TextBlock>\n\
</PrintSpace>\n</Page>\n</Layout>\n</alto>\n";
        assert_eq!(xml_model().alto().as_deref(), Some(expected));
        assert_eq!(
            WordBoxes::default().alto(),
            None,
            "ALTO holds a page at least"
        );
    }

    /// PAGE XML is the mapping, to the byte: one document a page, its
    /// metadata's two dates the epoch where the model states none, the
    /// regions nested as ALTO's blocks are, every box its polygon, a line of
    /// no words written with its empty text, and each line's text its words'.
    #[test]
    fn page_xml_writes_the_mapping() {
        let expected = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<PcGts xmlns=\"http://schema.primaresearch.org/PAGE/gts/pagecontent/2019-07-15\" \
xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" \
xsi:schemaLocation=\"http://schema.primaresearch.org/PAGE/gts/pagecontent/2019-07-15 \
https://www.primaresearch.org/schema/PAGE/gts/pagecontent/2019-07-15/pagecontent.xsd\">\n\
<Metadata>\n<Creator>tinker-pdf word-boxes/1</Creator>\n\
<Created>1970-01-01T00:00:00Z</Created>\n<LastChange>1970-01-01T00:00:00Z</LastChange>\n\
</Metadata>\n\
<Page imageFilename=\"\" imageWidth=\"100\" imageHeight=\"50\" imageXResolution=\"72\" \
imageYResolution=\"72\" imageResolutionUnit=\"PPI\">\n\
<TextRegion id=\"block_1_1\"><Coords points=\"10,5 90,5 90,45 10,45\"/>\n\
<TextRegion id=\"par_1_1_1\"><Coords points=\"10,5 90,5 90,20 10,20\"/>\n\
<TextLine id=\"line_1_1_1_1\"><Coords points=\"10,5 60,5 60,15 10,15\"/>\
<Word id=\"word_1_1_1_1_1\"><Coords points=\"10,5 20,5 20,15 10,15\"/>\
<TextEquiv conf=\"0.9650\"><Unicode>Hi</Unicode></TextEquiv></Word>\
<Word id=\"word_1_1_1_1_2\"><Coords points=\"25,5 40,5 40,15 25,15\"/>\
<TextEquiv><Unicode>&amp;&lt;</Unicode></TextEquiv></Word>\
<TextEquiv><Unicode>Hi &amp;&lt;</Unicode></TextEquiv></TextLine>\n\
<TextLine id=\"line_1_1_1_2\"><Coords points=\"10,16 20,16 20,20 10,20\"/>\
<TextEquiv><Unicode></Unicode></TextEquiv></TextLine>\n\
</TextRegion>\n\
<TextRegion id=\"par_1_1_2\"><Coords points=\"10,25 90,25 90,45 10,45\"/>\n\
<TextLine id=\"line_1_1_2_1\" readingDirection=\"right-to-left\">\
<Coords points=\"50,25 90,25 90,35 50,35\"/>\
<Word id=\"word_1_1_2_1_1\"><Coords points=\"50,25 90,25 90,35 50,35\"/>\
<TextEquiv><Unicode>\u{5E9}\u{5DC}\u{5D5}\u{5DD}</Unicode></TextEquiv></Word>\
<TextEquiv><Unicode>\u{5E9}\u{5DC}\u{5D5}\u{5DD}</Unicode></TextEquiv></TextLine>\n\
</TextRegion>\n\
</TextRegion>\n\
<TextRegion id=\"par_1_2_1\"><Coords points=\"0,0 30,0 30,30 0,30\"/>\n\
<TextLine id=\"line_1_2_1_1\"><Coords points=\"0,20 20,0 25,5 5,25\"/>\
<Word id=\"word_1_2_1_1_1\"><Coords points=\"0,20 20,0 25,5 5,25\"/>\
<TextEquiv><Unicode>up</Unicode></TextEquiv></Word>\
<TextEquiv><Unicode>up</Unicode></TextEquiv></TextLine>\n\
</TextRegion>\n\
</Page>\n</PcGts>\n";
        assert_eq!(xml_model().page_xml(), [expected]);
        assert!(WordBoxes::default().page_xml().is_empty());
    }

    /// The two dates: each stands for the other, one that is no `dateTime` is
    /// none, and with neither both are the epoch.
    #[test]
    fn page_xml_dates_stand_for_each_other() {
        let dates = |created: Option<&str>, modified: Option<&str>| {
            let boxes = WordBoxes {
                created: created.map(str::to_string),
                modified: modified.map(str::to_string),
                ..xml_model()
            };
            let written = boxes.page_xml().remove(0);
            let read = |tag: &str| {
                let open = format!("<{tag}>");
                let start = written.find(&open).expect("the tag") + open.len();
                let end = written[start..].find('<').expect("its end") + start;
                written[start..end].to_string()
            };
            (read("Created"), read("LastChange"))
        };
        let day = "2026-01-02T03:04:05Z";
        let other = "2026-02-03T04:05:06+05:30";
        assert_eq!(dates(Some(day), Some(other)), (day.into(), other.into()));
        assert_eq!(dates(Some(day), None), (day.into(), day.into()));
        assert_eq!(dates(None, Some(other)), (other.into(), other.into()));
        assert_eq!(
            dates(Some("yesterday"), Some(other)),
            (other.into(), other.into())
        );
        assert_eq!(dates(None, None), (NO_DATE.into(), NO_DATE.into()));
    }

    /// A `dateTime` is XML Schema 1.0's: its fields in their ranges, a day its
    /// month has, `24:00:00` alone past 23, and a zone to fourteen hours.
    #[test]
    fn a_date_time_is_xml_schemas() {
        for good in [
            "2026-01-02T03:04:05",
            "2026-01-02T03:04:05Z",
            "2026-01-02T03:04:05.125+14:00",
            "2024-02-29T00:00:00-08:00",
            "2000-02-29T24:00:00",
            "-0044-03-15T12:00:00Z",
            "12026-12-31T23:59:59.5",
        ] {
            assert!(is_date_time(good), "{good}");
        }
        for bad in [
            "",
            "2026-01-02",
            "2026-1-02T03:04:05",
            "0000-01-01T00:00:00",
            "02026-01-01T00:00:00",
            "2023-02-29T00:00:00",
            "1900-02-29T00:00:00",
            "2026-13-01T00:00:00",
            "2026-04-31T00:00:00",
            "2026-01-02T24:00:01",
            "2026-01-02T03:60:00",
            "2026-01-02T03:04:60",
            "2026-01-02T03:04:05.",
            "2026-01-02T03:04:05+14:01",
            "2026-01-02T03:04:05+5:30",
            "2026-01-02T03:04:05Zjunk",
            "2026-+1-02T03:04:05",
        ] {
            assert!(!is_date_time(bad), "{bad}");
        }
    }

    /// A polygon's corners are rounded to the nearest whole number and
    /// clamped into the page, upper-left first and around.
    #[test]
    fn a_polygon_is_rounded_and_clamped_into_the_page() {
        let mut out = String::new();
        let quad = Quad {
            ul: (-3.0, 4.4),
            ur: (12.5, 4.6),
            ll: (f64::NAN, 30.0),
            lr: (25.0, 9.49),
        };
        polygon(&mut out, &quad, 20, 10);
        assert_eq!(out, "0,4 13,5 20,9 0,10");
    }
}
