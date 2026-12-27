//! The text-extraction device.
//!
//! Glyphs arrive from the interpreter with a transform each; this assembles
//! them into characters, lines and blocks, and reports the quads selection and
//! search need. It implements [`Device`] and touches no rasterizer, which is
//! the whole reason text parity can be reached before pixels exist.
//!
//! One naming decision worth stating: **writing mode and directionality are
//! separate fields**. Tinker's current DTO carries a single `rtl` flag that is
//! actually `wmode != Horizontal` — vertical Japanese and right-to-left Arabic
//! are not the same property, and conflating them makes both wrong. The
//! engine reports them apart and lets the caller map as it needs.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::device::{Device, Glyph, GlyphQueries, MarkedProps, OutlineMatch, PathSegment};
use crate::plain::{PlainText, PlainTextOptions};
use crate::state::{GraphicsState, Matrix, TextRenderMode};
use crate::text_objects::TextObjects;
use crate::words::{reads_right_to_left, word_break, WordBreak};

/// Four corners, in device space (9.4.4).
///
/// ```
/// use tinker_pdf_content::Quad;
///
/// // A square that stands on one of its corners, as a word of a turned line may.
/// let turned = Quad { ul: (0.0, 1.0), ur: (1.0, 2.0), ll: (1.0, 0.0), lr: (2.0, 1.0) };
/// assert!(turned.is_finite());
/// // The rectangle round it: its left, its bottom, its right and its top.
/// assert_eq!(turned.bounds(), (0.0, 0.0, 2.0, 2.0));
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quad {
    /// Upper-left.
    pub ul: (f64, f64),
    /// Upper-right.
    pub ur: (f64, f64),
    /// Lower-left.
    pub ll: (f64, f64),
    /// Lower-right.
    pub lr: (f64, f64),
}

impl Quad {
    /// The enclosing axis-aligned rectangle, as `(x0, y0, x1, y1)`.
    ///
    /// The helper the engine this replaces never had: its `Quad` exposed four
    /// points and left every caller to write this, correctly or otherwise.
    #[must_use]
    pub fn bounds(&self) -> (f64, f64, f64, f64) {
        let xs = [self.ul.0, self.ur.0, self.ll.0, self.lr.0];
        let ys = [self.ul.1, self.ur.1, self.ll.1, self.lr.1];
        (
            xs.iter().copied().fold(f64::INFINITY, f64::min),
            ys.iter().copied().fold(f64::INFINITY, f64::min),
            xs.iter().copied().fold(f64::NEG_INFINITY, f64::max),
            ys.iter().copied().fold(f64::NEG_INFINITY, f64::max),
        )
    }

    /// Whether every corner is finite.
    #[must_use]
    pub fn is_finite(&self) -> bool {
        [self.ul, self.ur, self.ll, self.lr]
            .iter()
            .all(|(x, y)| x.is_finite() && y.is_finite())
    }
}

/// How a character was drawn and what it reads as, a bit a flag
/// (`docs/design/structured-text.md`, "The `TextChar` and `TextBlock`
/// fields"). Each flag is an inference from ink, defined there with its
/// evidence and its threshold, and a consumer may ignore any of them: the
/// text it decorates is the same either way.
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
/// # let content = b"BT /F1 10 Tf 2 Tr 0.4 w 20 700 Td (Paid) Tj ET";
/// # interpret(content, Matrix::IDENTITY, &mut device, &Fonts);
/// # let text: TextPage = device.finish();
/// use tinker_pdf_content::CharFlags;
///
/// // "Paid", filled and stroked in one colour: bold as it is drawn, and not by its font.
/// let flags = text.lines()[0].chars[0].flags;
/// assert!(flags.contains(CharFlags::FILLED.union(CharFlags::STROKED)));
/// assert!(flags.contains(CharFlags::SYNTHETIC_BOLD) && !flags.contains(CharFlags::BOLD));
/// // As one number and back, for whoever keeps them elsewhere.
/// assert_eq!(CharFlags::from_bits(flags.bits()), flags);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct CharFlags(u16);

impl CharFlags {
    /// Painted by filling its glyph: shown in render mode 0, 2, 4 or 6 (9.3.6,
    /// Table 106), or a Type 3 glyph, whose procedure paints it (9.6.5).
    pub const FILLED: CharFlags = CharFlags(1);
    /// Painted by stroking its glyph's outline: render mode 1, 2, 5 or 6.
    pub const STROKED: CharFlags = CharFlags(1 << 1);
    /// Shown in a font that states a bold weight ([`Glyph::bold`]).
    pub const BOLD: CharFlags = CharFlags(1 << 2);
    /// Emboldened by how it is drawn: filled and stroked in the fill's colour
    /// with a stroke at least [`SYNTHETIC_BOLD_STROKE`] of an em wide, or
    /// drawn again a hair to one side.
    pub const SYNTHETIC_BOLD: CharFlags = CharFlags(1 << 3);
    /// Outside the clip in force as its glyph was shown, by the rectangle
    /// rule ([`inside`]).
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
    /// # let content = b"q 18 690 24 30 re W n BT /F1 10 Tf 20 700 Td (Paid in full) Tj ET Q";
    /// # interpret(content, Matrix::IDENTITY, &mut device, &Fonts);
    /// # let text: TextPage = device.finish();
    /// use tinker_pdf_content::CharFlags;
    ///
    /// // "Paid in full", of which a clip leaves the first word to be seen.
    /// let line = text.lines()[0];
    /// let seen = line.chars.iter().filter(|c| !c.flags.contains(CharFlags::CLIPPED));
    /// assert_eq!(seen.map(|c| c.text.as_str()).collect::<String>(), "Paid");
    /// ```
    pub const CLIPPED: CharFlags = CharFlags(1 << 4);
    /// Shown under a clip that is no rectangle, which this reading does not
    /// intersect: whether it shows is not known, and it is never
    /// [`CharFlags::CLIPPED`].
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
    /// # let content = b"q 0 690 m 90 690 l 0 760 l h W n BT /F1 10 Tf 20 700 Td (Paid) Tj ET Q";
    /// # interpret(content, Matrix::IDENTITY, &mut device, &Fonts);
    /// # let text: TextPage = device.finish();
    /// use tinker_pdf_content::CharFlags;
    ///
    /// // "Paid", under a clip that is a triangle.
    /// let flags = text.lines()[0].chars[0].flags;
    /// assert!(flags.contains(CharFlags::CLIP_UNKNOWN));
    /// assert!(!flags.contains(CharFlags::CLIPPED));
    /// ```
    pub const CLIP_UNKNOWN: CharFlags = CharFlags(1 << 5);
    /// Under a rule drawn in the band below its run's baseline.
    pub const UNDERLINE: CharFlags = CharFlags(1 << 6);
    /// Under a rule drawn through the middle of its run.
    pub const STRIKE_OUT: CharFlags = CharFlags(1 << 7);

    /// The flags as one number, a bit a flag: [`CharFlags::FILLED`] is 1, and
    /// each after it twice the one before.
    #[must_use]
    pub fn bits(self) -> u16 {
        self.0
    }

    /// The flags a number that [`CharFlags::bits`] gave has. A bit that is no
    /// flag's says nothing.
    #[must_use]
    pub fn from_bits(bits: u16) -> CharFlags {
        CharFlags(bits)
    }

    /// Whether every flag of `other` is set here.
    #[must_use]
    pub fn contains(self, other: CharFlags) -> bool {
        self.0 & other.0 == other.0
    }

    /// Sets every flag of `other`.
    ///
    /// ```
    /// use tinker_pdf_content::CharFlags;
    ///
    /// // What is said of a filled character once a rule is found under it.
    /// let mut flags = CharFlags::FILLED;
    /// flags.insert(CharFlags::UNDERLINE);
    /// assert!(flags.contains(CharFlags::UNDERLINE));
    /// assert!(!flags.contains(CharFlags::STRIKE_OUT));
    /// ```
    pub fn insert(&mut self, other: CharFlags) {
        self.0 |= other.0;
    }

    /// The flags of both.
    #[must_use]
    pub fn union(self, other: CharFlags) -> CharFlags {
        CharFlags(self.0 | other.0)
    }
}

/// The narrowest stroke, in ems of a character's size, that emboldens a glyph
/// filled and stroked in the fill's colour (`docs/design/structured-text.md`,
/// "Synthetic bold from a stroke"): a text face's regular stems are about
/// 0.08 to 0.09 em and its bold's about 0.14, so this takes a regular face a
/// quarter of the way to its bold, which a reader sees as heavier.
pub const SYNTHETIC_BOLD_STROKE: f64 = 0.015;

/// The flags a glyph's painting gives it (`docs/design/structured-text.md`,
/// "Filled and stroked" and "Synthetic bold from a stroke"): filled and
/// stroked as its render mode says, a Type 3 glyph (`type3`) filled and never
/// stroked; synthetic bold where it is both, in one colour, with a stroke — the
/// line width carried into device space by the CTM — at least
/// [`SYNTHETIC_BOLD_STROKE`] of `size`, its size in device space; and bold
/// where its font says so.
fn painted(glyph: &Glyph, state: &GraphicsState, size: f64, type3: bool) -> CharFlags {
    let mut flags = CharFlags::default();
    let mode = state.text.render_mode;
    let (fills, strokes) = if type3 {
        (true, false)
    } else {
        (mode.fills(), mode.strokes())
    };
    if fills {
        flags.insert(CharFlags::FILLED);
    }
    if strokes {
        flags.insert(CharFlags::STROKED);
    }
    let width = state.line_width.abs() * state.ctm.expansion();
    if fills
        && strokes
        && state.fill_color == state.stroke_color
        && width.is_finite()
        && width > 0.0
        && width >= SYNTHETIC_BOLD_STROKE * size
    {
        flags.insert(CharFlags::SYNTHETIC_BOLD);
    }
    if glyph.bold {
        flags.insert(CharFlags::BOLD);
    }
    flags
}

/// One extracted character.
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
/// # let content = b"BT /F1 10 Tf 20 700 Td (Paid) Tj ET";
/// # interpret(content, Matrix::IDENTITY, &mut device, &Fonts);
/// # let text: TextPage = device.finish();
/// use tinker_pdf_content::TextChar;
///
/// // The last letter of "Paid", in a size of ten points from twenty points in.
/// let letter: &TextChar = &text.blocks()[0].lines[0].chars[3];
/// assert_eq!((letter.text.as_str(), letter.size), ("d", 10.0));
/// // Where its glyph begins on the baseline, and the box round it.
/// assert_eq!(letter.origin, (35.0, 700.0));
/// assert_eq!(letter.quad.bounds(), (35.0, 698.0, 40.0, 708.0));
/// ```
#[derive(Clone, Debug)]
pub struct TextChar {
    /// The text it stands for; more than one character for a ligature. Empty
    /// for a glyph whose code maps to no text, in an `/ActualText` span none
    /// of whose glyphs reads, or that states nothing ([`TextChar::stated`]):
    /// the span's text is what stands there (14.9.4), on such glyphs' boxes.
    pub text: String,
    /// Where it sits.
    pub quad: Quad,
    /// The font size in device units.
    pub size: f64,
    /// The origin of the glyph, which is where the next one starts from.
    pub origin: (f64, f64),
    /// The innermost `/MCID` in scope when it was shown (14.7.4.2).
    ///
    /// **Innermost, not outermost.** Marked content nests, and 14.7.4.2 makes
    /// the enclosing sequence the one that owns the content: a `/Span` with
    /// its own `/MCID` inside a `/P` with another belongs to the span, and
    /// reporting the paragraph instead puts the span's words in the wrong
    /// place in reading order while leaving the page's text unchanged — a
    /// reordering that looks like a layout opinion rather than a bug.
    ///
    /// `None` outside every marked sequence, and also inside one whose
    /// property list carried no `/MCID` — an `/Artifact` scope, a bare `BMC`,
    /// a `/Span` that only sets `/Lang`. Those characters are not orphans;
    /// they are content no structure element ever claimed, and
    /// `Page::structured_text` counts the two apart.
    pub mcid: Option<u32>,
    /// Which content stream the sequence carrying [`TextChar::mcid`] was
    /// opened in: a form XObject's packed indirect reference, or `0` for the
    /// page's own stream.
    ///
    /// 14.7.4.2 numbers marked-content sequences within a content stream, so
    /// this is half of the identifier and not decoration: a page invoking two
    /// forms that each write `/MCID 0` has two sequences numbered 0, and a
    /// structure join keyed on the number alone gives every element both.
    ///
    /// Taken from the enclosing `BDC` rather than from where the glyph was
    /// drawn, which is the same distinction [`TextChar::mcid`] draws: a `BDC`
    /// in the page's stream whose scope encloses a `Do` owns the form's
    /// glyphs, and the sequence still resides in the page's stream.
    ///
    /// `0` whenever [`TextChar::mcid`] is `None`, where it means nothing.
    pub stream: u64,
    /// The name of the font it was shown in — `/BaseFont` as the dictionary
    /// writes it, subset tag included, since two subsets of one face are two
    /// fonts to a file — or `None` where the font has no name this build could
    /// read. See [`Glyph::font_name`] for why it travels with the character.
    pub font: Option<std::sync::Arc<str>>,
    /// The outermost `/ActualText` span open when it was shown (14.9.4): an
    /// index into [`TextPage::stated`], or `None` outside every span.
    ///
    /// **Outermost, not innermost**, the other way round from
    /// [`TextChar::mcid`]: a span's text replaces everything it encloses,
    /// the spans inside it too. A span is recorded whether its property list
    /// carries an `/MCID` or not, and the facade's `Page::text` puts its text
    /// where its glyphs stand.
    pub stated: Option<u32>,
    /// Whether an `/Artifact` scope (14.8.2.2) drew it: only ever `true` on a
    /// page read by [`TextDevice::keeping_artifacts`], since every other
    /// reading drops what such a scope draws.
    pub artifact: bool,
    /// Which glyph drew it: the glyph's place among every glyph the content
    /// showed [`TextDevice`] on the page, in the content stream's order,
    /// counted from 0 — the ones it dropped among them, so a place says
    /// where in the stream the glyph was — or `None` for a character no
    /// glyph draws, an `/ActualText`'s character placed on its span's box.
    ///
    /// The key a box option's boxes are put in by ([`HeldBoxes`]), once
    /// ruling 14 has read the page with the em box.
    pub glyph: Option<u32>,
    /// Whether no glyph drew it: a space [`ExtractionOptions::insert_spaces`]
    /// inserted where the pen moved on past a word's width with no white
    /// space drawn. `false` on every character a glyph draws.
    pub inserted: bool,
    /// Which text-showing operator drew it: its glyph's [`Glyph::show`], the
    /// operator's place among the `Tj`, `TJ`, `'` and `"` the page ran,
    /// counted from 0 — shared by the pieces of a split ligature — or `None`
    /// for a character no operator drew, an inserted space or an
    /// `/ActualText`'s character placed on its span's box. What a writer's
    /// unmerged spans are cut by ([`crate::serialize::WriterOptions`]).
    pub show: Option<u32>,
    /// How its glyph was drawn and what it reads as
    /// (`docs/design/structured-text.md`): [`CharFlags::FILLED`] and
    /// [`CharFlags::STROKED`] from the render mode its glyph was shown in,
    /// [`CharFlags::SYNTHETIC_BOLD`] where the stroke thickens the fill, and
    /// [`CharFlags::BOLD`] where its font states a bold weight, and
    /// [`CharFlags::CLIPPED`] or [`CharFlags::CLIP_UNKNOWN`] as the clip in
    /// force when it was shown reads its em box ([`Clip::flag`]). A character
    /// no glyph draws is painted by none: an inserted space carries its
    /// font's [`CharFlags::BOLD`] and its own box's clip flag, and an
    /// `/ActualText`'s character its span's first glyph's flags.
    pub flags: CharFlags,
    /// The natural language it is in (14.9.2), the tag as the file writes it
    /// (`docs/design/structured-text.md`, "Language"): the `/Lang` of the
    /// innermost marked-content sequence around its glyph that states one,
    /// whether or not that sequence carries an `/MCID`, as [`TextDevice`]
    /// reads it; where none does, the facade's reading of the structure
    /// element that claims its sequence, and then the document's. An empty
    /// tag is a statement — the language unknown — and stops the search.
    /// `None` where nothing states one.
    pub lang: Option<Arc<str>>,
}

/// Which way a line runs.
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
/// #     fn is_vertical(&self, _: &[u8]) -> bool { true }
/// # }
/// # let mut device = TextDevice::new();
/// # let content = b"BT /F1 10 Tf 20 700 Td (ab) Tj ET";
/// # interpret(content, Matrix::IDENTITY, &mut device, &Fonts);
/// # let text: TextPage = device.finish();
/// use tinker_pdf_content::WritingMode;
///
/// // Two characters of a font that writes down the page.
/// let line = text.lines()[0];
/// assert_eq!(line.wmode, WritingMode::Vertical);
/// let [above, below] = &line.chars[..] else { panic!("two characters") };
/// assert!(below.origin.1 < above.origin.1);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WritingMode {
    /// Horizontal, the default (9.7.4.3 wmode 0).
    #[default]
    Horizontal,
    /// Vertical (wmode 1).
    Vertical,
}

/// One line of text.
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
/// # let content = b"BT /F1 10 Tf 20 700 Td (Paid on 9 March) Tj ET";
/// # interpret(content, Matrix::IDENTITY, &mut device, &Fonts);
/// # let text: TextPage = device.finish();
/// let line = text.lines()[0];
/// assert_eq!((line.text.as_str(), line.size), ("Paid on 9 March", 10.0));
/// // The box over its first four characters, and none that runs past its end.
/// let paid = line.span_quad(0, 3).ok_or("it has four")?;
/// assert_eq!(paid.bounds(), (20.0, 698.0, 40.0, 708.0));
/// assert!(line.span_quad(0, 99).is_none());
/// # Ok::<(), &str>(())
/// ```
#[derive(Clone, Debug)]
pub struct TextLine {
    /// The characters, in the order [`TextDevice`] collected them — the order
    /// the content stream showed them.
    ///
    /// The facade's `Page::text` puts a line holding a right-to-left
    /// character into **logical** order before a caller sees it (ruling 14,
    /// `docs/rulings.md`), so for a page read through it this is reading
    /// order; `Page::text_with` keeps the stream's.
    pub chars: Vec<TextChar>,
    /// The whole line's text.
    pub text: String,
    /// The line's bounding quad.
    pub quad: Quad,
    /// The font's writing mode.
    pub wmode: WritingMode,
    /// Whether the line's characters are predominantly right-to-left.
    ///
    /// Determined from the characters themselves, not from the writing mode:
    /// they are different properties and a vertical Japanese line is not
    /// right-to-left.
    ///
    /// [`TextDevice`] counts letters in the right-to-left scripts' blocks —
    /// Hebrew to Arabic Extended-A, the presentation forms and the
    /// supplementary planes' right-to-left ranges (`rtl_char`) — against
    /// alphabetic ones. The facade's `Page::text` replaces that
    /// count, for a line holding a right-to-left character, with the paragraph
    /// direction it read the line in (ruling 14), which comes from every
    /// character's `Bidi_Class` and from which end of the line its strong
    /// characters sit at.
    pub rtl: bool,
    /// The largest font size on the line, which is what the eye reads it as.
    pub size: f64,
}

/// One block of lines.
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
/// # let content = b"BT /F1 10 Tf 20 700 Td (Paid) Tj 0 -12 Td (on 9 March) Tj 0 -60 Td (by Ada) Tj ET";
/// # interpret(content, Matrix::IDENTITY, &mut device, &Fonts);
/// # let text: TextPage = device.finish();
/// use tinker_pdf_content::{Alignment, TextBlock};
///
/// // Two lines close together, and a third far below them.
/// let [paid, by]: &[TextBlock] = text.blocks() else { panic!("two blocks") };
/// assert_eq!((paid.lines.len(), by.lines.len()), (2, 1));
/// assert_eq!(paid.align, Some(Alignment::Left));
/// assert_eq!(by.quad.bounds(), (20.0, 626.0, 50.0, 636.0));
/// ```
#[derive(Clone, Debug)]
pub struct TextBlock {
    /// The lines, in reading order.
    pub lines: Vec<TextLine>,
    /// The block's bounding quad.
    pub quad: Quad,
    /// How its lines are set along its baseline, as their edges show
    /// ([`block_alignment`]): `None` where they show no one setting, and for
    /// a block of one row, which is flush with itself every way.
    pub align: Option<Alignment>,
}

/// How a block's lines are set along its baseline
/// (`docs/design/structured-text.md`, "Block alignment"), named as CSS Text's
/// `text-align` names them.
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
/// # let content = b"BT /F1 10 Tf 45 700 Td (Paid) Tj -15 -12 Td (on 9 March) Tj ET";
/// # interpret(content, Matrix::IDENTITY, &mut device, &Fonts);
/// # let text: TextPage = device.finish();
/// use tinker_pdf_content::Alignment;
///
/// // A short line over the middle of a long one.
/// let block = &text.blocks()[0];
/// assert_eq!(block.lines.len(), 2);
/// assert_eq!(block.align, Some(Alignment::Center));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Alignment {
    /// Every row starts at the block's left edge.
    Left,
    /// Every row ends at the block's right edge.
    Right,
    /// Every row's middle is the block's.
    Center,
    /// Every row but the last reaches both edges, and the last starts where
    /// the block's rows are read from.
    Justify,
}

/// How far, in ems of a row's own size, a row's edge or middle may stand from
/// the block's and still be flush with it: under the smallest word space a
/// justified line stretches to, and over the side bearings and kerning that
/// move a line's first or last glyph.
pub const FLUSH_EMS: f64 = 0.25;

/// One row of a block ([`block_alignment`]): the lines whose first origins
/// lie within half the larger size of each other across the baseline.
struct Row {
    /// Its first line's first origin, across the baseline.
    across: f64,
    /// The largest size among its lines.
    size: f64,
    /// Where its lines start and end along the baseline, together.
    start: f64,
    end: f64,
    /// How many of its lines there are, and how many read right to left.
    lines: usize,
    rtl: usize,
}

/// How `block`'s lines are set along its baseline
/// (`docs/design/structured-text.md`, "Block alignment"), read from geometry
/// alone, on the em boxes every decision reads, along the first line's
/// direction, so a block turned a quarter turn is measured along its turned
/// baseline, `left` the end the baseline runs from.
///
/// The lines are grouped into rows — a line whose first origin lies within
/// half the larger of its and a row's size across the baseline from the
/// row's is in it, so a line the stream drew in two pieces is one row however
/// they were drawn — and each row's extent is its lines' together. The
/// block's left edge `L` is its rows' smallest start and its right edge `R`
/// their largest end. A row is flush left within [`FLUSH_EMS`] of its own
/// size of `L`, flush right likewise of `R`, and centred where its middle is
/// within that of `(L + R) / 2`. Read in order, the first that holds decides:
/// [`Alignment::Justify`] where there are two rows or more, every row but the
/// last is flush at both edges and the last is flush at its reading start —
/// left, or right where most rows read right to left ([`TextLine::rtl`]);
/// [`Alignment::Left`], [`Alignment::Right`] and [`Alignment::Center`] where
/// every row is flush left, flush right or centred; otherwise none. A block of
/// one row, and one of vertical lines, whose baseline the rule does not read,
/// has none.
#[must_use]
pub fn block_alignment(block: &TextBlock) -> Option<Alignment> {
    let first = block.lines.first()?;
    if first.wmode != WritingMode::Horizontal {
        return None;
    }
    let glyph = first.chars.first()?;
    let frame = Frame::of(
        WritingMode::Horizontal,
        (
            glyph.quad.lr.0 - glyph.quad.ll.0,
            glyph.quad.lr.1 - glyph.quad.ll.1,
        ),
    );
    let mut rows: Vec<Row> = Vec::new();
    for line in &block.lines {
        let Some(origin) = line.chars.first().map(|c| c.origin) else {
            continue;
        };
        let across = frame.across(origin);
        let (start, end) = line
            .chars
            .iter()
            .flat_map(|c| [c.quad.ll, c.quad.lr, c.quad.ul, c.quad.ur])
            .map(|corner| frame.along(corner))
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), at| {
                (lo.min(at), hi.max(at))
            });
        if !(across.is_finite() && start.is_finite() && end.is_finite()) {
            continue;
        }
        let rtl = usize::from(line.rtl);
        match rows
            .iter_mut()
            .find(|row| (row.across - across).abs() <= 0.5 * row.size.max(line.size))
        {
            Some(row) => {
                row.size = row.size.max(line.size);
                row.start = row.start.min(start);
                row.end = row.end.max(end);
                row.lines += 1;
                row.rtl += rtl;
            }
            None => rows.push(Row {
                across,
                size: line.size,
                start,
                end,
                lines: 1,
                rtl,
            }),
        }
    }
    if rows.len() < 2 {
        return None;
    }
    let left = rows
        .iter()
        .map(|row| row.start)
        .fold(f64::INFINITY, f64::min);
    let right = rows
        .iter()
        .map(|row| row.end)
        .fold(f64::NEG_INFINITY, f64::max);
    let middle = (left + right) / 2.0;
    let flush_left = |row: &Row| (row.start - left).abs() <= FLUSH_EMS * row.size;
    let flush_right = |row: &Row| (row.end - right).abs() <= FLUSH_EMS * row.size;
    let centred = |row: &Row| ((row.start + row.end) / 2.0 - middle).abs() <= FLUSH_EMS * row.size;
    let right_to_left = rows.iter().filter(|row| 2 * row.rtl > row.lines).count() * 2 > rows.len();
    let (last, body) = rows.split_last()?;
    let reading_start = if right_to_left {
        flush_right(last)
    } else {
        flush_left(last)
    };
    if reading_start && body.iter().all(|row| flush_left(row) && flush_right(row)) {
        return Some(Alignment::Justify);
    }
    if rows.iter().all(flush_left) {
        return Some(Alignment::Left);
    }
    if rows.iter().all(flush_right) {
        return Some(Alignment::Right);
    }
    if rows.iter().all(centred) {
        return Some(Alignment::Center);
    }
    None
}

/// A page's text.
///
/// Its blocks are read through [`TextPage::blocks`] and changed through
/// [`TextPage::blocks_mut`] alone, because a search keeps what it folded
/// them into ([`crate::search`]): `blocks_mut` drops every kept form before
/// it hands the blocks out, so a search after any change reads the blocks as
/// they are.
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
/// # let content = b"BT /F1 10 Tf 20 700 Td (Paid on 9 March) Tj 0 -14 Td (by Ada) Tj ET";
/// # interpret(content, Matrix::IDENTITY, &mut device, &Fonts);
/// # let text: TextPage = device.finish();
/// // `text` is that of a page that says "Paid on 9 March" and, below it, "by Ada".
/// assert_eq!(text.plain_text(), "Paid on 9 March\nby Ada\n");
/// assert_eq!(text.blocks().len(), 1);
/// assert_eq!(text.lines()[1].text, "by Ada");
/// // A box for each place it says so, whatever the case of its letters.
/// let [march] = text.search("march")[..] else { panic!("it says so once") };
/// assert_eq!(march.bounds(), (70.0, 698.0, 95.0, 708.0));
/// ```
#[derive(Clone, Debug, Default)]
pub struct TextPage {
    /// The blocks, in reading order.
    blocks: Vec<TextBlock>,
    /// The 14.9 values each marked sequence's property list carried, keyed by
    /// the pair 14.7.4.2 identifies a sequence with: the content stream the
    /// `BDC` was written in — a form XObject's packed indirect reference, or
    /// `0` for the page's own — and the `/MCID`.
    ///
    /// Keyed on the pair and not on the `/MCID` alone for the reason
    /// [`TextChar::stream`] exists: two forms on one page may each number a
    /// sequence 0, and a map keyed on the number would give whichever drew
    /// first its `/ActualText` to both.
    ///
    /// 14.9 lets `/ActualText`, `/Alt`, `/Lang` and `/E` sit on a *property
    /// list* as well as on a structure element, and a producer that writes
    /// them there writes nothing about them in the structure tree. Without
    /// this the two placements would not be equivalent, and a page whose soft
    /// hyphens are removed by an `/ActualText` on the `BDC` would extract
    /// them anyway.
    ///
    /// A `BTreeMap` because ruling 4 makes iteration order a correctness
    /// question everywhere in this engine. **First writer wins**: 14.7.4.2
    /// makes an `/MCID` unique within its content stream, so a repeat is a
    /// malformation, and letting the later one overwrite would make what a
    /// page says depend on how far down its own damage sits.
    pub mcid_props: BTreeMap<(u64, u32), MarkedProps>,
    /// Each `/ActualText` span's text (14.9.4), by the index
    /// [`TextChar::stated`] names, in the order the spans opened.
    pub stated: Vec<String>,
    /// Each glyph shown inside a span that another span encloses, by its
    /// place ([`TextChar::glyph`]), and the spans open inside the outermost
    /// when it was shown, outermost first, each an index into
    /// [`TextPage::stated`] — up to eight of them (`MAX_NESTED_SPANS`).
    ///
    /// The outermost span's text replaces what it encloses, the spans inside
    /// it too ([`TextChar::stated`]), but an inner span still says which of
    /// its glyphs stand for which of its characters: a writer that states a
    /// cluster whose glyph another letter's text claims, and then a line
    /// round it, says of that glyph that it draws the cluster. A reader that
    /// puts the outer span's text on its glyphs puts each inner span's text
    /// on that span's glyphs first, and the outer text's characters on
    /// those, so that a letter stands on the glyph that draws it.
    pub nested: BTreeMap<u32, Vec<u32>>,
    /// What extraction had to tolerate.
    ///
    /// Ruling 2 applies to text as much as to pixels: a page whose font could
    /// not be read still extracts what it can, and a caller comparing two
    /// extractions needs to know which one was guessing. Without this the
    /// difference between "this page has no text" and "this page has text this
    /// build could not decode" is invisible.
    pub warnings: Vec<TextWarning>,
    /// The page's text in each of the four folds a search reads it in, each
    /// built at the first search that asks for it and kept for every search
    /// after (`docs/design/performance.md`, P-24).
    pub(crate) forms: crate::search::Forms,
}

/// Something extraction could not do exactly.
///
/// ```
/// # use tinker_pdf_content::{interpret, FontSource, Matrix, TextDevice, TextPage};
/// # struct Fonts;
/// # impl FontSource for Fonts {
/// #     fn decode(&self, _: &[u8], codes: &[u8]) -> Vec<(u32, String, f64)> {
/// #         codes.iter().map(|&c| (c.into(), char::from(c).to_string(), 500.0))
/// #             .map(|(code, text, wide)| (code, if code < 32 { String::new() } else { text }, wide))
/// #             .collect()
/// #     }
/// #     fn vertical_metrics(&self, _: &[u8], _: u32) -> (f64, f64, f64) {
/// #         (0.0, 880.0, -1000.0)
/// #     }
/// # }
/// # let mut device = TextDevice::new();
/// # let content = b"BT /F1 10 Tf 20 700 Td (Paid\\003) Tj ET";
/// # interpret(content, Matrix::IDENTITY, &mut device, &Fonts);
/// # let text: TextPage = device.finish();
/// use tinker_pdf_content::TextWarning;
///
/// // The font says of its code 3 nothing that could be read.
/// assert_eq!(text.plain_text(), "Paid\n");
/// assert_eq!(text.warnings, [TextWarning::UnmappedCode { code: 3 }]);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextWarning {
    /// A font resource the page named could not be resolved, so its codes were
    /// decoded by their bytes rather than by its encoding.
    ///
    /// Remedy: have the program that made the document write the font again.
    /// Its text may be other than what is seen.
    UnknownFont {
        /// The resource name.
        name: String,
    },
    /// A glyph's code had no `/ToUnicode` entry and no encoding that named it,
    /// so the glyph stands for no text this build could read (9.10.2).
    ///
    /// Said once for each such code a page shows, before the glyph is
    /// dropped, so a page whose text could not all be decoded does not read
    /// as a page with less text (ruling 2).
    ///
    /// Remedy: read the characters by the look of their glyphs with
    /// `TextOptions::match_outlines`, or write the font a map with
    /// `DocumentEditor::add_to_unicode`.
    UnmappedCode {
        /// The code, as the font's encoding reads it: a simple font's byte, a
        /// composite font's CMap code.
        code: u32,
    },
    /// The document states no text for a glyph's code, and the glyph was read
    /// from its outline (`docs/design/glyph-matching.md`): as what the glyph
    /// of a known face with the same outline stands for, or, a glyph that
    /// draws nothing and moves the pen, as a space. Said once for each code
    /// and the text it is read as, under [`ExtractionOptions::match_outlines`]
    /// alone.
    ///
    /// Remedy: none is needed where the text reads as it should: it is what the
    /// glyphs look like.
    MatchedByOutline {
        /// The code, as [`TextWarning::UnmappedCode`] gives one.
        code: u32,
        /// The text the glyph is read as.
        text: String,
    },
    /// The document states no text for a glyph's code, and known glyphs that
    /// stand for different text each draw its outline, so it was read as none
    /// of them. Said once for each code, under
    /// [`ExtractionOptions::match_outlines`] alone.
    ///
    /// Remedy: say what the code stands for with
    /// `DocumentEditor::add_to_unicode`.
    OutlineAmbiguous {
        /// The code, as [`TextWarning::UnmappedCode`] gives one.
        code: u32,
    },
    /// The document states no text for a glyph's code, and the search for a
    /// known glyph with its outline met a bound before it had an answer. Said
    /// once for each code, under [`ExtractionOptions::match_outlines`] alone.
    ///
    /// Remedy: say what the code stands for with
    /// `DocumentEditor::add_to_unicode`.
    OutlineSearchCapped {
        /// The code, as [`TextWarning::UnmappedCode`] gives one.
        code: u32,
    },
}

impl TextPage {
    /// A page of `blocks`, in reading order, with the property lists, the
    /// stated texts and the warnings [`TextDevice::finish`] would give it, and
    /// no form folded yet.
    ///
    /// ```
    /// # use tinker_pdf_content::{interpret, FontSource, Matrix, TextDevice};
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
    /// # let content = b"BT /F1 10 Tf 20 700 Td (by Ada) Tj ET";
    /// # interpret(content, Matrix::IDENTITY, &mut device, &Fonts);
    /// # let first: TextPage = device.finish();
    /// # let mut device = TextDevice::new();
    /// # let content = b"BT /F1 10 Tf 20 700 Td (and Ada again) Tj ET";
    /// # interpret(content, Matrix::IDENTITY, &mut device, &Fonts);
    /// # let second: TextPage = device.finish();
    /// use std::collections::BTreeMap;
    /// use tinker_pdf_content::TextPage;
    ///
    /// // The blocks of two pages, as one.
    /// let mut blocks = first.into_blocks();
    /// blocks.extend(second.into_blocks());
    /// let mut both = TextPage::new(blocks, BTreeMap::new(), Vec::new(), Vec::new());
    /// assert_eq!(both.search("ada").len(), 2);
    /// // A search after a change reads the blocks as they are.
    /// both.blocks_mut().pop();
    /// assert_eq!(both.search("ada").len(), 1);
    /// ```
    #[must_use]
    pub fn new(
        blocks: Vec<TextBlock>,
        mcid_props: BTreeMap<(u64, u32), MarkedProps>,
        stated: Vec<String>,
        warnings: Vec<TextWarning>,
    ) -> TextPage {
        TextPage {
            blocks,
            mcid_props,
            stated,
            nested: BTreeMap::new(),
            warnings,
            forms: crate::search::Forms::default(),
        }
    }

    /// The blocks, in reading order.
    #[must_use]
    pub fn blocks(&self) -> &[TextBlock] {
        &self.blocks
    }

    /// The blocks, to change: every form a search kept of them is dropped
    /// first, so the next search folds the blocks as they then are.
    pub fn blocks_mut(&mut self) -> &mut Vec<TextBlock> {
        self.forms.clear();
        &mut self.blocks
    }

    /// The blocks, taken out of the page.
    #[must_use]
    pub fn into_blocks(self) -> Vec<TextBlock> {
        self.blocks
    }

    /// Every line, flattened.
    #[must_use]
    pub fn lines(&self) -> Vec<&TextLine> {
        self.blocks.iter().flat_map(|b| b.lines.iter()).collect()
    }

    /// The page's text, one line per line.
    #[must_use]
    pub fn plain_text(&self) -> String {
        let mut out = String::new();
        for block in &self.blocks {
            for line in &block.lines {
                out.push_str(&line.text);
                out.push('\n');
            }
        }
        out
    }

    /// The page's text, assembled as `options` asks, with a count of what
    /// assembling it changed.
    ///
    /// With [`PlainTextOptions::default`] the text is [`TextPage::plain_text`]
    /// to the byte and every count is zero. With
    /// [`PlainTextOptions::rejoin_hyphens`] soft hyphens are removed and words
    /// hyphenated across a line end are rejoined — the rule, and why the
    /// inferred joins are counted apart from the certain ones, is in
    /// [`crate::plain`].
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
    /// # let content = b"BT /F1 10 Tf 20 700 Td (A well-) Tj 0 -12 Td (known word) Tj ET";
    /// # interpret(content, Matrix::IDENTITY, &mut device, &Fonts);
    /// # let text: TextPage = device.finish();
    /// use tinker_pdf_content::PlainTextOptions;
    ///
    /// assert_eq!(text.plain_text(), "A well-\nknown word\n");
    /// let joined = text.plain_text_with(&PlainTextOptions { rejoin_hyphens: true });
    /// // Nothing on the page says that the hyphen was the word's own.
    /// assert_eq!(joined.text, "A wellknown word\n");
    /// assert_eq!(joined.hyphens.hard_joins, 1);
    /// ```
    #[must_use]
    pub fn plain_text_with(&self, options: &PlainTextOptions) -> PlainText {
        crate::plain::assemble(
            self.blocks
                .iter()
                .flat_map(|b| b.lines.iter())
                .map(|l| l.text.as_str()),
            options,
        )
    }

    /// Finds `needle`, case-insensitively and literally.
    ///
    /// Matches within a line, returning one quad per match. Case folding is
    /// the simple ASCII-plus-Unicode-lowercase kind, which is what the engine
    /// being replaced did and what callers have calibrated against: both
    /// sides through `str::to_lowercase`, the page's a glyph at a time. The
    /// page's lower-cased text is folded at the first search that reads it
    /// and kept ([`crate::search`]), so a search after it folds its needle
    /// alone.
    #[must_use]
    pub fn search(&self, needle: &str) -> Vec<Quad> {
        self.find(needle, &crate::search::SearchOptions::default(), None)
    }
}

impl TextLine {
    /// The quad covering glyphs `first..=last` of the line, the one a page's
    /// search reports for a hit over them, so a search across lines and
    /// pages (`docs/design/document-search.md`) boxes what it finds as one
    /// page's search does; `None` where either is not a glyph of the line.
    #[must_use]
    pub fn span_quad(&self, first: usize, last: usize) -> Option<Quad> {
        span_quad(self, first, last)
    }
}

/// The quad covering glyphs `a..=b` of a line.
///
/// The left edge is taken from whichever of the two ends starts first along
/// the first one's baseline. For a line in the order it was drawn that is `a`,
/// and nothing changes; for a right-to-left line in logical order (ruling 14)
/// the logically first glyph is the rightmost, and a quad taken from it as
/// though it were the left end would be turned inside out.
pub(crate) fn span_quad(line: &TextLine, a: usize, b: usize) -> Option<Quad> {
    let mut first = line.chars.get(a)?;
    let mut last = line.chars.get(b)?;
    let (ux, uy) = (
        first.quad.lr.0 - first.quad.ll.0,
        first.quad.lr.1 - first.quad.ll.1,
    );
    let along = |p: (f64, f64)| p.0 * ux + p.1 * uy;
    if along(last.quad.lr) < along(first.quad.ll) {
        core::mem::swap(&mut first, &mut last);
    }
    Some(Quad {
        ul: first.quad.ul,
        ll: first.quad.ll,
        ur: last.quad.ur,
        lr: last.quad.lr,
    })
}

/// What a glyph whose code maps to no text becomes
/// (`docs/design/extraction-options.md`, "5. Code or glyph-id fallback").
///
/// Whatever the mode, the code is reported ([`TextWarning::UnmappedCode`]).
///
/// ```
/// use tinker_pdf_content::Unmapped;
///
/// // What stands for code 65 of a font that says no character for it, and draws glyph 12.
/// assert_eq!(Unmapped::Drop.text(65, Some(12)), None);
/// assert_eq!(Unmapped::Code.text(65, Some(12)), Some('\u{F0041}'));
/// assert_eq!(Unmapped::Glyph.text(65, Some(12)), Some('\u{10000C}'));
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Unmapped {
    /// Dropped: the page's text is what its codes name, and nothing else.
    #[default]
    Drop,
    /// Kept as one character standing for its code ([`Glyph::code`]): U+F0000
    /// plus the code, in Supplementary Private Use Area-A, for a code up to
    /// 0xFFFD, and U+FFFD for a larger one.
    Code,
    /// Kept as one character standing for the glyph its font program selects
    /// for the code ([`Glyph::glyph_id`]): U+100000 plus the glyph index, in
    /// Supplementary Private Use Area-B, for an index up to 0xFFFD, and U+FFFD
    /// for a larger one and for a glyph whose font cannot say.
    Glyph,
}

/// The first code point of the area [`Unmapped::Code`] writes a code in.
pub const UNMAPPED_CODE_AREA: u32 = 0xF_0000;

/// The first code point of the area [`Unmapped::Glyph`] writes a glyph index
/// in.
pub const UNMAPPED_GLYPH_AREA: u32 = 0x10_0000;

/// The largest code or glyph index a private-use area holds: each area ends
/// at its plane's U+xFFFD, the planes' last two code points being
/// noncharacters.
const LARGEST_IN_AN_AREA: u32 = 0xFFFD;

impl Unmapped {
    /// The text a glyph of `code`, selecting `glyph_id`, stands for under
    /// this mode, where its code maps to none: `None` for [`Unmapped::Drop`].
    #[must_use]
    pub fn text(self, code: u32, glyph_id: Option<u16>) -> Option<char> {
        let in_area = |area: u32, value: u32| {
            (value <= LARGEST_IN_AN_AREA)
                .then(|| char::from_u32(area + value))
                .flatten()
                .unwrap_or('\u{FFFD}')
        };
        match self {
            Unmapped::Drop => None,
            Unmapped::Code => Some(in_area(UNMAPPED_CODE_AREA, code)),
            Unmapped::Glyph => Some(glyph_id.map_or('\u{FFFD}', |glyph| {
                in_area(UNMAPPED_GLYPH_AREA, u32::from(glyph))
            })),
        }
    }
}

/// Which box a character is reported with
/// (`docs/design/extraction-options.md`, options 6 and 7), in the glyph's own
/// space, where an em is one unit along each axis and the glyph's transform
/// takes it to the page.
///
/// Every decision extraction makes from geometry reads the em box whatever
/// this says — which glyphs are a line, which lines a block, and ruling 14's
/// reading — so a box option changes the quads a caller reads and nothing
/// else ([`HeldBoxes`]).
///
/// ```
/// # use tinker_pdf_content::{interpret, FontSource, Matrix, TextDevice};
/// # struct Fonts;
/// # impl FontSource for Fonts {
/// #     fn decode(&self, _: &[u8], codes: &[u8]) -> Vec<(u32, String, f64)> {
/// #         codes.iter().map(|&c| (c.into(), char::from(c).to_string(), 500.0)).collect()
/// #     }
/// #     fn vertical_metrics(&self, _: &[u8], _: u32) -> (f64, f64, f64) {
/// #         (0.0, 880.0, -1000.0)
/// #     }
/// #     fn font_extent(&self, _: &[u8]) -> Option<(f64, f64)> { Some((0.7, -0.25)) }
/// # }
/// # let read = |options: &ExtractionOptions| {
/// #     let mut device = TextDevice::with_options(options);
/// #     let content = b"BT /F1 10 Tf 20 700 Td (Paid) Tj ET";
/// #     interpret(content, Matrix::IDENTITY, &mut device, &Fonts);
/// #     device.finish()
/// # };
/// use tinker_pdf_content::{CharBoxes, ExtractionOptions};
///
/// // The box of the first letter of a page that `read` reads by the options it is given.
/// let boxed = |boxes: CharBoxes| {
///     let options = ExtractionOptions { boxes, ..ExtractionOptions::default() };
///     read(&options).lines()[0].chars[0].quad.bounds()
/// };
/// assert_eq!(boxed(CharBoxes::EmBox), (20.0, 698.0, 25.0, 708.0));
/// // Its font goes 0.7 of an em above the baseline and 0.25 below it.
/// assert_eq!(boxed(CharBoxes::FontMetrics), (20.0, 697.5, 25.0, 707.0));
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum CharBoxes {
    /// The em box: the advance wide (at least a thousandth of an em), 0.2 of
    /// an em below the baseline to 0.8 above; a vertical glyph one em wide and
    /// its advance high.
    #[default]
    EmBox,
    /// Ascenders and side bearings: a horizontal glyph from where its
    /// outline's bounds start to where they end, or across its advance where
    /// it draws nothing, and from the font's descent to its ascent, or as the
    /// em box where the font states neither. A vertical glyph keeps the em
    /// box: ascent and descent are horizontal metrics.
    FontMetrics,
    /// The outline's bounds, where the glyph draws something; the
    /// [`CharBoxes::FontMetrics`] box, or a vertical glyph's em box, where it
    /// draws nothing.
    Outline,
}

impl CharBoxes {
    /// The quad `glyph` is reported with under this option, other than its
    /// em box: `w` and `h` the em box's width and height in glyph space, as
    /// [`TextDevice`] measures them. `None` under [`CharBoxes::EmBox`], and
    /// wherever the glyph's extent was not read — a Type 3 glyph — so the
    /// em box stands.
    fn quad(self, glyph: &Glyph, w: f64, h: f64) -> Option<Quad> {
        if self == CharBoxes::EmBox {
            return None;
        }
        let extent = glyph.extent.as_deref()?;
        let em = (0.0, -0.2 * h, w, 0.8 * h);
        let (x0, y0, x1, y1) = match (self, glyph.vertical, extent.ink) {
            (CharBoxes::Outline, _, Some(ink)) => ink,
            (_, true, _) => em,
            (_, false, ink) => {
                let (x0, x1) = ink.map_or((0.0, w), |(x0, _, x1, _)| (x0, x1));
                let (y0, y1) = extent
                    .ascent_descent
                    .map_or((-0.2, 0.8), |(ascent, descent)| (descent, ascent));
                (x0, y0, x1, y1)
            }
        };
        let t = &glyph.transform;
        Some(Quad {
            ll: t.apply(x0, y0),
            lr: t.apply(x1, y0),
            ul: t.apply(x0, y1),
            ur: t.apply(x1, y1),
        })
    }
}

/// A glyph's advance in ems, `advance` and `size` as [`Glyph`] carries them:
/// none where the advance is no number.
fn em_advance(advance: f64, size: f64) -> f64 {
    if advance.is_finite() {
        advance / size.max(f64::MIN_POSITIVE)
    } else {
        0.0
    }
}

/// The width and the height of a glyph's em box in its own space, where an em
/// is one unit ([`CharBoxes::EmBox`]).
pub(crate) fn em_extent(advance: f64, size: f64, vertical: bool) -> (f64, f64) {
    let advance = em_advance(advance, size);
    if vertical {
        (1.0, advance.abs().max(0.001))
    } else {
        (advance.max(0.001), 1.0)
    }
}

/// The em box `w` wide and `h` high of the glyph `transform` places.
pub(crate) fn em_box(transform: &Matrix, (w, h): (f64, f64)) -> Quad {
    let corner = |x: f64, y: f64| transform.apply(x, y);
    Quad {
        ll: corner(0.0, -0.2 * h),
        lr: corner(w, -0.2 * h),
        ul: corner(0.0, 0.8 * h),
        ur: corner(w, 0.8 * h),
    }
}

/// How [`TextDevice`] reads a page (`docs/design/extraction-options.md`):
/// the extraction options the facade's `TextOptions` carries for this crate.
///
/// [`ExtractionOptions::default`] reads every page as it has always been read.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ExtractionOptions {
    /// What a glyph whose code maps to no text becomes.
    pub unmapped: Unmapped,
    /// Whether a glyph whose code the document states no text for is read
    /// from its outline, looked up among those of known faces
    /// ([`Glyph::outline_match`], `docs/design/glyph-matching.md`). `false`
    /// reads every code as its font's dictionary has it read.
    pub match_outlines: bool,
    /// Which box a character is reported with.
    pub boxes: CharBoxes,
    /// Whether a character whose text is several letters — a ligature its
    /// `/ToUnicode` spells out — or is a ligature presentation form is split
    /// into its letters, each with its share of the character's box
    /// ([`apply_character_options`]). `false` keeps ligatures, as the page
    /// states them.
    pub split_ligatures: bool,
    /// Whether every `White_Space` character of a character's text but
    /// U+0020 SPACE is written U+0020 ([`apply_character_options`]). `false`
    /// keeps white space as the page states it.
    pub normalize_whitespace: bool,
    /// Whether a space is inserted where two glyphs on a horizontal line
    /// stand further apart along it than [`INSERTED_SPACE_GAP`] of an em and
    /// no white space was drawn between them ([`TextChar::inserted`]).
    /// `false` inserts nothing, as the page states its text.
    pub insert_spaces: bool,
    /// The rectangle, `(x0, y0, x1, y1)` in the space glyphs are reported in,
    /// outside which a glyph is left out as it arrives: one whose reported
    /// box's centre is outside it ([`inside`]). `None` keeps every glyph.
    pub clip: Option<(f64, f64, f64, f64)>,
    /// Whether a block is also cut before a line that starts a paragraph by
    /// its first-line indent ([`TextDevice::finish`],
    /// `docs/design/extraction-options.md`'s option 9). `false` groups lines
    /// into blocks by their vertical gap alone.
    pub indent_breaks: bool,
    /// Whether the page is read as its glyphs draw it, no `/ActualText`
    /// span's text put in their place by whoever reads the page (option 4):
    /// a glyph whose code maps to no text is then dropped inside a span as
    /// outside one. `false` keeps the glyphs of a span none of whose glyphs
    /// reads, for its text to stand on, and those of a span that states
    /// nothing ([`TextChar::text`]).
    pub as_drawn: bool,
}

/// Whether a character whose box is `quad` is inside `(x0, y0, x1, y1)`
/// (`docs/design/extraction-options.md`, "The rectangle rule"): the centre
/// of the quad's enclosing rectangle is, edges included. Nothing is inside a
/// rectangle with a coordinate that is not a number, and nothing whose
/// centre is not one is inside any.
#[must_use]
pub fn inside((x0, y0, x1, y1): (f64, f64, f64, f64), quad: &Quad) -> bool {
    let (qx0, qy0, qx1, qy1) = quad.bounds();
    let (cx, cy) = ((qx0 + qx1) / 2.0, (qy0 + qy1) / 2.0);
    x0 <= cx && cx <= x1 && y0 <= cy && cy <= y1
}

/// The clip in force, as far as a reading by rectangles goes
/// (`docs/design/structured-text.md`, "The clipped flag"): what
/// [`ClipStack`] accumulates from a stream's clipping paths, in device
/// space, and what the text device flags a glyph by and the facade's table
/// inference keeps a rule by.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Clip {
    /// Nothing clips.
    Open,
    /// A rectangle, `(x0, y0, x1, y1)`: the intersection of every clipping
    /// path added, each a rectangle. Empty where `x0 > x1` or `y0 > y1`,
    /// which clips everything.
    Rect(f64, f64, f64, f64),
    /// Something that is not a rectangle — a clipping path that is none, or
    /// glyphs a text object added to the clip (9.3.6) — so whether a point
    /// shows under it is not a question this answers.
    Shaped,
}

impl Clip {
    /// The intersection of the two.
    #[must_use]
    pub fn and(self, other: Clip) -> Clip {
        match (self, other) {
            (Clip::Shaped, _) | (_, Clip::Shaped) => Clip::Shaped,
            (Clip::Open, other) | (other, Clip::Open) => other,
            (Clip::Rect(a0, b0, a1, b1), Clip::Rect(c0, d0, c1, d1)) => {
                Clip::Rect(a0.max(c0), b0.max(d0), a1.min(c1), b1.min(d1))
            }
        }
    }

    /// The clip `path` adds (8.5.4): a rectangle where it is one subpath that
    /// is an axis-aligned rectangle ([`rectangles`]), and otherwise shaped.
    #[must_use]
    pub fn of_path(path: &[PathSegment]) -> Clip {
        match rectangles(path) {
            (rects, true) if rects.len() == 1 => {
                let (x0, y0, x1, y1) = rects[0];
                Clip::Rect(x0, y0, x1, y1)
            }
            _ => Clip::Shaped,
        }
    }

    /// What a character whose em box is `quad` is flagged with under this
    /// clip: nothing under none, [`CharFlags::CLIPPED`] outside a rectangle by
    /// the rectangle rule ([`inside`]), and [`CharFlags::CLIP_UNKNOWN`] under
    /// a shaped clip, which is never taken to clip it.
    #[must_use]
    pub fn flag(self, quad: &Quad) -> CharFlags {
        match self {
            Clip::Open => CharFlags::default(),
            Clip::Rect(x0, y0, x1, y1) if inside((x0, y0, x1, y1), quad) => CharFlags::default(),
            Clip::Rect(..) => CharFlags::CLIPPED,
            Clip::Shaped => CharFlags::CLIP_UNKNOWN,
        }
    }
}

/// How deep a [`ClipStack`]'s saved clips and its forms go.
///
/// The interpreter refuses `q` past 64 and forms past
/// [`crate::MAX_FORM_DEPTH`], so a stack this deep is never reached by a
/// real page; it only keeps a bracket imbalance from growing it (ruling 1).
const MAX_SAVED_CLIPS: usize = 1 << 10;

/// The clip a content stream's device calls leave in force, as rectangles
/// (`docs/design/structured-text.md`, "The clipped flag"): each clipping path
/// intersected in ([`Clip::and`]), the clip saved at `q` and put back at `Q`,
/// a form's entry and exit putting back the clip and the saved stack's depth
/// as they were, and a text object that showed a glyph in a clipping mode (4
/// to 7) making the clip [`Clip::Shaped`] at its `ET`, where 9.3.6 adds the
/// glyphs to it ([`TextObjects`]). The text device keeps one, and a device beside it reads
/// that one ([`TextDevice::clip`]).
#[derive(Clone, Debug)]
pub struct ClipStack {
    clip: Clip,
    saved: Vec<Clip>,
    /// Each open form's entry: how deep `saved` was and the clip in force.
    forms: Vec<(usize, Clip)>,
    /// Forms opened past [`MAX_SAVED_CLIPS`], whose ends put back nothing.
    forms_unrecorded: usize,
    /// Whether the text object open showed a glyph in a clipping mode.
    clipping_text: TextObjects<bool>,
}

impl Default for ClipStack {
    fn default() -> ClipStack {
        ClipStack {
            clip: Clip::Open,
            saved: Vec::new(),
            forms: Vec::new(),
            forms_unrecorded: 0,
            clipping_text: TextObjects::default(),
        }
    }
}

impl ClipStack {
    /// The clip in force.
    #[must_use]
    pub fn clip(&self) -> Clip {
        self.clip
    }

    /// `q`: the clip saved.
    pub fn save(&mut self) {
        if self.saved.len() < MAX_SAVED_CLIPS {
            self.saved.push(self.clip);
        }
        self.clipping_text.save();
    }

    /// `Q`: the clip the matching `q` saved put back.
    pub fn restore(&mut self) {
        self.clipping_text.restore();
        if let Some(clip) = self.saved.pop() {
            self.clip = clip;
        }
    }

    /// A clipping path added (8.5.4).
    pub fn add(&mut self, path: &[PathSegment]) {
        self.clip = self.clip.and(Clip::of_path(path));
    }

    /// A form about to run (8.10.2). The interpreter runs it on a `q` stack
    /// of its own and drops what it left open, so its end puts back the
    /// clip and the saved stack's depth both: popping one entry would put
    /// back the form's own last `q` and leave its `/BBox` clipping the rest
    /// of the page.
    pub fn begin_form(&mut self) {
        self.clipping_text.enter();
        if self.forms.len() < MAX_SAVED_CLIPS {
            self.forms.push((self.saved.len(), self.clip));
        } else {
            self.forms_unrecorded = self.forms_unrecorded.saturating_add(1);
        }
    }

    /// The form [`ClipStack::begin_form`] began has run.
    pub fn end_form(&mut self) {
        self.clipping_text.leave();
        if self.forms_unrecorded > 0 {
            self.forms_unrecorded -= 1;
        } else if let Some((depth, clip)) = self.forms.pop() {
            self.saved.truncate(depth);
            self.clip = clip;
        }
    }

    /// `BT`: a text object that gathers its own clipping glyphs.
    pub fn begin_text(&mut self) {
        self.clipping_text.begin();
    }

    /// A glyph shown in render mode `mode`, which a clipping mode adds to
    /// the clip at the text object's end (9.3.6).
    pub fn show(&mut self, mode: TextRenderMode) {
        *self.clipping_text.gathered() |= mode.clips();
    }

    /// `ET`: the glyphs a clipping mode showed added to the clip, which a
    /// rectangle does not describe.
    pub fn end_text(&mut self) {
        if self.clipping_text.end() {
            self.clip = Clip::Shaped;
        }
    }
}

/// The subpaths of `path` that are axis-aligned rectangles, as
/// `(x0, y0, x1, y1)`, and whether every subpath was one.
#[must_use]
pub fn rectangles(path: &[PathSegment]) -> (Vec<(f64, f64, f64, f64)>, bool) {
    let mut out = Vec::new();
    let mut all = true;
    for subpath in subpaths(path) {
        match rectangle(subpath) {
            Some(rect) => out.push(rect),
            None => all = false,
        }
    }
    (out, all)
}

/// `path` cut at every `MoveTo`.
fn subpaths(path: &[PathSegment]) -> Vec<&[PathSegment]> {
    let mut out = Vec::new();
    let mut start = 0usize;
    for (at, segment) in path.iter().enumerate() {
        if at > start && matches!(segment, PathSegment::MoveTo { .. }) {
            if let Some(piece) = path.get(start..at) {
                out.push(piece);
            }
            start = at;
        }
    }
    if let Some(piece) = path.get(start..) {
        if !piece.is_empty() {
            out.push(piece);
        }
    }
    out
}

/// One subpath as an axis-aligned rectangle: a `MoveTo`, three or four
/// `LineTo`s that each move along one axis, and an optional `Close`, the
/// corners closing back on the start.
fn rectangle(subpath: &[PathSegment]) -> Option<(f64, f64, f64, f64)> {
    let mut points = Vec::with_capacity(5);
    for segment in subpath {
        match *segment {
            PathSegment::MoveTo { x, y } if points.is_empty() => points.push((x, y)),
            PathSegment::LineTo { x, y } if !points.is_empty() && points.len() < 5 => {
                points.push((x, y));
            }
            PathSegment::Close => {}
            _ => return None,
        }
    }
    let first = *points.first()?;
    if points.len() == 5 && points.last().copied() == Some(first) {
        points.pop();
    }
    if points.len() != 4 {
        return None;
    }
    // Every edge moves along exactly one axis, and the edges alternate.
    let mut horizontal_edges = 0;
    for at in 0..4 {
        let a = *points.get(at)?;
        let b = *points.get((at + 1) % 4)?;
        let (dx, dy) = ((b.0 - a.0).abs(), (b.1 - a.1).abs());
        if dy <= 1e-6 && dx > 1e-6 {
            horizontal_edges += 1;
        } else if !(dx <= 1e-6 && dy > 1e-6) {
            return None;
        }
    }
    if horizontal_edges != 2 {
        return None;
    }
    let xs = points.iter().map(|p| p.0);
    let ys = points.iter().map(|p| p.1);
    let x0 = xs.clone().fold(f64::INFINITY, f64::min);
    let x1 = xs.fold(f64::NEG_INFINITY, f64::max);
    let y0 = ys.clone().fold(f64::INFINITY, f64::min);
    let y1 = ys.fold(f64::NEG_INFINITY, f64::max);
    [x0, y0, x1, y1]
        .iter()
        .all(|v| v.is_finite())
        .then_some((x0, y0, x1, y1))
}

/// The gap along a line, in ems of the larger of the two sizes either side
/// of it, past which [`ExtractionOptions::insert_spaces`] inserts a space:
/// under the narrowest word space of the common text faces, a quarter to a
/// third of an em, and over a kern or a tracking adjustment, which stays
/// under a tenth.
pub const INSERTED_SPACE_GAP: f64 = 0.15;

include!(concat!(env!("OUT_DIR"), "/ligatures.rs"));

/// The letters a ligature presentation form stands for
/// (`docs/design/extraction-options.md`, option 1): its tagged
/// decomposition's, from [`LIGATURE_FORMS`]; `None` for a character that is
/// no such form.
#[must_use]
pub fn ligature_letters(c: char) -> Option<&'static [char]> {
    LIGATURE_FORMS
        .binary_search_by_key(&c, |(form, _)| *form)
        .ok()
        .and_then(|at| LIGATURE_FORMS.get(at))
        .map(|(_, letters)| *letters)
}

/// `text` in its pieces: each character with every character after it whose
/// UAX #29 `Word_Break` is `Extend`, `Format` or `ZWJ`, which ride on what
/// precedes them ([`strong`]). A text that opens with such a character keeps
/// it in its first piece.
fn pieces(text: &str) -> Vec<&str> {
    let mut out: Vec<&str> = Vec::new();
    let mut start = 0usize;
    // Whether the piece being read holds a character that rides on nothing.
    let mut base = false;
    for (at, c) in text.char_indices() {
        let rides = matches!(
            word_break(c),
            WordBreak::Extend | WordBreak::Format | WordBreak::ZWJ
        );
        if !rides {
            if base {
                out.extend(text.get(start..at));
                start = at;
            }
            base = true;
        }
    }
    if start < text.len() {
        out.extend(text.get(start..));
    }
    out
}

/// A point `fraction` of the way from `a` to `b`.
fn between(a: (f64, f64), b: (f64, f64), fraction: f64) -> (f64, f64) {
    (a.0 + (b.0 - a.0) * fraction, a.1 + (b.1 - a.1) * fraction)
}

/// `c`, a character of a line of `wmode`, split into its letters where its
/// text is two pieces or more, or one ligature presentation form whose
/// letters are; `None` where it is one letter, kept as it is.
///
/// Each letter takes an equal share of the quad along the baseline — the
/// first at the quad's start where the letters hold no right-to-left
/// character, and at its end where they hold one, as each is drawn; on a
/// vertical line from the top down — and its origin is the character's moved
/// along the baseline by its share's offset from the quad's start. Every other
/// field is the character's.
fn split_ligature(c: &TextChar, wmode: WritingMode) -> Option<Vec<TextChar>> {
    let mut chars = c.text.chars();
    let form = match (chars.next(), chars.next()) {
        (Some(only), None) => {
            ligature_letters(only).map(|letters| letters.iter().collect::<String>())
        }
        _ => None,
    };
    let letters = form.as_deref().unwrap_or(&c.text);
    let pieces = pieces(letters);
    if pieces.len() < 2 {
        return None;
    }
    let n = pieces.len() as f64;
    let backwards = wmode == WritingMode::Horizontal && letters.chars().any(reads_right_to_left);
    let q = &c.quad;
    let mut out = Vec::with_capacity(pieces.len());
    for (k, piece) in pieces.iter().enumerate() {
        let share = if backwards { pieces.len() - 1 - k } else { k } as f64;
        let (from, to) = (share / n, (share + 1.0) / n);
        // The share's corners, and where it starts, against where the quad
        // does: along the baseline, or down the column.
        let (quad, start, quad_start) = match wmode {
            WritingMode::Horizontal => (
                Quad {
                    ll: between(q.ll, q.lr, from),
                    lr: between(q.ll, q.lr, to),
                    ul: between(q.ul, q.ur, from),
                    ur: between(q.ul, q.ur, to),
                },
                between(q.ll, q.lr, from),
                q.ll,
            ),
            WritingMode::Vertical => (
                Quad {
                    ul: between(q.ul, q.ll, from),
                    ur: between(q.ur, q.lr, from),
                    ll: between(q.ul, q.ll, to),
                    lr: between(q.ur, q.lr, to),
                },
                between(q.ul, q.ll, from),
                q.ul,
            ),
        };
        let offset = (start.0 - quad_start.0, start.1 - quad_start.1);
        out.push(TextChar {
            text: (*piece).to_owned(),
            quad,
            origin: (c.origin.0 + offset.0, c.origin.1 + offset.1),
            ..c.clone()
        });
    }
    Some(out)
}

/// Writes every `White_Space` character of `text` but U+0020 as U+0020, and
/// says whether it wrote any.
fn normalize_whitespace(text: &mut String) -> bool {
    if !text.chars().any(|c| c.is_whitespace() && c != ' ') {
        return false;
    }
    *text = text
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .collect();
    true
}

/// The character options of `options` applied to every character of `page`
/// (`docs/design/extraction-options.md`, options 1 and 2): ligatures split
/// into their letters ([`ExtractionOptions::split_ligatures`]), then white
/// space normalised ([`ExtractionOptions::normalize_whitespace`]), each line's
/// text made again from its characters where any changed. Its boxes and its
/// order are the page's: a split character's letters tile its quad.
///
/// Run after ruling 14 has read the page and its boxes are in, so that the
/// characters an `/ActualText` states are split and normalised as the
/// glyphs' are, and a share is of the box the caller reads. With both off
/// the page is left as it is, to the bit.
pub fn apply_character_options(page: &mut TextPage, options: &ExtractionOptions) {
    if !options.split_ligatures && !options.normalize_whitespace {
        return;
    }
    for block in page.blocks_mut() {
        for line in &mut block.lines {
            let mut changed = false;
            if options.split_ligatures {
                let chars = std::mem::take(&mut line.chars);
                let mut out = Vec::with_capacity(chars.len());
                for c in chars {
                    match split_ligature(&c, line.wmode) {
                        Some(letters) => {
                            out.extend(letters);
                            changed = true;
                        }
                        None => out.push(c),
                    }
                }
                line.chars = out;
            }
            if options.normalize_whitespace {
                for c in &mut line.chars {
                    changed |= normalize_whitespace(&mut c.text);
                }
            }
            if changed {
                line.text = line.chars.iter().map(|c| c.text.as_str()).collect();
            }
        }
    }
}

/// The boxes a box option asked for ([`CharBoxes`]), held apart from a page
/// read with the em box until ruling 14 has read it
/// ([`TextDevice::finish_held`]): each glyph's, by its place
/// ([`TextChar::glyph`]), and the union of each `/ActualText` span's, by the
/// span ([`TextChar::stated`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HeldBoxes {
    glyphs: BTreeMap<u32, Quad>,
    spans: BTreeMap<u32, Quad>,
}

impl HeldBoxes {
    /// Whether nothing is held: what [`CharBoxes::EmBox`] holds.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.glyphs.is_empty()
    }

    /// Holds `quad`, the box asked for of the glyph at `place`, under the
    /// outermost `/ActualText` span `stated` names where one is open.
    fn hold(&mut self, place: u32, stated: Option<u32>, quad: Quad) {
        self.glyphs.insert(place, quad);
        if let Some(span) = stated {
            self.spans
                .entry(span)
                .and_modify(|union| {
                    if let Some(both) = enclosing([*union, quad].into_iter()) {
                        *union = both;
                    }
                })
                .or_insert(quad);
        }
    }

    /// The box held for `c`: its glyph's, where a glyph drew it, and the union
    /// of its span's where an `/ActualText` placed it on its span's box rather
    /// than on a glyph. `None` where none was held, and for an inserted space,
    /// which keeps the gap it spans: no glyph and no span's text stands there.
    #[must_use]
    pub fn of(&self, c: &TextChar) -> Option<Quad> {
        match (c.glyph, c.stated) {
            (Some(place), _) => self.glyphs.get(&place).copied(),
            (None, Some(span)) if !c.inserted => self.of_span(span),
            (None, _) => None,
        }
    }

    /// The union of the boxes held for the glyphs of the `/ActualText` span
    /// `span` ([`TextChar::stated`]): what one character that stands for
    /// several glyphs is drawn as.
    #[must_use]
    pub fn of_span(&self, span: u32) -> Option<Quad> {
        self.spans.get(&span).copied()
    }

    /// Puts the held boxes into `page`: each character takes the box held for
    /// it ([`HeldBoxes::of`]), and every line's and block's quad is made again
    /// from its characters', as [`TextDevice::finish`] makes them. Nothing is
    /// done where nothing is held, so a page read with the em box is left as
    /// it is, to the bit.
    pub fn apply(self, page: &mut TextPage) {
        if self.is_empty() {
            return;
        }
        for block in page.blocks_mut() {
            for line in &mut block.lines {
                for c in &mut line.chars {
                    if let Some(quad) = self.of(c) {
                        c.quad = quad;
                    }
                }
                if let Some(quad) = enclosing(line.chars.iter().map(|c| c.quad)) {
                    line.quad = quad;
                }
            }
            if let Some(quad) = enclosing(block.lines.iter().map(|l| l.quad)) {
                block.quad = quad;
            }
        }
    }
}

/// Collects glyphs into a [`TextPage`].
#[derive(Default)]
pub struct TextDevice {
    lines: Vec<PendingLine>,
    current: Option<PendingLine>,
    warnings: Vec<TextWarning>,
    /// How the page is read.
    options: ExtractionOptions,
    /// How many glyphs the device has been handed: the next one's place
    /// ([`TextChar::glyph`]).
    shown: u32,
    /// The boxes a box option asked for, by glyph, held until the page is
    /// read ([`TextDevice::finish_held`]).
    held: HeldBoxes,
    /// How many `/Artifact` scopes are open (14.8.2.2).
    ///
    /// A **counter and not a flag**, because marked content nests and an
    /// `/Artifact` inside an `/Artifact` closes one of them: a flag cleared by
    /// the inner `EMC` would put the rest of the outer artifact back into the
    /// text. The interpreter guarantees one `end_marked_content` per accepted
    /// begin, so this cannot go negative and cannot leak past a form XObject.
    artifacts: usize,
    /// Whether what an `/Artifact` scope draws is kept, marked
    /// [`TextChar::artifact`], rather than dropped
    /// ([`TextDevice::keeping_artifacts`]).
    keep_artifacts: bool,
    /// One entry per open scope, innermost last.
    ///
    /// `EMC` names no tag and carries no property list, so closing correctly
    /// needs the stack rather than a pair of counts — a `/Span` opened inside
    /// an `/Artifact` and closed first would otherwise decrement the artifact
    /// count and let the rest of the artifact through, and the same mistake
    /// with `/MCID` would attribute the rest of a paragraph to a span that
    /// had already ended.
    scopes: Vec<Scope>,
    /// The `/MCID`s in scope, innermost last (14.7.4.2).
    ///
    /// Separate from [`TextDevice::scopes`] rather than searched for in it:
    /// most scopes carry no `/MCID` at all, and the innermost one that does
    /// is wanted per glyph. A stack answers that in one lookup; scanning the
    /// scope stack backwards answers it in as many as the nesting is deep,
    /// on the hottest path in extraction.
    /// Paired with the stream each `BDC` was written in, because 14.7.4.2
    /// numbers sequences *within* a stream: `/MCID 0` in one form XObject and
    /// `/MCID 0` in another are two sequences, and the identifier alone
    /// cannot say which one a glyph belongs to.
    mcids: Vec<(u64, u32)>,
    /// The `/Lang` of each open scope that states one, innermost last
    /// (14.9.2): stamped on each character as [`TextChar::lang`]. A scope
    /// states a language whether or not its `BDC` carries an `/MCID`.
    langs: Vec<Arc<str>>,
    /// The 14.9 values seen per sequence, first writer winning.
    mcid_props: BTreeMap<(u64, u32), MarkedProps>,
    /// The `/ActualText` spans open, outermost first, each an index into
    /// [`TextDevice::stated_texts`] (14.9.4). A glyph is held by the first.
    stated: Vec<u32>,
    /// Each span's text, in the order the spans opened.
    stated_texts: Vec<String>,
    /// The spans open inside the outermost for each glyph shown inside more
    /// than one ([`TextPage::nested`]).
    nested: BTreeMap<u32, Vec<u32>>,
    /// The glyphs of the outermost span open whose codes map to no text, in
    /// the order shown, held until one of the span's glyphs reads as
    /// something, which drops them, or the span ends ([`Unread`]).
    unread: Vec<Unread>,
    /// Whether a glyph of the outermost span open became a character, so
    /// that the span's text has a glyph to stand on.
    span_reads: bool,
    /// The codes reported as [`TextWarning::UnmappedCode`], so that a glyph
    /// whose code was reported costs one lookup and not a walk of the
    /// warnings: a page of a font with no `/ToUnicode` shows such a code at
    /// every glyph.
    unmapped: BTreeSet<u32>,
    /// The clip in force, as rectangles, which each character is flagged
    /// against ([`CharFlags::CLIPPED`], [`CharFlags::CLIP_UNKNOWN`]) and a
    /// device beside this one reads ([`TextDevice::clip`]).
    clips: ClipStack,
    /// What says which part of the page a marked sequence is of, where a
    /// reader knows ([`TextDevice::ending_lines_with`]).
    part_of: Option<PartOf>,
}

/// The part of a page that a marked sequence, a `(stream, /MCID)` pair, is of,
/// by a number of its own; `None` where that is not known.
type PartOf = Box<dyn FnMut((u64, u32)) -> Option<u64> + Send>;

/// Where a line stands among the marked sequences and the parts of its page
/// ([`TextDevice::ending_lines_with`]).
#[derive(Clone, Copy, Default)]
struct Within {
    /// The last sequence one of its glyphs is in.
    sequence: Option<(u64, u32)>,
    /// The part of the page it is of: the last one asked about that is known.
    /// It is asked once a glyph of a second sequence would go on with the line.
    part: Option<u64>,
}

impl Within {
    /// A line whose first glyph is in `sequence`, of which nothing was asked.
    fn of(sequence: Option<(u64, u32)>) -> Within {
        Within {
            sequence,
            part: None,
        }
    }

    /// The part of the page it is of, asked of `part_of` where that has not
    /// been.
    fn part_by(self, part_of: &mut PartOf) -> Option<u64> {
        self.part.or_else(|| part_of(self.sequence?))
    }
}

/// How many warnings of one kind a page keeps: a page whose font is unknown
/// says so once rather than once a glyph, and a page of thousands of codes
/// nothing maps names the first of them and not every one. Each kind is
/// bounded apart, so a page that shows many unmapped codes still names every
/// font it could not resolve.
const MAX_WARNINGS_OF_A_KIND: usize = 64;

/// One open marked-content scope.
struct Scope {
    /// Whether its tag was `/Artifact` (14.8.2.2).
    artifact: bool,
    /// Whether it pushed onto [`TextDevice::mcids`], so `EMC` knows whether
    /// to pop. A scope with no `/MCID` must not pop its parent's.
    carried_mcid: bool,
    /// Whether it pushed onto [`TextDevice::stated`], for the same reason.
    carried_stated: bool,
    /// Whether it pushed onto [`TextDevice::langs`], for the same reason.
    carried_lang: bool,
}

/// What a glyph's character takes from where the glyph was shown, beside the
/// glyph itself.
struct Shown {
    /// The glyph's place among those handed ([`TextChar::glyph`]).
    ordinal: u32,
    /// The innermost sequence open, by its stream and its `/MCID`.
    sequence: Option<(u64, u32)>,
    /// The outermost `/ActualText` span open.
    stated: Option<u32>,
    /// The spans open inside it, to [`MAX_NESTED_SPANS`].
    nested: Vec<u32>,
    /// Whether an `/Artifact` scope was open.
    artifact: bool,
    /// The language in force.
    lang: Option<Arc<str>>,
    /// The clip in force.
    clip: Clip,
    /// `Tc` and `Tw` (9.3.2, 9.3.3).
    spacing: (f64, f64),
    /// What its painting flags it as ([`painted`]).
    flags: CharFlags,
}

/// **A glyph whose code maps to no text, shown inside an `/ActualText`
/// span** (14.9.4): the span's text replaces what the span encloses, whether
/// or not a reader could read it, so where none of the span's glyphs reads
/// the text still stands where they are drawn. The glyph is held until the
/// span ends, since only then is it known that none of them does, and
/// becomes a character with no text, which the span's text is put on
/// ([`TextChar::stated`]). Where one does read, the span's text stands on
/// that one and the glyphs held are dropped, as any glyph that stands for no
/// text is.
struct Unread {
    glyph: Glyph,
    shown: Shown,
    /// What ended after it and before the next glyph held
    /// ([`TextDevice::end`]).
    ended: Option<Ended>,
}

/// What the content stream ended between two glyphs, the lesser first.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Ended {
    /// A text object (9.4.1): the pen is put down, and the line goes on only
    /// where the next glyph continues it ([`PendingLine::closed`]).
    Object,
    /// The line, at an artifact's edge (14.8.2.2).
    Line,
}

/// How a glyph's text reads, for what the device decides by it: its own
/// text, or its span's where the glyph has none ([`Unread`]).
#[derive(Clone, Copy)]
struct Reads {
    /// Whether it is white space alone, and some.
    blank: bool,
    /// The direction it reads in ([`strong`]).
    strong: Option<Strong>,
}

impl Reads {
    fn of(text: &str) -> Reads {
        Reads {
            blank: !text.is_empty() && text.chars().all(char::is_whitespace),
            strong: strong(text),
        }
    }
}

/// How many `/ActualText` spans one page records (14.9.4).
///
/// An honest page states a span a line at most. The cap exists so that a
/// stream of nothing but `BDC` cannot turn a bounded page into unbounded
/// memory; past it a span is not recorded, and its glyphs read as drawn.
const MAX_STATED: usize = 1 << 16;

/// How many spans inside the outermost a glyph records ([`TextPage::nested`]):
/// a writer states a cluster inside a line, two deep, and a stream that nests
/// spans past this does not cost a glyph more than this many indices. A
/// deeper span's glyphs stand for the deepest recorded one's text.
const MAX_NESTED_SPANS: usize = 8;

/// How many distinct `/MCID`s one page retains 14.9 values for.
///
/// 14.7.4.2 numbers marked sequences within a content stream, so an honest
/// page's count is its paragraph count. The cap is far above that and exists
/// only so a stream of nothing but `BDC` cannot turn a bounded page into
/// unbounded memory; past it the property lists are dropped and the
/// characters keep their `/MCID`, which loses alternate descriptions and
/// never loses text.
const MAX_MCID_PROPS: usize = 1 << 16;

impl PendingLine {
    /// Whether a glyph whose baseline runs as `direction` says runs another way
    /// than this line does.
    fn is_turned_from(&self, direction: (f64, f64)) -> bool {
        (self.direction.0 * direction.1 - self.direction.1 * direction.0).abs() > 0.01
    }

    /// Whether `anchor`, a glyph of device size `size`'s place on its baseline,
    /// is off the baseline of this line, or off a vertical one's column.
    fn is_off(&self, anchor: (f64, f64), size: f64) -> bool {
        let across = self.frame.across(anchor) - self.frame.across(self.origin);
        across.abs() > size.max(1.0) * 0.5
    }

    /// Whether no glyph of it reads as anything but white space.
    fn is_blank(&self) -> bool {
        let blank = |c: &TextChar| c.text.chars().all(char::is_whitespace);
        self.chars.iter().all(blank)
    }

    /// Where its glyphs start and end along `frame`, and the largest size of
    /// them.
    fn reach(&self, frame: Frame) -> (f64, f64, f64) {
        let nothing = (f64::INFINITY, f64::NEG_INFINITY, 0.0f64);
        self.chars.iter().fold(nothing, |(start, end, size), c| {
            let (from, to) = frame.extent(&c.quad, c.quad.bounds());
            (start.min(from), end.max(to), size.max(c.size))
        })
    }
}

struct PendingLine {
    chars: Vec<TextChar>,
    wmode: WritingMode,
    /// The baseline direction, used to decide whether a glyph continues the
    /// line or starts a new one.
    direction: (f64, f64),
    /// The axes the line is measured on ([`Frame`]): its first glyph's
    /// direction's, or, for the rest of a line ([`Self::rest`]), the frame of
    /// the line it is the rest of, so that [`mends`] compares the two lines'
    /// ends on one axis.
    frame: Frame,
    origin: (f64, f64),
    /// Where the last glyph's box ended along the line — the furthest place
    /// of its corners ([`Frame::along`]) — which is where the pen would be if
    /// the run continued. In a column, where the baseline origin of the next
    /// glyph would be: the box says where a glyph is drawn, a position vector
    /// away from the pen (9.7.4.3), and not where that stopped.
    pen: f64,
    /// Where `Tc`, and after a word space `Tw`, left the pen, past
    /// [`Self::pen`], after the last glyph of a horizontal line that holds a
    /// word — see [`Stretch`]; `None` otherwise.
    stretched: Option<Stretch>,
    /// Whether the line holds a left-to-right letter, counting the word a cut
    /// on its baseline interrupted where the spacing put the next glyph
    /// ([`Stretch`]), which counts against a carry.
    holds_ltr: bool,
    /// Whether the line holds a right-to-left letter of its own — one of its
    /// glyphs, not of the word a cut interrupted ([`Stretch`]).
    holds_rtl: bool,
    /// The direction of the last word on the line — its glyphs since the
    /// white space before it, taken together ([`Strong::with`]) — counting
    /// the word a cut on its baseline interrupted where the spacing put the
    /// next glyph ([`Stretch`]); `None` before the line holds one, of
    /// anything but white space and marks with no letter before them.
    word: Option<Strong>,
    /// Whether the last word holds a right-to-left letter of the line's own,
    /// not only of the word a cut interrupted ([`Stretch`]).
    word_rtl: bool,
    /// Whether the last glyph was part of a word, not white space, so that
    /// the next one that is not continues that word.
    in_word: bool,
    /// Where the line's glyphs since its last white space start and end
    /// along it, the nearest and the furthest of their boxes' places
    /// ([`Frame::extent`]); `None` at the line's start and after white space.
    /// What an inserted space is measured from ([`inserted_space`]), so a
    /// mark drawn back over its base is inside its word.
    word_extent: Option<(f64, f64)>,
    /// Whether the line is **the rest of the one before**: started at a cut
    /// [`TextDevice::show_glyph`] made for the slack alone — not for a turn,
    /// another baseline or a jump back — after a word space that `Tw` moved
    /// the pen on past ([`Stretch::word_space`]), at a glyph that starts
    /// where the stretch left the pen and is not carried. As it ends it is
    /// appended to the line before where [`mends`] says.
    rest: bool,
    /// The leftmost and the rightmost of the line's own glyphs that read
    /// either way ([`Strong`]), kept as glyphs arrive; `None` before it
    /// holds one.
    ends: Option<(End, End)>,
    font_id: u64,
    /// The marked sequence and the part of the page it stands in.
    within: Within,
    /// Whether an `ET` closed the text object this line was collected in.
    ///
    /// Not a line break by itself — see [`TextDevice::end_text`] — but the next
    /// glyph has to **continue** the line rather than merely share its
    /// baseline, because within a text object the pen carries the position and
    /// across one it does not.
    closed: bool,
}

impl TextDevice {
    /// A device with nothing collected yet, reading as
    /// [`ExtractionOptions::default`] reads.
    #[must_use]
    pub fn new() -> TextDevice {
        TextDevice::default()
    }

    /// A device with nothing collected yet, reading as `options` asks.
    #[must_use]
    pub fn with_options(options: &ExtractionOptions) -> TextDevice {
        TextDevice {
            options: *options,
            ..TextDevice::default()
        }
    }

    /// A device that reads `/Artifact` scopes (14.8.2.2) as content, as an
    /// untagged reader sees them: each glyph one draws is kept and marked
    /// [`TextChar::artifact`], and a line is broken at the scope's edges as
    /// at a dropped scope's, so an artifact's text is lines of its own.
    #[must_use]
    pub fn keeping_artifacts() -> TextDevice {
        TextDevice {
            keep_artifacts: true,
            ..TextDevice::default()
        }
    }

    /// This device, each line of it ending with the part of the page it is in.
    ///
    /// `part_of` tells the part a marked sequence, a `(stream, /MCID)` pair
    /// (14.7.4.2), is of, where that is known. A glyph of another part than the
    /// last one before it on its line whose part is known begins a line of its
    /// own, and takes nothing over from the line before, neither its word nor
    /// where its spacing left the pen: a part reads as it would if the others
    /// were not there. A glyph of no sequence, or of one whose part is not
    /// known, stays with what is before it.
    ///
    /// It is for a reader that knows more of a page than its glyphs show. Two
    /// cells of a table that stand less than half an em apart, or in one text
    /// object, are one line to the device, and only the structure tree says that
    /// they are two. A page is asked about only where the glyphs of a second
    /// sequence would go on with a line.
    #[doc(hidden)]
    #[must_use]
    pub fn ending_lines_with(
        mut self,
        part_of: impl FnMut((u64, u32)) -> Option<u64> + Send + 'static,
    ) -> TextDevice {
        self.part_of = Some(Box::new(part_of));
        self
    }

    /// Where the line being built stands once a glyph in `sequence` goes on with
    /// it; `None` where that glyph is of another part of the page than the line,
    /// or no line is being built.
    fn going_on(&mut self, sequence: Option<(u64, u32)>) -> Option<Within> {
        let line = self.current.as_ref()?.within;
        let Some(own) = sequence.filter(|own| line.sequence != Some(*own)) else {
            return Some(line);
        };
        let Some(part_of) = &mut self.part_of else {
            return Some(line);
        };
        let (before, part) = (line.part_by(part_of), part_of(own));
        let is_another = before.is_some() && part.is_some() && before != part;
        (!is_another).then_some(Within {
            sequence: Some(own),
            part: part.or(before),
        })
    }

    /// The clip in force, as the device accumulates it from the calls it
    /// is handed ([`ClipStack`]): what a device that tees into this one
    /// reads, so that the two read one clip.
    #[must_use]
    pub fn clip(&self) -> Clip {
        self.clips.clip()
    }

    /// Records something extraction had to tolerate.
    ///
    /// Deduplicated: a page whose font is unknown says so once rather than
    /// once per glyph, which would bury the report under its own noise. At
    /// most [`MAX_WARNINGS_OF_A_KIND`] of each kind are kept, each kind
    /// bounded apart from the other, in the order first met.
    pub fn warn(&mut self, warning: TextWarning) {
        if let TextWarning::UnmappedCode { code } = warning {
            if self.unmapped.len() < MAX_WARNINGS_OF_A_KIND && self.unmapped.insert(code) {
                self.warnings.push(warning);
            }
            return;
        }
        let kind = core::mem::discriminant(&warning);
        let of_its_kind = self
            .warnings
            .iter()
            .filter(|kept| core::mem::discriminant(*kept) == kind)
            .count();
        if of_its_kind < MAX_WARNINGS_OF_A_KIND && !self.warnings.contains(&warning) {
            self.warnings.push(warning);
        }
    }

    /// The page assembled from everything shown so far, its characters in
    /// the boxes [`ExtractionOptions::boxes`] asks for.
    #[must_use]
    pub fn finish(self) -> TextPage {
        let (mut page, held) = self.finish_held();
        held.apply(&mut page);
        page
    }

    /// The page assembled from everything shown so far, its characters in
    /// their em boxes, and the boxes a box option asked for held beside it
    /// ([`HeldBoxes::apply`] puts them in): for a caller that reads the page
    /// with the em box first — ruling 14's ordering — so that the boxes
    /// change no decision it makes.
    #[must_use]
    pub fn finish_held(mut self) -> (TextPage, HeldBoxes) {
        // A span the stream left open ends with it (14.6.2).
        self.read_unread();
        self.flush();

        // The spans whose text no line would carry if a line drawing white
        // space alone were dropped; none on a page read as drawn.
        let texts: &[String] = if self.options.as_drawn {
            &[]
        } else {
            &self.stated_texts
        };
        let spans = SpanTexts::of(texts, &self.lines);
        // Each line, and whether it is horizontal and measured on the page's
        // own axes ([`Frame::Page`]), which option 9 asks of a block's lines.
        let part_of = &mut self.part_of;
        let lines: Vec<(TextLine, bool)> = without_blank_lines(self.lines, &spans, part_of)
            .into_iter()
            .filter_map(|pending| {
                let text: String = pending.chars.iter().map(|c| c.text.as_str()).collect();
                let quad = enclosing(pending.chars.iter().map(|c| c.quad))?;
                let size = pending.chars.iter().map(|c| c.size).fold(0.0f64, f64::max);
                let rtl = match spans.read_for(&pending.chars) {
                    Some(reads) => is_rtl(&reads),
                    None => is_rtl(&text),
                };
                let upright =
                    pending.wmode == WritingMode::Horizontal && pending.frame == Frame::Page;
                Some((
                    TextLine {
                        chars: pending.chars,
                        text,
                        quad,
                        wmode: pending.wmode,
                        rtl,
                        size,
                    },
                    upright,
                ))
            })
            .collect();

        // Blocks: consecutive lines whose vertical gap is no more than about
        // one line height belong together. A cheap heuristic, and the one that
        // matches how paragraphs are actually set.
        let mut blocks: Vec<TextBlock> = Vec::new();
        // Whether every line of each block is upright, block by block.
        let mut upright: Vec<bool> = Vec::new();
        for (line, line_upright) in lines {
            let joins = blocks
                .last()
                .and_then(|b| b.lines.last())
                .is_some_and(|prev| {
                    let (_, py0, _, py1) = prev.quad.bounds();
                    let (_, ly0, _, ly1) = line.quad.bounds();
                    let height = (py1 - py0).max(line.size).max(1.0);
                    let gap = (py0 - ly1).abs().min((ly0 - py1).abs());
                    gap <= height * 1.5
                });

            match (joins, blocks.last_mut(), upright.last_mut()) {
                (true, Some(block), Some(all)) => {
                    block.lines.push(line);
                    *all &= line_upright;
                }
                _ => {
                    blocks.push(TextBlock {
                        quad: line.quad,
                        lines: vec![line],
                        align: None,
                    });
                    upright.push(line_upright);
                }
            }
        }

        // Option 9: a block of upright lines is cut further where a line
        // starts a paragraph by its first-line indent.
        if self.options.indent_breaks {
            blocks = blocks
                .into_iter()
                .zip(upright)
                .flat_map(|(block, upright)| {
                    if upright {
                        cut_at_indents(block.lines)
                    } else {
                        vec![block]
                    }
                })
                .collect();
        }

        for block in &mut blocks {
            if let Some(quad) = enclosing(block.lines.iter().map(|l| l.quad)) {
                block.quad = quad;
            }
            // Once option 9 has cut the blocks: an alignment is a block's.
            block.align = block_alignment(block);
        }

        let mut page = TextPage::new(
            blocks,
            std::mem::take(&mut self.mcid_props),
            std::mem::take(&mut self.stated_texts),
            std::mem::take(&mut self.warnings),
        );
        page.nested = std::mem::take(&mut self.nested);
        (page, std::mem::take(&mut self.held))
    }

    /// Ends the line being collected: as the next starts, at an artifact's
    /// edge, or in [`TextDevice::finish`]. A line that is the rest of the
    /// one before ([`PendingLine::rest`]) is appended to it where the two
    /// read as one left-to-right line ([`mends`]).
    fn flush(&mut self) {
        if let Some(line) = self.current.take() {
            match self.lines.last_mut() {
                Some(before) if line.rest && mends(before, &line) => {
                    before.ends = End::joined(before.ends, line.ends);
                    before.holds_rtl |= line.holds_rtl;
                    before.holds_ltr |= line.holds_ltr;
                    before.within = line.within;
                    before.chars.extend(line.chars);
                }
                _ => self.lines.push(line),
            }
        }
    }
}

/// `lines` without those that draw white space alone, which no reader misses,
/// but for one whose span's text would go with it ([`SpanTexts::unread_on`]).
///
/// **A space drawn by itself between two parts of a right-to-left line is that
/// line's.** A producer that sets such a line in reading order goes back past
/// a word it has drawn, and the glyph it goes back to starts a line of the
/// device's own: `שלום`, then the space to its left, then `עולם`, each in a
/// text object of its own, are three. Ruling 14's reading joins the words
/// again by where they stand, and has no space to read between them unless the
/// line before keeps it. In left-to-right text the pen goes on through the
/// space, so nothing is asked of a line neither side of which holds a
/// right-to-left letter; nor is a space part of a line that goes on in another
/// part of the page, as `part_of` tells them ([`TextDevice::ending_lines_with`]).
fn without_blank_lines(
    lines: Vec<PendingLine>,
    spans: &SpanTexts<'_>,
    part_of: &mut Option<PartOf>,
) -> Vec<PendingLine> {
    let mut kept: Vec<PendingLine> = Vec::with_capacity(lines.len());
    // The lines of white space since the last one kept.
    let mut spaces: Vec<PendingLine> = Vec::new();
    for line in lines.into_iter().filter(|line| !line.chars.is_empty()) {
        if line.is_blank() && !spans.unread_on(&line.chars) {
            spaces.push(line);
            continue;
        }
        let spaces = std::mem::take(&mut spaces);
        if let Some(before) = kept.last_mut().filter(|_| !spaces.is_empty()) {
            if (before.holds_rtl || line.holds_rtl)
                && lead_on(before, &spaces, &line)
                && are_of_one_part(before, &spaces, &line, part_of)
            {
                let chars = spaces.into_iter().flat_map(|space| space.chars);
                before.chars.extend(chars);
            }
        }
        kept.push(line);
    }
    kept
}

/// Whether the lines from `before` to `after` are of one part of the page, those
/// left out whose part `part_of` does not know.
fn are_of_one_part(
    before: &PendingLine,
    spaces: &[PendingLine],
    after: &PendingLine,
    part_of: &mut Option<PartOf>,
) -> bool {
    let Some(part_of) = part_of else {
        return true;
    };
    let lines = [before].into_iter().chain(spaces).chain([after]);
    let mut parts = lines.filter_map(|line| line.within.part_by(part_of));
    let first = parts.next();
    parts.all(|part| Some(part) == first)
}

/// Whether `spaces` lead from the line `before` them to the one `after` them:
/// all on one baseline, each beside what is before it, give or take half an em
/// and overlapping it by no more than half of the shorter of the two.
fn lead_on(before: &PendingLine, spaces: &[PendingLine], after: &PendingLine) -> bool {
    let frame = before.frame;
    let (mut start, mut end, mut size) = before.reach(frame);
    spaces.iter().chain([after]).all(|next| {
        let (from, to, its_size) = next.reach(frame);
        size = size.max(its_size);
        let gap = (from - end).max(start - to);
        let overlap = end.min(to) - start.max(from);
        let shorter = (end - start).min(to - from);
        start = start.min(from);
        end = end.max(to);
        before.wmode == WritingMode::Horizontal
            && next.wmode == WritingMode::Horizontal
            && !before.is_turned_from(next.direction)
            && !before.is_off(next.origin, size)
            && gap <= size.max(1.0) * 0.5
            && overlap <= shorter * 0.5
    })
}

/// `lines`, a block the gap rule made whose lines are all horizontal and on
/// the page's own axes, as the blocks option 9 cuts it into
/// (`docs/design/extraction-options.md`, "9. Paragraph breaks by first-line
/// indent"), each block's quad its first line's until [`TextDevice::finish`]
/// makes it again from its lines'.
///
/// A line's start is its left edge where the device counts it left to right
/// ([`TextLine::rtl`] false) and its right edge where it counts it right to
/// left; it is indented where its start stands at least one em of its own
/// size in from the block's edge on its side — the leftmost left edge of the
/// block's left-to-right lines, or the rightmost right edge of its
/// right-to-left ones. Where the lines that are not indented outnumber the
/// ones that are, the block is cut before every indented line that
/// [`follows`] a line that is not; otherwise — a hanging indent, centred
/// lines, as many of each — it is kept whole.
fn cut_at_indents(lines: Vec<TextLine>) -> Vec<TextBlock> {
    let left = lines
        .iter()
        .filter(|line| !line.rtl)
        .map(|line| line.quad.bounds().0)
        .fold(f64::INFINITY, f64::min);
    let right = lines
        .iter()
        .filter(|line| line.rtl)
        .map(|line| line.quad.bounds().2)
        .fold(f64::NEG_INFINITY, f64::max);
    let indented: Vec<bool> = lines
        .iter()
        .map(|line| {
            let (x0, _, x1, _) = line.quad.bounds();
            if line.rtl {
                right - x1 >= line.size
            } else {
                x0 - left >= line.size
            }
        })
        .collect();
    let deep = indented.iter().filter(|&&indented| indented).count();
    let cut = lines.len() - deep > deep;

    let mut blocks: Vec<TextBlock> = Vec::new();
    for (at, line) in lines.into_iter().enumerate() {
        let starts = cut
            && indented.get(at).copied().unwrap_or(false)
            && at
                .checked_sub(1)
                .and_then(|before| indented.get(before))
                .is_some_and(|&before| !before)
            && blocks
                .last()
                .and_then(|block| block.lines.last())
                .is_some_and(|before| follows(before, &line));
        match blocks.last_mut() {
            Some(block) if !starts => block.lines.push(line),
            _ => blocks.push(TextBlock {
                quad: line.quad,
                lines: vec![line],
                align: None,
            }),
        }
    }
    blocks
}

/// Whether `line` follows `before` (option 9): its first character's origin
/// is below that of `before`'s first character by more than half the larger
/// of their sizes, so two pieces of one row — two cells, a word a gap set
/// apart — are never a paragraph break.
fn follows(before: &TextLine, line: &TextLine) -> bool {
    match (before.chars.first(), line.chars.first()) {
        (Some(above), Some(first)) => {
            above.origin.1 - first.origin.1 > 0.5 * before.size.max(line.size)
        }
        _ => false,
    }
}

/// Which way a glyph's text reads: right to left (a letter of `Bidi_Class`
/// `R` or `AL`, or the ARABIC COMMA — [`reads_right_to_left`]), left to right
/// (any other letter), or neither (digits — an Arabic-Indic one too, which is
/// `AN` — other punctuation, the right-to-left scripts' own among it but for
/// that comma, symbols).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Strong {
    RightToLeft,
    LeftToRight,
    Neither,
}

impl Strong {
    /// The direction of a word holding glyphs of both directions: left to
    /// right if either is, else right to left if either is.
    fn with(self, other: Strong) -> Strong {
        match (self, other) {
            (Strong::LeftToRight, _) | (_, Strong::LeftToRight) => Strong::LeftToRight,
            (Strong::RightToLeft, _) | (_, Strong::RightToLeft) => Strong::RightToLeft,
            _ => Strong::Neither,
        }
    }
}

/// A glyph text's [`Strong`] direction: right to left if any character is,
/// else left to right if any is a letter — or `None` for a glyph of nothing
/// but combining marks and joiners (UAX #29's `Extend`, `Format` and `ZWJ`),
/// which rides on the glyph before it and takes its direction: `ố` drawn as an
/// `o` and two accents is a Latin word's end.
fn strong(text: &str) -> Option<Strong> {
    if text.chars().all(|c| {
        matches!(
            word_break(c),
            WordBreak::Extend | WordBreak::Format | WordBreak::ZWJ
        )
    }) {
        None
    } else if text.chars().any(reads_right_to_left) {
        Some(Strong::RightToLeft)
    } else if text.chars().any(char::is_alphabetic) {
        Some(Strong::LeftToRight)
    } else {
        Some(Strong::Neither)
    }
}

/// How far from where spacing left the pen the next glyph may start and still
/// be carried there ([`Stretch::carries`]), in ems: a rounding, not a gap.
const STRETCH_ROUNDING: f64 = 0.05;

/// **Where spacing left the pen** after a glyph — a word space stretched by
/// justification, or a letter followed by `letter-spacing`.
///
/// A line closed by an `ET` is resumed only where the last glyph's box
/// ended, give or take half an em. A glyph's box ends where its own width
/// does, and 9.4.4 moves the pen on past it by `Tc`, and past a word space by
/// `Tw` as well: resumed from the box alone, a justified line set as one text
/// object per font — its words in the overflow font and its spaces in a
/// standard one, as this engine's EPUB writer sets a book's Arabic — would be
/// cut at every word space justification stretches past half an em. Cut so,
/// a right-to-left line drawn in visual order is read a word at a time in the
/// order the words were drawn, left to right: backwards (a narrowed
/// right-to-left paragraph justified at `margin: 0 35%`). And a line
/// letter-spaced by half an em would be cut where one text object ends and
/// the next begins, at a gap that is the spacing and nothing else:
/// `مُدَّة مُعلِّم.` in monospace at `letter-spacing: 8px`, its full stop
/// drawn left of its word space as UAX #9 draws it, would be cut after the
/// stop and read `مُدَّة مُعلِّم .`.
///
/// **So within right-to-left text spacing carries the pen**
/// ([`Stretch::carries`]), and nowhere else. Every piece a carry joins is one
/// the device would otherwise cut apart, and read apart each reads right: a
/// carry is worth taking only where the line it makes is right-to-left text
/// that ruling 14 reads as such, and every other carry reads wrong a line
/// whose pieces read right apart:
///
/// - carried everywhere, the stretch joins a right-to-left word to a longer
///   Latin run (`hello world שלום`), read by its majority as a left-to-right
///   line, and `The word` to a longer Arabic phrase, read as a right-to-left
///   one;
/// - carried after a right-to-left word into a neutral, the pen goes on into
///   a Latin word the neutral opens — `שָׁלוֹם עוֹלָם <b>(HDAC)</b>.`,
///   `⟨HDAC⟩`, `( עוֹלָם` after `(x) and` — and the line so joined falls into
///   ruling 14's limits;
/// - carried after a word of neutrals, `- ` in `שָׁלוֹם - (HDAC) - עוֹלָם`
///   with no `dir`, it joins the Hebrew after it to a line that holds the
///   Latin, read right to left as its two Hebrew ends say;
/// - carried a little further than the spacing reaches, it crosses from
///   one table cell to the next: `td { letter-spacing: 0.5em }` with
///   `border-spacing: 2px` reads two Hebrew cells as one word, `גדולספר`;
/// - carried after neutrals on a line that holds no left-to-right letter, it
///   joins a neutral the device cut from the Latin text it belongs to, and
///   that starts a line afresh, to the right-to-left word after it — an
///   opening `«`, `"`, `(`, `#` or `...` in a text object of its own, `<i>?!</i>`
///   and its stretched space before `שָׁלוֹם`, a table cell's `[` — and the
///   line reads its mark at the wrong end: `«שָׁלוֹם עוֹלָם»` letter-spaced as
///   `שָׁלוֹם עוֹלָם«`, `<td>[שָׁלוֹם]</td>` as `שָׁלוֹם[`;
/// - carried into an Arabic-Indic digit, which the block table counts as
///   right to left, it reads `(١٢٣)` after a Hebrew word as `٢٣ (١)`, and a
///   search for `١٢٣` finds nothing;
/// - and carried out of or into an ORNATE PARENTHESIS, which is `ON` like
///   `(` but which the table takes in with the Arabic block's punctuation, a
///   `﴿` in a text object of its own goes on into the word after it,
///   `﴿عوامل عدّة﴾` letter-spaced reading `﴾عوامل عدّة﴿`; and the ARABIC
///   PERCENT SIGN, `ET`, so taken in, joins a justified line whole that
///   then reads the sign at its far end.
///
/// So the pen is carried only into a glyph that reads right to left by its
/// own class ([`reads_right_to_left`]), only as far as the spacing reaches,
/// and only after a right-to-left word or, after neutrals, on a line that
/// holds a right-to-left letter **of its own** and no left-to-right one: a
/// line the device starts at a cut holds nothing from before the cut but the
/// word the cut interrupted where the spacing put the next glyph, which
/// counts against a carry and never for one.
/// A left-to-right page is collected exactly as if spacing carried nothing,
/// and so is every line that holds a left-to-right letter but after a
/// right-to-left word on it: the two words of a Hebrew gloss in an English
/// sentence, `peace (עוֹלָם מִלְחָמָה)`, justified, are one piece of
/// right-to-left text as they are in a right-to-left paragraph. A run of
/// neutrals the EPUB writer draws at the start of a right-to-left run, the
/// ` (` of a sans-serif book's Helvetica, is a text object no right-to-left
/// letter precedes, so the writer draws its word space first, where the
/// stretch stays inside it (`paint`'s `opens_with_its_word_space`).
///
/// **A word cut on one baseline goes on into the next piece where the spacing
/// put it.** A word is all of its glyphs since the white space before it; a
/// line the device cut inside a word, at a gap the spacing accounts for
/// ([`Stretch::reaches`]), holds that word's left-to-right letter, if it has
/// one, from its first glyph: `[ŋ̊ə̃] חו`, letter-spaced by half an em and cut
/// before its `]`, does not carry the pen from the `] ` into the Hebrew word.
/// A gap no spacing accounts for — a table cell's, a column's — ends the word
/// as white space does: two cells of a right-to-left table row at
/// `word-spacing: 1em`, `<td>def</td><td>أصبحنا نعرف</td>`, have no white
/// space between them, and the Arabic cell's first drawn glyph starts 4.7 em
/// right of `def`'s end. Taken on into it, `def`'s left-to-right word would
/// take in the Arabic letters drawn after it, the stretched space after them
/// would carry nothing, and the cell would read in two, cut at that space:
/// ruling 14 rejoins two pieces only where they meet end to end.
///
/// **A cut at a word space's stretch is mended once the piece after it
/// ends** (`docs/design/rtl-read-back.md`, "A word space styled apart
/// across a two-em stretch"). Where the carry refuses a gap that a word
/// space's `Tw` accounts for, the line the next glyph starts is the
/// rest of the one before ([`PendingLine::rest`]), and as it ends it is
/// appended to it where the two hold a right-to-left letter of their own and
/// the leftmost and the rightmost of their glyphs that read either way both
/// read left to right ([`mends`]): `αλφα <b>βήτα</b> ספר בית xyz.` at
/// `word-spacing: 2em` with no `dir`, cut at `β` and at the gloss's first
/// drawn glyph, reads `αλφα ` and `βήτα ספר בית xyz.`. The mend waits for
/// the line's far end, which the gap does not show: taken at the gap,
/// `αλφα βήτα ספר בית` is a line with a Hebrew right end, which ruling 14
/// reads by its majority.
#[derive(Clone, Copy, Debug)]
struct Stretch {
    /// Where the pen stood after the glyph, along the line ([`Frame::along`]).
    pen: f64,
    /// Whether the glyph was a word space that `Tw` moved the pen on past:
    /// a code 32 that decodes to white space, under a `Tw` above zero.
    word_space: bool,
}

impl Stretch {
    /// Whether a glyph of direction `next`, drawn at `origin` along the
    /// baseline by a font of `size`, continues `line` from the stretched pen.
    ///
    /// Three things, each of which a carry once crossed (see [`Stretch`]):
    /// the word before the gap reads right to left by a letter of the line's
    /// own, or, after neutrals, the line holds a right-to-left letter of its
    /// own and no left-to-right one; the glyph after the gap is itself right
    /// to left — not a neutral, which says nothing of the word it opens; and
    /// it starts where the spacing left the pen ([`Stretch::reaches`]), so
    /// that a gap the spacing does not account for, a cell's or a column's,
    /// is never carried across. A word a cut on the baseline interrupted, at
    /// a gap the spacing accounts for, counts against a carry — a
    /// left-to-right letter of it is the line's — and never for one; at any
    /// other gap it ended there, and counts for nothing.
    fn carries(self, line: &PendingLine, next: Option<Strong>, origin: f64, size: f64) -> bool {
        let after_its_word = line.word == Some(Strong::RightToLeft) && line.word_rtl;
        let after_neutrals = line.holds_rtl && !line.holds_ltr;
        (after_its_word || after_neutrals)
            && next == Some(Strong::RightToLeft)
            && self.reaches(origin, size)
    }

    /// Whether a glyph drawn at `origin` along the baseline by a font of
    /// `size` starts where the spacing left the pen, give or take
    /// [`STRETCH_ROUNDING`] of an em: a gap the spacing accounts for, and
    /// no other — not a cell's, a column's or a margin's.
    fn reaches(self, origin: f64, size: f64) -> bool {
        (origin - self.pen).abs() <= size.max(1.0) * STRETCH_ROUNDING
    }
}

/// A glyph of a line that reads either way ([`Strong`]), and where its box
/// starts along the line: the nearest place of its corners in the line's
/// [`Frame`], which the rest of a line shares with the line it is the rest
/// of.
#[derive(Clone, Copy, Debug)]
struct End {
    at: f64,
    strong: Strong,
}

impl End {
    /// The leftmost and the rightmost of two sets of ends, `b`'s glyphs
    /// collected after `a`'s. At a tie the earlier glyph is the left one and
    /// the later the right, as `text_order`'s stable sort by where each base
    /// starts puts them.
    fn joined(a: Option<(End, End)>, b: Option<(End, End)>) -> Option<(End, End)> {
        match (a, b) {
            (Some((a_left, a_right)), Some((b_left, b_right))) => Some((
                if b_left.at < a_left.at {
                    b_left
                } else {
                    a_left
                },
                if b_right.at >= a_right.at {
                    b_right
                } else {
                    a_right
                },
            )),
            (ends, None) | (None, ends) => ends,
        }
    }
}

/// Whether `rest`, the rest of `before` ([`PendingLine::rest`]), is appended
/// to it as it ends: where the two hold a right-to-left letter of their own
/// ([`PendingLine::holds_rtl`]) and the leftmost and the rightmost of their
/// glyphs that read either way both read left to right, so that ruling 14
/// reads the line they make by its ends, left to right. Left-to-right text
/// is never joined, nor a line with a right-to-left glyph at either end,
/// which ruling 14 reads by its majority or from the right: `The word` before
/// a longer Arabic phrase, `שלום abcdef <b>עולם</b>` with no `dir`.
fn mends(before: &PendingLine, rest: &PendingLine) -> bool {
    (before.holds_rtl || rest.holds_rtl)
        && End::joined(before.ends, rest.ends).is_some_and(|(left, right)| {
            left.strong == Strong::LeftToRight && right.strong == Strong::LeftToRight
        })
}

/// **The axes a line is measured on** (`docs/design/rtl-read-back.md`, "A
/// line under a half turn"): `u`, the line's direction over its length, and
/// `n`, `u` turned a quarter anticlockwise. A point's place along the line is
/// its dot product with `u`, and across it its dot product with `n`.
///
/// Measured on the page's axes, a line under a half turn runs to the page's
/// left: its pen would stand where its last glyph starts, no [`Stretch`]
/// would be kept, a text object's end would part a glyph gone back along the
/// line past half an em and none gone on, and `backwards` would cut one gone
/// on past three ems and none gone back — `25٪ <b>W</b> ١٢٣ … 2010،` in an
/// Arabic paragraph turned by `rotate(180deg)` at `word-spacing: 1em` would
/// read `25` alone. Measured in its own frame, it is continued and cut as it
/// is unturned.
///
/// A line whose direction is `(a, 0)` with `a > 0` — every unturned line and
/// every one under a positive scale — takes the page's `x` and `y`
/// themselves, not a dot product, so that its lines, characters and order are
/// those the page's axes give, to the bit; so does one whose direction has no
/// finite, non-zero length.
///
/// A vertical line's direction is the one its glyphs go down it by (9.7.4.3),
/// the second column of their transform turned about. An unturned column's is
/// `(0, −1)`, by which a point's place is its `y`, negated, along the column
/// and its `x` across it, to the bit; under a turn each glyph of a column would
/// stand an em off the one before it on the page's axes.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Frame {
    /// The page's own `x` and `y`.
    Page,
    /// `u`, a unit vector along the line.
    Along((f64, f64)),
}

impl Frame {
    /// The frame of a line of `wmode` whose glyphs go on along `direction`:
    /// the first column of its first glyph's transform, or the second turned
    /// about where it is vertical. Its length is the square root of the sum of
    /// squares, which IEEE 754 rounds correctly and so alike on every target
    /// (ruling 4), where `hypot` is rounded as each platform's library rounds
    /// it; a direction too long or too short for its squares to be finite and
    /// above zero is an unturned line's.
    fn of(wmode: WritingMode, (a, b): (f64, f64)) -> Frame {
        let unturned = match wmode {
            WritingMode::Horizontal => Frame::Page,
            WritingMode::Vertical => Frame::Along((0.0, -1.0)),
        };
        if wmode == WritingMode::Horizontal && a > 0.0 && b == 0.0 {
            return unturned;
        }
        let length = (a * a + b * b).sqrt();
        if length.is_finite() && length > 0.0 {
            Frame::Along((a / length, b / length))
        } else {
            unturned
        }
    }

    /// A point's place along the line.
    fn along(self, (x, y): (f64, f64)) -> f64 {
        match self {
            Frame::Page => x,
            Frame::Along((ux, uy)) => x * ux + y * uy,
        }
    }

    /// A point's place across the line, along `n`.
    fn across(self, (x, y): (f64, f64)) -> f64 {
        match self {
            Frame::Page => y,
            Frame::Along((ux, uy)) => y * ux - x * uy,
        }
    }

    /// The point `along` the line and `across` it: the page's own `x` and
    /// `y`, or `along · u + across · n`.
    fn point(self, along: f64, across: f64) -> (f64, f64) {
        match self {
            Frame::Page => (along, across),
            Frame::Along((ux, uy)) => (along * ux - across * uy, along * uy + across * ux),
        }
    }

    /// Where a glyph's box starts and ends along the line: the nearest and
    /// the furthest places of its corners. `bounds` is the quad's
    /// [`Quad::bounds`], which the page's axes read as they always have.
    fn extent(self, quad: &Quad, (x0, _, x1, _): (f64, f64, f64, f64)) -> (f64, f64) {
        match self {
            Frame::Page => (x0, x1.max(x0)),
            Frame::Along(_) => [quad.ll, quad.lr, quad.ul, quad.ur].into_iter().fold(
                (f64::INFINITY, f64::NEG_INFINITY),
                |(lo, hi), corner| {
                    let at = self.along(corner);
                    (lo.min(at), hi.max(at))
                },
            ),
        }
    }
}

/// Whether a character is in one of the right-to-left scripts' blocks — the
/// ranges `DerivedBidiClass.txt` gives `Bidi_Class` `R` or `AL` by default:
/// Hebrew to Arabic Extended-A, whole (U+0590 to U+08FF: Syriac, the Arabic
/// Supplement, Thaana, N'Ko, Samaritan, Mandaic and the Syriac Supplement and
/// Arabic Extended-B among them), the Hebrew and Arabic presentation forms,
/// and the supplementary planes' right-to-left blocks (U+10800 to U+10FFF,
/// Arabic Extended-C and Sogdian among them, and U+1E800 to U+1EFFF, Adlam's).
///
/// By block, for [`is_rtl`]'s count of a line's direction alone, in which a
/// character of another class inside these blocks — an Arabic-Indic digit, a
/// mark, a separator — is counted in with the script it belongs to. Whether
/// spacing carries the pen into a glyph is asked of its own class instead
/// ([`reads_right_to_left`]): carried into an Arabic-Indic digit, which is
/// `AN`, a Hebrew paragraph's `(١٢٣)` would read `٢٣ (١)`.
fn rtl_char(c: char) -> bool {
    let code = u32::from(c);
    (0x0590..=0x08FF).contains(&code)
        || (0xFB1D..=0xFDFF).contains(&code)
        || (0xFE70..=0xFEFF).contains(&code)
        || (0x1_0800..=0x1_0FFF).contains(&code)
        || (0x1_E800..=0x1_EFFF).contains(&code)
}

/// Whether a run of text is predominantly right-to-left.
///
/// Counts strong directional characters: those of the right-to-left
/// scripts' blocks ([`rtl_char`]) against everything with a left-to-right
/// property. Deliberately not a full bidi implementation — reordering is a
/// caller's concern, and reporting the dominant direction is what a text
/// layer needs.
fn is_rtl(text: &str) -> bool {
    let mut rtl = 0usize;
    let mut ltr = 0usize;
    for c in text.chars() {
        if rtl_char(c) {
            rtl += 1;
        } else if c.is_alphabetic() {
            ltr += 1;
        }
    }
    rtl > ltr
}

/// The space [`ExtractionOptions::insert_spaces`] inserts on `line` before a
/// glyph of writing mode `wmode`, em box `quad` and device size `size` that
/// continues it and is not white space, drawn inside the `/ActualText` span
/// `span` or none (`docs/design/extraction-options.md`, "3. No inserted
/// spaces"), or `None`.
///
/// Only on a horizontal line, after a glyph that is not white space: where
/// this glyph's box starts past the furthest place the line's glyphs since
/// its last white space reach ([`PendingLine::word_extent`]), or, for a pen
/// gone back along the line, ends before the nearest, by more than
/// [`INSERTED_SPACE_GAP`] of an em of the larger of its size and the last
/// glyph's. The space's text is U+0020; its quad spans the gap along the
/// line, as tall across it as the last glyph's em box; its origin is the
/// word's edge the gap starts at, on the last glyph's baseline; and it takes
/// the last glyph's size, sequence, font and artifact mark, with no glyph. It
/// is in the last glyph's `/ActualText` span only where this glyph is in it
/// too: a space between a span and what follows it is no part of what the
/// span's text replaces.
fn inserted_space(
    line: &PendingLine,
    quad: &Quad,
    size: f64,
    wmode: WritingMode,
    span: Option<u32>,
) -> Option<TextChar> {
    if wmode != WritingMode::Horizontal {
        return None;
    }
    let (from, to, start) = word_gap(line, quad, size)?;
    let last = line.chars.last()?;
    let frame = line.frame;
    let (low, high) = [last.quad.ll, last.quad.lr, last.quad.ul, last.quad.ur]
        .into_iter()
        .map(|corner| frame.across(corner))
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), at| {
            (low.min(at), high.max(at))
        });
    let space = Quad {
        ll: frame.point(from, low),
        lr: frame.point(to, low),
        ul: frame.point(from, high),
        ur: frame.point(to, high),
    };
    let origin = frame.point(start, frame.across(last.origin));
    (space.is_finite() && origin.0.is_finite() && origin.1.is_finite()).then(|| TextChar {
        text: " ".to_owned(),
        quad: space,
        size: last.size,
        origin,
        mcid: last.mcid,
        stream: last.stream,
        font: last.font.clone(),
        stated: last.stated.filter(|held| Some(*held) == span),
        artifact: last.artifact,
        glyph: None,
        inserted: true,
        show: None,
        // Nothing paints it; it carries the font it takes, and that font's
        // weight.
        flags: if last.flags.contains(CharFlags::BOLD) {
            CharFlags::BOLD
        } else {
            CharFlags::default()
        },
        // It reads as part of the word it follows.
        lang: last.lang.clone(),
    })
}

/// The gap along `line`, a horizontal one, between its word so far and a glyph
/// of em box `quad` and device size `size`, where it is wide enough for a word
/// space ([`INSERTED_SPACE_GAP`]): its nearer and further ends, and the one the
/// word ends at.
fn word_gap(line: &PendingLine, quad: &Quad, size: f64) -> Option<(f64, f64, f64)> {
    if line.wmode != WritingMode::Horizontal {
        return None;
    }
    let (word_near, word_far) = line.word_extent?;
    let threshold = INSERTED_SPACE_GAP * line.chars.last()?.size.max(size);
    let (near, far) = line.frame.extent(quad, quad.bounds());
    if near - word_far > threshold {
        Some((word_far, near, word_far))
    } else if word_near - far > threshold {
        Some((far, word_near, word_near))
    } else {
        None
    }
}

fn enclosing(quads: impl Iterator<Item = Quad>) -> Option<Quad> {
    let mut bounds: Option<(f64, f64, f64, f64)> = None;
    for quad in quads {
        if !quad.is_finite() {
            continue;
        }
        let (x0, y0, x1, y1) = quad.bounds();
        bounds = Some(match bounds {
            None => (x0, y0, x1, y1),
            Some((ax0, ay0, ax1, ay1)) => (ax0.min(x0), ay0.min(y0), ax1.max(x1), ay1.max(y1)),
        });
    }
    let (x0, y0, x1, y1) = bounds?;
    Some(Quad {
        ul: (x0, y1),
        ur: (x1, y1),
        ll: (x0, y0),
        lr: (x1, y0),
    })
}

impl Device for TextDevice {
    /// 14.8.2.2: an artifact is *"a graphics object that is not part of the
    /// author's original content"* — a running head, a rule, a generated list
    /// marker — and 14.8.2's whole point is that it is **excluded** from the
    /// logical content a consumer reads.
    ///
    /// So text inside one is not extracted, and the asymmetry with the
    /// renderer is deliberate and is the reason the tag is passed at all: an
    /// artifact is drawn and not read, and an invisible optional-content layer
    /// is read and not drawn.
    fn begin_marked_content(
        &mut self,
        tag: &[u8],
        _visible: bool,
        _hidden_layer: Option<&str>,
        props: Option<&MarkedProps>,
    ) {
        let artifact = tag == b"Artifact";
        // 14.7.4.2's `/MCID` is recorded even for an artifact scope. A
        // producer that tags an artifact is writing something malformed, and
        // dropping the identifier here would make it an *orphan* in the
        // structured view — a character the structure tree claims and
        // extraction cannot find — rather than what it is, which is content
        // 14.8.2.2 excludes. The glyphs are still dropped; only the
        // bookkeeping is honest about why.
        let key = props.and_then(|p| p.mcid.map(|mcid| (p.stream, mcid)));
        if let Some(key) = key {
            self.mcids.push(key);
            if let Some(props) = props.filter(|p| p.mcid.is_some()) {
                if self.mcid_props.len() < MAX_MCID_PROPS {
                    self.mcid_props.entry(key).or_insert_with(|| props.clone());
                }
            }
        }
        // 14.9.4: a span's `/ActualText` replaces what it encloses, with an
        // `/MCID` on the same list or without one.
        let stated = props
            .and_then(|p| p.actual_text.as_ref())
            .filter(|_| self.stated_texts.len() < MAX_STATED);
        if let Some(text) = stated {
            let at = u32::try_from(self.stated_texts.len()).unwrap_or(u32::MAX);
            self.stated_texts.push(text.clone());
            if self.stated.is_empty() {
                self.unread.clear();
                self.span_reads = false;
            }
            self.stated.push(at);
        }
        // 14.9.2: a scope's `/Lang` holds for what it encloses, with an
        // `/MCID` on the same list or without one; an empty one is kept, a
        // statement that the language is unknown.
        let lang = props.and_then(|p| p.lang.as_deref());
        if let Some(lang) = lang {
            self.langs.push(Arc::from(lang));
        }
        self.scopes.push(Scope {
            artifact,
            carried_mcid: key.is_some(),
            carried_stated: stated.is_some(),
            carried_lang: lang.is_some(),
        });
        if artifact {
            // A line may not straddle the boundary: the artifact's glyphs are
            // dropped, and the ones before it must not be joined to the ones
            // after as though nothing had been between them; or they are kept,
            // and are lines of their own.
            self.end(Ended::Line);
            self.artifacts += 1;
        }
    }

    fn end_marked_content(&mut self) {
        let Some(scope) = self.scopes.pop() else {
            return;
        };
        if scope.carried_mcid {
            self.mcids.pop();
        }
        if scope.carried_stated {
            self.stated.pop();
            if self.stated.is_empty() {
                self.read_unread();
            }
        }
        if scope.carried_lang {
            self.langs.pop();
        }
        if scope.artifact {
            self.end(Ended::Line);
            self.artifacts = self.artifacts.saturating_sub(1);
        }
    }

    /// 9.6.4: a Type 3 glyph stands for its text as any glyph does, though
    /// what it draws is its procedure's; it is read where it is placed, as a
    /// shown glyph is, and a code that maps to nothing adds nothing and is
    /// reported, as a shown glyph's is.
    fn show_type3_glyph(&mut self, glyph: &Glyph, state: &GraphicsState) {
        self.show(glyph, state, true);
    }

    fn show_glyph(&mut self, glyph: &Glyph, state: &GraphicsState) {
        self.show(glyph, state, false);
    }

    fn clip_path(&mut self, path: &[PathSegment], _state: &GraphicsState, _even_odd: bool) {
        self.clips.add(path);
    }

    fn save_state(&mut self) {
        self.clips.save();
    }

    fn restore_state(&mut self) {
        self.clips.restore();
    }

    /// Every form is read, as the trait's default reads it; its clip is put
    /// back as it was where it ends (8.10.2).
    fn begin_form(&mut self, _id: u64, _name: &[u8]) -> bool {
        self.clips.begin_form();
        true
    }

    fn end_form(&mut self, _id: u64) {
        self.clips.end_form();
    }

    /// The glyph a code with no text selects, where a fallback stands for
    /// it ([`Unmapped::Glyph`]), each glyph's extent, where a box option
    /// builds a box from it ([`CharBoxes`]), or that of each with no text,
    /// where spaces are inserted in gaps
    /// ([`ExtractionOptions::insert_spaces`]), and what its outline reads as,
    /// where the options match outlines
    /// ([`ExtractionOptions::match_outlines`]), so the default reading parses
    /// no font program; and always the operator that showed each glyph, which
    /// the interpreter counts and reads nothing for.
    fn glyph_queries(&self) -> GlyphQueries {
        GlyphQueries {
            unmapped_glyph_ids: self.options.unmapped == Unmapped::Glyph,
            extents: self.options.boxes != CharBoxes::EmBox,
            // What draws and reads as nothing is no gap between two words
            // ([`TextDevice::pass_over`]).
            unmapped_extents: self.options.insert_spaces,
            // Every character says which operator drew it
            // ([`TextChar::show`]), what a writer's unmerged spans read.
            shows: true,
            outline_matches: self.options.match_outlines,
        }
    }

    fn begin_text(&mut self) {
        self.clips.begin_text();
    }

    fn end_text(&mut self) {
        // **A text object's end is not a line break.** It was, until gap 31's
        // milestone 9 made this build produce the counter-example: a PDF string
        // is bytes in *one* font, so `css-fonts-4` §5.3's per-character
        // matching turns one paragraph into one `BT … ET` object per stretch of
        // characters sharing a face — and a rule that broke a line at every
        // `ET` broke that paragraph wherever its font changed, which is
        // wherever the fallback did its job. It is not an EPUB-only shape: a
        // producer that emits a text object per styled span writes the same
        // page, and every bold word in the middle of a sentence is one.
        //
        // What an `ET` does mean is that the pen is put down. So the line is
        // held open and the next glyph has to **continue** it — same baseline,
        // same direction, and within half an em of where the last one ended —
        // rather than merely land somewhere on the same line, which is what two
        // cells of a table row do.
        self.end(Ended::Object);
        // 9.3.6: the glyphs a clipping mode showed join the clip here.
        self.clips.end_text();
    }
}

impl TextDevice {
    /// A glyph shown, a Type 3 glyph's report where `type3` says so: its
    /// character, on the line it continues or one of its own.
    fn show(&mut self, glyph: &Glyph, state: &GraphicsState, type3: bool) {
        // Every glyph handed counts toward the next one's place, the ones
        // dropped among them ([`TextChar::glyph`]); and every glyph shown in
        // a clipping mode clips at the text object's end, whatever reads it,
        // but one of a Type 3 font, which no mode has an effect on (9.3.6).
        let ordinal = self.shown;
        self.shown = self.shown.saturating_add(1);
        if !type3 {
            self.clips.show(state.text.render_mode);
        }
        if self.artifacts > 0 && !self.keep_artifacts {
            return;
        }
        if let Some(found) = glyph.outline_match {
            let code = glyph.code;
            self.warn(match found {
                OutlineMatch::Matched => TextWarning::MatchedByOutline {
                    code,
                    text: glyph.text.clone(),
                },
                OutlineMatch::Ambiguous => TextWarning::OutlineAmbiguous { code },
                OutlineMatch::Capped => TextWarning::OutlineSearchCapped { code },
            });
        }
        // 9.10.2: a code no `/ToUnicode` entry and no encoding names stands
        // for no text this build can read. It is said, once a code, before
        // the glyph is dropped: a page with text that could not be decoded
        // must not read as a page with less text (ruling 2). A caller who
        // asked for a fallback has the glyph kept, standing for its code or
        // its glyph ([`Unmapped`]); and one inside an `/ActualText` span is
        // kept for what the span states ([`TextDevice::show_unread`]).
        let fallback: String;
        let text: &str = if glyph.text.is_empty() {
            self.warn(TextWarning::UnmappedCode { code: glyph.code });
            let Some(stands_for) = self.options.unmapped.text(glyph.code, glyph.glyph_id) else {
                self.show_unread(glyph, state, type3, ordinal);
                return;
            };
            fallback = stands_for.to_string();
            &fallback
        } else {
            &glyph.text
        };
        if !glyph.transform.is_finite() {
            return;
        }
        let shown = self.shown_here(glyph, state, type3, ordinal);
        self.place(glyph, text, Reads::of(text), shown);
    }

    /// Ends what `ended` says, after the last glyph held of a span
    /// ([`Unread`]) where one is, and on the line being built otherwise.
    fn end(&mut self, ended: Ended) {
        if let Some(held) = self.unread.last_mut() {
            held.ended = held.ended.max(Some(ended));
            return;
        }
        match ended {
            Ended::Object => {
                if let Some(line) = &mut self.current {
                    line.closed = true;
                }
            }
            Ended::Line => self.flush(),
        }
    }

    /// A glyph shown whose code maps to no text: kept inside an
    /// `/ActualText` span, on a page whose spans' texts are read, and dropped
    /// outside one.
    ///
    /// In a span stating something, it is held for the span's text to stand
    /// on where no glyph of the span reads ([`Unread`]). In a span stating
    /// nothing — around the tatweels a justified line is elongated with, or
    /// the dotted circle under a mark that has no letter — no glyph stands
    /// for anything whatever its code maps to, and each is a character with
    /// no text, so that the line's pen moves over it as over one whose code
    /// does map to something.
    fn show_unread(&mut self, glyph: &Glyph, state: &GraphicsState, type3: bool, ordinal: u32) {
        if !glyph.transform.is_finite() {
            return;
        }
        let states_nothing = self
            .stated
            .first()
            .filter(|_| !self.options.as_drawn)
            .and_then(|span| self.stated_texts.get(usize::try_from(*span).ok()?))
            .map(String::is_empty);
        let Some(states_nothing) = states_nothing.filter(|nothing| *nothing || !self.span_reads)
        else {
            self.pass_over(glyph);
            return;
        };
        let shown = self.shown_here(glyph, state, type3, ordinal);
        if states_nothing {
            self.place(glyph, "", Reads::of(""), shown);
        } else {
            self.unread.push(Unread {
                glyph: glyph.clone(),
                shown,
                ended: None,
            });
        }
    }

    /// Takes `glyph`, which reads as nothing and becomes no character, into
    /// the word it stands beside, where it draws something: a syllable drawn
    /// as several glyphs of which one says all of it has no gap where the
    /// others stand ([`ExtractionOptions::insert_spaces`]). One past a gap of
    /// its own leaves the gap as it is, and one that draws nothing is a gap.
    fn pass_over(&mut self, glyph: &Glyph) {
        let is_drawn = glyph.extent.as_ref().is_some_and(|it| it.ink.is_some());
        if !self.options.insert_spaces || !is_drawn || glyph.vertical {
            return;
        }
        let Some(line) = &mut self.current else {
            return;
        };
        let t = &glyph.transform;
        let quad = em_box(t, em_extent(glyph.advance, glyph.size, false));
        let anchor = glyph.baseline.unwrap_or((t.e, t.f));
        let clip = self.options.clip;
        if !quad.is_finite()
            || line.is_turned_from((t.a, t.b))
            || line.is_off(anchor, t.expansion())
            || !clip.is_none_or(|clip| inside(clip, &quad))
            || word_gap(line, &quad, t.expansion()).is_some()
        {
            return;
        }
        let (near, far) = line.frame.extent(&quad, quad.bounds());
        line.word_extent = line
            .word_extent
            .map(|(low, high)| (low.min(near), high.max(far)));
    }

    /// What `glyph`, the glyph at place `ordinal`, takes from where it is
    /// shown ([`Shown`]).
    fn shown_here(&self, glyph: &Glyph, state: &GraphicsState, type3: bool, ordinal: u32) -> Shown {
        let inner = self.stated.get(1..).unwrap_or_default();
        Shown {
            ordinal,
            sequence: self.mcids.last().copied(),
            stated: self.stated.first().copied(),
            nested: inner.get(..MAX_NESTED_SPANS).unwrap_or(inner).to_vec(),
            artifact: self.artifacts > 0,
            lang: self.langs.last().cloned(),
            clip: self.clips.clip(),
            spacing: (state.text.char_spacing, state.text.word_spacing),
            flags: painted(glyph, state, glyph.transform.expansion(), type3),
        }
    }

    /// A glyph of the outermost span reads as something, so its text stands
    /// on that one: the glyphs held before it are dropped, and what ended
    /// among them ends the line it would join.
    fn drop_unread(&mut self) {
        self.span_reads = true;
        let held = std::mem::take(&mut self.unread);
        for unread in &held {
            self.pass_over(&unread.glyph);
        }
        if let Some(ended) = held.iter().filter_map(|unread| unread.ended).max() {
            self.end(ended);
        }
    }

    /// Ends the outermost span: the glyphs of it held become characters with
    /// no text, which its text is put on ([`Unread`]), none being held where
    /// one of its glyphs read.
    fn read_unread(&mut self) {
        let held = std::mem::take(&mut self.unread);
        let Some(reads) = held
            .first()
            .and_then(|first| first.shown.stated)
            .and_then(|span| self.stated_texts.get(usize::try_from(span).ok()?))
            .map(|text| Reads::of(text))
        else {
            return;
        };
        for Unread {
            glyph,
            shown,
            ended,
        } in held
        {
            self.place(&glyph, "", reads, shown);
            if let Some(ended) = ended {
                self.end(ended);
            }
        }
    }

    /// The character `glyph` is, its text `text` and read as `reads`, put on
    /// the line it continues or one of its own. It is none where its box is
    /// no number, or outside the rectangle asked for (option 8).
    fn place(&mut self, glyph: &Glyph, text: &str, reads: Reads, shown: Shown) {
        // The glyph's em box: the advance wide, 0.8 of an em above the
        // baseline and 0.2 below, which is close enough for a selection
        // rectangle and needs no font program to compute. Every decision the
        // device makes reads it, under every box option
        // (`docs/design/extraction-options.md`, "The em box").
        let t = &glyph.transform;
        let (w, h) = em_extent(glyph.advance, glyph.size, glyph.vertical);
        let quad = em_box(t, (w, h));
        if !quad.is_finite() {
            return;
        }
        // The box the caller asked for, held apart until ruling 14 has read
        // the page with the em box ([`HeldBoxes`]).
        let asked = self.options.boxes.quad(glyph, w, h).filter(Quad::is_finite);
        // Option 8: a glyph whose reported box's centre is outside the
        // rectangle is no character, joins no line and moves no pen.
        if let Some(clip) = self.options.clip {
            if !inside(clip, asked.as_ref().unwrap_or(&quad)) {
                return;
            }
        }
        if shown.stated.is_some() && !text.is_empty() && !self.span_reads {
            self.drop_unread();
        }

        let origin = (t.e, t.f);
        // Which line this glyph belongs to is asked at the **baseline**: 9.4.3's
        // `Ts` displaces the glyph and leaves the pen where it was, so a
        // superscript marker, a subscript and a `GPOS` mark raised onto its base
        // are all on the line they interrupt. Without this a base-mark-base
        // sequence splits the line twice — once where the rise starts and once
        // where it returns to zero, because `line.origin` below is the previous
        // glyph's.
        //
        // The rule considered and **rejected** is *"a zero-advance glyph never
        // starts a line"*. It is not equivalent and it is not safe: a producer
        // that writes every `/W` as zero and positions with `TJ` is in the
        // corpus, and that rule would collapse such a page into one line. The
        // baseline rule is **monotone** — it changes nothing when the rise is
        // zero, so it can only join lines a `Ts` splits today and can never
        // split a line that is joined.
        //
        // `quad` and [`TextChar::origin`] keep the risen position, which is
        // where the ink is, so nothing a caller reports moves.
        let anchor = glyph.baseline.unwrap_or(origin);
        // The transform already carries the font size (9.4.4 builds it from
        // `Tf`), so its expansion *is* the device-space size. Multiplying by
        // `glyph.size` again would square it.
        let size = t.expansion();
        let wmode = if glyph.vertical {
            WritingMode::Vertical
        } else {
            WritingMode::Horizontal
        };
        let direction = (t.a, t.b);

        let (starts_new_line, word, rest) = match &self.current {
            None => (true, None, false),
            Some(line) => {
                let same_font = line.font_id == glyph.font_id;
                // A glyph continues the line when it runs the same way and sits
                // near where the previous one ended — measured in the line's own
                // frame ([`Frame`]): along it and across it.
                let frame = line.frame;
                let turned = line.is_turned_from(direction);
                let expected_gap = size.max(1.0) * 3.0;
                let far = line.is_off(anchor, size);
                let backwards = frame.along(anchor) + expected_gap < frame.along(line.origin);
                // A line that an `ET` closed is resumed only where the last one
                // stopped. Half an em of slack, which is a space and is not a
                // column: two cells of a table row sit on one baseline and are
                // two lines, and a paragraph that changed font mid-word is one.
                let slack = size.max(1.0) * 0.5;
                let along = frame.along(match wmode {
                    WritingMode::Horizontal => origin,
                    WritingMode::Vertical => anchor,
                });
                let carried = wmode == WritingMode::Horizontal
                    && line
                        .stretched
                        .is_some_and(|stretch| stretch.carries(line, reads.strong, along, size));
                let disjoint = line.closed && !carried && along > line.pen + slack;
                let elsewhere = turned || far || backwards || (line.wmode != wmode && !same_font);
                // A line cut only where the pen moved on along the same
                // baseline goes on with the word its last glyph was in, unless
                // white space ended it or a gap no spacing accounts for did:
                // `[ŋ̊ə̃]` letter-spaced by half an em and cut before its `]`
                // is still one left-to-right word, and the `]` begins a line
                // that holds it, but a table cell that starts past where the
                // spacing left the pen begins a word of its own ([`Stretch`]).
                let spaced = wmode == WritingMode::Horizontal
                    && line
                        .stretched
                        .is_some_and(|stretch| stretch.reaches(along, size));
                let word = if elsewhere || !line.in_word || (disjoint && !spaced) {
                    None
                } else {
                    line.word
                };
                // A cut for the slack alone, after a word space `Tw` moved
                // the pen on past, at a glyph that starts where the stretch
                // left the pen and is not carried: the line it starts is the
                // rest of this one ([`PendingLine::rest`]).
                let rest = !elsewhere
                    && disjoint
                    && spaced
                    && line.stretched.is_some_and(|stretch| stretch.word_space);
                (elsewhere || disjoint, word, rest)
            }
        };
        // A line ends with the part of the page it is in, and what is of
        // another begins afresh ([`TextDevice::ending_lines_with`]).
        let goes_on = !starts_new_line || word.is_some() || rest;
        let within = goes_on.then(|| self.going_on(shown.sequence)).flatten();
        let (starts_new_line, word, rest) = match within {
            Some(_) => (starts_new_line, word, rest),
            None => (true, None, false),
        };
        let within = within.unwrap_or(Within::of(shown.sequence));

        if starts_new_line {
            // The rest of a line is measured in the frame of the line it is
            // the rest of ([`PendingLine::frame`]).
            let frame = match &self.current {
                Some(before) if rest => before.frame,
                _ => match wmode {
                    WritingMode::Horizontal => Frame::of(wmode, direction),
                    WritingMode::Vertical => Frame::of(wmode, (-t.c, -t.d)),
                },
            };
            self.flush();
            self.current = Some(PendingLine {
                chars: Vec::new(),
                wmode,
                direction,
                frame,
                origin: anchor,
                pen: frame.along(anchor),
                font_id: glyph.font_id,
                within,
                closed: false,
                stretched: None,
                holds_ltr: word == Some(Strong::LeftToRight),
                holds_rtl: false,
                word,
                word_rtl: false,
                in_word: word.is_some(),
                word_extent: None,
                rest,
                ends: None,
            });
        }

        if let Some(line) = &mut self.current {
            let blank = reads.blank;
            // Option 3 (`docs/design/extraction-options.md`): a space before
            // a glyph that continues the line past a word space's width from
            // the word before it, with no white space drawn between.
            if self.options.insert_spaces && !starts_new_line && !blank {
                if let Some(mut space) = inserted_space(line, &quad, size, wmode, shown.stated) {
                    space.flags.insert(shown.clip.flag(&space.quad));
                    line.chars.push(space);
                    line.in_word = false;
                    line.word_extent = None;
                }
            }
            line.origin = anchor;
            line.font_id = glyph.font_id;
            line.within = within;
            line.closed = false;
            let bounds = quad.bounds();
            let (nearest, furthest) = line.frame.extent(&quad, bounds);
            line.pen = match wmode {
                WritingMode::Horizontal => furthest,
                WritingMode::Vertical => {
                    let down = t.apply(0.0, -h);
                    let next = (anchor.0 + down.0 - origin.0, anchor.1 + down.1 - origin.1);
                    line.frame.along(next)
                }
            };
            line.word_extent = if blank {
                None
            } else {
                Some(line.word_extent.map_or((nearest, furthest), |(low, high)| {
                    (low.min(nearest), high.max(furthest))
                }))
            };
            // The word this glyph is in, taken whole: `(HDAC).` holds a
            // left-to-right letter whatever its last glyph. A space ends it; a
            // mark or a joiner belongs to the word before it.
            if blank {
                line.in_word = false;
            } else if let Some(own) = reads.strong {
                let rtl = own == Strong::RightToLeft;
                (line.word, line.word_rtl) = match line.word {
                    Some(word) if line.in_word => (Some(word.with(own)), line.word_rtl || rtl),
                    _ => (Some(own), rtl),
                };
                line.in_word = true;
                line.holds_ltr |= own == Strong::LeftToRight;
                line.holds_rtl |= rtl;
                if own != Strong::Neither {
                    let end = End {
                        at: nearest,
                        strong: own,
                    };
                    line.ends = End::joined(line.ends, Some((end, end)));
                }
            }
            line.stretched = match wmode {
                // 9.4.4: `tx = (w0 × Tfs + Tc + Tw) × Th`, which is
                // `w0 + (Tc + Tw) / Tfs` in glyph space; `Tw` where the
                // interpreter moves the pen by it, after a single byte 32
                // (9.3.3), and only where that decodes to white space — not
                // after a letter a font draws at code 32, after which the pen
                // moves on by `Tw` all the same.
                WritingMode::Horizontal if line.word.is_some() => {
                    let (tc, tw) = shown.spacing;
                    let tw = if glyph.word_spaced && blank { tw } else { 0.0 };
                    let spacing = (tc + tw) / glyph.size;
                    let advance = em_advance(glyph.advance, glyph.size);
                    let at = line.frame.along(t.apply(advance + spacing, 0.0));
                    (at.is_finite() && at > line.pen).then_some(Stretch {
                        pen: at,
                        word_space: tw > 0.0,
                    })
                }
                _ => None,
            };
            if let Some(asked) = asked {
                self.held.hold(shown.ordinal, shown.stated, asked);
            }
            if !shown.nested.is_empty() {
                self.nested.insert(shown.ordinal, shown.nested);
            }
            line.chars.push(TextChar {
                inserted: false,
                text: text.to_owned(),
                quad,
                size,
                origin,
                mcid: shown.sequence.map(|(_, mcid)| mcid),
                stream: shown.sequence.map_or(0, |(stream, _)| stream),
                font: glyph.font_name.clone(),
                stated: shown.stated,
                artifact: shown.artifact,
                glyph: Some(shown.ordinal),
                show: glyph.show,
                flags: shown.flags.union(shown.clip.flag(&quad)),
                lang: shown.lang,
            });
        }
    }
}

/// What the page's `/ActualText` spans state for characters that read as
/// nothing, or as white space alone, of [`TextDevice::finish_held`]'s lines.
struct SpanTexts<'a> {
    texts: &'a [String],
    /// Whether the span states something more than white space and none of
    /// its characters, on any line, reads as more.
    unread: Vec<bool>,
}

impl<'a> SpanTexts<'a> {
    fn of(texts: &'a [String], lines: &[PendingLine]) -> SpanTexts<'a> {
        let states = |text: &String| !text.chars().all(char::is_whitespace);
        let mut unread: Vec<bool> = texts.iter().map(states).collect();
        if unread.contains(&true) {
            for c in lines.iter().flat_map(|line| line.chars.iter()) {
                let Some(slot) = c.stated.and_then(|span| unread.get_mut(span as usize)) else {
                    continue;
                };
                *slot = *slot && c.text.chars().all(char::is_whitespace);
            }
        }
        SpanTexts { texts, unread }
    }

    /// Whether dropping a line of these characters would lose a span's text.
    fn unread_on(&self, chars: &[TextChar]) -> bool {
        chars
            .iter()
            .filter_map(|c| c.stated)
            .any(|span| self.unread.get(span as usize).copied().unwrap_or(false))
    }

    /// The text a line of `chars` reads as where a character of it reads as
    /// nothing: each such character's span's text, once, among the others'
    /// own; `None` where every character has a text.
    fn read_for(&self, chars: &[TextChar]) -> Option<String> {
        if chars.iter().all(|c| !c.text.is_empty()) {
            return None;
        }
        let mut out = String::new();
        let mut placed = BTreeSet::new();
        for c in chars {
            match c.stated.filter(|_| c.text.is_empty()) {
                Some(span) if placed.insert(span) => {
                    out.push_str(self.texts.get(span as usize).map_or("", String::as_str));
                }
                Some(_) => {}
                None => out.push_str(&c.text),
            }
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::GlyphExtent;
    use crate::state::Matrix;

    /// A path is a rectangle where it is one axis-aligned rectangle, closed
    /// or not; a triangle is none, and a clip of two rectangles is shaped.
    #[test]
    fn a_rectangle_is_recognised_and_a_triangle_is_not() {
        let rect_path = |x0: f64, y0: f64, x1: f64, y1: f64| {
            vec![
                PathSegment::MoveTo { x: x0, y: y0 },
                PathSegment::LineTo { x: x1, y: y0 },
                PathSegment::LineTo { x: x1, y: y1 },
                PathSegment::LineTo { x: x0, y: y1 },
                PathSegment::Close,
            ]
        };
        assert_eq!(
            rectangle(&rect_path(1.0, 2.0, 5.0, 9.0)),
            Some((1.0, 2.0, 5.0, 9.0))
        );
        let triangle = [
            PathSegment::MoveTo { x: 0.0, y: 0.0 },
            PathSegment::LineTo { x: 4.0, y: 0.0 },
            PathSegment::LineTo { x: 0.0, y: 4.0 },
            PathSegment::Close,
        ];
        assert_eq!(rectangle(&triangle), None);
        assert_eq!(
            Clip::of_path(&rect_path(1.0, 2.0, 5.0, 9.0)),
            Clip::Rect(1.0, 2.0, 5.0, 9.0)
        );
        assert_eq!(Clip::of_path(&triangle), Clip::Shaped);
        let mut two = rect_path(0.0, 0.0, 1.0, 1.0);
        two.extend(rect_path(2.0, 2.0, 3.0, 3.0));
        assert_eq!(Clip::of_path(&two), Clip::Shaped);
    }

    /// The clip stack intersects each clip added, puts the saved one back at
    /// `Q`, and puts a form's clip and depth back where it ends, whatever
    /// the form left open; a text object that showed a clipping glyph leaves
    /// the clip shaped at its `ET`, until the `Q` that restores it, and one
    /// inside another at its own.
    #[test]
    fn the_clip_stack_keeps_the_clip_in_force() {
        let rect = |x0: f64, y0: f64, x1: f64, y1: f64| {
            vec![
                PathSegment::MoveTo { x: x0, y: y0 },
                PathSegment::LineTo { x: x1, y: y0 },
                PathSegment::LineTo { x: x1, y: y1 },
                PathSegment::LineTo { x: x0, y: y1 },
                PathSegment::Close,
            ]
        };
        let mut clips = ClipStack::default();
        assert_eq!(clips.clip(), Clip::Open);
        clips.save();
        clips.add(&rect(0.0, 0.0, 100.0, 100.0));
        clips.save();
        clips.add(&rect(50.0, 50.0, 200.0, 200.0));
        assert_eq!(clips.clip(), Clip::Rect(50.0, 50.0, 100.0, 100.0));
        clips.restore();
        assert_eq!(clips.clip(), Clip::Rect(0.0, 0.0, 100.0, 100.0));
        clips.begin_form();
        clips.add(&rect(10.0, 10.0, 20.0, 20.0));
        clips.save();
        clips.save();
        clips.end_form();
        assert_eq!(clips.clip(), Clip::Rect(0.0, 0.0, 100.0, 100.0));
        clips.save();
        clips.show(TextRenderMode::Fill);
        clips.end_text();
        assert_eq!(clips.clip(), Clip::Rect(0.0, 0.0, 100.0, 100.0));
        clips.show(TextRenderMode::Clip);
        assert_eq!(
            clips.clip(),
            Clip::Rect(0.0, 0.0, 100.0, 100.0),
            "not before ET"
        );
        clips.end_text();
        assert_eq!(clips.clip(), Clip::Shaped);
        clips.restore();
        assert_eq!(clips.clip(), Clip::Rect(0.0, 0.0, 100.0, 100.0));
        clips.save();
        clips.begin_text();
        clips.show(TextRenderMode::Clip);
        for shows in [TextRenderMode::Fill, TextRenderMode::Clip] {
            clips.begin_form();
            clips.begin_text();
            clips.show(shows);
            clips.end_text();
            assert_eq!(clips.clip() == Clip::Shaped, shows.clips());
            clips.begin_text();
            clips.show(TextRenderMode::Clip);
            clips.end_form();
            assert_eq!(clips.clip(), Clip::Rect(0.0, 0.0, 100.0, 100.0));
        }
        clips.end_text();
        assert_eq!(clips.clip(), Clip::Shaped);
        clips.restore();
        clips.restore();
        assert_eq!(clips.clip(), Clip::Open);
        let quad = Quad {
            ll: (10.0, 10.0),
            lr: (20.0, 10.0),
            ul: (10.0, 20.0),
            ur: (20.0, 20.0),
        };
        assert_eq!(Clip::Open.flag(&quad), CharFlags::default());
        assert_eq!(
            Clip::Rect(0.0, 0.0, 15.0, 15.0).flag(&quad),
            CharFlags::default()
        );
        assert_eq!(
            Clip::Rect(0.0, 0.0, 14.0, 15.0).flag(&quad),
            CharFlags::CLIPPED
        );
        assert_eq!(
            Clip::Rect(1.0, 1.0, 0.0, 0.0).flag(&quad),
            CharFlags::CLIPPED,
            "empty"
        );
        assert_eq!(Clip::Shaped.flag(&quad), CharFlags::CLIP_UNKNOWN);
    }

    fn glyph(text: &str, x: f64, y: f64, size: f64) -> Glyph {
        Glyph {
            bold: false,
            code: text.chars().next().map_or(0, u32::from),
            text: text.to_string(),
            transform: Matrix {
                a: size,
                b: 0.0,
                c: 0.0,
                d: size,
                e: x,
                f: y,
            },
            baseline: None,
            advance: size * 0.5,
            word_spaced: text.starts_with(' '),
            size,
            vertical: false,
            font_id: 1,
            font_name: None,
            glyph_id: None,
            outline_match: None,
            extent: None,
            show: None,
        }
    }

    fn page(glyphs: &[Glyph]) -> TextPage {
        let mut d = TextDevice::new();
        let state = GraphicsState::new(Matrix::IDENTITY);
        for g in glyphs {
            d.show_glyph(g, &state);
        }
        d.finish()
    }

    /// A glyph's em box is the box of the character it is read as, whichever way its text
    /// runs.
    #[test]
    fn a_glyphs_em_box_is_its_characters() {
        let turned = Matrix {
            a: 0.0,
            b: 12.0,
            c: -12.0,
            d: 0.0,
            e: 50.0,
            f: 60.0,
        };
        for (vertical, transform) in [
            (false, Matrix::IDENTITY.then(&turned)),
            (false, glyph("a", 5.0, 7.0, 10.0).transform),
            (true, glyph("a", 5.0, 7.0, 10.0).transform),
        ] {
            let glyph = Glyph {
                vertical,
                transform,
                ..glyph("a", 0.0, 0.0, 10.0)
            };
            let read = page(std::slice::from_ref(&glyph));
            assert_eq!(read.blocks[0].lines[0].chars[0].quad, glyph.em_box());
        }
    }

    /// 14.8.2.2's artifact: drawn, and **not** part of the logical content.
    ///
    /// Three claims, because three different mistakes give three different
    /// answers: the artifact's own glyphs are dropped, the glyphs either side
    /// of it are kept, and they are not joined into one line across the hole.
    #[test]
    fn an_artifact_is_drawn_and_is_not_extracted() {
        let mut d = TextDevice::new();
        let state = GraphicsState::new(Matrix::IDENTITY);
        d.show_glyph(&glyph("a", 0.0, 700.0, 10.0), &state);
        d.begin_marked_content(b"Artifact", true, None, None);
        d.show_glyph(&glyph("X", 20.0, 700.0, 10.0), &state);
        d.end_marked_content();
        d.show_glyph(&glyph("b", 40.0, 700.0, 10.0), &state);
        let text = d.finish().plain_text();
        assert!(!text.contains('X'), "an artifact was extracted: {text:?}");
        assert!(text.contains('a') && text.contains('b'), "{text:?}");
    }

    /// A scope opened **inside** an artifact does not end it.
    ///
    /// A counter — or worse, a flag cleared by any `EMC` — lets the rest of an
    /// artifact back into the text at the first nested scope's end, and marked
    /// content nests by construction: 14.6.2's own examples put a `/Span`
    /// inside a structure element. No content stream this repository writes
    /// nests one today, which is why a defect that reduced the stack to a flag
    /// survived the whole suite until this test existed.
    #[test]
    fn a_scope_inside_an_artifact_does_not_end_it() {
        let mut d = TextDevice::new();
        let state = GraphicsState::new(Matrix::IDENTITY);
        d.begin_marked_content(b"Artifact", true, None, None);
        d.show_glyph(&glyph("X", 0.0, 700.0, 10.0), &state);
        d.begin_marked_content(b"Span", true, None, None);
        d.show_glyph(&glyph("Y", 10.0, 700.0, 10.0), &state);
        d.end_marked_content();
        d.show_glyph(&glyph("Z", 20.0, 700.0, 10.0), &state);
        d.end_marked_content();
        d.show_glyph(&glyph("a", 30.0, 700.0, 10.0), &state);
        let text = d.finish().plain_text();
        for gone in ['X', 'Y', 'Z'] {
            assert!(
                !text.contains(gone),
                "{gone} escaped the artifact: {text:?}"
            );
        }
        assert!(text.contains('a'), "the artifact never ended: {text:?}");
    }

    /// And an ordinary scope changes nothing, which is what says the two tests
    /// above are about `/Artifact` rather than about marked content.
    #[test]
    fn an_ordinary_marked_content_scope_extracts_normally() {
        let mut d = TextDevice::new();
        let state = GraphicsState::new(Matrix::IDENTITY);
        d.begin_marked_content(b"Span", true, None, None);
        d.show_glyph(&glyph("k", 0.0, 700.0, 10.0), &state);
        d.end_marked_content();
        assert!(d.finish().plain_text().contains('k'));
    }

    #[test]
    fn glyphs_on_one_baseline_become_one_line() {
        let p = page(&[glyph("H", 0.0, 700.0, 10.0), glyph("i", 5.0, 700.0, 10.0)]);
        assert_eq!(p.lines().len(), 1);
        assert_eq!(p.plain_text(), "Hi\n");
    }

    #[test]
    fn a_new_baseline_starts_a_new_line() {
        let p = page(&[glyph("A", 0.0, 700.0, 10.0), glyph("B", 0.0, 680.0, 10.0)]);
        assert_eq!(p.lines().len(), 2);
        assert_eq!(p.plain_text(), "A\nB\n");
    }

    /// **A text object's end is not a line break, and a gap on one baseline
    /// still is.**
    ///
    /// Two independent consequences of [`TextDevice::end_text`], and a test for
    /// one of them is not a test: a build that flushed at every `ET` breaks a
    /// paragraph wherever its font changes, and a build that never broke at all
    /// joins two cells of a table row into one line.
    ///
    /// The first half is not hypothetical. Gap 31's milestone 9 makes this
    /// build write one `BT … ET` object per stretch of characters sharing a
    /// face, because a PDF string is bytes in one font — so `ABCDEFGHI` set in
    /// three faces is three objects on one baseline, and used to extract as
    /// three lines.
    #[test]
    fn a_text_object_boundary_is_not_a_line_break_and_a_gap_still_is() {
        let mut resumed = TextDevice::new();
        let state = GraphicsState::new(Matrix::IDENTITY);
        // Three objects, each ending where the last left off: 10-point glyphs
        // at half an em.
        for (at, text) in [(0.0, "AB"), (10.0, "CD"), (20.0, "EF")] {
            for (offset, ch) in text.chars().enumerate() {
                let x = at + offset as f64 * 5.0;
                resumed.show_glyph(&glyph(&ch.to_string(), x, 700.0, 10.0), &state);
            }
            resumed.end_text();
        }
        assert_eq!(
            resumed.finish().plain_text(),
            "ABCDEF\n",
            "a run split across three text objects extracted as three lines"
        );

        // And the same baseline with a real gap in it stays two lines: two
        // cells of a table row, or a heading and a page number.
        let mut apart = TextDevice::new();
        apart.show_glyph(&glyph("A", 0.0, 700.0, 10.0), &state);
        apart.end_text();
        apart.show_glyph(&glyph("B", 200.0, 700.0, 10.0), &state);
        apart.end_text();
        assert_eq!(
            apart.finish().plain_text(),
            "A\nB\n",
            "two text objects far apart on one baseline became one line"
        );
    }

    /// **A column goes on past a text object's end as a line does**: where the
    /// next glyph is shown from where the pen stopped, or within half an em of
    /// it, however long the two are and wherever `Ts` has them drawn; and a
    /// wider gap begins another, which is what two columns of one table row are
    /// in vertical writing.
    #[test]
    fn a_column_goes_on_across_text_objects() {
        // Each piece a glyph as many ems long as it says, in an object of its
        // own, shown from where the one before it left the pen and as far on as
        // it says, risen by what it says.
        let lines = |pieces: &[(&str, f64, f64, f64)]| -> Vec<String> {
            let mut device = TextDevice::new();
            let state = GraphicsState::new(Matrix::IDENTITY);
            let mut pen = 700.0;
            for (text, long, apart, rise) in pieces {
                pen -= apart * 10.0;
                // 9.7.4.3: 0.88 of an em up and half the width across.
                let mut shown = glyph(text, 95.0, pen - 8.8 + rise, 10.0);
                shown.baseline = (*rise != 0.0).then_some((95.0, pen - 8.8));
                (shown.vertical, shown.advance) = (true, -10.0 * long);
                device.show_glyph(&shown, &state);
                device.end_text();
                pen -= long * 10.0;
            }
            let page = device.finish();
            page.lines().iter().map(|line| line.text.clone()).collect()
        };
        let whole = |text: &'static str| (text, 1.0, 0.0, 0.0);
        assert_eq!(lines(&[whole("山"), whole("川"), whole("水")]), ["山川水"]);
        let short = [whole("山"), (" ", 0.25, 0.0, 0.0), whole("川")];
        assert_eq!(lines(&short), ["山 川"]);
        let halves = [("a", 0.5, 0.0, 0.0), whole("山"), ("b", 0.5, 0.0, 0.0)];
        assert_eq!(lines(&halves), ["a山b"]);
        let risen = [whole("山"), ("川", 1.0, 0.0, -6.0), whole("水")];
        assert_eq!(lines(&risen), ["山川水"]);
        let near = [whole("山"), ("川", 1.0, 0.45, 0.0)];
        assert_eq!(lines(&near), ["山川"]);
        let apart = [whole("山"), ("川", 1.0, 0.55, 0.0)];
        assert_eq!(lines(&apart), ["山", "川"]);
    }

    /// **A column is read down its own direction**: turned by any angle, stretched or
    /// slanted, it is continued and cut as it is upright, across its text objects and
    /// within them, and two columns stay two.
    #[test]
    fn a_turned_column_is_continued_and_cut_as_it_is_unturned() {
        // Each text object the glyphs it shows, a character that begins on the baseline
        // so far across and so far down a column.
        type Column = &'static [&'static [(&'static str, f64, f64)]];
        let columns: [(Column, &[&str]); 6] = [
            (
                &[&[("山", 0.0, 0.0), ("川", 0.0, 10.0), ("水", 0.0, 20.0)]],
                &["山川水"],
            ),
            (
                &[
                    &[("山", 0.0, 0.0)],
                    &[("川", 0.0, 10.0)],
                    &[("水", 0.0, 24.0)],
                ],
                &["山川水"],
            ),
            (&[&[("山", 0.0, 0.0)], &[("川", 0.0, 18.0)]], &["山", "川"]),
            (&[&[("山", 0.0, 0.0), ("川", 0.0, 60.0)]], &["山川"]),
            (&[&[("山", 0.0, 60.0), ("川", 0.0, 0.0)]], &["山", "川"]),
            (
                &[&[
                    ("山", 0.0, 0.0),
                    ("川", 0.0, 10.0),
                    ("水", -20.0, 0.0),
                    ("火", -20.0, 10.0),
                ]],
                &["山川", "水火"],
            ),
        ];
        let upright = [1.0, 0.0, 0.0, 1.0];
        let turned = [
            upright,
            [0.0, 1.0, -1.0, 0.0],
            [-1.0, 0.0, 0.0, -1.0],
            [0.0, -1.0, 1.0, 0.0],
            [0.6, 0.8, -0.8, 0.6],
            [2.0, 0.0, 0.0, 2.0],
            [1.0, 0.0, 0.25, 1.0],
            [-1.0, 0.0, 0.0, 1.0],
        ];
        for (objects, expected) in columns {
            for [a, b, c, d] in turned {
                let page = Matrix {
                    a,
                    b,
                    c,
                    d,
                    e: 400.0,
                    f: 300.0,
                };
                let mut device = TextDevice::new();
                let state = GraphicsState::new(Matrix::IDENTITY);
                for object in objects {
                    for (text, across, down) in *object {
                        // 9.7.4.3: 0.88 of an em up and half the width across.
                        let mut shown = glyph(text, across - 5.0, -8.8 - down, 10.0);
                        shown.transform = shown.transform.then(&page);
                        (shown.vertical, shown.advance) = (true, -10.0);
                        device.show_glyph(&shown, &state);
                    }
                    device.end_text();
                }
                assert_eq!(read_lines(device), expected, "{objects:?} under {page:?}");
            }
        }
    }

    /// Each of `pieces` shown as a text object of its own — a word, then a
    /// word space, then the next word, as one text object per font draws a
    /// justified line — under `Tw` of `word_spacing`, and the page's lines.
    fn justified(pieces: &[(&str, f64)], word_spacing: f64) -> Vec<String> {
        spaced(pieces, 0.0, word_spacing)
    }

    /// [`justified`], under `Tc` of `char_spacing` as well.
    fn spaced(pieces: &[(&str, f64)], char_spacing: f64, word_spacing: f64) -> Vec<String> {
        let mut device = TextDevice::new();
        let mut state = GraphicsState::new(Matrix::IDENTITY);
        state.text.char_spacing = char_spacing;
        state.text.word_spacing = word_spacing;
        for (text, x) in pieces {
            device.show_glyph(&glyph(text, *x, 700.0, 10.0), &state);
            device.end_text();
        }
        device
            .finish()
            .lines()
            .iter()
            .map(|line| line.text.clone())
            .collect()
    }

    /// **A justified word space carries the pen within right-to-left text.**
    /// Two Hebrew words, each a text object, with a space between them in a
    /// third: the space's box is half an em wide, and `Tw` of eight points
    /// moves the pen on to where the next word is written, 0.8 em past the
    /// box — more than the half em a line closed by `ET` is resumed within.
    /// Read from the box, the line would be cut there, and a right-to-left
    /// line cut so is read a word at a time in the order the words were
    /// drawn: backwards.
    #[test]
    fn a_justified_word_space_carries_the_pen_within_right_to_left_text() {
        let pieces = [("\u{5D0}", 0.0), (" ", 5.0), ("\u{5D1}", 18.0)];
        assert_eq!(justified(&pieces, 8.0), ["\u{5D0} \u{5D1}"]);
        // With no `Tw` the same gap is a gap, and cuts the line as before.
        assert_eq!(justified(&pieces, 0.0), ["\u{5D0} ", "\u{5D1}"]);
        // And a neutral before the space carries it too, on a line that holds
        // a right-to-left letter of its own: the `(` that opens a bracketed
        // Arabic phrase, in a face of its own.
        let neutral: &[(&str, f64)] = &[("\u{5D0}", 0.0), (" ", 5.0), ("(", 18.0), (" ", 23.0)];
        let hebrew: &[(&str, f64)] = &[("\u{5D1}", 36.0)];
        assert_eq!(
            objects_spaced(&[neutral, hebrew], 0.0, 8.0),
            ["\u{5D0} ( \u{5D1}"]
        );
        // Every letter of `Bidi_Class` `R` or `AL` reads right to left: the
        // Arabic Supplement's letters, N'Ko's and Adlam's among them.
        for (first, second) in [
            ("\u{750}", "\u{751}"),
            ("\u{7CA}", "\u{7CB}"),
            ("\u{1E900}", "\u{1E901}"),
        ] {
            let pieces = [(first, 0.0), (" ", 5.0), (second, 18.0)];
            assert_eq!(justified(&pieces, 8.0), [format!("{first} {second}")]);
        }
    }

    /// **And nowhere else**: not beside a left-to-right word on either side,
    /// not after a space that ends no word, and not in left-to-right text at
    /// all — every such line is cut where it was, because carried there the
    /// stretch joined pieces that each read right alone and together read
    /// wrong (a Hebrew word and a longer Latin run, by their majority). A
    /// combining mark ends the word its base letter does.
    #[test]
    fn a_justified_word_space_beside_left_to_right_text_cuts_as_before() {
        for pieces in [
            [("a", 0.0), (" ", 5.0), ("\u{5D1}", 18.0)],
            [("\u{5D0}", 0.0), (" ", 5.0), ("b", 18.0)],
            [("a", 0.0), (" ", 5.0), ("b", 18.0)],
            [("\u{301}", 0.0), (" ", 5.0), ("\u{5D1}", 18.0)],
        ] {
            assert_eq!(
                justified(&pieces, 8.0).len(),
                2,
                "{pieces:?} was joined across its stretched space"
            );
        }
        // An accent ends the Latin word its letter does.
        let mut device = TextDevice::new();
        let mut state = GraphicsState::new(Matrix::IDENTITY);
        state.text.word_spacing = 8.0;
        device.show_glyph(&glyph("o", 0.0, 700.0, 10.0), &state);
        device.show_glyph(&glyph("\u{302}", 5.0, 700.0, 10.0), &state);
        device.end_text();
        device.show_glyph(&glyph(" ", 10.0, 700.0, 10.0), &state);
        device.end_text();
        device.show_glyph(&glyph("\u{5D1}", 23.0, 700.0, 10.0), &state);
        device.end_text();
        assert_eq!(device.finish().lines().len(), 2);
        // A space alone on its line ends no word.
        let pieces = [(" ", 5.0), ("\u{5D1}", 18.0)];
        assert_eq!(justified(&pieces, 8.0), ["\u{5D1}"]);
        // A word is all its glyphs: `a.` is a left-to-right word, though its
        // last glyph is a neutral — `(HDAC). ` before a Hebrew word in a
        // justified paragraph with no `dir`.
        let pieces = [("a", 0.0), (".", 5.0), (" ", 10.0), ("\u{5D1}", 23.0)];
        assert_eq!(justified(&pieces, 8.0), ["a. ", "\u{5D1}"]);
        // And a word of neutrals and right-to-left letters is a
        // right-to-left one, whichever glyph ends it.
        let pieces = [("\u{5D0}", 0.0), (".", 5.0), (" ", 10.0), ("\u{5D1}", 23.0)];
        assert_eq!(justified(&pieces, 8.0), ["\u{5D0}. \u{5D1}"]);
    }

    /// **`Tw` is carried only after a space it moves the pen after** (9.3.3). A
    /// space a font draws with another code than a single byte 32 — a Type 0
    /// font's two bytes, whether they are 32 or its `/ToUnicode` names CID 3 a
    /// space — is not moved by `Tw`, so a gap after it is a gap the content
    /// stream drew, and the line is cut there.
    #[test]
    fn word_spacing_carries_the_pen_only_after_a_space_it_moves() {
        for (code, word_spaced, lines) in [(32, true, 1), (32, false, 2), (3, false, 2)] {
            let mut device = TextDevice::new();
            let mut state = GraphicsState::new(Matrix::IDENTITY);
            state.text.word_spacing = 8.0;
            let space = Glyph {
                code,
                word_spaced,
                ..glyph(" ", 5.0, 700.0, 10.0)
            };
            for shown in [
                glyph("\u{5D0}", 0.0, 700.0, 10.0),
                space,
                glyph("\u{5D1}", 18.0, 700.0, 10.0),
            ] {
                device.show_glyph(&shown, &state);
                device.end_text();
            }
            let read = device.finish().lines().len();
            assert_eq!(read, lines, "code {code}, moved by it: {word_spaced}");
        }
    }

    /// The lines of a page whose text objects are `objects`, each its glyphs
    /// at their places, under `Tc` of `char_spacing`.
    fn objects(objects: &[&[(&str, f64)]], char_spacing: f64) -> Vec<String> {
        objects_spaced(objects, char_spacing, 0.0)
    }

    /// [`objects`], under `Tw` of `word_spacing` as well.
    fn objects_spaced(
        objects: &[&[(&str, f64)]],
        char_spacing: f64,
        word_spacing: f64,
    ) -> Vec<String> {
        let mut device = TextDevice::new();
        let mut state = GraphicsState::new(Matrix::IDENTITY);
        state.text.char_spacing = char_spacing;
        state.text.word_spacing = word_spacing;
        for object in objects {
            for (text, x) in *object {
                device.show_glyph(&glyph(text, *x, 700.0, 10.0), &state);
            }
            device.end_text();
        }
        device
            .finish()
            .lines()
            .iter()
            .map(|line| line.text.clone())
            .collect()
    }

    /// **Letter-spacing carries the pen within right-to-left text too.** A
    /// Hebrew letter, a space and a full stop in one text object and another
    /// letter in the next, under `Tc` of six points: each glyph's box is half
    /// an em wide and the next is written 0.6 em past it, where `Tc` left the
    /// pen — more than the half em a line closed by `ET` is resumed within.
    /// Read from the box, the line would be cut there: `مُدَّة مُعلِّم.` in
    /// monospace at `letter-spacing: 8px`, its stop drawn left of its space
    /// as UAX #9 draws it, would read `مُدَّة مُعلِّم .`.
    #[test]
    fn letter_spacing_carries_the_pen_within_right_to_left_text() {
        let first: &[(&str, f64)] = &[("\u{5D0}", 0.0), (" ", 11.0), (".", 22.0)];
        let second: &[(&str, f64)] = &[("\u{5D1}", 33.0)];
        assert_eq!(objects(&[first, second], 6.0), ["\u{5D0} .\u{5D1}"]);
        // With no `Tc` the same gap is a gap, and cuts the line as before.
        assert_eq!(objects(&[first, second], 0.0).len(), 2);
        // A space after a right-to-left word carries both its spacings.
        let pieces = [("\u{5D0}", 0.0), (" ", 6.0), ("\u{5D1}", 20.0)];
        assert_eq!(spaced(&pieces, 1.0, 8.0), ["\u{5D0} \u{5D1}"]);
    }

    /// **And only into a right-to-left glyph, where `Tc` alone moved the
    /// pen.** The glyph after a word's last letter is often its space, a
    /// neutral that says nothing of the word after it: carried into it,
    /// `<p>חו x …</p>` letter-spaced by half an em joined its Hebrew word to the
    /// Latin text after it, a line whose majority read it backwards. Beside a
    /// left-to-right letter, or in left-to-right text, nothing is carried
    /// either: every such line is cut where it always was.
    #[test]
    fn letter_spacing_carries_nothing_into_a_neutral_or_beside_left_to_right_text() {
        for pieces in [
            [("\u{5D0}", 0.0), (".", 11.0)],
            [("a", 0.0), ("b", 11.0)],
            [("\u{5D0}", 0.0), ("b", 11.0)],
            [("a", 0.0), ("\u{5D1}", 11.0)],
        ] {
            let lines = spaced(&pieces, 6.0, 0.0);
            assert_eq!(lines.len(), 2, "{pieces:?}: {lines:?}");
        }
        // A Hebrew word, then a space and a Latin letter in a text object of
        // their own: the line is cut before the space, as it was.
        let first: &[(&str, f64)] = &[("\u{5D0}", 0.0)];
        let second: &[(&str, f64)] = &[(" ", 11.0), ("x", 16.0)];
        assert_eq!(objects(&[first, second], 6.0), ["\u{5D0}", " x"]);
        // A word the device cut goes on in the line after the cut: `a]` is a
        // left-to-right word though its `]` begins a line, so the space after
        // it does not carry the pen into the Hebrew letter — `[ŋ̊ə̃] חו`,
        // letter-spaced by half an em, read `חו ]` when it did.
        let word: &[(&str, f64)] = &[("a", 0.0)];
        let bracket: &[(&str, f64)] = &[("]", 11.0), (" ", 16.0)];
        let hebrew: &[(&str, f64)] = &[("\u{5D1}", 27.0)];
        assert_eq!(
            objects(&[word, bracket, hebrew], 6.0),
            ["a", "] ", "\u{5D1}"]
        );
    }

    /// **Spacing carries the pen only into a glyph that is itself right to
    /// left.** After a right-to-left word and a stretched space, the next
    /// text object's first glyph is here a neutral — the `(` of
    /// `<b>(HDAC)</b>`, the `⟨` of `⟨HDAC⟩` — and a neutral says nothing of
    /// the word it opens: carried into it, a dir-less Hebrew line would be
    /// joined to its Latin run and read by its Hebrew ends as a right-to-left
    /// paragraph's, `.מִלְחָמָה … .)HDAC( …`.
    #[test]
    fn spacing_carries_the_pen_only_into_a_right_to_left_glyph() {
        for opening in ["(", "\u{27E8}", "-"] {
            let pieces = [("\u{5D0}", 0.0), (" ", 5.0), (opening, 18.0)];
            assert_eq!(
                justified(&pieces, 8.0).len(),
                2,
                "{opening:?}: carried into a neutral"
            );
        }
        let pieces = [("\u{5D0}", 0.0), (" ", 5.0), ("\u{5D1}", 18.0)];
        assert_eq!(justified(&pieces, 8.0), ["\u{5D0} \u{5D1}"]);
    }

    /// **And after neutrals only on a line holding a right-to-left letter of
    /// its own and no left-to-right one, or after a right-to-left word.** `שָׁלוֹם - (HDAC) - עוֹלָם` with no `dir`, its
    /// `- (HDAC) - ` one text object: the stretched space after the second
    /// `-` carried the pen into the Hebrew, and the line, which held the
    /// Latin, was read by its two Hebrew ends as a right-to-left paragraph's.
    /// After a right-to-left word the pen is carried still, on any line: the
    /// two words of a Hebrew gloss in an English sentence, `peace (עוֹלָם
    /// מִלְחָמָה)`, justified.
    #[test]
    fn spacing_carries_nothing_after_neutrals_on_a_line_that_holds_a_latin_letter() {
        let hebrew: &[(&str, f64)] = &[("\u{5D1}", 28.0)];
        let latin_dash: &[(&str, f64)] = &[("a", 0.0), (" ", 5.0), ("-", 10.0), (" ", 15.0)];
        assert_eq!(objects_spaced(&[latin_dash, hebrew], 0.0, 8.0).len(), 2);
        let hebrew_dash: &[(&str, f64)] = &[("\u{5D0}", 0.0), (" ", 5.0), ("-", 10.0), (" ", 15.0)];
        assert_eq!(objects_spaced(&[hebrew_dash, hebrew], 0.0, 8.0).len(), 1);
        let latin_word: &[(&str, f64)] = &[("a", 0.0), (" ", 5.0), ("\u{5D0}", 10.0), (" ", 15.0)];
        assert_eq!(objects_spaced(&[latin_word, hebrew], 0.0, 8.0).len(), 1);
    }

    /// **After neutrals, only on a line that holds a right-to-left letter of
    /// its own.** The device starts a line afresh at every cut, so a neutral
    /// cut from the Latin text it belongs to — an opening `«`, `"`, `(` or `#`
    /// in a text object of its own, `<p><i>«</i>שָׁלוֹם עוֹלָם<i>»</i></p>`
    /// letter-spaced by `0.55em` — begins a line that holds no left-to-right
    /// letter, and carried from it into the Hebrew word the line would read
    /// right to left with its `«` last, `שָׁלוֹם עוֹלָם«`; and `<i>?!</i> שָׁלוֹם`
    /// at `word-spacing: 1em`, its `?!` and a stretched space before the word,
    /// would read `שָׁלוֹם !?`. Taken where the line holds a right-to-left
    /// letter of its own, the pen still goes on after `- ` or `( ` in a
    /// right-to-left line.
    #[test]
    fn spacing_carries_nothing_out_of_a_line_of_neutrals_alone() {
        let hebrew: &[(&str, f64)] = &[("\u{5D1}", 11.0)];
        for opening in ["\u{AB}", "\"", "(", "#"] {
            let mark: &[(&str, f64)] = &[(opening, 0.0)];
            assert_eq!(
                objects(&[mark, hebrew], 6.0),
                [opening, "\u{5D1}"],
                "{opening:?}: carried out of a line of neutrals"
            );
        }
        let marks: &[(&str, f64)] = &[("?", 0.0), ("!", 5.0), (" ", 10.0)];
        let hebrew: &[(&str, f64)] = &[("\u{5D1}", 23.0)];
        assert_eq!(objects_spaced(&[marks, hebrew], 0.0, 8.0).len(), 2);
    }

    /// **A word a cut interrupted counts against a carry, and never for
    /// one.** Two table cells with no space between them, letter-spaced: the
    /// first cell's Hebrew word and the second's `[` are one word to the
    /// device, cut where the cell ends, and the line the `[` begins goes on
    /// with that right-to-left word — were the word counted for a carry, the
    /// pen would go on from the `[` into the second cell's Hebrew, and
    /// `[שָׁלוֹם]` would read `שָׁלוֹם[`. A left-to-right word interrupted so
    /// still stops a carry: `[ŋ̊ə̃] חו`
    /// (`letter_spacing_carries_nothing_into_a_neutral_or_beside_left_to_right_text`).
    #[test]
    fn a_word_a_cut_interrupted_never_enables_a_carry() {
        let first: &[(&str, f64)] = &[("\u{5D0}", 0.0)];
        let bracket: &[(&str, f64)] = &[("[", 11.0)];
        let second: &[(&str, f64)] = &[("\u{5D1}", 22.0)];
        assert_eq!(
            objects(&[first, bracket, second], 6.0),
            ["\u{5D0}", "[", "\u{5D1}"]
        );
    }

    /// **A word goes on across a cut only where the spacing put the glyph
    /// after it.** Two cells of a right-to-left table row at
    /// `word-spacing: 1em`, `<td>def</td><td>أصبحنا نعرف</td>`, have no white
    /// space between them, and the Arabic cell's first drawn glyph starts 4.7
    /// em past the end of `def`, where no spacing put it. If the line it
    /// begins went on with `def`'s left-to-right word, the Arabic letters
    /// would join that word, the stretched space after them would carry
    /// nothing, and the device would cut the cell in two at that space. A gap
    /// no spacing accounts for ends the word as white space does: here 0.8 em
    /// with no spacing at all, and 0.45 em past where a tenth of an em of
    /// letter-spacing left the pen. Where the spacing did put the next glyph
    /// the word goes on, and still counts against a carry: `a` letter-spaced
    /// by 0.6 em and cut before a Hebrew letter is one left-to-right word with
    /// it, as `[ŋ̊ə̃]` cut before its `]` is
    /// (`letter_spacing_carries_nothing_into_a_neutral_or_beside_left_to_right_text`).
    #[test]
    fn a_gap_no_spacing_accounts_for_ends_the_word_before_it() {
        let pieces = [
            ("a", 0.0),
            ("\u{5D0}", 13.0),
            (" ", 18.0),
            ("\u{5D1}", 31.0),
        ];
        assert_eq!(justified(&pieces, 8.0), ["a", "\u{5D0} \u{5D1}"]);
        let latin: &[(&str, f64)] = &[("a", 0.0)];
        let hebrew: &[(&str, f64)] = &[("\u{5D0}", 10.5), (" ", 15.5)];
        let next: &[(&str, f64)] = &[("\u{5D1}", 29.5)];
        assert_eq!(
            objects_spaced(&[latin, hebrew, next], 1.0, 8.0),
            ["a", "\u{5D0} \u{5D1}"]
        );
        let hebrew: &[(&str, f64)] = &[("\u{5D0}", 11.0), (" ", 22.0)];
        let next: &[(&str, f64)] = &[("\u{5D1}", 41.0)];
        assert_eq!(
            objects_spaced(&[latin, hebrew, next], 6.0, 8.0),
            ["a", "\u{5D0} ", "\u{5D1}"]
        );
    }

    /// **A glyph reads right to left by its own class, not its block.** A
    /// digit is no right-to-left letter, an Arabic-Indic one either: its
    /// `Bidi_Class` is `AN`, though it stands in the Arabic block. Carried
    /// into `(١٢٣)` after a Hebrew word in a justified paragraph, the digits
    /// would read `٢٣ (١)`, and a search for `١٢٣` would find nothing. The
    /// punctuation of the right-to-left scripts does read right to left, the
    /// ARABIC COMMA among it though its class is `CS`: a right-to-left word
    /// that ends in one is drawn from it, and a justified line of a
    /// right-to-left paragraph narrowed by `margin: 0 35%`, not carried into
    /// it, would read `منخلايا،`, its words apart.
    #[test]
    fn a_glyph_reads_right_to_left_by_its_class() {
        for digit in ["\u{661}", "\u{6F1}", "1"] {
            let pieces = [("\u{5D0}", 0.0), (" ", 5.0), (digit, 18.0)];
            assert_eq!(justified(&pieces, 8.0).len(), 2, "{digit:?}");
        }
        let pieces = [("\u{627}", 0.0), (" ", 5.0), ("\u{60C}", 18.0)];
        assert_eq!(justified(&pieces, 8.0), ["\u{627} \u{60C}"]);
        assert!(!reads_right_to_left('\u{661}'));
        assert!(!reads_right_to_left('\u{64B}'));
        assert!(reads_right_to_left('\u{627}') && reads_right_to_left('\u{5D0}'));
        assert!(reads_right_to_left('\u{200F}'), "RIGHT-TO-LEFT MARK is `R`");
    }

    /// **And only as far as the spacing reaches**, give or take a rounding.
    /// Two Hebrew table cells letter-spaced by half an em, `border-spacing:
    /// 2px` apart: the second cell starts a quarter of an em past where `Tc`
    /// left the pen, and carried there the two would read as one word,
    /// `גדולספר`.
    #[test]
    fn spacing_carries_the_pen_only_as_far_as_it_reaches() {
        let first: &[(&str, f64)] = &[("\u{5D0}", 0.0)];
        // The box ends at 5, and `Tc` leaves the pen at 11.
        for (at, lines) in [(11.0, 1), (11.4, 1), (10.6, 1), (14.0, 2), (12.0, 2)] {
            let second: &[(&str, f64)] = &[("\u{5D1}", at)];
            assert_eq!(objects(&[first, second], 6.0).len(), lines, "at {at}");
        }
    }

    /// **A cut at a word space's stretch is mended once the piece after it
    /// ends** (`docs/design/rtl-read-back.md`, "A word space styled apart
    /// across a two-em stretch"). `a` and its word space, `Tw` of eight
    /// points moving the pen on to 18, and `ב c` in a text object of its own
    /// at the stretched pen: the carry refuses the gap after a left-to-right
    /// word, and the piece after it, ending in `c`, makes with it a line
    /// whose ends both read left to right.
    #[test]
    fn a_cut_at_a_word_spaces_stretch_is_mended_where_the_line_reads_left_to_right() {
        let a: &[(&str, f64)] = &[("a", 0.0), (" ", 5.0)];
        let cell = |at: f64| [("\u{5D1}", at), (" ", at + 5.0), ("c", at + 18.0)];
        let mended = cell(18.0);
        assert_eq!(objects_spaced(&[a, &mended], 0.0, 8.0), ["a \u{5D1} c"]);
        // Three pieces, as `αλφα <b>βήτα</b> ספר בית xyz.` is cut at
        // `word-spacing: 2em`: `x` and `y` apart, since the two hold no
        // right-to-left letter, and `y` and `ב z` one line.
        let x: &[(&str, f64)] = &[("x", 0.0), (" ", 5.0)];
        let y: &[(&str, f64)] = &[("y", 18.0), (" ", 23.0)];
        let gloss: &[(&str, f64)] = &[("\u{5D1}", 36.0), (" ", 41.0), ("z", 54.0)];
        assert_eq!(
            objects_spaced(&[x, y, gloss], 0.0, 8.0),
            ["x ", "y \u{5D1} z"]
        );
        // With no `Tw` the gap is one the spacing does not account for.
        assert_eq!(objects_spaced(&[a, &mended], 0.0, 0.0).len(), 2);
    }

    /// **And nowhere else**: not a cell set two points past or short of the
    /// stretched pen, where padding or `border-spacing` put it; not a line
    /// with Hebrew at either end, which ruling 14 reads by its majority or
    /// from the right; and not left-to-right text, collected as before.
    #[test]
    fn a_cut_at_a_word_spaces_stretch_stays_where_the_line_would_not_read_left_to_right() {
        let a: &[(&str, f64)] = &[("a", 0.0), (" ", 5.0)];
        for at in [20.0, 16.0] {
            let cell = [("\u{5D1}", at), (" ", at + 5.0), ("c", at + 18.0)];
            assert_eq!(
                objects_spaced(&[a, &cell], 0.0, 8.0).len(),
                2,
                "a cell at {at} was joined"
            );
        }
        let hebrew: &[(&str, f64)] = &[("\u{5D0}", 0.0), (" ", 5.0), ("b", 18.0), (" ", 23.0)];
        let last: &[(&str, f64)] = &[("\u{5D2}", 36.0)];
        assert_eq!(
            objects_spaced(&[hebrew, last], 0.0, 8.0),
            ["\u{5D0} b ", "\u{5D2}"]
        );
        let latin: &[(&str, f64)] = &[("b", 18.0), (" ", 23.0), ("c", 36.0)];
        assert_eq!(objects_spaced(&[a, latin], 0.0, 8.0), ["a ", "b c"]);
    }

    /// The texts of the lines `device` collected.
    fn read_lines(device: TextDevice) -> Vec<String> {
        device
            .finish()
            .lines()
            .iter()
            .map(|line| line.text.clone())
            .collect()
    }

    /// The lines `device` makes of `objects`, text objects on one baseline under
    /// `Tc` and `Tw` of `spacing`, each glyph its text, its place and the marked
    /// sequence it is in; and the sequences whose part was asked about, in
    /// order. Sequences 1 and 2 are of one part of the page, 3 is of another,
    /// and nothing is known of any other.
    fn in_parts(
        device: TextDevice,
        objects: &[&[(&str, f64, Option<u32>)]],
        spacing: (f64, f64),
    ) -> (Vec<String>, Vec<u32>) {
        let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
        let notes = Arc::clone(&asked);
        let mut device = device.ending_lines_with(move |(stream, mcid)| {
            assert_eq!(stream, 7, "a sequence is asked about with its stream");
            notes.lock().expect("no panic held it").push(mcid);
            match mcid {
                1 | 2 => Some(10),
                3 => Some(30),
                _ => None,
            }
        });
        let mut state = GraphicsState::new(Matrix::IDENTITY);
        (state.text.char_spacing, state.text.word_spacing) = spacing;
        for object in objects {
            for (text, x, sequence) in *object {
                let props = MarkedProps {
                    mcid: *sequence,
                    stream: 7,
                    ..MarkedProps::default()
                };
                device.begin_marked_content(b"Span", true, None, Some(&props));
                device.show_glyph(&glyph(text, *x, 700.0, 10.0), &state);
                device.end_marked_content();
            }
            device.end_text();
        }
        let lines = read_lines(device);
        let asked = std::mem::take(&mut *asked.lock().expect("no panic held it"));
        (lines, asked)
    }

    /// **A line ends with the part of the page it is in**
    /// ([`TextDevice::ending_lines_with`]), in one text object as over several,
    /// whichever of a part's sequences a glyph is in. A glyph of no sequence, or
    /// of one whose part is not known, stays with what is before it, and the
    /// part before it is still the one that what comes after is held to. A
    /// page is asked about only where a second sequence would go on with a line.
    #[test]
    fn a_line_ends_with_the_part_of_the_page_it_is_in() {
        let read = |objects: &[&[_]]| in_parts(TextDevice::new(), objects, (0.0, 0.0));
        let row = [
            ("a", 0.0, None),
            ("b", 5.0, Some(1)),
            ("c", 10.0, Some(2)),
            ("d", 15.0, None),
            ("e", 20.0, Some(4)),
            ("f", 25.0, Some(3)),
            ("g", 30.0, Some(4)),
            ("h", 35.0, Some(1)),
        ];
        assert_eq!(read(&[&row]).0, ["abcde", "fg", "h"]);
        let each: Vec<&[_]> = row.chunks(1).collect();
        assert_eq!(read(&each).0, ["abcde", "fg", "h"]);

        let of_one = [
            ("a", 0.0, Some(1)),
            ("b", 5.0, Some(4)),
            ("c", 10.0, Some(2)),
            ("d", 15.0, Some(5)),
        ];
        assert_eq!(
            read(&[&of_one]),
            (vec!["abcd".to_owned()], vec![1, 4, 2, 5])
        );
        let unknown = [("a", 0.0, Some(4)), ("b", 5.0, Some(5))];
        assert_eq!(read(&[&unknown]).0, ["ab"]);
        let one = [("a", 0.0, Some(1)), ("b", 5.0, Some(1))];
        assert_eq!(read(&[&one]), (vec!["ab".to_owned()], vec![]));
        let (near, far) = ([("a", 0.0, Some(1))], [("b", 30.0, Some(3))]);
        assert_eq!(
            read(&[&near, &far]),
            (vec!["a".to_owned(), "b".to_owned()], vec![])
        );
    }

    /// No space is put in where a part ends, one the page draws there stays,
    /// and a part of white space alone is left out, as a line of it is.
    #[test]
    fn no_space_is_put_in_where_a_part_ends_and_none_alone_is_one() {
        let read = |object: &[_]| {
            let options = ExtractionOptions {
                insert_spaces: true,
                ..ExtractionOptions::default()
            };
            in_parts(TextDevice::with_options(&options), &[object], (0.0, 0.0)).0
        };
        let (one, too, other) = (Some(1), Some(2), Some(3));
        assert_eq!(read(&[("a", 0.0, one), ("b", 8.0, too)]), ["a b"]);
        assert_eq!(read(&[("a", 0.0, one), ("b", 8.0, other)]), ["a", "b"]);
        let drawn = [("a", 0.0, one), (" ", 5.0, one), ("b", 10.0, other)];
        assert_eq!(read(&drawn), ["a ", "b"]);
        let between = [("a", 0.0, one), (" ", 5.0, other), ("b", 10.0, one)];
        assert_eq!(read(&between), ["a", "b"]);
        assert!(read(&[(" ", 0.0, one), (" ", 5.0, other)]).is_empty());
    }

    /// **A part reads as it would if the others were not there.** Whether the pen
    /// is carried over a stretched space, or between spaced letters, into a
    /// right-to-left one goes by what the line holds before it. A left-to-right
    /// word of another part beside it, however near, has no say in it: `ב` is
    /// read with the `א` it follows, and not cut from it for the `a.` or the `a`
    /// that ends where they begin. And a piece cut at a word space's stretch is
    /// not put back on the line of another part.
    #[test]
    fn a_part_of_a_line_is_read_as_if_the_others_were_not_there() {
        let (alef, bet) = ("\u{5D0}", "\u{5D1}");
        // The lines, and those of the same page all of whose text is of one part.
        let read = |objects: &[&[(&'static str, f64, u32)]], spacing: (f64, f64)| {
            [3, 2].map(|second| {
                let objects: Vec<Vec<_>> = objects
                    .iter()
                    .map(|object| {
                        let own = |mcid| if mcid == 1 { mcid } else { second };
                        let glyphs = object.iter();
                        glyphs
                            .map(|(text, x, of)| (*text, *x, Some(own(*of))))
                            .collect()
                    })
                    .collect();
                let objects: Vec<&[_]> = objects.iter().map(Vec::as_slice).collect();
                in_parts(TextDevice::new(), &objects, spacing).0
            })
        };
        let word: &[_] = &[("a", 0.0, 1), (".", 5.0, 1)];
        let after = [[(alef, 10.0, 3)], [(" ", 15.0, 3)], [(bet, 28.0, 3)]];
        assert_eq!(
            read(&[word, &after[0], &after[1], &after[2]], (0.0, 8.0)),
            [
                vec!["a.".to_owned(), format!("{alef} {bet}")],
                vec![format!("a.{alef} "), bet.to_owned()],
            ]
        );
        // Past half an em, where the letter spacing left the pen.
        let after = [[(alef, 11.0, 3)], [(bet, 22.0, 3)]];
        assert_eq!(
            read(&[&[("a", 0.0, 1)], &after[0], &after[1]], (6.0, 0.0)),
            [
                vec!["a".to_owned(), format!("{alef}{bet}")],
                vec!["a".to_owned(), alef.to_owned(), bet.to_owned()],
            ]
        );
        let word: &[_] = &[("a", 0.0, 1), (" ", 5.0, 1)];
        let after: &[_] = &[(bet, 18.0, 3), (" ", 23.0, 3), ("c", 36.0, 3)];
        assert_eq!(
            read(&[word, after], (0.0, 8.0)),
            [
                vec!["a ".to_owned(), format!("{bet} c")],
                vec![format!("a {bet} c")],
            ]
        );
    }

    /// A space drawn by itself between two right-to-left words is the first
    /// one's where all three are of one part of the page, or of none that is
    /// known, and is left out where one of them is of another.
    #[test]
    fn a_space_alone_between_two_parts_is_of_neither() {
        let (alef, bet) = ("\u{5D0}", "\u{5D1}");
        let run = |text: &'static str, x: f64, of: u32| -> Vec<(&'static str, f64, Option<u32>)> {
            let places = (0..if text == " " { 1 } else { 8 }).map(|n| x + 5.0 * f64::from(n));
            places.map(|x| (text, x, Some(of))).collect()
        };
        let read = |[first, space, second]: [u32; 3]| {
            let runs = [
                run(alef, 300.0, first),
                run(" ", 295.0, space),
                run(bet, 255.0, second),
            ];
            let runs = runs.each_ref().map(Vec::as_slice);
            in_parts(TextDevice::new(), &runs, (0.0, 0.0)).0
        };
        let words = |between: &str| [format!("{}{between}", alef.repeat(8)), bet.repeat(8)];
        for of in [[1, 1, 1], [1, 2, 1], [1, 4, 2], [4, 5, 4]] {
            assert_eq!(read(of), words(" "), "{of:?}");
        }
        for of in [[1, 1, 3], [1, 3, 3], [1, 3, 2], [1, 4, 3]] {
            assert_eq!(read(of), words(""), "{of:?}");
        }
    }

    /// The lines of a page whose text objects are `objects`, each glyph
    /// `(text, x, y)` drawn at `(x, y)` in text space under `page`, under `Tc`
    /// of `char_spacing` and `Tw` of `word_spacing`.
    fn objects_under(
        objects: &[Vec<(&str, f64, f64)>],
        char_spacing: f64,
        word_spacing: f64,
        page: &Matrix,
    ) -> Vec<String> {
        let mut device = TextDevice::new();
        let mut state = GraphicsState::new(Matrix::IDENTITY);
        state.text.char_spacing = char_spacing;
        state.text.word_spacing = word_spacing;
        for object in objects {
            for (text, x, y) in object {
                let mut shown = glyph(text, *x, *y, 10.0);
                shown.transform = shown.transform.then(page);
                device.show_glyph(&shown, &state);
            }
            device.end_text();
        }
        read_lines(device)
    }

    /// A page's text objects, each its glyphs `(text, x, y)`.
    type Objects = Vec<Vec<(&'static str, f64, f64)>>;

    /// `objects`, each glyph on the baseline `y = 700`.
    fn on_700(objects: &[&[(&'static str, f64)]]) -> Objects {
        objects
            .iter()
            .map(|object| object.iter().map(|(text, x)| (*text, *x, 700.0)).collect())
            .collect()
    }

    /// Each of `pieces` a text object of its own, as [`justified`] draws them.
    fn each_alone(pieces: &[(&'static str, f64)]) -> Objects {
        pieces
            .iter()
            .map(|(text, x)| vec![(*text, *x, 700.0)])
            .collect()
    }

    /// **A line under a half turn is continued and cut as it is unturned**
    /// (`docs/design/rtl-read-back.md`, "A line under a half turn"). The
    /// glyphs of the tests above that hold where a line is cut — a text
    /// object's end resumed and a gap kept, a stretched word space and
    /// letter-spacing carried and refused, a word taken whole across a cut, a
    /// cut at a word space's stretch mended and kept — and a new baseline and
    /// glyphs gone back past three ems and within them, drawn under a half
    /// turn and under a quarter turn at places exact in binary, read into the
    /// same lines, characters and order as unturned: each line is measured
    /// along its own baseline and across it ([`Frame`]). Measured on the
    /// page's `x` and `y`, a half turn's pen would stand where its last glyph
    /// starts, so a text object's end would part none of these gaps, and a
    /// quarter turn's every glyph would stand half an em up the page from the
    /// one before.
    #[test]
    fn a_line_under_a_half_turn_is_continued_and_cut_as_it_is_unturned() {
        let (alef, bet, gimel) = ("\u{5D0}", "\u{5D1}", "\u{5D2}");
        let mut sets: Vec<(f64, f64, Objects)> = vec![
            (
                0.0,
                0.0,
                on_700(&[
                    &[("A", 0.0), ("B", 5.0)],
                    &[("C", 10.0), ("D", 15.0)],
                    &[("E", 20.0), ("F", 25.0)],
                ]),
            ),
            (0.0, 0.0, on_700(&[&[("A", 0.0)], &[("B", 200.0)]])),
            (0.0, 0.0, vec![vec![("A", 0.0, 700.0), ("B", 0.0, 680.0)]]),
            (0.0, 0.0, on_700(&[&[("a", 100.0)], &[("b", 60.0)]])),
            (0.0, 0.0, on_700(&[&[("a", 100.0), ("b", 75.0)]])),
            (
                0.0,
                8.0,
                on_700(&[
                    &[(alef, 0.0), (" ", 5.0), ("(", 18.0), (" ", 23.0)],
                    &[(bet, 36.0)],
                ]),
            ),
            (
                0.0,
                8.0,
                on_700(&[
                    &[("o", 0.0), ("\u{302}", 5.0)],
                    &[(" ", 10.0)],
                    &[(bet, 23.0)],
                ]),
            ),
            (
                6.0,
                0.0,
                on_700(&[&[(alef, 0.0), (" ", 11.0), (".", 22.0)], &[(bet, 33.0)]]),
            ),
            (
                0.0,
                0.0,
                on_700(&[&[(alef, 0.0), (" ", 11.0), (".", 22.0)], &[(bet, 33.0)]]),
            ),
            (
                6.0,
                0.0,
                on_700(&[&[(alef, 0.0)], &[(" ", 11.0), ("x", 16.0)]]),
            ),
            (
                6.0,
                0.0,
                on_700(&[&[("a", 0.0)], &[("]", 11.0), (" ", 16.0)], &[(bet, 27.0)]]),
            ),
            (
                0.0,
                8.0,
                on_700(&[
                    &[("a", 0.0), (" ", 5.0), ("-", 10.0), (" ", 15.0)],
                    &[(bet, 28.0)],
                ]),
            ),
            (
                0.0,
                8.0,
                on_700(&[
                    &[(alef, 0.0), (" ", 5.0), ("-", 10.0), (" ", 15.0)],
                    &[(bet, 28.0)],
                ]),
            ),
            (
                0.0,
                8.0,
                on_700(&[
                    &[("a", 0.0), (" ", 5.0), (alef, 10.0), (" ", 15.0)],
                    &[(bet, 28.0)],
                ]),
            ),
            (
                0.0,
                8.0,
                on_700(&[&[("?", 0.0), ("!", 5.0), (" ", 10.0)], &[(bet, 23.0)]]),
            ),
            (
                6.0,
                0.0,
                on_700(&[&[(alef, 0.0)], &[("[", 11.0)], &[(bet, 22.0)]]),
            ),
            (
                1.0,
                8.0,
                on_700(&[&[("a", 0.0)], &[(alef, 10.5), (" ", 15.5)], &[(bet, 29.5)]]),
            ),
            (
                6.0,
                8.0,
                on_700(&[&[("a", 0.0)], &[(alef, 11.0), (" ", 22.0)], &[(bet, 41.0)]]),
            ),
            (
                0.0,
                8.0,
                on_700(&[
                    &[("a", 0.0), (" ", 5.0)],
                    &[(bet, 18.0), (" ", 23.0), ("c", 36.0)],
                ]),
            ),
            (
                0.0,
                0.0,
                on_700(&[
                    &[("a", 0.0), (" ", 5.0)],
                    &[(bet, 18.0), (" ", 23.0), ("c", 36.0)],
                ]),
            ),
            (
                0.0,
                8.0,
                on_700(&[
                    &[("x", 0.0), (" ", 5.0)],
                    &[("y", 18.0), (" ", 23.0)],
                    &[(bet, 36.0), (" ", 41.0), ("z", 54.0)],
                ]),
            ),
            (
                0.0,
                8.0,
                on_700(&[
                    &[(alef, 0.0), (" ", 5.0), ("b", 18.0), (" ", 23.0)],
                    &[(gimel, 36.0)],
                ]),
            ),
            (
                0.0,
                8.0,
                on_700(&[
                    &[("a", 0.0), (" ", 5.0)],
                    &[("b", 18.0), (" ", 23.0), ("c", 36.0)],
                ]),
            ),
        ];
        for word_spacing in [8.0, 0.0] {
            sets.push((
                0.0,
                word_spacing,
                each_alone(&[(alef, 0.0), (" ", 5.0), (bet, 18.0)]),
            ));
        }
        for (first, second) in [
            ("\u{750}", "\u{751}"),
            ("\u{7CA}", "\u{7CB}"),
            ("\u{1E900}", "\u{1E901}"),
        ] {
            sets.push((
                0.0,
                8.0,
                each_alone(&[(first, 0.0), (" ", 5.0), (second, 18.0)]),
            ));
        }
        for (before, after) in [("a", bet), (alef, "b"), ("a", "b"), ("\u{301}", bet)] {
            sets.push((
                0.0,
                8.0,
                each_alone(&[(before, 0.0), (" ", 5.0), (after, 18.0)]),
            ));
        }
        for opening in ["(", "\u{27E8}", "-", "\u{661}", "\u{6F1}", "1"] {
            sets.push((
                0.0,
                8.0,
                each_alone(&[(alef, 0.0), (" ", 5.0), (opening, 18.0)]),
            ));
        }
        sets.push((
            0.0,
            8.0,
            each_alone(&[("\u{627}", 0.0), (" ", 5.0), ("\u{60C}", 18.0)]),
        ));
        sets.push((0.0, 8.0, each_alone(&[(" ", 5.0), (bet, 18.0)])));
        for first in ["a", alef] {
            sets.push((
                0.0,
                8.0,
                each_alone(&[(first, 0.0), (".", 5.0), (" ", 10.0), (bet, 23.0)]),
            ));
        }
        sets.push((
            0.0,
            8.0,
            each_alone(&[("a", 0.0), (alef, 13.0), (" ", 18.0), (bet, 31.0)]),
        ));
        sets.push((
            1.0,
            8.0,
            each_alone(&[(alef, 0.0), (" ", 6.0), (bet, 20.0)]),
        ));
        for (first, second) in [(alef, "."), ("a", "b"), (alef, "b"), ("a", bet)] {
            sets.push((6.0, 0.0, each_alone(&[(first, 0.0), (second, 11.0)])));
        }
        for opening in ["\u{AB}", "\"", "(", "#"] {
            sets.push((6.0, 0.0, each_alone(&[(opening, 0.0), (bet, 11.0)])));
        }
        for at in [11.0, 11.25, 10.75, 14.0, 12.0] {
            sets.push((6.0, 0.0, each_alone(&[(alef, 0.0), (bet, at)])));
        }
        for at in [20.0, 16.0] {
            sets.push((
                0.0,
                8.0,
                on_700(&[
                    &[("a", 0.0), (" ", 5.0)],
                    &[(bet, at), (" ", at + 5.0), ("c", at + 18.0)],
                ]),
            ));
        }
        let half = Matrix {
            a: -1.0,
            b: 0.0,
            c: 0.0,
            d: -1.0,
            e: 1024.0,
            f: 1400.0,
        };
        let quarter = Matrix {
            a: 0.0,
            b: 1.0,
            c: -1.0,
            d: 0.0,
            e: 800.0,
            f: 0.0,
        };
        for (char_spacing, word_spacing, objects) in &sets {
            let flat = objects_under(objects, *char_spacing, *word_spacing, &Matrix::IDENTITY);
            for (turn, page) in [("a half turn", &half), ("a quarter turn", &quarter)] {
                assert_eq!(
                    objects_under(objects, *char_spacing, *word_spacing, page),
                    flat,
                    "{objects:?} under {turn}, Tc {char_spacing}, Tw {word_spacing}"
                );
            }
        }
        // A loop over nothing would pass: every set is here, and most of
        // them are more than one line.
        assert_eq!(sets.len(), 59);
        let cut = sets
            .iter()
            .filter(|(tc, tw, objects)| {
                objects_under(objects, *tc, *tw, &Matrix::IDENTITY).len() > 1
            })
            .count();
        assert_eq!(cut, 41);
    }

    /// The lines of a page whose text objects are `objects`, each glyph
    /// `(text, x, y)` set at `(x, y)` on the page, its transform `linear`
    /// scaled by a size of 10, under `Tw` of `word_spacing`.
    fn placed(
        objects: &[Vec<(&str, f64, f64)>],
        linear: &Matrix,
        word_spacing: f64,
    ) -> Vec<String> {
        let mut device = TextDevice::new();
        let mut state = GraphicsState::new(Matrix::IDENTITY);
        state.text.word_spacing = word_spacing;
        let sized = Matrix::scale(10.0, 10.0).then(linear);
        for object in objects {
            for (text, x, y) in object {
                let mut shown = glyph(text, *x, *y, 10.0);
                shown.transform = Matrix {
                    e: *x,
                    f: *y,
                    ..sized
                };
                device.show_glyph(&shown, &state);
            }
            device.end_text();
        }
        read_lines(device)
    }

    /// **An unturned line reads as before**: a line whose direction is
    /// `(a, 0)` with `a > 0` is measured on the page's `x` and `y`
    /// themselves, not by a dot product ([`Frame`]). Each threshold a line is
    /// cut at, met exactly — a text object's end resumed half an em past the
    /// pen, a glyph three ems back, a glyph half an em up the page, a word
    /// space's stretch carried and mended within a twentieth of an em — under
    /// the identity, a shift and `scaleX(2)`, continues the line, and passed,
    /// cuts it, as the page's `x` and `y` decide: each place below is the sum
    /// the device itself makes, so a tie is a tie in its own arithmetic.
    #[test]
    fn an_unturned_line_reads_as_before() {
        let (alef, bet) = ("\u{5D0}", "\u{5D1}");
        for (name, linear, (x0, y0)) in [
            ("the identity", Matrix::IDENTITY, (0.0, 0.0)),
            ("a shift", Matrix::IDENTITY, (64.5, -32.25)),
            ("scaleX(2)", Matrix::scale(2.0, 1.0), (-35.0, 0.0)),
        ] {
            let sized = Matrix::scale(10.0, 10.0).then(&linear);
            let em = sized.expansion().max(1.0);
            let (slack, back, rounding) = (em * 0.5, em * 3.0, em * STRETCH_ROUNDING);
            // Where a glyph set at `x` ends, and where a word space set at `x`
            // under `Tw` of 7.5 leaves the pen.
            let end = |x: f64| Matrix { e: x, ..sized }.apply(0.5, 0.0).0;
            let stretch = |x: f64| Matrix { e: x, ..sized }.apply(1.25, 0.0).0;
            for past in [false, true] {
                let lines = |tie: Vec<String>, cut: Vec<String>| if past { cut } else { tie };
                let by = if past { 1.0 } else { 0.0 };
                let resumed = vec![vec![("a", x0, y0)], vec![("b", end(x0) + slack + by, y0)]];
                assert_eq!(
                    placed(&resumed, &linear, 0.0),
                    lines(vec!["ab".into()], vec!["a".into(), "b".into()]),
                    "{name}: a text object's end resumed half an em past the pen, past {past}"
                );
                let jumped = vec![vec![("a", x0 + back + by, y0)], vec![("b", x0, y0)]];
                assert_eq!(
                    placed(&jumped, &linear, 0.0),
                    lines(vec!["ab".into()], vec!["a".into(), "b".into()]),
                    "{name}: a glyph three ems back, past {past}"
                );
                let raised = vec![vec![("a", x0, y0), ("b", end(x0), y0 + slack + by)]];
                assert_eq!(
                    placed(&raised, &linear, 0.0),
                    lines(vec!["ab".into()], vec!["a".into(), "b".into()]),
                    "{name}: a glyph half an em up the page, past {past}"
                );
                let reach = if past { 2.0 * rounding } else { rounding };
                let carried = vec![
                    vec![(alef, x0, y0)],
                    vec![(" ", end(x0), y0)],
                    vec![(bet, stretch(end(x0)) + reach, y0)],
                ];
                assert_eq!(
                    placed(&carried, &linear, 7.5),
                    lines(
                        vec![format!("{alef} {bet}")],
                        vec![format!("{alef} "), bet.to_string()]
                    ),
                    "{name}: a word space's stretch carried, past {past}"
                );
                let at = stretch(end(x0)) + reach;
                let mended = vec![
                    vec![("a", x0, y0), (" ", end(x0), y0)],
                    vec![(bet, at, y0), (" ", end(at), y0), ("c", end(end(at)), y0)],
                ];
                assert_eq!(
                    placed(&mended, &linear, 7.5),
                    lines(
                        vec![format!("a {bet} c")],
                        vec!["a ".into(), format!("{bet} c")]
                    ),
                    "{name}: a cut at a word space's stretch mended, past {past}"
                );
            }
        }
    }

    #[test]
    fn quads_enclose_their_glyphs_and_bound_correctly() {
        let p = page(&[glyph("A", 10.0, 700.0, 12.0)]);
        let line = p.lines().first().copied().expect("a line");
        let (x0, y0, x1, y1) = line.quad.bounds();
        assert!(x0 >= 9.9 && x1 > x0, "x range {x0}..{x1}");
        assert!(y0 < y1, "y range {y0}..{y1}");
        assert!(line.quad.is_finite());
    }

    #[test]
    fn search_is_literal_and_case_insensitive() {
        let p = page(&[
            glyph("T", 0.0, 700.0, 10.0),
            glyph("i", 5.0, 700.0, 10.0),
            glyph("n", 10.0, 700.0, 10.0),
            glyph("k", 15.0, 700.0, 10.0),
        ]);
        assert_eq!(p.search("Tink").len(), 1);
        assert_eq!(p.search("TINK").len(), 1, "case-insensitive by default");
        assert_eq!(p.search("tink").len(), 1);
        assert_eq!(p.search("ink").len(), 1);
        assert_eq!(p.search("zzz").len(), 0);
        assert_eq!(p.search("").len(), 0, "an empty needle finds nothing");
    }

    #[test]
    fn a_search_hit_covers_the_glyphs_it_matched() {
        let p = page(&[
            glyph("A", 0.0, 700.0, 10.0),
            glyph("B", 10.0, 700.0, 10.0),
            glyph("C", 20.0, 700.0, 10.0),
        ]);
        let hits = p.search("BC");
        let quad = hits.first().copied().expect("a hit");
        let (x0, _, x1, _) = quad.bounds();
        assert!(x0 >= 9.9, "the hit starts at B, not A: {x0}");
        assert!(x1 > 20.0, "and extends past C's origin: {x1}");
    }

    #[test]
    fn writing_mode_and_direction_are_separate_properties() {
        // Vertical Latin text is vertical but not right-to-left.
        let mut vertical = glyph("A", 0.0, 700.0, 10.0);
        vertical.vertical = true;
        let p = page(&[vertical]);
        let line = p.lines().first().copied().expect("a line");
        assert_eq!(line.wmode, WritingMode::Vertical);
        assert!(!line.rtl, "vertical is not the same as right-to-left");

        // Hebrew is right-to-left but horizontal.
        let p = page(&[glyph("\u{05D0}", 0.0, 700.0, 10.0)]);
        let line = p.lines().first().copied().expect("a line");
        assert_eq!(line.wmode, WritingMode::Horizontal);
        assert!(line.rtl);
    }

    #[test]
    fn an_empty_page_is_empty_not_an_error() {
        let p = page(&[]);
        assert!(p.blocks.is_empty());
        assert_eq!(p.plain_text(), "");
        assert!(p.search("anything").is_empty());
    }

    /// A run of glyphs, one per character, half an em apart on one baseline.
    fn run(text: &str, x: f64, y: f64) -> Vec<Glyph> {
        text.chars()
            .enumerate()
            .map(|(i, c)| glyph(&c.to_string(), x + i as f64 * 5.0, y, 10.0))
            .collect()
    }

    /// Hyphen rejoining through a page the device assembled, not only through
    /// [`crate::plain::assemble`]: the lines it joins are the lines
    /// extraction made, and the default is `plain_text` to the byte.
    #[test]
    fn plain_text_with_rejoins_hyphens_across_the_lines_extraction_made() {
        let mut glyphs = run("a hyphen-", 0.0, 700.0);
        glyphs.extend(run("ation and a soft\u{AD}", 0.0, 688.0));
        glyphs.extend(run("ware well-", 0.0, 676.0));
        glyphs.extend(run("Known", 0.0, 664.0));
        let p = page(&glyphs);
        assert_eq!(p.lines().len(), 4);

        let default = p.plain_text_with(&PlainTextOptions::default());
        assert_eq!(default.text, p.plain_text(), "the default changes nothing");
        assert_eq!(default.hyphens.joins(), 0);

        let joined = p.plain_text_with(&PlainTextOptions {
            rejoin_hyphens: true,
        });
        assert_eq!(
            joined.text, "a hyphenation and a software well-\nKnown\n",
            "the soft hyphen joined, the hard one before a capital did not"
        );
        assert_eq!(joined.hyphens.hard_joins, 1);
        assert_eq!(joined.hyphens.soft_joins, 1);
        assert_eq!(joined.hyphens.soft_removed, 1);
    }

    #[test]
    fn non_finite_glyphs_are_dropped_rather_than_poisoning_the_page() {
        let mut bad = glyph("X", 0.0, 0.0, 10.0);
        bad.transform.e = f64::NAN;
        let p = page(&[bad, glyph("A", 0.0, 700.0, 10.0)]);
        assert_eq!(p.plain_text(), "A\n");
    }

    /// A glyph of `code` that maps to no text, drawn at `x`.
    fn unmapped(code: u32, x: f64) -> Glyph {
        Glyph {
            code,
            text: String::new(),
            ..glyph("x", x, 700.0, 10.0)
        }
    }

    /// The text and the quad of every character of `page`, in order.
    fn drawn_chars(page: &TextPage) -> Vec<(String, Quad)> {
        page.lines()
            .iter()
            .flat_map(|line| line.chars.iter())
            .map(|c| (c.text.clone(), c.quad))
            .collect()
    }

    /// **A code nothing maps is said, once**: two glyphs of one unmapped
    /// code and one of another give two warnings, in the order first met,
    /// and the text, the lines and the quads are the page's without them.
    #[test]
    fn a_code_nothing_maps_is_reported_once() {
        let reported = page(&[
            glyph("a", 0.0, 700.0, 10.0),
            unmapped(1, 5.0),
            unmapped(1, 10.0),
            unmapped(2, 15.0),
            glyph("b", 20.0, 700.0, 10.0),
        ]);
        assert_eq!(
            reported.warnings,
            vec![
                TextWarning::UnmappedCode { code: 1 },
                TextWarning::UnmappedCode { code: 2 },
            ]
        );
        let drawn = page(&[glyph("a", 0.0, 700.0, 10.0), glyph("b", 20.0, 700.0, 10.0)]);
        assert!(drawn.warnings.is_empty(), "{:?}", drawn.warnings);
        assert_eq!(reported.plain_text(), "ab\n");
        assert_eq!(reported.plain_text(), drawn.plain_text());
        assert_eq!(reported.lines().len(), drawn.lines().len());
        assert_eq!(drawn_chars(&reported), drawn_chars(&drawn));
    }

    /// A non-finite glyph whose code maps to nothing is said as any other
    /// is: what it stands for is the question, not where it was drawn.
    #[test]
    fn a_non_finite_glyph_of_an_unmapped_code_is_reported() {
        let mut bad = unmapped(7, 0.0);
        bad.transform.f = f64::INFINITY;
        let p = page(&[bad, glyph("A", 0.0, 700.0, 10.0)]);
        assert_eq!(p.plain_text(), "A\n");
        assert_eq!(p.warnings, vec![TextWarning::UnmappedCode { code: 7 }]);
    }

    /// **Each kind is bounded apart**: a page of a hundred unmapped codes
    /// keeps the first sixty-four, and still names every font it could not
    /// resolve after them; and a page of seventy unknown fonts keeps
    /// sixty-four of those.
    #[test]
    fn unmapped_codes_are_bounded_apart_from_unknown_fonts() {
        let mut d = TextDevice::new();
        let state = GraphicsState::new(Matrix::IDENTITY);
        for code in 0..100u32 {
            d.show_glyph(&unmapped(code, f64::from(code)), &state);
        }
        for name in ["F1", "F2", "F1", "F3"] {
            d.warn(TextWarning::UnknownFont { name: name.into() });
        }
        let p = d.finish();
        let codes: Vec<u32> = p
            .warnings
            .iter()
            .filter_map(|w| match w {
                TextWarning::UnmappedCode { code } => Some(*code),
                _ => None,
            })
            .collect();
        assert_eq!(codes, (0..64).collect::<Vec<u32>>());
        let fonts: Vec<&str> = p
            .warnings
            .iter()
            .filter_map(|w| match w {
                TextWarning::UnknownFont { name } => Some(name.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(fonts, vec!["F1", "F2", "F3"]);
        assert!(p.plain_text().is_empty());

        let mut d = TextDevice::new();
        for at in 0..70 {
            d.warn(TextWarning::UnknownFont {
                name: format!("F{at}"),
            });
        }
        d.warn(TextWarning::UnmappedCode { code: 9 });
        let p = d.finish();
        assert_eq!(p.warnings.len(), 65);
        assert_eq!(
            p.warnings.last(),
            Some(&TextWarning::UnmappedCode { code: 9 })
        );
    }

    /// A device reading as `unmapped` asks of its glyphs.
    fn falling_back(unmapped: Unmapped) -> TextDevice {
        TextDevice::with_options(&ExtractionOptions {
            unmapped,
            ..ExtractionOptions::default()
        })
    }

    /// **An unmapped glyph falls back as its options ask**
    /// (`docs/design/extraction-options.md`, option 5): dropped by default;
    /// kept as U+F0000 plus its code, or U+100000 plus its glyph index, with
    /// the box a mapped glyph there would have; U+FFFD past an area's end and
    /// for a glyph whose font cannot say; and reported in every mode.
    #[test]
    fn an_unmapped_code_falls_back_as_its_options_ask() {
        let state = GraphicsState::new(Matrix::IDENTITY);
        let unmapped_at = |code: u32, glyph_id: Option<u16>, x: f64| Glyph {
            glyph_id,
            ..unmapped(code, x)
        };
        let read = |mode: Unmapped| {
            let mut d = falling_back(mode);
            d.show_glyph(&glyph("a", 0.0, 700.0, 10.0), &state);
            d.show_glyph(&unmapped_at(0x41, Some(7), 5.0), &state);
            d.show_glyph(&unmapped_at(0x1_0000, Some(0xFFFE), 10.0), &state);
            d.show_glyph(&unmapped_at(0xFFFD, None, 15.0), &state);
            d.show_glyph(&glyph("b", 20.0, 700.0, 10.0), &state);
            d.finish()
        };
        let reported = vec![
            TextWarning::UnmappedCode { code: 0x41 },
            TextWarning::UnmappedCode { code: 0x1_0000 },
            TextWarning::UnmappedCode { code: 0xFFFD },
        ];

        let dropped = read(Unmapped::Drop);
        assert_eq!(dropped.plain_text(), "ab\n");
        assert_eq!(dropped.warnings, reported);

        let code = read(Unmapped::Code);
        assert_eq!(code.plain_text(), "a\u{F0041}\u{FFFD}\u{FFFFD}b\n");
        assert_eq!(code.warnings, reported);

        let glyphs = read(Unmapped::Glyph);
        assert_eq!(glyphs.plain_text(), "a\u{100007}\u{FFFD}\u{FFFD}b\n");
        assert_eq!(glyphs.warnings, reported);

        // Each kept glyph has the box a glyph mapped to text there has.
        let mapped = page(&[
            glyph("a", 0.0, 700.0, 10.0),
            glyph("x", 5.0, 700.0, 10.0),
            glyph("y", 10.0, 700.0, 10.0),
            glyph("z", 15.0, 700.0, 10.0),
            glyph("b", 20.0, 700.0, 10.0),
        ]);
        let quads = |page: &TextPage| -> Vec<Quad> {
            drawn_chars(page)
                .into_iter()
                .map(|(_, quad)| quad)
                .collect()
        };
        assert_eq!(quads(&code), quads(&mapped));
        assert_eq!(quads(&glyphs), quads(&mapped));
        assert_eq!(code.lines().len(), 1);
    }

    /// The areas end where their planes' noncharacters begin, and the
    /// value is the character less its area's first code point.
    #[test]
    fn an_unmapped_codes_character_is_its_area_plus_its_value() {
        assert_eq!(Unmapped::Drop.text(5, Some(5)), None);
        assert_eq!(Unmapped::Code.text(0, None), Some('\u{F0000}'));
        assert_eq!(Unmapped::Code.text(0xFFFD, None), Some('\u{FFFFD}'));
        assert_eq!(Unmapped::Code.text(0xFFFE, None), Some('\u{FFFD}'));
        assert_eq!(Unmapped::Code.text(u32::MAX, None), Some('\u{FFFD}'));
        assert_eq!(Unmapped::Glyph.text(9, Some(0)), Some('\u{100000}'));
        assert_eq!(Unmapped::Glyph.text(9, Some(0xFFFD)), Some('\u{10FFFD}'));
        assert_eq!(Unmapped::Glyph.text(9, Some(0xFFFF)), Some('\u{FFFD}'));
        assert_eq!(Unmapped::Glyph.text(9, None), Some('\u{FFFD}'));
        for value in [0u32, 0x41, 0x1234, 0xFFFD] {
            let code = Unmapped::Code.text(value, None).expect("kept");
            assert_eq!(u32::from(code) - UNMAPPED_CODE_AREA, value);
            let glyph = Unmapped::Glyph
                .text(0, u16::try_from(value).ok())
                .expect("kept");
            assert_eq!(u32::from(glyph) - UNMAPPED_GLYPH_AREA, value);
        }
    }

    /// The device asks for glyph indices only where its mode stands a glyph
    /// for its index: the default reading asks nothing of a font program,
    /// only which operator showed each glyph, which the interpreter counts.
    #[test]
    fn the_device_asks_for_glyph_ids_only_for_the_glyph_fallback() {
        let operators = GlyphQueries {
            shows: true,
            ..GlyphQueries::default()
        };
        assert_eq!(TextDevice::new().glyph_queries(), operators);
        assert_eq!(falling_back(Unmapped::Code).glyph_queries(), operators);
        assert!(
            falling_back(Unmapped::Glyph)
                .glyph_queries()
                .unmapped_glyph_ids
        );
        assert!(
            !TextDevice::keeping_artifacts()
                .glyph_queries()
                .unmapped_glyph_ids
        );
        let spacing = TextDevice::with_options(&ExtractionOptions {
            insert_spaces: true,
            ..ExtractionOptions::default()
        });
        let inks = GlyphQueries {
            unmapped_extents: true,
            ..operators
        };
        assert_eq!(spacing.glyph_queries(), inks, "for what stands in a gap");
    }

    /// A source that stands each byte for itself but `0x01` and `0x02`,
    /// which stand for nothing, selects glyph `3 * code` for every code, and
    /// counts how often it is asked.
    struct Selecting {
        asked: std::cell::Cell<usize>,
    }

    impl crate::interpret::FontSource for Selecting {
        fn decode(&self, _font: &[u8], bytes: &[u8]) -> Vec<(u32, String, f64)> {
            bytes
                .iter()
                .map(|&b| {
                    let text = if b <= 2 {
                        String::new()
                    } else {
                        char::from(b).to_string()
                    };
                    (u32::from(b), text, 500.0)
                })
                .collect()
        }
        fn vertical_metrics(&self, _font: &[u8], _code: u32) -> (f64, f64, f64) {
            (0.0, 880.0, -1000.0)
        }
        fn glyph_id(&self, _font: &[u8], code: u32) -> Option<u16> {
            self.asked.set(self.asked.get() + 1);
            u16::try_from(code * 3).ok()
        }
    }

    /// **The interpreter asks for a glyph index only where the device wants
    /// one, and only for a code with no text**: a default device's reading
    /// asks the source nothing, and one standing glyphs for their indices
    /// asks once for each glyph whose code maps to nothing, and stands each
    /// for the index the source selects.
    #[test]
    fn the_interpreter_asks_for_a_glyph_id_only_where_the_device_wants_one() {
        let content = b"BT /F 10 Tf 100 700 Td (a\\001b\\002\\001) Tj ET";
        let source = Selecting {
            asked: std::cell::Cell::new(0),
        };
        let mut plain = TextDevice::new();
        crate::interpret::interpret(content, Matrix::IDENTITY, &mut plain, &source);
        assert_eq!(plain.finish().plain_text(), "ab\n");
        assert_eq!(source.asked.get(), 0, "the default asks nothing");

        let mut code = falling_back(Unmapped::Code);
        crate::interpret::interpret(content, Matrix::IDENTITY, &mut code, &source);
        assert_eq!(
            code.finish().plain_text(),
            "a\u{F0001}b\u{F0002}\u{F0001}\n"
        );
        assert_eq!(source.asked.get(), 0, "standing for its code asks nothing");

        let mut glyphs = falling_back(Unmapped::Glyph);
        crate::interpret::interpret(content, Matrix::IDENTITY, &mut glyphs, &source);
        let read = glyphs.finish();
        assert_eq!(read.plain_text(), "a\u{100003}b\u{100006}\u{100003}\n");
        assert_eq!(source.asked.get(), 3, "once for each glyph with no text");
        assert_eq!(
            read.warnings,
            vec![
                TextWarning::UnmappedCode { code: 1 },
                TextWarning::UnmappedCode { code: 2 },
            ]
        );
    }

    /// A Type 3 glyph is a procedure, with no program glyph: under the glyph
    /// fallback one whose code maps to nothing stands as U+FFFD, and the
    /// fallback for its code is its code's.
    #[test]
    fn a_type3_glyph_has_no_glyph_id_to_fall_back_to() {
        let read = |mode: Unmapped| {
            let mut device = falling_back(mode);
            crate::interpret::interpret(
                b"BT /T3 10 Tf 100 700 Td (azb) Tj ET",
                Matrix::IDENTITY,
                &mut device,
                &Threes,
            );
            device.finish().plain_text()
        };
        assert_eq!(read(Unmapped::Drop), "Hi\n");
        assert_eq!(read(Unmapped::Glyph), "H\u{FFFD}i\n");
        assert_eq!(read(Unmapped::Code), "H\u{F007A}i\n");
    }

    /// A source that knows glyphs by their outlines: `0x01` and `a` are drawn
    /// as `x` and `é` are, `0x02` and `b` as two known glyphs are, the search
    /// for `c` meets its bound, and no known face draws another. Each code
    /// but `0x01` to `0x03` stands for itself all the same, as a reading of
    /// last resort. `/T3` is a Type 3 font.
    #[derive(Default)]
    struct Drawn {
        outlines_asked: std::cell::RefCell<Vec<u32>>,
        glyphs_asked: std::cell::RefCell<Vec<u32>>,
    }

    impl crate::interpret::FontSource for Drawn {
        fn decode(&self, _font: &[u8], bytes: &[u8]) -> Vec<(u32, String, f64)> {
            let text = |b: u8| (b > 3).then(|| char::from(b).to_string());
            bytes
                .iter()
                .map(|&b| (u32::from(b), text(b).unwrap_or_default(), 500.0))
                .collect()
        }
        fn vertical_metrics(&self, _font: &[u8], _code: u32) -> (f64, f64, f64) {
            (0.0, 880.0, -1000.0)
        }
        fn glyph_id(&self, _font: &[u8], code: u32) -> Option<u16> {
            self.glyphs_asked.borrow_mut().push(code);
            u16::try_from(code).ok()
        }
        fn outline_match(&self, _font: &[u8], code: u32) -> Option<(OutlineMatch, Arc<str>)> {
            self.outlines_asked.borrow_mut().push(code);
            let (found, text) = match code {
                0x01 => (OutlineMatch::Matched, "x"),
                0x61 => (OutlineMatch::Matched, "\u{e9}"),
                0x02 | 0x62 => (OutlineMatch::Ambiguous, ""),
                0x63 => (OutlineMatch::Capped, ""),
                _ => return None,
            };
            Some((found, Arc::from(text)))
        }
        fn type3_glyph(&self, font: &[u8], _code: u32) -> Option<crate::interpret::Type3Glyph> {
            (font == b"T3").then(|| crate::interpret::Type3Glyph {
                content: b"0 0 500 700 re f".to_vec(),
                matrix: Matrix {
                    a: 0.001,
                    d: 0.001,
                    ..Matrix::IDENTITY
                },
                stream: 0,
                font: 0,
            })
        }
    }

    /// **A glyph is read from its outline where the options ask for it, and
    /// only there** (`docs/design/glyph-matching.md`, "How a match reaches
    /// extraction"): the source is then asked of every glyph shown, a Type 3
    /// font's apart, which has none; a matched one stands for the text the
    /// source hands back, whatever its code read as, and is said to; one that
    /// two known glyphs draw, one the search gave up on and one no face draws
    /// each keep what their codes read as, the first two said so; and a glyph
    /// with no text still is reported unmapped, and falls back as the options
    /// have it, its glyph asked for only then.
    #[test]
    fn a_glyph_is_read_from_its_outline_where_the_options_ask() {
        let content = b"/Artifact BMC BT /F 10 Tf 10 10 Td (a) Tj ET EMC \
            BT /F 10 Tf 100 700 Td (\\001abc\\002d\\003\\001) Tj /T3 10 Tf (a) Tj ET";
        let read = |match_outlines: bool| {
            let source = Drawn::default();
            let mut device = TextDevice::with_options(&ExtractionOptions {
                match_outlines,
                unmapped: Unmapped::Glyph,
                ..ExtractionOptions::default()
            });
            crate::interpret::interpret(content, Matrix::IDENTITY, &mut device, &source);
            let page = device.finish();
            (page.plain_text(), page.warnings, source)
        };

        let (text, warnings, source) = read(false);
        assert_eq!(text, "\u{100001}abc\u{100002}d\u{100003}\u{100001}a\n");
        let unmapped = |code| TextWarning::UnmappedCode { code };
        assert_eq!(warnings, [unmapped(1), unmapped(2), unmapped(3)]);
        assert_eq!(*source.outlines_asked.borrow(), [0u32; 0], "asked nothing");
        assert_eq!(*source.glyphs_asked.borrow(), [1, 2, 3, 1]);

        let (text, warnings, source) = read(true);
        assert_eq!(text, "x\u{e9}bc\u{100002}d\u{100003}xa\n");
        let matched = |code, text: &str| TextWarning::MatchedByOutline {
            code,
            text: text.to_string(),
        };
        assert_eq!(
            warnings,
            [
                matched(0x01, "x"),
                matched(0x61, "\u{e9}"),
                TextWarning::OutlineAmbiguous { code: 0x62 },
                TextWarning::OutlineSearchCapped { code: 0x63 },
                TextWarning::OutlineAmbiguous { code: 0x02 },
                unmapped(2),
                unmapped(3),
            ]
        );
        assert_eq!(
            *source.outlines_asked.borrow(),
            [0x61, 0x01, 0x61, 0x62, 0x63, 0x02, 0x64, 0x03, 0x01],
            "each glyph shown, a dropped artifact's too, and no Type 3 glyph"
        );
        assert_eq!(*source.glyphs_asked.borrow(), [2, 3]);
    }

    /// **A match is said once for each code and the text it was read as**,
    /// however often a page shows the glyph; two fonts whose glyphs of one
    /// code are two characters are said apart; and a page keeps sixty-four
    /// matches, as many ambiguities and as many searches given up.
    #[test]
    fn a_match_is_said_once_for_a_code_and_its_text() {
        let state = GraphicsState::new(Matrix::IDENTITY);
        let found = |code: u32, text: &str, found: OutlineMatch, x: f64| Glyph {
            code,
            outline_match: Some(found),
            ..glyph(text, x, 700.0, 10.0)
        };
        let mut d = TextDevice::new();
        for (code, text) in [(7, "a"), (7, "a"), (7, "b"), (8, "a"), (7, "a")] {
            d.show_glyph(&found(code, text, OutlineMatch::Matched, 0.0), &state);
        }
        let matched = |code, text: &str| TextWarning::MatchedByOutline {
            code,
            text: text.to_string(),
        };
        assert_eq!(
            d.finish().warnings,
            [matched(7, "a"), matched(7, "b"), matched(8, "a")]
        );

        let mut d = TextDevice::new();
        for code in 0..100 {
            for how in [
                OutlineMatch::Matched,
                OutlineMatch::Ambiguous,
                OutlineMatch::Capped,
            ] {
                d.show_glyph(&found(code, "a", how, f64::from(code)), &state);
            }
        }
        let kept = d.finish().warnings;
        assert_eq!(kept.len(), 3 * MAX_WARNINGS_OF_A_KIND);
        assert_eq!(
            kept.last(),
            Some(&TextWarning::OutlineSearchCapped { code: 63 })
        );
    }

    /// A device reporting characters in `boxes`.
    fn boxed(boxes: CharBoxes) -> TextDevice {
        TextDevice::with_options(&ExtractionOptions {
            boxes,
            ..ExtractionOptions::default()
        })
    }

    /// `glyph` with `extent` read for it.
    fn with_extent(glyph: Glyph, extent: Option<GlyphExtent>) -> Glyph {
        Glyph {
            extent: extent.map(Box::new),
            ..glyph
        }
    }

    /// The quad a glyph of size 10 at `(x, 700)`, upright, has for the glyph
    /// space box `(x0, y0, x1, y1)`.
    fn upright(x: f64, (x0, y0, x1, y1): (f64, f64, f64, f64)) -> Quad {
        let at = |gx: f64, gy: f64| (x + 10.0 * gx, 700.0 + 10.0 * gy);
        Quad {
            ll: at(x0, y0),
            lr: at(x1, y0),
            ul: at(x0, y1),
            ur: at(x1, y1),
        }
    }

    /// Whether two quads are one, corner by corner.
    fn same_quad(a: &Quad, b: &Quad) -> bool {
        near(a.ll, b.ll) && near(a.lr, b.lr) && near(a.ul, b.ul) && near(a.ur, b.ur)
    }

    /// The one character a device in `boxes` reads from `glyph`.
    fn one_char(boxes: CharBoxes, glyph: &Glyph) -> TextChar {
        let mut d = boxed(boxes);
        d.show_glyph(glyph, &GraphicsState::new(Matrix::IDENTITY));
        let page = d.finish();
        let lines = page.lines();
        assert_eq!(lines.len(), 1, "{boxes:?}");
        lines[0].chars[0].clone()
    }

    /// **Each box option builds its quad from the glyph's extent**
    /// (`docs/design/extraction-options.md`, options 6 and 7): the em box by
    /// default; the outline's sides and the font's ascent and descent for
    /// the metrics; the outline's bounds for the outline. A glyph that draws
    /// nothing takes its advance, a font that states no ascent the em box's
    /// heights, and a glyph whose extent was not read the em box.
    #[test]
    fn each_box_option_builds_its_quad_from_the_glyphs_extent() {
        let extent = GlyphExtent {
            ascent_descent: Some((0.9, -0.25)),
            ink: Some((0.05, -0.1, 0.45, 0.7)),
        };
        // Half an em wide: an advance of 5 at a size of 10.
        let g = with_extent(glyph("g", 10.0, 700.0, 10.0), Some(extent));
        for (boxes, expected) in [
            (CharBoxes::EmBox, (0.0, -0.2, 0.5, 0.8)),
            (CharBoxes::FontMetrics, (0.05, -0.25, 0.45, 0.9)),
            (CharBoxes::Outline, (0.05, -0.1, 0.45, 0.7)),
        ] {
            let c = one_char(boxes, &g);
            assert!(
                same_quad(&c.quad, &upright(10.0, expected)),
                "{boxes:?}: {:?}",
                c.quad
            );
            assert!(near(c.origin, (10.0, 700.0)), "{boxes:?}: the origin stays");
        }

        // A space: no ink, so its advance; and a font with no ascent.
        let space = with_extent(
            glyph(" ", 10.0, 700.0, 10.0),
            Some(GlyphExtent {
                ascent_descent: None,
                ink: None,
            }),
        );
        let mut d = boxed(CharBoxes::Outline);
        let state = GraphicsState::new(Matrix::IDENTITY);
        d.show_glyph(
            &with_extent(glyph("a", 0.0, 700.0, 10.0), Some(extent)),
            &state,
        );
        d.show_glyph(&space, &state);
        let page = d.finish();
        let held = &page.lines()[0].chars[1];
        assert!(
            same_quad(&held.quad, &upright(10.0, (0.0, -0.2, 0.5, 0.8))),
            "a space in no font's metrics: {:?}",
            held.quad
        );
        let spaced = with_extent(
            glyph(" ", 10.0, 700.0, 10.0),
            Some(GlyphExtent {
                ascent_descent: Some((0.9, -0.25)),
                ink: None,
            }),
        );
        for boxes in [CharBoxes::FontMetrics, CharBoxes::Outline] {
            let mut d = boxed(boxes);
            d.show_glyph(
                &with_extent(glyph("a", 0.0, 700.0, 10.0), Some(extent)),
                &state,
            );
            d.show_glyph(&spaced, &state);
            let page = d.finish();
            let held = &page.lines()[0].chars[1];
            assert!(
                same_quad(&held.quad, &upright(10.0, (0.0, -0.25, 0.5, 0.9))),
                "{boxes:?}: a space across its advance: {:?}",
                held.quad
            );
        }

        // No extent read — a Type 3 glyph's — keeps the em box.
        for boxes in [CharBoxes::FontMetrics, CharBoxes::Outline] {
            let c = one_char(boxes, &glyph("g", 10.0, 700.0, 10.0));
            assert!(same_quad(&c.quad, &upright(10.0, (0.0, -0.2, 0.5, 0.8))));
        }
    }

    /// A vertical glyph keeps its em box for the metrics, since ascent and
    /// descent are horizontal metrics, and takes its outline for the outline.
    #[test]
    fn a_vertical_glyph_takes_its_outline_and_keeps_its_em_box_otherwise() {
        let mut v = glyph("v", 10.0, 700.0, 10.0);
        v.vertical = true;
        v.advance = -10.0;
        let ink = (0.1, -0.9, 0.8, -0.1);
        let v = with_extent(
            v,
            Some(GlyphExtent {
                ascent_descent: Some((0.9, -0.25)),
                ink: Some(ink),
            }),
        );
        let em = upright(10.0, (0.0, -0.2, 1.0, 0.8));
        assert!(same_quad(&one_char(CharBoxes::EmBox, &v).quad, &em));
        assert!(same_quad(&one_char(CharBoxes::FontMetrics, &v).quad, &em));
        assert!(same_quad(
            &one_char(CharBoxes::Outline, &v).quad,
            &upright(10.0, ink)
        ));
    }

    /// **The boxes are held until the page is read**: `finish_held` hands the
    /// page back in its em boxes with the boxes asked for beside it, and
    /// `apply` puts them in, each line's and block's quad made again from
    /// its characters'; under the em box nothing is held, and `apply` leaves
    /// the page to the bit; `finish` is the two at once.
    #[test]
    fn a_box_option_is_held_and_put_in_after() {
        let extent = GlyphExtent {
            ascent_descent: Some((0.9, -0.25)),
            ink: Some((0.1, 0.0, 0.4, 0.6)),
        };
        let glyphs = [
            with_extent(glyph("a", 0.0, 700.0, 10.0), Some(extent)),
            with_extent(glyph("b", 5.0, 700.0, 10.0), Some(extent)),
        ];
        let read = |boxes: CharBoxes| {
            let mut d = boxed(boxes);
            let state = GraphicsState::new(Matrix::IDENTITY);
            for g in &glyphs {
                d.show_glyph(g, &state);
            }
            d.finish_held()
        };
        let (em_page, em_held) = read(CharBoxes::EmBox);
        assert!(em_held.is_empty());
        let mut applied = em_page.clone();
        em_held.apply(&mut applied);
        assert_eq!(format!("{applied:?}"), format!("{em_page:?}"));

        let (page, held) = read(CharBoxes::Outline);
        assert!(!held.is_empty());
        assert_eq!(drawn_chars(&page), drawn_chars(&em_page), "held, not in");
        let mut outlined = page.clone();
        held.apply(&mut outlined);
        let chars: Vec<&TextChar> = outlined
            .lines()
            .into_iter()
            .flat_map(|l| l.chars.iter())
            .collect();
        assert!(same_quad(
            &chars[0].quad,
            &upright(0.0, (0.1, 0.0, 0.4, 0.6))
        ));
        assert!(same_quad(
            &chars[1].quad,
            &upright(5.0, (0.1, 0.0, 0.4, 0.6))
        ));
        let line = outlined.lines()[0];
        let (x0, y0, x1, y1) = line.quad.bounds();
        assert!(
            near((x0, y0), (1.0, 700.0)) && near((x1, y1), (9.0, 706.0)),
            "{:?}",
            line.quad
        );
        assert_eq!(outlined.blocks()[0].quad, line.quad);
        assert_eq!(chars[0].glyph, Some(0));
        assert_eq!(chars[1].glyph, Some(1));

        let mut d = boxed(CharBoxes::Outline);
        let state = GraphicsState::new(Matrix::IDENTITY);
        for g in &glyphs {
            d.show_glyph(g, &state);
        }
        assert_eq!(
            format!("{:?}", d.finish()),
            format!("{outlined:?}"),
            "finish is finish_held and apply"
        );
    }

    /// **Every decision reads the em box**: two lines whose em boxes are
    /// within a block's gap of each other and whose glyphs' ink is not are
    /// one block under every box option, and read the same text.
    #[test]
    fn a_box_option_changes_no_line_and_no_block() {
        // Ink a tenth of an em high, six tenths up: twenty-three points
        // between the two lines' ink, fourteen between their em boxes.
        let extent = GlyphExtent {
            ascent_descent: Some((0.7, -0.1)),
            ink: Some((0.1, 0.6, 0.4, 0.7)),
        };
        let glyphs = [
            with_extent(glyph("a", 0.0, 700.0, 10.0), Some(extent)),
            with_extent(glyph("b", 5.0, 700.0, 10.0), Some(extent)),
            with_extent(glyph("c", 0.0, 676.0, 10.0), Some(extent)),
            with_extent(glyph("d", 5.0, 676.0, 10.0), Some(extent)),
        ];
        let mut texts = Vec::new();
        for boxes in [CharBoxes::EmBox, CharBoxes::FontMetrics, CharBoxes::Outline] {
            let mut d = boxed(boxes);
            let state = GraphicsState::new(Matrix::IDENTITY);
            for g in &glyphs {
                d.show_glyph(g, &state);
            }
            let page = d.finish();
            assert_eq!(page.blocks().len(), 1, "{boxes:?}: one block");
            assert_eq!(page.lines().len(), 2, "{boxes:?}: two lines");
            texts.push(page.plain_text());
        }
        assert!(texts.iter().all(|text| text == "ab\ncd\n"), "{texts:?}");
    }

    /// **A glyph shown inside a span another span encloses keeps the spans
    /// inside the outermost** (`TextPage::nested`), outermost first, by the
    /// glyph's place: a glyph inside one span keeps none, and one inside
    /// spans nested deeper than `MAX_NESTED_SPANS` keeps that many, the
    /// outermost of them first.
    #[test]
    fn a_glyph_inside_nested_spans_keeps_the_spans_inside_the_outermost() {
        let mut d = TextDevice::new();
        let state = GraphicsState::new(Matrix::IDENTITY);
        let stating = |text: &str| MarkedProps {
            actual_text: Some(text.to_owned()),
            ..MarkedProps::default()
        };
        d.begin_marked_content(b"Span", true, None, Some(&stating("ab")));
        d.show_glyph(&glyph("a", 0.0, 700.0, 10.0), &state);
        d.begin_marked_content(b"Span", true, None, Some(&stating("b")));
        d.show_glyph(&glyph("a", 5.0, 700.0, 10.0), &state);
        d.end_marked_content();
        d.end_marked_content();
        let deep = MAX_NESTED_SPANS + 4;
        for depth in 0..deep {
            d.begin_marked_content(b"Span", true, None, Some(&stating(&depth.to_string())));
        }
        d.show_glyph(&glyph("c", 10.0, 700.0, 10.0), &state);
        for _ in 0..deep {
            d.end_marked_content();
        }
        let page = d.finish();
        assert_eq!(page.stated.len(), 2 + deep, "every span is recorded");
        assert_eq!(page.nested.get(&0), None, "inside one span");
        assert_eq!(
            page.nested.get(&1),
            Some(&vec![1]),
            "inside the span stating b"
        );
        let inner: Vec<u32> = (3..).take(MAX_NESTED_SPANS).collect();
        assert_eq!(
            page.nested.get(&2),
            Some(&inner),
            "bounded, the outermost first"
        );
    }

    /// What [`spanned`] tells a device, in order.
    enum Step<'a> {
        /// A span stating this text opens.
        Open(&'a str),
        /// The innermost scope ends.
        Close,
        /// An artifact opens.
        Artifact,
        /// A glyph reading as this text is shown at this `x`; one of a code
        /// that maps to none where it is empty.
        Show(&'a str, f64),
        /// A glyph that draws something, of a code that maps to no text, is
        /// shown at this `x`.
        Draw(f64),
        /// The text object ends and another begins (9.4.1).
        NextObject,
    }

    /// The glyph of a code that maps to no text, which draws something, at `x`.
    fn picture(x: f64) -> Glyph {
        let extent = GlyphExtent {
            ascent_descent: None,
            ink: Some((0.0, 0.0, 0.5, 0.7)),
        };
        with_extent(unmapped(2, x), Some(extent))
    }

    /// The page a device under `options` makes of `steps`.
    fn spanned(options: &ExtractionOptions, steps: &[Step<'_>]) -> TextPage {
        told(TextDevice::with_options(options), steps)
    }

    /// The page `d` makes of `steps`.
    fn told(mut d: TextDevice, steps: &[Step<'_>]) -> TextPage {
        let state = GraphicsState::new(Matrix::IDENTITY);
        for step in steps {
            match step {
                Step::Open(text) => d.begin_marked_content(
                    b"Span",
                    true,
                    None,
                    Some(&MarkedProps {
                        actual_text: Some((*text).to_owned()),
                        ..MarkedProps::default()
                    }),
                ),
                Step::Close => d.end_marked_content(),
                Step::Artifact => d.begin_marked_content(b"Artifact", true, None, None),
                Step::Show("", x) => d.show_glyph(&unmapped(1, *x), &state),
                Step::Draw(x) => d.show_glyph(&picture(*x), &state),
                Step::Show(text, x) => d.show_glyph(&glyph(text, *x, 700.0, 10.0), &state),
                Step::NextObject => {
                    d.end_text();
                    d.begin_text();
                }
            }
        }
        d.finish()
    }

    /// Each line's characters: their texts, the left edges of their boxes
    /// and the spans they stand for.
    fn standing(page: &TextPage) -> Vec<Vec<(String, f64, Option<u32>)>> {
        page.lines()
            .iter()
            .map(|line| {
                line.chars
                    .iter()
                    .map(|c| (c.text.clone(), c.quad.bounds().0, c.stated))
                    .collect()
            })
            .collect()
    }

    /// **A span none of whose glyphs reads keeps them, for its text to stand
    /// on** (14.9.4): characters of no text on the glyphs' own boxes, among
    /// the line's others where they are drawn, their codes reported as ever.
    /// A page read as drawn has no text put on them and drops them.
    #[test]
    fn a_span_none_of_whose_glyphs_reads_keeps_them() {
        let kept = |text: &'static str| {
            [
                Step::Show("a", 0.0),
                Step::Open(text),
                Step::Show("", 5.0),
                Step::Show("", 10.0),
                Step::Close,
                Step::Show("b", 15.0),
            ]
        };
        let own = |text: &str, x: f64| (text.to_owned(), x, None);
        let on = |x: f64| (String::new(), x, Some(0));
        let default = ExtractionOptions::default();
        let page = spanned(&default, &kept("xy"));
        assert_eq!(
            standing(&page),
            [[own("a", 0.0), on(5.0), on(10.0), own("b", 15.0)]]
        );
        assert_eq!(page.warnings, [TextWarning::UnmappedCode { code: 1 }]);
        let as_drawn = ExtractionOptions {
            as_drawn: true,
            ..ExtractionOptions::default()
        };
        let drawn = spanned(&as_drawn, &kept("xy"));
        assert_eq!(standing(&drawn), [[own("a", 0.0), own("b", 15.0)]]);
        assert_eq!(drawn.warnings, page.warnings);
    }

    /// **The glyphs of a span that states nothing hold their place on the
    /// line whatever their codes map to**: a line elongated by tatweels, each
    /// drawn in a text object of its own as the letters either side are, is
    /// one line where the tatweels read as something and where they do not,
    /// and two where nothing is drawn between the letters. A line of nothing
    /// else is none.
    #[test]
    fn the_glyphs_of_a_span_that_states_nothing_hold_their_place() {
        let elongated = |tatweel: &'static str| {
            let mut steps = vec![Step::Show("a", 0.0), Step::NextObject, Step::Open("")];
            for x in [5.0, 10.0, 15.0, 20.0] {
                steps.extend([Step::Show(tatweel, x), Step::NextObject]);
            }
            steps.extend([Step::Close, Step::Show("b", 25.0)]);
            steps
        };
        let default = ExtractionOptions::default();
        let own = |text: &str, x: f64| (text.to_owned(), x, None);
        for tatweel in ["\u{640}", ""] {
            let on = |x: f64| (tatweel.to_owned(), x, Some(0));
            assert_eq!(
                standing(&spanned(&default, &elongated(tatweel))),
                [[
                    own("a", 0.0),
                    on(5.0),
                    on(10.0),
                    on(15.0),
                    on(20.0),
                    own("b", 25.0)
                ]],
                "{tatweel:?}"
            );
        }
        let apart = [
            Step::Show("a", 0.0),
            Step::NextObject,
            Step::Show("b", 25.0),
        ];
        assert_eq!(
            standing(&spanned(&default, &apart)),
            [[own("a", 0.0)], [own("b", 25.0)]]
        );
        let alone = [Step::Open(""), Step::Show("", 0.0), Step::Close];
        assert_eq!(spanned(&default, &alone).lines().len(), 0);
    }

    /// **One glyph of a span that reads is what its text stands on**,
    /// whether it is shown before the glyphs that do not or after them, and
    /// those are dropped; the span after it is its own.
    #[test]
    fn a_span_one_of_whose_glyphs_reads_drops_the_others() {
        let default = ExtractionOptions::default();
        let on = |text: &str, x: f64, span: u32| (text.to_owned(), x, Some(span));
        for (shown, at) in [
            ([("f", 0.0), ("", 5.0), ("", 10.0)], 0.0),
            ([("", 0.0), ("", 5.0), ("f", 10.0)], 10.0),
        ] {
            let mut steps = vec![Step::Open("fix")];
            steps.extend(shown.map(|(text, x)| Step::Show(text, x)));
            steps.extend([
                Step::Close,
                Step::Open("y"),
                Step::Show("", 15.0),
                Step::Close,
            ]);
            assert_eq!(
                standing(&spanned(&default, &steps)),
                [[on("f", at, 0), on("", 15.0, 1)]]
            );
        }
    }

    /// **A line drawing nothing that reads is kept where its span's text
    /// would be lost with it**: one of white space, or of glyphs whose codes
    /// map to nothing, in a span whose glyphs read nowhere as more, and one a
    /// span the stream never closes ends. Its direction is the text's. White
    /// space alone in a span stating white space, or whose text stands on a
    /// glyph of another line, is dropped as outside a span.
    #[test]
    fn a_line_of_white_space_is_kept_for_the_text_its_span_states() {
        let default = ExtractionOptions::default();
        let lines = |steps: &[Step<'_>]| -> Vec<(usize, bool)> {
            spanned(&default, steps)
                .lines()
                .iter()
                .map(|line| (line.chars.len(), line.rtl))
                .collect()
        };
        for (text, rtl) in [("word", false), ("\u{5e9}\u{5dc}", true)] {
            assert_eq!(
                lines(&[Step::Open(text), Step::Show("", 0.0), Step::Show("", 5.0)]),
                [(2, rtl)],
                "{text}: codes that map to nothing"
            );
            assert_eq!(
                lines(&[Step::Open(text), Step::Show(" ", 0.0), Step::Close]).len(),
                1,
                "{text}: white space"
            );
        }
        assert_eq!(
            lines(&[Step::Open(" "), Step::Show(" ", 0.0), Step::Close]),
            []
        );
        assert_eq!(
            lines(&[Step::Open("  "), Step::Show("", 0.0), Step::Close]),
            []
        );
        assert_eq!(
            lines(&[
                Step::Open("word"),
                Step::Show("w", 0.0),
                Step::NextObject,
                Step::Show(" ", 200.0),
                Step::Close,
            ]),
            [(1, false)],
            "the text stands on the first line"
        );
    }

    /// **A space drawn by itself between two parts of a right-to-left line is
    /// that line's.** Words wider than three ems, each and the space between
    /// them a text object, in reading order: the pen goes back further than a
    /// line lets it at every one, and the space ends the line before it, on
    /// the page's axes and under a quarter turn, however many there are.
    /// Beside left-to-right text alone, off the baseline, further than half an
    /// em from either word, over the word before it, or with nothing after it
    /// the space is no part of a line, as before.
    #[test]
    fn a_space_alone_between_two_right_to_left_words_stays_with_the_first() {
        let quarter = Matrix {
            a: 0.0,
            b: 1.0,
            c: -1.0,
            d: 0.0,
            e: 0.0,
            f: 0.0,
        };
        // Eight of the text from `x` on, or a space there.
        let run = |text: &str, x: f64, y: f64| -> Vec<Glyph> {
            let count = if text == " " { 1 } else { 8 };
            (0..count)
                .map(|n| glyph(text, x + 5.0 * f64::from(n), y, 10.0))
                .collect()
        };
        let read = |runs: &[Vec<Glyph>], turn: &Matrix| -> Vec<String> {
            let mut device = TextDevice::new();
            let state = GraphicsState::new(Matrix::IDENTITY);
            for run in runs {
                for glyph in run {
                    let transform = glyph.transform.then(turn);
                    let glyph = Glyph {
                        transform,
                        ..glyph.clone()
                    };
                    device.show_glyph(&glyph, &state);
                }
                device.end_text();
            }
            let page = device.finish();
            page.lines().iter().map(|line| line.text.clone()).collect()
        };
        let (alef, bet) = ("\u{5D0}", "\u{5D1}");
        for turn in [Matrix::IDENTITY, quarter] {
            for (first, second) in [(alef, bet), (alef, "b"), ("a", bet)] {
                let runs = [
                    run(first, 300.0, 700.0),
                    run(" ", 295.0, 700.0),
                    run(second, 255.0, 700.0),
                ];
                assert_eq!(
                    read(&runs, &turn),
                    [format!("{} ", first.repeat(8)), second.repeat(8)]
                );
            }
        }
        let on_the_page = |runs: &[Vec<Glyph>]| read(runs, &Matrix::IDENTITY);
        let two = [
            run(alef, 300.0, 700.0),
            run(" ", 295.0, 700.0),
            run(" ", 290.0, 700.0),
            run(bet, 250.0, 700.0),
        ];
        assert_eq!(
            on_the_page(&two),
            [format!("{}  ", alef.repeat(8)), bet.repeat(8)]
        );

        for (why, first, (space, height), second) in [
            ("left to right", "a", (295.0, 700.0), Some(("b", 255.0))),
            ("off the baseline", alef, (295.0, 690.0), Some((bet, 255.0))),
            (
                "far from the first",
                alef,
                (289.0, 700.0),
                Some((bet, 249.0)),
            ),
            (
                "far from the second",
                alef,
                (295.0, 700.0),
                Some((bet, 249.0)),
            ),
            ("over the first", alef, (302.0, 700.0), Some((bet, 262.0))),
            ("with nothing after it", alef, (295.0, 700.0), None),
        ] {
            let mut runs = vec![run(first, 300.0, 700.0), run(" ", space, height)];
            runs.extend(second.map(|(text, x)| run(text, x, 700.0)));
            let mut words = vec![first.repeat(8)];
            words.extend(second.map(|(text, _)| text.repeat(8)));
            assert_eq!(on_the_page(&runs), words, "{why}");
        }
    }

    /// **The glyphs a span held are laid out as any are**, so their lines
    /// stand where the same page's do whose glyphs read: a text object that
    /// ended between two of them ends the line where the next stands apart
    /// and not where it goes on, one that ended after them moves nothing
    /// before them, and an artifact inside the span is a line of its own
    /// where it is kept and breaks the line where it is not.
    #[test]
    fn a_span_of_unread_glyphs_breaks_its_lines_where_any_does() {
        use Step::{Artifact, Close, NextObject, Open, Show};
        let edges = |page: &TextPage| -> Vec<Vec<f64>> {
            standing(page)
                .iter()
                .map(|line| line.iter().map(|(_, x, _)| *x).collect())
                .collect()
        };
        // Each span's inside after a glyph outside it, and how many lines the
        // two are, the artifact kept and not.
        let cases: [(&[Step<'_>], usize, usize); 6] = [
            (&[Show("", 0.0), NextObject, Show("", 200.0)], 2, 2),
            (&[Show("", 0.0), NextObject, Show("", 5.0)], 1, 1),
            (&[Show("", 60.0), NextObject], 1, 1),
            (&[NextObject, Show("", 200.0), Show("", 205.0)], 2, 2),
            (
                &[
                    Show("", 0.0),
                    Artifact,
                    Show("", 5.0),
                    Close,
                    Show("", 10.0),
                ],
                3,
                2,
            ),
            (&[Artifact, Show("", 5.0), Close], 2, 1),
        ];
        for (at, (inside, keeping, dropping)) in cases.iter().enumerate() {
            let page = |text: &str, reads: bool, d: TextDevice| {
                let mut steps = vec![Show("a", -5.0), Open(text)];
                steps.extend(inside.iter().map(|step| match step {
                    Show(_, x) if reads => Show("x", *x),
                    Show(text, x) => Show(text, *x),
                    Step::Draw(x) => Step::Draw(*x),
                    Artifact => Artifact,
                    NextObject => NextObject,
                    Open(_) | Close => Close,
                }));
                steps.push(Close);
                told(d, &steps)
            };
            for (d, lines) in [
                (TextDevice::keeping_artifacts as fn() -> TextDevice, keeping),
                (TextDevice::new, dropping),
            ] {
                let unread = page("two", false, d());
                assert_eq!(edges(&unread), edges(&page("two", true, d())), "case {at}");
                assert_eq!(unread.lines().len(), *lines, "case {at}");
            }
        }
    }

    /// The box held for a character is asked for by the character: its
    /// glyph's, its span's where no glyph drew it, and none for a space
    /// nothing drew and for a page read with the em box.
    #[test]
    fn a_held_box_is_asked_for_by_its_character() {
        let extent = GlyphExtent {
            ascent_descent: None,
            ink: Some((0.1, 0.0, 0.4, 0.6)),
        };
        let read = |boxes: CharBoxes| {
            let mut d = boxed(boxes);
            let state = GraphicsState::new(Matrix::IDENTITY);
            let props = MarkedProps {
                actual_text: Some("a".into()),
                ..MarkedProps::default()
            };
            d.begin_marked_content(b"Span", true, None, Some(&props));
            for (x, text) in [(0.0, "a"), (5.0, "b")] {
                d.show_glyph(
                    &with_extent(glyph(text, x, 700.0, 10.0), Some(extent)),
                    &state,
                );
            }
            d.end_marked_content();
            d.finish_held()
        };
        let (page, held) = read(CharBoxes::Outline);
        let drawn = page.lines()[0].chars[0].clone();
        let span = drawn.stated.expect("in the span");
        let whole = held.of_span(span).expect("the span's");
        let (x0, y0, x1, y1) = whole.bounds();
        assert!(near((x0, y0), (1.0, 700.0)) && near((x1, y1), (9.0, 706.0)));
        assert_eq!(held.of_span(span + 1), None);

        let mut on_glyph = drawn.clone();
        on_glyph.glyph = Some(1);
        let second = upright(5.0, (0.1, 0.0, 0.4, 0.6));
        assert!(same_quad(&held.of(&on_glyph).expect("held"), &second));
        let mut on_span = drawn;
        on_span.glyph = None;
        assert_eq!(held.of(&on_span), Some(whole));
        on_span.inserted = true;
        assert_eq!(held.of(&on_span), None);

        let (page, held) = read(CharBoxes::EmBox);
        assert_eq!(held.of(&page.lines()[0].chars[0]), None);
    }

    /// An `/ActualText` character placed on its span's box rather than on a
    /// glyph takes the union of its span's held boxes; a character of no
    /// glyph and no span keeps its quad.
    #[test]
    fn a_stated_character_on_its_span_takes_its_spans_boxes() {
        let extent = GlyphExtent {
            ascent_descent: None,
            ink: Some((0.1, 0.0, 0.4, 0.6)),
        };
        let mut d = boxed(CharBoxes::Outline);
        let state = GraphicsState::new(Matrix::IDENTITY);
        let props = MarkedProps {
            actual_text: Some("xy".into()),
            ..MarkedProps::default()
        };
        d.begin_marked_content(b"Span", true, None, Some(&props));
        d.show_glyph(
            &with_extent(glyph("a", 0.0, 700.0, 10.0), Some(extent)),
            &state,
        );
        d.show_glyph(
            &with_extent(glyph("b", 5.0, 700.0, 10.0), Some(extent)),
            &state,
        );
        d.end_marked_content();
        let (mut page, held) = d.finish_held();
        let lone = Quad {
            ll: (50.0, 50.0),
            lr: (51.0, 50.0),
            ul: (50.0, 51.0),
            ur: (51.0, 51.0),
        };
        if let Some(line) = page
            .blocks_mut()
            .first_mut()
            .and_then(|b| b.lines.first_mut())
        {
            let mut stated = line.chars[0].clone();
            stated.glyph = None;
            stated.text = "x".into();
            let mut neither = stated.clone();
            neither.stated = None;
            neither.quad = lone;
            line.chars.push(stated);
            line.chars.push(neither);
        }
        held.apply(&mut page);
        let chars: Vec<&TextChar> = page
            .lines()
            .into_iter()
            .flat_map(|l| l.chars.iter())
            .collect();
        let (x0, y0, x1, y1) = chars[2].quad.bounds();
        assert!(
            near((x0, y0), (1.0, 700.0)) && near((x1, y1), (9.0, 706.0)),
            "{:?}",
            chars[2].quad
        );
        assert_eq!(chars[3].quad, lone);
    }

    /// A source that answers every glyph's extent and counts the questions; a
    /// code under 32 of it stands for no text.
    struct Measuring {
        fonts: std::cell::Cell<usize>,
        inks: std::cell::Cell<usize>,
    }

    impl crate::interpret::FontSource for Measuring {
        fn decode(&self, font: &[u8], bytes: &[u8]) -> Vec<(u32, String, f64)> {
            let mut decoded = crate::interpret::FontSource::decode(&Simple, font, bytes);
            for (code, text, _) in &mut decoded {
                if *code < 32 {
                    text.clear();
                }
            }
            decoded
        }
        fn vertical_metrics(&self, font: &[u8], code: u32) -> (f64, f64, f64) {
            crate::interpret::FontSource::vertical_metrics(&Simple, font, code)
        }
        fn font_extent(&self, _font: &[u8]) -> Option<(f64, f64)> {
            self.fonts.set(self.fonts.get() + 1);
            Some((0.75, -0.25))
        }
        fn glyph_ink(&self, _font: &[u8], code: u32) -> Option<(f64, f64, f64, f64)> {
            self.inks.set(self.inks.get() + 1);
            (code != u32::from(b' ')).then_some((0.0, 0.0, 0.5, 0.5))
        }
    }

    /// **The interpreter asks for extents only where the device wants
    /// them**: the font's once a showing operator and the ink once a glyph,
    /// under a box option; the ink of the glyphs that say nothing, where
    /// spaces are inserted; and nothing by default.
    #[test]
    fn the_interpreter_asks_for_extents_only_where_the_device_wants_them() {
        let content = b"BT /F 10 Tf 100 700 Td (ab) Tj [(c) -100 ( d)] TJ ET";
        let source = Measuring {
            fonts: std::cell::Cell::new(0),
            inks: std::cell::Cell::new(0),
        };
        let mut plain = TextDevice::new();
        crate::interpret::interpret(content, Matrix::IDENTITY, &mut plain, &source);
        assert_eq!((source.fonts.get(), source.inks.get()), (0, 0));
        let em = plain.finish();

        let mut outlined = boxed(CharBoxes::Outline);
        crate::interpret::interpret(content, Matrix::IDENTITY, &mut outlined, &source);
        // `(ab)`, `(c)` and `( d)`: three strings shown, five glyphs.
        assert_eq!((source.fonts.get(), source.inks.get()), (3, 5));
        let outlined = outlined.finish();
        assert_eq!(outlined.plain_text(), em.plain_text());

        let source = Measuring {
            fonts: std::cell::Cell::new(0),
            inks: std::cell::Cell::new(0),
        };
        let mut spacing = TextDevice::with_options(&ExtractionOptions {
            insert_spaces: true,
            ..ExtractionOptions::default()
        });
        let said = b"BT /F 10 Tf 100 700 Td (a\x01\x02b c) Tj ET";
        crate::interpret::interpret(said, Matrix::IDENTITY, &mut spacing, &source);
        assert_eq!((source.fonts.get(), source.inks.get()), (0, 2));
        assert_eq!(spacing.finish().plain_text(), "ab c\n");

        let quads: Vec<Quad> = drawn_chars(&outlined).into_iter().map(|(_, q)| q).collect();
        let at_a = &quads[0];
        assert!(
            near(at_a.ll, (100.0, 700.0)) && near(at_a.ur, (105.0, 705.0)),
            "{at_a:?}"
        );
    }

    /// A character of `text` at `x` along an upright baseline at 700, at a
    /// size of 10, `ems` wide, carrying a sequence, a stream, a font, a span
    /// and a glyph, so that a split is seen to keep them.
    fn drawn(text: &str, x: f64, ems: f64) -> TextChar {
        TextChar {
            flags: Default::default(),
            inserted: false,
            text: text.into(),
            quad: upright(x, (0.0, -0.2, ems, 0.8)),
            size: 10.0,
            origin: (x, 700.0),
            mcid: Some(4),
            stream: 7,
            font: Some(std::sync::Arc::from("Lig")),
            stated: Some(2),
            artifact: false,
            glyph: Some(9),
            show: Some(3),
            lang: None,
        }
    }

    /// A page of one line of `chars`, in `wmode`, read left to right.
    fn line_of(chars: Vec<TextChar>, wmode: WritingMode) -> TextPage {
        let text: String = chars.iter().map(|c| c.text.as_str()).collect();
        let quad = enclosing(chars.iter().map(|c| c.quad)).expect("a box");
        TextPage::new(
            vec![TextBlock {
                lines: vec![TextLine {
                    chars,
                    text,
                    quad,
                    wmode,
                    rtl: false,
                    size: 10.0,
                }],
                quad,
                align: None,
            }],
            BTreeMap::new(),
            Vec::new(),
            Vec::new(),
        )
    }

    /// The options that split ligatures, or normalise white space, alone.
    fn character_options(split_ligatures: bool, normalize_whitespace: bool) -> ExtractionOptions {
        ExtractionOptions {
            split_ligatures,
            normalize_whitespace,
            ..ExtractionOptions::default()
        }
    }

    /// The text, the box's left and right and the origin's `x` of each of
    /// `page`'s characters.
    fn spans_of(page: &TextPage) -> Vec<(String, f64, f64, f64)> {
        page.lines()
            .iter()
            .flat_map(|line| line.chars.iter())
            .map(|c| {
                let (x0, _, x1, _) = c.quad.bounds();
                (c.text.clone(), x0, x1, c.origin.0)
            })
            .collect()
    }

    /// Whether two lists of characters' texts, boxes and origins are one, to
    /// a millionth of a point.
    fn same_spans(a: &[(String, f64, f64, f64)], b: &[(&str, f64, f64, f64)]) -> bool {
        a.len() == b.len()
            && a.iter().zip(b).all(|((t, x0, x1, o), (u, y0, y1, p))| {
                t == u && near((*x0, *x1), (*y0, *y1)) && (o - p).abs() < 1e-6
            })
    }

    /// **A ligature splits into its letters, tiling its quad**
    /// (`docs/design/extraction-options.md`, option 1): a character whose
    /// text is `ffi` comes back as three, U+FB01 as two, each an equal share
    /// along the baseline in reading order, its origin at its share's start
    /// and every other field the character's; an Arabic and a Hebrew
    /// ligature form give their first letter the share at the right; a
    /// letter and its mark, and a mark opening a text, stay one piece.
    #[test]
    fn a_ligature_splits_into_its_letters_tiling_its_quad() {
        let mut page = line_of(
            vec![
                drawn("ffi", 0.0, 1.5),
                drawn("\u{FB01}", 20.0, 1.0),
                drawn("\u{FEFB}", 40.0, 1.0),
                drawn("\u{FB4F}", 60.0, 1.0),
                drawn("e\u{301}", 80.0, 0.5),
                drawn("\u{301}x", 90.0, 0.5),
            ],
            WritingMode::Horizontal,
        );
        apply_character_options(&mut page, &character_options(true, false));
        assert!(
            same_spans(
                &spans_of(&page),
                &[
                    ("f", 0.0, 5.0, 0.0),
                    ("f", 5.0, 10.0, 5.0),
                    ("i", 10.0, 15.0, 10.0),
                    ("f", 20.0, 25.0, 20.0),
                    ("i", 25.0, 30.0, 25.0),
                    ("\u{644}", 45.0, 50.0, 45.0),
                    ("\u{627}", 40.0, 45.0, 40.0),
                    ("\u{5D0}", 65.0, 70.0, 65.0),
                    ("\u{5DC}", 60.0, 65.0, 60.0),
                    ("e\u{301}", 80.0, 85.0, 80.0),
                    ("\u{301}x", 90.0, 95.0, 90.0),
                ]
            ),
            "{:?}",
            spans_of(&page)
        );
        let line = page.lines()[0];
        assert_eq!(
            line.text,
            "ffifi\u{644}\u{627}\u{5D0}\u{5DC}e\u{301}\u{301}x"
        );
        for c in &line.chars {
            assert_eq!(
                (
                    c.mcid,
                    c.stream,
                    c.font.as_deref(),
                    c.stated,
                    c.glyph,
                    c.show,
                    c.size
                ),
                (Some(4), 7, Some("Lig"), Some(2), Some(9), Some(3), 10.0),
                "{:?} keeps its fields",
                c.text
            );
            let (_, y0, _, y1) = c.quad.bounds();
            assert!(near((y0, y1), (698.0, 708.0)), "{:?}: its height", c.text);
        }
        assert_eq!(ligature_letters('\u{FB03}'), Some(&['f', 'f', 'i'][..]));
        assert_eq!(ligature_letters('f'), None);
        assert_eq!(
            ligature_letters('\u{FB2A}'),
            None,
            "a letter with its point"
        );
    }

    /// A vertical line's letters run down its column, the first at the top.
    #[test]
    fn a_vertical_ligature_splits_down_its_column() {
        let mut c = drawn("fl", 0.0, 1.0);
        c.quad = Quad {
            ul: (0.0, 720.0),
            ur: (10.0, 720.0),
            ll: (0.0, 700.0),
            lr: (10.0, 700.0),
        };
        c.origin = (5.0, 720.0);
        let mut page = line_of(vec![c], WritingMode::Vertical);
        apply_character_options(&mut page, &character_options(true, false));
        let chars = &page.lines()[0].chars;
        assert_eq!(chars.len(), 2);
        assert_eq!((chars[0].text.as_str(), chars[1].text.as_str()), ("f", "l"));
        assert!(near(chars[0].quad.ul, (0.0, 720.0)) && near(chars[0].quad.ll, (0.0, 710.0)));
        assert!(near(chars[1].quad.ul, (0.0, 710.0)) && near(chars[1].quad.lr, (10.0, 700.0)));
        assert!(near(chars[0].origin, (5.0, 720.0)) && near(chars[1].origin, (5.0, 710.0)));
    }

    /// **White space is normalised**: a tab, a no-break space and an
    /// ideographic space each read as one U+0020, an em space inside a text
    /// too, each character keeping its box; a zero-width space, which is no
    /// white space, is kept; and with the splits a ligature's white space
    /// reads so as well.
    #[test]
    fn white_space_is_normalised_one_for_one() {
        let fresh = || {
            line_of(
                vec![
                    drawn("a", 0.0, 0.5),
                    drawn("\t", 5.0, 0.5),
                    drawn("b", 10.0, 0.5),
                    drawn("\u{A0}", 15.0, 0.5),
                    drawn("c", 20.0, 0.5),
                    drawn("\u{3000}", 25.0, 1.0),
                    drawn("d\u{2003}e", 35.0, 1.0),
                    drawn("\u{200B}", 45.0, 0.5),
                ],
                WritingMode::Horizontal,
            )
        };
        let mut page = fresh();
        apply_character_options(&mut page, &character_options(false, true));
        assert_eq!(page.plain_text(), "a b c d e\u{200B}\n");
        let quads = |page: &TextPage| -> Vec<Quad> {
            page.lines()
                .iter()
                .flat_map(|line| line.chars.iter())
                .map(|c| c.quad)
                .collect()
        };
        assert_eq!(quads(&page), quads(&fresh()));

        let mut both = fresh();
        apply_character_options(&mut both, &character_options(true, true));
        assert_eq!(both.plain_text(), "a b c d e\u{200B}\n");
        assert_eq!(both.lines()[0].chars.len(), 10, "d, the space and e split");
    }

    /// **With both options off the page is left as it is**, to the bit;
    /// and a search after a split finds a match inside a ligature boxed
    /// inside it, where before it the match was the whole glyph or none.
    #[test]
    fn the_character_options_change_nothing_unasked_and_search_reads_the_letters() {
        let fresh = || {
            line_of(
                vec![drawn("ffi", 0.0, 1.5), drawn("\u{FB01}", 20.0, 1.0)],
                WritingMode::Horizontal,
            )
        };
        let mut kept = fresh();
        apply_character_options(&mut kept, &ExtractionOptions::default());
        assert_eq!(format!("{kept:?}"), format!("{:?}", fresh()));

        let before = fresh();
        assert_eq!(before.search("fi").len(), 1, "inside the ffi glyph only");
        let mut split = fresh();
        apply_character_options(&mut split, &character_options(true, false));
        let hits = split.search("fi");
        assert_eq!(hits.len(), 2, "{hits:?}");
        let (x0, _, x1, _) = hits[0].bounds();
        assert!(near((x0, x1), (5.0, 15.0)), "inside ffi: {x0}..{x1}");
        let (x0, _, x1, _) = hits[1].bounds();
        assert!(near((x0, x1), (20.0, 30.0)), "the fi ligature: {x0}..{x1}");
    }

    /// What an artifact scope draws is not the page's text (14.8.2.2), so a
    /// code nothing maps inside a dropped one is not said; a device that
    /// keeps artifacts reads it, and says it.
    #[test]
    fn an_unmapped_code_only_counts_where_its_glyph_would_be_read() {
        let state = GraphicsState::new(Matrix::IDENTITY);
        for keep in [false, true] {
            let mut d = if keep {
                TextDevice::keeping_artifacts()
            } else {
                TextDevice::new()
            };
            d.show_glyph(&glyph("a", 0.0, 700.0, 10.0), &state);
            d.begin_marked_content(b"Artifact", true, None, None);
            d.show_glyph(&unmapped(3, 10.0), &state);
            d.end_marked_content();
            let p = d.finish();
            let expected = if keep {
                vec![TextWarning::UnmappedCode { code: 3 }]
            } else {
                Vec::new()
            };
            assert_eq!(p.warnings, expected, "keeping artifacts: {keep}");
        }
    }

    /// Through the interpreter: a byte the font maps to nothing, between two
    /// it maps, is said once however often it is shown, and the text reads
    /// the two that map, as one line.
    #[test]
    fn an_unmapped_byte_of_a_shown_string_is_reported() {
        let page = extract_threes(b"BT /F 10 Tf 100 700 Td (a\\001\\001b) Tj (\\001) Tj ET");
        assert_eq!(page.plain_text(), "ab\n");
        assert_eq!(page.lines().len(), 1);
        assert_eq!(page.warnings, vec![TextWarning::UnmappedCode { code: 1 }]);
    }

    /// Every byte is one code, half an em wide, standing for itself.
    struct Simple;

    impl crate::interpret::FontSource for Simple {
        fn decode(&self, _font: &[u8], bytes: &[u8]) -> Vec<(u32, String, f64)> {
            bytes
                .iter()
                .map(|&b| (u32::from(b), char::from(b).to_string(), 500.0))
                .collect()
        }
        fn vertical_metrics(&self, _font: &[u8], _code: u32) -> (f64, f64, f64) {
            (0.0, 880.0, -1000.0)
        }
    }

    fn extract(content: &[u8]) -> TextPage {
        let mut device = TextDevice::new();
        crate::interpret::interpret(content, Matrix::IDENTITY, &mut device, &Simple);
        device.finish()
    }

    /// **A rise is not a line break**, and one raised glyph between two
    /// ordinary ones is the case that says so.
    ///
    /// `A`, then `B` twelve units up, then `C` back on the baseline, at a size
    /// of ten — so the rise is more than half an em and a build that asked
    /// where the *ink* was would split the line at `B` and again at `C`, since
    /// the line's remembered origin is the previous glyph's. Three lines out
    /// of one sentence, and the sentence is a footnote marker in the middle of
    /// a paragraph or a `GPOS` mark on its base.
    ///
    /// The glyphs are counted as well as the lines, because a build that
    /// dropped the raised glyph altogether would also produce one line.
    #[test]
    fn a_rise_does_not_start_a_new_line() {
        let page = extract(b"BT /F0 10 Tf 0 700 Td (A) Tj 12 Ts (B) Tj 0 Ts (C) Tj ET");
        let lines = page.lines();
        assert_eq!(
            lines.len(),
            1,
            "a superscript split the line: {:?}",
            page.plain_text()
        );
        assert_eq!(page.plain_text(), "ABC\n");
    }

    /// And the geometry a caller reads back is still the **risen** one.
    ///
    /// The baseline is used to decide line membership and for nothing else: a
    /// selection rectangle drawn on the baseline would not cover the
    /// superscript it is selecting, so `TextChar::origin` and the quad keep
    /// where the ink is.
    #[test]
    fn a_risen_glyph_keeps_the_position_it_was_drawn_at() {
        let page = extract(b"BT /F0 10 Tf 0 700 Td (A) Tj 12 Ts (B) Tj 0 Ts (C) Tj ET");
        let line = page.lines().first().copied().expect("one line");
        let raised = line
            .chars
            .iter()
            .find(|c| c.text == "B")
            .expect("the raised glyph");
        assert!(
            (raised.origin.1 - 712.0).abs() < 1e-9,
            "the raised glyph moved to {:?}",
            raised.origin
        );
        let (_, y0, _, _) = raised.quad.bounds();
        assert!(y0 > 700.0, "its quad is on the baseline: {y0}");
    }

    /// A scope with one ordinary font, `/F`, every byte of which stands for
    /// itself but `0x01`, which stands for nothing, and one Type 3 font,
    /// `/T3`, whose codes each test a way a glyph procedure can go:
    ///
    /// - `a` and `b` stand for `H` and `i`, a full em and half an em wide,
    ///   and fill a square;
    /// - `s` stands for `S` and shows `x` in `/F`;
    /// - `u` stands for `U` and shows `/F`'s code that stands for nothing;
    /// - `z` stands for nothing, takes no width, and fills;
    /// - `r` stands for `R` and shows itself, with no identity to be taken
    ///   for a cycle by, so it runs until the depth cap stops it.
    struct Threes;

    impl crate::interpret::FontSource for Threes {
        fn decode(&self, font: &[u8], bytes: &[u8]) -> Vec<(u32, String, f64)> {
            bytes
                .iter()
                .map(|&b| {
                    let (text, width) = match (font, b) {
                        (b"T3", b'a') => ("H".to_string(), 1000.0),
                        (b"T3", b'b') => ("i".to_string(), 500.0),
                        (b"T3", b's') => ("S".to_string(), 1000.0),
                        (b"T3", b'u') => ("U".to_string(), 1000.0),
                        (b"T3", b'r') => ("R".to_string(), 1000.0),
                        (b"T3", _) => (String::new(), 0.0),
                        (_, 1) => (String::new(), 600.0),
                        _ => (char::from(b).to_string(), 600.0),
                    };
                    (u32::from(b), text, width)
                })
                .collect()
        }

        fn vertical_metrics(&self, _font: &[u8], _code: u32) -> (f64, f64, f64) {
            (0.0, 880.0, -1000.0)
        }

        fn type3_glyph(&self, font: &[u8], code: u32) -> Option<crate::interpret::Type3Glyph> {
            if font != b"T3" {
                return None;
            }
            let content: &[u8] = match u8::try_from(code).ok()? {
                b's' => b"1000 0 d0 BT /F 1000 Tf (x) Tj ET",
                b'u' => b"1000 0 d0 BT /F 1000 Tf <01> Tj ET",
                b'r' => b"1000 0 d0 0 0 1000 500 re f BT /T3 1000 Tf (r) Tj ET",
                _ => b"1000 0 d0 0 0 1000 1000 re f",
            };
            Some(crate::interpret::Type3Glyph {
                content: content.to_vec(),
                matrix: Matrix::scale(0.001, 0.001),
                stream: 0,
                font: 0,
            })
        }
    }

    fn extract_threes(content: &[u8]) -> TextPage {
        let mut device = TextDevice::new();
        crate::interpret::interpret(content, Matrix::IDENTITY, &mut device, &Threes);
        device.finish()
    }

    fn near(a: (f64, f64), b: (f64, f64)) -> bool {
        (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9
    }

    /// 9.6.4: a Type 3 glyph's text is read where the glyph is placed — the
    /// text matrix and the size, the font matrix taking its width to text
    /// space — though nothing of the glyph but its procedure's square is
    /// drawn.
    #[test]
    fn a_type3_glyph_is_read_where_it_is_placed() {
        let page = extract_threes(b"BT /T3 10 Tf 100 700 Td (ab) Tj ET");
        assert_eq!(page.plain_text(), "Hi\n");
        let line = page.lines().first().copied().expect("one line");
        assert_eq!(line.chars.len(), 2);
        let (h, i) = (&line.chars[0], &line.chars[1]);
        assert!(near(h.origin, (100.0, 700.0)), "{:?}", h.origin);
        // A full em of a ten-unit size, through the font matrix's 0.001.
        assert!(near(i.origin, (110.0, 700.0)), "{:?}", i.origin);
        assert!(near(h.quad.ll, (100.0, 698.0)), "{:?}", h.quad);
        assert!(near(h.quad.ur, (110.0, 708.0)), "{:?}", h.quad);
        // Half an em wide.
        assert!(near(i.quad.lr, (115.0, 698.0)), "{:?}", i.quad);
        assert_eq!(page.search("hi").len(), 1, "and it is found");
    }

    /// A procedure that draws its glyph with text of its own has handed that
    /// text over already, so the glyph's own is not read again: `s` reads as
    /// the `x` its procedure shows, once.
    #[test]
    fn a_procedure_that_shows_text_is_read_once() {
        let page = extract_threes(b"BT /T3 10 Tf 100 700 Td (s) Tj ET");
        assert_eq!(page.plain_text(), "x\n");
    }

    /// But text that stands for nothing is no text: `u`'s procedure shows a
    /// code that maps to nothing, and the glyph reads as its own `U`.
    #[test]
    fn a_procedure_whose_own_text_maps_nothing_is_read_as_its_glyph() {
        let page = extract_threes(b"BT /T3 10 Tf 100 700 Td (u) Tj ET");
        assert_eq!(page.plain_text(), "U\n");
    }

    /// A code that maps to nothing adds nothing, as a shown glyph's does, and
    /// the glyphs either side of it stay one line.
    #[test]
    fn a_type3_code_that_maps_nothing_adds_nothing() {
        let page = extract_threes(b"BT /T3 10 Tf 100 700 Td (azb) Tj ET");
        assert_eq!(page.plain_text(), "Hi\n");
        assert!(extract_threes(b"BT /T3 10 Tf 100 700 Td (zz) Tj ET")
            .plain_text()
            .is_empty());
    }

    /// And a Type 3 code that maps to nothing is said, as a shown glyph's is;
    /// a procedure that shows a code its own font maps to nothing says that
    /// code, and its glyph still reads as its own `U`.
    #[test]
    fn a_type3_code_that_maps_nothing_is_reported() {
        let page = extract_threes(b"BT /T3 10 Tf 100 700 Td (azbz) Tj ET");
        assert_eq!(page.plain_text(), "Hi\n");
        assert_eq!(
            page.warnings,
            vec![TextWarning::UnmappedCode {
                code: u32::from(b'z')
            }]
        );
        let page = extract_threes(b"BT /T3 10 Tf 100 700 Td (u) Tj ET");
        assert_eq!(page.plain_text(), "U\n");
        assert_eq!(page.warnings, vec![TextWarning::UnmappedCode { code: 1 }]);
        assert!(extract_threes(b"BT /T3 10 Tf 100 700 Td (ab) Tj ET")
            .warnings
            .is_empty());
    }

    /// A procedure passed over — here at the depth cap, the innermost of the
    /// sixteen runs of a glyph that shows itself — is a drawing's limit and
    /// not the text's: the innermost glyph is read, and every glyph around it
    /// has that text as its procedure's own, so `R` is read once.
    #[test]
    fn a_glyph_passed_over_at_the_depth_cap_is_read_once() {
        let page = extract_threes(b"BT /T3 10 Tf 100 700 Td (r) Tj ET");
        assert_eq!(page.plain_text(), "R\n");
    }

    /// A Type 3 glyph's text is the page's as any glyph's is: inside an
    /// artifact it is dropped (14.8.2.2), and beside an ordinary font's
    /// glyphs it joins their line.
    #[test]
    fn a_type3_glyph_reads_as_any_glyph_reads() {
        assert!(
            extract_threes(b"/Artifact BMC BT /T3 10 Tf 100 700 Td (ab) Tj ET EMC")
                .plain_text()
                .is_empty()
        );
        let page = extract_threes(b"BT /F 10 Tf 100 700 Td (x) Tj /T3 10 Tf (ab) Tj ET");
        assert_eq!(page.plain_text(), "xHi\n");
        assert_eq!(page.lines().len(), 1);
    }

    /// Every drawing device leaves the report alone: a recording of a Type 3
    /// run is the procedure's paints and nothing else, the same calls in the
    /// same order whatever the glyph's codes stand for.
    #[test]
    fn a_recording_keeps_none_of_a_type3_glyphs_text() {
        use crate::record::{EventKind, RecordingDevice};
        let kinds = |content: &[u8]| {
            let mut device = RecordingDevice::new();
            crate::interpret::interpret(content, Matrix::IDENTITY, &mut device, &Threes);
            device.kinds()
        };
        let mapped = kinds(b"BT /T3 10 Tf 100 700 Td (ab) Tj ET");
        let unmapped = kinds(b"BT /T3 10 Tf 100 700 Td (zz) Tj ET");
        assert_eq!(mapped, unmapped, "the text a code stands for draws nothing");
        assert_eq!(
            mapped
                .iter()
                .filter(|kind| **kind == EventKind::FillPath)
                .count(),
            2,
            "each glyph's square: {mapped:?}"
        );
        assert!(
            !mapped.contains(&EventKind::ShowGlyph),
            "a Type 3 glyph is run, not shown: {mapped:?}"
        );
    }

    /// A page of `glyphs`, each shown as it comes, read with spaces inserted
    /// (`docs/design/extraction-options.md`, option 3) or not.
    fn with_spaces(glyphs: &[Glyph], insert_spaces: bool) -> TextPage {
        let mut d = TextDevice::with_options(&ExtractionOptions {
            insert_spaces,
            ..ExtractionOptions::default()
        });
        let state = GraphicsState::new(Matrix::IDENTITY);
        for g in glyphs {
            d.show_glyph(g, &state);
        }
        d.finish()
    }

    /// Each character of a page's lines: its text and whether it was
    /// inserted.
    fn inserted_marks(page: &TextPage) -> Vec<Vec<(String, bool)>> {
        page.lines()
            .iter()
            .map(|line| {
                line.chars
                    .iter()
                    .map(|c| (c.text.clone(), c.inserted))
                    .collect()
            })
            .collect()
    }

    /// **A gap wider than 0.15 of an em is a space when asked** (FT-17.7):
    /// two glyphs of 10 units an em, the first's box ending at 5 and the
    /// second's starting at 7, read `a b` with the option, the space's quad
    /// spanning 5 to 7 along the line and the first glyph's em box across
    /// it, its origin the first glyph's far edge on its baseline, its size,
    /// sequence and font the first glyph's and no glyph; and `ab` without it.
    #[test]
    fn a_gap_wider_than_the_threshold_is_a_space_when_asked() {
        let mut a = glyph("a", 0.0, 700.0, 10.0);
        a.font_name = Some("F".into());
        let mut b = glyph("b", 7.0, 700.0, 10.0);
        b.font_name = Some("F".into());
        let glyphs = [a, b];
        assert_eq!(
            with_spaces(&glyphs, false).plain_text(),
            "ab\n",
            "off by default"
        );
        assert_eq!(page(&glyphs).plain_text(), "ab\n");

        let page = with_spaces(&glyphs, true);
        assert_eq!(page.plain_text(), "a b\n");
        let line = page.lines()[0];
        assert_eq!(line.chars.len(), 3);
        let space = &line.chars[1];
        assert!(space.inserted);
        assert!(!line.chars[0].inserted && !line.chars[2].inserted);
        assert_eq!(space.quad.bounds(), (5.0, 698.0, 7.0, 708.0));
        assert_eq!(space.origin, (5.0, 700.0));
        assert_eq!(space.size, 10.0);
        assert_eq!(space.glyph, None);
        assert_eq!(space.font.as_deref(), Some("F"));
        assert_eq!(
            (space.mcid, space.stated, space.artifact),
            (None, None, false)
        );
        assert_eq!(line.chars[2].glyph, Some(1), "the glyphs keep their places");
    }

    /// **A kern, a drawn space and a new line insert nothing** (FT-17.7): a
    /// gap of exactly 0.15 of an em and one of a tenth add nothing; a space
    /// drawn between two words, however far apart, is the only space; the
    /// larger of two sizes sets the threshold; and a glyph on another
    /// baseline starts a line rather than gaining a space.
    #[test]
    fn a_kern_a_drawn_space_and_a_new_line_insert_nothing() {
        for gap in [1.5, 1.0, 0.0, -1.0] {
            let glyphs = [
                glyph("a", 0.0, 700.0, 10.0),
                glyph("b", 5.0 + gap, 700.0, 10.0),
            ];
            assert_eq!(
                with_spaces(&glyphs, true).plain_text(),
                "ab\n",
                "a gap of {gap}"
            );
        }
        let drawn = [
            glyph("a", 0.0, 700.0, 10.0),
            glyph(" ", 9.0, 700.0, 10.0),
            glyph("b", 20.0, 700.0, 10.0),
        ];
        assert_eq!(
            inserted_marks(&with_spaces(&drawn, true)),
            vec![vec![
                ("a".to_owned(), false),
                (" ".to_owned(), false),
                ("b".to_owned(), false)
            ]]
        );
        // 1.6 is past 0.15 of 10 and not of 20.
        let larger = [glyph("a", 0.0, 700.0, 10.0), glyph("b", 6.6, 700.0, 20.0)];
        assert_eq!(with_spaces(&larger, true).plain_text(), "ab\n");
        let lines = [glyph("a", 0.0, 700.0, 10.0), glyph("b", 20.0, 680.0, 10.0)];
        assert_eq!(with_spaces(&lines, true).plain_text(), "a\nb\n");
    }

    /// **A pen gone back along the line takes its space between the same
    /// two glyphs** (FT-17.7): `b` drawn at 20 and then `a` at 10, its box
    /// ending at 15, is a space from 15 to 20 whose origin is `b`'s near
    /// edge, where the gap starts as the pen goes.
    #[test]
    fn a_pen_gone_back_takes_its_space_between_the_same_two_glyphs() {
        let glyphs = [glyph("b", 20.0, 700.0, 10.0), glyph("a", 10.0, 700.0, 10.0)];
        let page = with_spaces(&glyphs, true);
        let line = page.lines()[0];
        let texts: Vec<&str> = line.chars.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(texts, ["b", " ", "a"], "in the order drawn");
        assert_eq!(line.chars[1].quad.bounds(), (15.0, 698.0, 20.0, 708.0));
        assert_eq!(line.chars[1].origin, (20.0, 700.0));
        assert!(line.chars[1].inserted);
    }

    /// **A mark drawn back over its base is inside its word** (FT-17.7): a
    /// combining acute of no advance drawn half a glyph back over its `e`
    /// leaves the word reaching the `e`'s far edge, so the `f` drawn there
    /// gains no space, and one drawn past the gap does.
    #[test]
    fn a_mark_drawn_back_over_its_base_is_inside_its_word() {
        let mut acute = glyph("\u{301}", 2.5, 700.0, 10.0);
        acute.advance = 0.0;
        let touching = [
            glyph("e", 0.0, 700.0, 10.0),
            acute.clone(),
            glyph("f", 5.0, 700.0, 10.0),
        ];
        assert_eq!(with_spaces(&touching, true).plain_text(), "e\u{301}f\n");
        let apart = [
            glyph("e", 0.0, 700.0, 10.0),
            acute,
            glyph("f", 8.0, 700.0, 10.0),
        ];
        assert_eq!(with_spaces(&apart, true).plain_text(), "e\u{301} f\n");
    }

    /// **What draws and reads as nothing is no gap between two words**
    /// (FT-17.7): a syllable drawn as several glyphs, of which one says all of
    /// it, is whole, whichever glyph that is, in an `/ActualText` span or out of
    /// one and however the page is read. A glyph that draws nothing is a gap,
    /// and so is the room before one that stands apart itself, or on another
    /// baseline.
    #[test]
    fn what_draws_and_reads_as_nothing_is_no_gap() {
        use Step::{Close, Draw, Open, Show};
        let read = |as_drawn: bool, steps: &[Step<'_>]| {
            let options = ExtractionOptions {
                insert_spaces: true,
                as_drawn,
                ..ExtractionOptions::default()
            };
            let page = spanned(&options, steps);
            let lines = page.lines();
            assert_eq!(lines.len(), 1);
            let drawn = lines[0].chars.iter().map(|c| c.text.as_str());
            drawn.collect::<String>()
        };
        for as_drawn in [false, true] {
            let read = |steps: &[Step<'_>]| read(as_drawn, steps);
            // Each glyph is five units wide.
            assert_eq!(read(&[Show("a", 0.0), Draw(5.0), Show("b", 10.0)]), "ab");
            let several = [Show("a", 0.0), Draw(5.0), Draw(10.0), Show("b", 15.0)];
            assert_eq!(read(&several), "ab");
            let blank = [Show("a", 0.0), Show("", 5.0), Show("b", 10.0)];
            assert_eq!(read(&blank), "a b", "nothing is drawn there");
            let apart = [Show("a", 0.0), Draw(8.0), Show("b", 13.0)];
            assert_eq!(read(&apart), "a b", "a gap stands before it");
            let after = [Show("a", 0.0), Draw(5.0), Show("b", 13.0)];
            assert_eq!(read(&after), "a b", "a gap stands after it");
            let back = [Show("b", 20.0), Draw(15.0), Show("a", 10.0)];
            assert_eq!(read(&back), "ba", "the pen goes back");
            let first = [
                Show("a", 0.0),
                Open("ki"),
                Draw(5.0),
                Show("ki", 10.0),
                Close,
                Show("b", 15.0),
            ];
            assert_eq!(read(&first), "akib", "what is said last is drawn first");
            let last = [
                Show("a", 0.0),
                Open("ki"),
                Show("ki", 5.0),
                Draw(10.0),
                Close,
                Show("b", 15.0),
            ];
            assert_eq!(read(&last), "akib", "and the other way round");
        }

        // One raised onto another baseline is no part of the word.
        let state = GraphicsState::new(Matrix::IDENTITY);
        let mut device = TextDevice::with_options(&ExtractionOptions {
            insert_spaces: true,
            ..ExtractionOptions::default()
        });
        let mut above = picture(5.0);
        above.transform.f = 720.0;
        for shown in [
            &glyph("a", 0.0, 700.0, 10.0),
            &above,
            &glyph("b", 10.0, 700.0, 10.0),
        ] {
            device.show_glyph(shown, &state);
        }
        assert_eq!(device.finish().plain_text(), "a b\n");
    }

    /// **Vertical lines take no space, and a turned line takes it in its own
    /// frame** (FT-17.7): two glyphs of a vertical run far apart are read
    /// as drawn; two of a line turned a quarter turn, the second starting 2
    /// units up past the first's box, gain a space spanning those 2 units up
    /// the page, as wide across as the first glyph's box.
    #[test]
    fn a_vertical_line_takes_no_space_and_a_turned_line_takes_it_in_its_frame() {
        let mut top = glyph("a", 100.0, 700.0, 10.0);
        top.vertical = true;
        let mut below = glyph("b", 100.0, 680.0, 10.0);
        below.vertical = true;
        assert_eq!(with_spaces(&[top, below], true).plain_text(), "ab\n");

        let turned = |text: &str, y: f64| {
            let mut g = glyph(text, 100.0, y, 10.0);
            g.transform = Matrix {
                a: 0.0,
                b: 10.0,
                c: -10.0,
                d: 0.0,
                e: 100.0,
                f: y,
            };
            g
        };
        let page = with_spaces(&[turned("a", 700.0), turned("b", 707.0)], true);
        assert_eq!(page.plain_text(), "a b\n");
        let line = page.lines()[0];
        let (first, space) = (&line.chars[0], &line.chars[1]);
        let (x0, y0, x1, y1) = space.quad.bounds();
        let (fx0, _, fx1, _) = first.quad.bounds();
        let near = |a: f64, b: f64| (a - b).abs() < 1e-9;
        assert!(
            near(y0, 705.0) && near(y1, 707.0) && near(x0, fx0) && near(x1, fx1),
            "{:?} against the first glyph's {:?}",
            space.quad.bounds(),
            first.quad.bounds()
        );
        assert!(near(space.origin.0, 100.0) && near(space.origin.1, 705.0));
    }

    /// **An inserted space is in a span only between two of its glyphs**
    /// (FT-17.7): inside an `/ActualText` span, a gap between two of its
    /// glyphs is a space in the span; past the span's end, the gap before
    /// the next glyph is a space in none, so the span's text, which replaces
    /// what the span encloses, does not take it.
    #[test]
    fn an_inserted_space_is_in_a_span_only_between_two_of_its_glyphs() {
        let mut d = TextDevice::with_options(&ExtractionOptions {
            insert_spaces: true,
            ..ExtractionOptions::default()
        });
        let state = GraphicsState::new(Matrix::IDENTITY);
        let stated = MarkedProps {
            actual_text: Some("ab".to_owned()),
            ..MarkedProps::default()
        };
        d.begin_marked_content(b"Span", true, None, Some(&stated));
        d.show_glyph(&glyph("a", 0.0, 700.0, 10.0), &state);
        d.show_glyph(&glyph("b", 7.0, 700.0, 10.0), &state);
        d.end_marked_content();
        d.show_glyph(&glyph("c", 14.0, 700.0, 10.0), &state);
        let page = d.finish();
        let chars: Vec<(&str, bool, Option<u32>)> = page.lines()[0]
            .chars
            .iter()
            .map(|c| (c.text.as_str(), c.inserted, c.stated))
            .collect();
        assert_eq!(
            chars,
            [
                ("a", false, Some(0)),
                (" ", true, Some(0)),
                ("b", false, Some(0)),
                (" ", true, None),
                ("c", false, None),
            ]
        );
    }

    /// **An inserted space keeps its gap under a box option** (FT-17.7): an
    /// outline box option puts each glyph's outline box in, and the space a
    /// span holds between two of its glyphs, drawn by no glyph, keeps the
    /// gap it spans rather than taking its span's box.
    #[test]
    fn an_inserted_space_keeps_its_gap_under_a_box_option() {
        let extent = GlyphExtent {
            ascent_descent: Some((0.9, -0.25)),
            ink: Some((0.1, 0.0, 0.4, 0.6)),
        };
        let mut d = TextDevice::with_options(&ExtractionOptions {
            boxes: CharBoxes::Outline,
            insert_spaces: true,
            ..ExtractionOptions::default()
        });
        let state = GraphicsState::new(Matrix::IDENTITY);
        let stated = MarkedProps {
            actual_text: Some("a b".to_owned()),
            ..MarkedProps::default()
        };
        d.begin_marked_content(b"Span", true, None, Some(&stated));
        d.show_glyph(
            &with_extent(glyph("a", 0.0, 700.0, 10.0), Some(extent)),
            &state,
        );
        d.show_glyph(
            &with_extent(glyph("b", 7.0, 700.0, 10.0), Some(extent)),
            &state,
        );
        d.end_marked_content();
        let (mut page, held) = d.finish_held();
        let gap = page.lines()[0].chars[1].quad;
        assert_eq!(gap.bounds(), (5.0, 698.0, 7.0, 708.0));
        held.apply(&mut page);
        let chars = &page.lines()[0].chars;
        assert!(chars[1].inserted);
        assert_eq!(chars[1].quad, gap, "the space keeps the gap");
        assert!(same_quad(
            &chars[0].quad,
            &upright(0.0, (0.1, 0.0, 0.4, 0.6))
        ));
    }

    /// **A glyph outside the clip is left out as it arrives** (FT-17.8): a
    /// character is inside where the centre of its reported box is, edges
    /// included; one left out joins no line, moves no pen and gains no
    /// inserted space, so the line and its quad are the kept characters'.
    /// Under a box option the reported box decides; a rectangle with a
    /// coordinate that is not a number keeps nothing.
    #[test]
    fn a_glyph_outside_the_clip_is_left_out_as_it_arrives() {
        let read = |clip, boxes| {
            let mut d = TextDevice::with_options(&ExtractionOptions {
                clip,
                boxes,
                insert_spaces: true,
                ..ExtractionOptions::default()
            });
            let state = GraphicsState::new(Matrix::IDENTITY);
            let extent = GlyphExtent {
                ascent_descent: Some((0.9, -0.25)),
                ink: Some((0.3, 0.0, 0.5, 0.6)),
            };
            for (text, x) in [("a", 0.0), ("b", 18.0), ("c", 5.0), ("d", 40.0)] {
                d.show_glyph(
                    &with_extent(glyph(text, x, 700.0, 10.0), Some(extent)),
                    &state,
                );
            }
            d.finish()
        };
        // The em boxes' centres are 2.5, 20.5, 7.5 and 42.5; `c` draws on
        // from `a`, so with `b` left out no gap is between them.
        let page = read(Some((0.0, 690.0, 20.0, 710.0)), CharBoxes::EmBox);
        assert_eq!(page.plain_text(), "ac\n", "b and d are past 20");
        let line = page.lines()[0];
        assert_eq!(
            line.chars.iter().map(|c| c.glyph).collect::<Vec<_>>(),
            [Some(0), Some(2)]
        );
        assert_eq!(line.quad.bounds(), (0.0, 698.0, 10.0, 708.0));
        // Edges included: a centre on x1 is inside, and `b` then stands
        // apart from both.
        assert_eq!(
            read(Some((0.0, 690.0, 20.5, 710.0)), CharBoxes::EmBox).plain_text(),
            "a b c\n"
        );
        // Under the outline option b's box is 21 to 23, its centre 22.
        assert_eq!(
            read(Some((0.0, 690.0, 21.0, 710.0)), CharBoxes::Outline).plain_text(),
            "ac\n"
        );
        assert_eq!(read(None, CharBoxes::EmBox).plain_text(), "a b c d\n");
        assert!(read(Some((f64::NAN, 0.0, 100.0, 800.0)), CharBoxes::EmBox)
            .lines()
            .is_empty());
    }

    /// Each of `rows` — a text and where its first glyph's box starts and
    /// its baseline — as a text object of its own, its 10-point glyphs half
    /// an em apart, and the page read with option 9 or without.
    fn paragraphs(rows: &[(&str, f64, f64)], indent_breaks: bool) -> TextPage {
        let mut d = TextDevice::with_options(&ExtractionOptions {
            indent_breaks,
            ..ExtractionOptions::default()
        });
        let state = GraphicsState::new(Matrix::IDENTITY);
        for &(text, x, y) in rows {
            for g in run(text, x, y) {
                d.show_glyph(&g, &state);
            }
            d.end_text();
        }
        d.finish()
    }

    /// Each block's lines' texts.
    fn blocks_of(page: &TextPage) -> Vec<Vec<&str>> {
        page.blocks()
            .iter()
            .map(|block| block.lines.iter().map(|line| line.text.as_str()).collect())
            .collect()
    }

    /// **An indented line starts a block when asked**
    /// (`docs/design/extraction-options.md`, option 9): two paragraphs at
    /// even leading, the second's first line two ems in, are one block by
    /// the gap and two with the option, each block's box its lines'; and a
    /// right-to-left paragraph indented from the right is cut the same way.
    #[test]
    fn an_indented_line_starts_a_block_only_when_asked() {
        let rows = [
            ("The first one", 0.0, 700.0),
            ("runs on and", 0.0, 688.0),
            ("ends.", 0.0, 676.0),
            ("The second", 20.0, 664.0),
            ("runs on to", 0.0, 652.0),
            ("its end.", 0.0, 640.0),
        ];
        let one = paragraphs(&rows, false);
        assert_eq!(blocks_of(&one).len(), 1, "the gap alone joins them");
        let two = paragraphs(&rows, true);
        assert_eq!(
            blocks_of(&two),
            [
                vec!["The first one", "runs on and", "ends."],
                vec!["The second", "runs on to", "its end."],
            ]
        );
        for block in two.blocks() {
            let lines = enclosing(block.lines.iter().map(|line| line.quad));
            assert_eq!(Some(block.quad), lines, "a block's box is its lines'");
        }
        assert_eq!(two.plain_text(), one.plain_text(), "the text is the same");

        // Right to left, each line set against x = 100 and the second
        // paragraph's first line two ems in from the right.
        let right = |text: &str, inset: f64, y: f64| {
            let x = 100.0 - inset - 5.0 * text.chars().count() as f64;
            (text.to_string(), x, y)
        };
        let rtl = [
            right("\u{5D0}\u{5D1}\u{5D2}\u{5D3}\u{5D4}", 0.0, 700.0),
            right("\u{5D5}\u{5D6}\u{5D7}", 0.0, 688.0),
            right("\u{5D8}\u{5D9}\u{5DB}\u{5DC}", 20.0, 676.0),
            right("\u{5DE}\u{5E0}\u{5E1}\u{5E2}\u{5E4}", 0.0, 664.0),
            right("\u{5E6}\u{5E7}", 0.0, 652.0),
        ];
        let rows: Vec<(&str, f64, f64)> =
            rtl.iter().map(|(t, x, y)| (t.as_str(), *x, *y)).collect();
        let cut = paragraphs(&rows, true);
        assert!(cut.lines().iter().all(|line| line.rtl));
        let lines: Vec<usize> = cut.blocks().iter().map(|b| b.lines.len()).collect();
        assert_eq!(lines, [2, 3], "cut before the line indented from the right");
        assert_eq!(paragraphs(&rows, false).blocks().len(), 1);
    }

    /// What option 9 keeps whole: a hanging indent, whose indented lines
    /// outnumber the others; centred lines; two pieces of one row, the
    /// second far in from the margin but on its row's baseline; and a block
    /// turned on the page, which is not measured at all.
    #[test]
    fn a_hanging_indent_centred_lines_a_row_and_a_turned_block_are_kept_whole() {
        let hanging = [
            ("Author, A.", 0.0, 700.0),
            ("A title set", 20.0, 688.0),
            ("on two lines.", 20.0, 676.0),
            ("Author, B.", 0.0, 664.0),
            ("Another title", 20.0, 652.0),
            ("and its place.", 20.0, 640.0),
        ];
        assert_eq!(blocks_of(&paragraphs(&hanging, true)).len(), 1);

        // Twenty, twelve, ten and fourteen glyphs centred on x = 50.
        let centred: Vec<(String, f64, f64)> = [20, 12, 10, 14]
            .iter()
            .enumerate()
            .map(|(at, &n)| {
                (
                    "x".repeat(n),
                    50.0 - 2.5 * n as f64,
                    700.0 - 12.0 * at as f64,
                )
            })
            .collect();
        let rows: Vec<(&str, f64, f64)> = centred
            .iter()
            .map(|(t, x, y)| (t.as_str(), *x, *y))
            .collect();
        assert_eq!(blocks_of(&paragraphs(&rows, true)).len(), 1);

        let row = [
            ("Name", 0.0, 700.0),
            ("Value", 60.0, 700.0),
            ("Other name", 0.0, 688.0),
            ("Last", 0.0, 676.0),
        ];
        let read = paragraphs(&row, true);
        assert_eq!(read.lines().len(), 4, "the row is two lines");
        assert_eq!(
            blocks_of(&read).len(),
            1,
            "a piece of a row follows nothing"
        );

        // A half turn: each glyph drawn upside down with the pen going left,
        // the lines going down the page and the fourth's left edge two ems
        // right of the others'. Measured, it would be cut.
        let mut d = TextDevice::with_options(&ExtractionOptions {
            indent_breaks: true,
            ..ExtractionOptions::default()
        });
        let state = GraphicsState::new(Matrix::IDENTITY);
        for (at, start) in [100.0, 100.0, 100.0, 120.0, 100.0, 100.0]
            .iter()
            .enumerate()
        {
            for i in 0..8 {
                let mut g = glyph("o", start - 5.0 * i as f64, 700.0 - 12.0 * at as f64, 10.0);
                g.transform.a = -10.0;
                g.transform.d = -10.0;
                d.show_glyph(&g, &state);
            }
            d.end_text();
        }
        let turned = d.finish();
        assert_eq!(turned.lines().len(), 6);
        assert_eq!(turned.blocks().len(), 1, "a turned block is not measured");
    }
}
