//! Ruling 14: extracted text is reported in **logical** order.
//!
//! A page draws its glyphs in *visual* order — left to right along the
//! baseline — and a right-to-left script is read the other way. So the
//! characters `tinker-pdf-content`'s `TextDevice` collects in content-stream
//! order are, for a producer that draws visually, an Arabic or Hebrew line
//! read backwards; and for one that draws each glyph in reading order with the
//! pen moving left, they are already right. [`into_logical_order`] answers
//! both the same way, because it never trusts the stream's order for a line
//! that holds a right-to-left character — including for where the line ends:
//!
//! The device ends a line of a tagged page with the table cell it is in, where
//! the structure tree says which that is ([`crate::Page::ending_lines_with_cells`]),
//! and no reading of the lines goes from one cell into another.
//!
//! 0. **A line the stream's order cut is one line again.** A right-to-left
//!    word drawn in reading order as several text objects, inside a
//!    left-to-right line, reaches `TextDevice` as pieces on one baseline,
//!    since a line resumes after an `ET` only where it stopped. Consecutive
//!    lines that meet end to end on one baseline make a chain, and in a chain
//!    any piece of which holds a right-to-left character, a piece joins the
//!    one before it where either holds one ([`rejoin_split_lines`]). The
//!    chain is joined whole where the bracket tie-break turns it read so — a
//!    `(` cut off at the right end of a right-to-left line from the Latin run
//!    it opens, neither holding a right-to-left character, with the rest.
//! 1. **Marks are kept with their base.** A character whose first code point
//!    is a nonspacing mark (`Bidi_Class` `NSM`) belongs to the base glyph it
//!    sits on — the neighbour, in content order, whose extent along the
//!    baseline holds the mark's centre, or failing that the nearer one. Which
//!    side of its base a producer wrote a mark on is a producer's habit, and
//!    the pairing has to survive both habits.
//! 2. **The line is put in visual order**, by where each base glyph starts
//!    along the baseline. A stable sort, so glyphs a producer overprinted at
//!    one position keep the order it wrote them in.
//! 3. **The visual line is read back through UAX #9**, by
//!    [`tinker_pdf_shape::bidi::logical_order`]: the order whose text, drawn
//!    by the algorithm, is the line as it stands. Not L2 applied to levels
//!    resolved over the drawn line — those are other levels, because W2, W5
//!    and W7 look backwards for a strong character and N1 at both neighbours,
//!    and a `%` drawn beside Arabic digits would join them. Every order is
//!    checked forwards before it is used.
//! 4. **The paragraph direction is read off the drawn line**
//!    ([`tinker_pdf_shape::bidi::drawn_direction`]): P2's first strong
//!    character is the leftmost strong one for a left-to-right paragraph and
//!    the rightmost for a right-to-left one, so a line whose two ends agree is
//!    that direction, and a line whose ends disagree goes by its majority.
//!    Classes are `Bidi_Class`, so N'Ko and Adlam read right to left like
//!    Hebrew. **One tie-break** (the ruling as amended 10 October 2026): a
//!    line with no left-to-right strong character whose leftmost unit is a
//!    strong right-to-left character and whose rightmost is punctuation
//!    (`CS`, `ON`, `ES` or `ET`, but not an opening bracket or quotation
//!    mark; whitespace and invisible format characters passed over) reads
//!    as a left-to-right paragraph **if a left-to-right paragraph draws
//!    it** — a Hebrew or Arabic word quoted in left-to-right
//!    text with its comma after it, `חו,` drawn `וח,`, which both paragraphs
//!    draw alike and which read right to left came back `,חו`. Where no
//!    left-to-right reading draws the line, it stays right to left. **And a
//!    bracket tie-break** (amended 10 October 2026, a second time;
//!    accepted by the owner on 11 October 2026): a line that draws a closing
//!    bracket left of an opening one of its kind, `)histone deacetylase(`,
//!    is read in the other direction where that direction draws the line,
//!    pairs more brackets in all, and pairs more of them facing outward and
//!    hugging what they enclose — a pair faces outward only at a
//!    right-to-left level whose `/ToUnicode` names the typed character, as
//!    this engine's writers name it, and two brackets that are no pair, a
//!    list marker's `1)` and a later `(`, pair only with the spaces outside
//!    them turned inside.
//!    [`TextLine::rtl`] is set to the direction read, for every line this
//!    touches.
//! 5. **A line of a paragraph is read in it** ([`paragraph`],
//!    [`read_in_paragraphs`]): UAX #9 resolves a paragraph before it breaks it
//!    into lines, so the lines a block sets as one are read with the text
//!    either side of each, and one its paragraph would draw otherwise than from
//!    the order step 3 reads it in is read again there. Its direction stays
//!    step 4's.
//!
//! A line with no right-to-left character is left exactly as it was
//! collected, byte for byte: no sort, no reorder. That is what keeps every
//! left-to-right page this engine has ever extracted unchanged by the ruling,
//! and it is asserted rather than assumed.
//!
//! # What it does not undo
//!
//! - **Mirroring (rule L4).** A right-to-left `(` is drawn with the glyph of
//!   `)`, and whether a producer's `/ToUnicode` names the character it stands
//!   for or the glyph's own shape is not recoverable from the line. This
//!   engine's own writers name the character, so nothing is swapped.
//! - **Texts UAX #9 draws alike.** The algorithm is not one-to-one: in a
//!   right-to-left paragraph `שלום 2026 now` and `שלום now 2026` are one
//!   picture, and this reads it as the second. `logical_order` states which
//!   one it returns; every answer draws the line as drawn.
//! - **Bracket pairs.** Rule N0 pairs brackets in the logical text, and a
//!   right-to-left run draws them mirrored, so a line holding a bracket pair
//!   can read back as another text the same picture could be:
//!   `BidiCharacterTest.txt` has 669 such cases of 91 616, and no others.
//!   And a pair drawn facing inward does not say which paragraph drew it: a
//!   line with no `dir`, Arabic at both ends and `(HDAC).` between is drawn
//!   exactly as a right-to-left paragraph whose `/ToUnicode` names the
//!   mirrored glyph draws another text, and reads as that one, `.)HDAC(`.
//! - **The paragraph's direction.** Each line's is read off the line, and a
//!   line of another direction than the ones round it is read by itself. A
//!   line of a right-to-left paragraph that begins and ends with Latin reads
//!   as a left-to-right one, and its runs come back each in the right order but
//!   placed as a left-to-right paragraph would place them. A line holding
//!   one bracket of a pair a line break parted, or quotation marks, which
//!   BD16 does not pair, gives the bracket tie-break nothing to count: where
//!   its ends disagree its majority decides, so `deacetylase). وقد أصبحنا`
//!   reads `وقد أصبحنا .)deacetylase`. And a line of a
//!   right-to-left paragraph that holds nothing left to right and *opens*
//!   with a mark of `Bidi_Class` `CS`, `ON`, `ES` or `ET` that is not `Ps` or
//!   `Pi` — a dash (`— שלום` drawn `םולש —`), a bullet, `*`, `#`, `%`, an
//!   ellipsis, or a straight or closing-form quotation mark used to open — is
//!   the tie-break's shape, a left-to-right paragraph draws it too, and it
//!   reads with the mark at its end, `שלום —`: the price of the tie-break,
//!   chosen because a quoted word's trailing punctuation is far commoner
//!   (`text_logical_order.rs` pins it by name). An opening bracket or
//!   quotation mark does not pay where `/ToUnicode` names the typed character,
//!   `(١) بند`, `“שלום` (where it names the mirrored glyph, `»` for `«`, the
//!   line ends in a closing mark and pays like a dash); nor does a mark a
//!   European number follows, `(1) פריט`, `— 2026 שלום`, `• 5 תפוחים`,
//!   since no left-to-right paragraph draws one next to the mark.
//!   Arabic-Indic digits (`AN`) do not spare it, `— ١ بند` reading
//!   `١ بند —`, nor does a number further on, `— שלום 5 חו`.
//! - **Vertical lines**, which UAX #9 does not describe.
//!
//! [`crate::Page::text_with`] with [`TextOptions::content_order`] is the
//! opt-out: the characters in the order the content stream showed them, as
//! `TextDevice` collected them.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use tinker_pdf_content::serialize::same_number;
use tinker_pdf_content::text::INSERTED_SPACE_GAP;
use tinker_pdf_content::{
    CharBoxes, CharFlags, ExtractionOptions, Quad, TextBlock, TextChar, TextLine, TextPage,
    Unmapped, WritingMode,
};
use tinker_pdf_shape::bidi::{
    drawn_reading, faces_outward, logical_order, BaseDirection, DrawnReading,
};
use tinker_pdf_shape::unicode::{bidi_class, BidiClass};

use crate::structure::Declarations;
use crate::Parallelism;

pub(crate) mod paragraph;

use paragraph::{Paragraphs, Round};

/// How [`crate::Page::text_with`] reads a page: the order of its lines, the
/// threads a walk of pages spends, and the extraction options
/// (`docs/design/extraction-options.md`).
///
/// `Default` is [`crate::Page::text`]'s behaviour, to the byte. Every field is
/// a `bool` or an enum whose default is that behaviour, so the type stays
/// `Copy` and `Eq`, and a caller names a base for the fields it does not set
/// (`..TextOptions::default()`).
///
/// A line whose producer moved to each word and wrote no space between them:
///
/// ```
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.raw(b"BT /F1 12 Tf 20 160 Td [(Pay)-300(by)-300(9)-300(March)] TJ ET");
/// # });
/// # let document = tinker_pdf::Document::open(builder.finish())?;
/// use tinker_pdf::TextOptions;
///
/// let page = document.page(0).ok_or("a page")?;
/// assert_eq!(page.text().plain_text(), "Payby9March\n");
/// let options = TextOptions { insert_spaces: true, ..TextOptions::default() };
/// assert_eq!(page.text_with(&options).plain_text(), "Pay by 9 March\n");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TextOptions {
    /// Report every line's characters in the order the content stream showed
    /// them, rather than in logical order (ruling 14).
    ///
    /// For a caller that needs the stream's own order — a redaction tool
    /// matching operators, a diff of two producers' output — and for nothing
    /// that reads the text as text.
    pub content_order: bool,
    /// The threads a text extraction may spend. [`Parallelism::Serial`] by
    /// default.
    ///
    /// Spent on the pages of [`crate::Document::text_pages`], each page read
    /// on a thread of the engine's own pool that the call starts and joins,
    /// the pages handed back in page order: each is the one
    /// [`crate::Page::text_with`] returns serially, warnings included. A page
    /// read by [`crate::Page::text_with`] is read on the calling thread
    /// whatever this says.
    pub parallelism: Parallelism,
    /// What a glyph whose code maps to no text becomes: dropped
    /// ([`Unmapped::Drop`], the default), or kept as a character standing for
    /// its code or for the glyph its font program selects. Every such code
    /// is reported as a `TextWarning::UnmappedCode` whatever this says; one
    /// [`TextOptions::match_outlines`] reads has text, and is not such a code.
    pub unmapped: Unmapped,
    /// Read a glyph whose code the document states no text for from its
    /// outline (`docs/design/glyph-matching.md`): as what the glyph with the
    /// same outline stands for in a font whose glyphs are known — the
    /// document's own that state their text, then the faces handed to
    /// [`crate::Document::with_known_faces`], then those the build carries
    /// (`bundled-fonts`, `cjk-fonts`) — or, for a glyph that draws nothing and
    /// moves the pen, as a space.
    ///
    /// The document states no text for a code where neither the font's
    /// `/ToUnicode` nor its encoding gives it any. Without this such a code
    /// has no text, or has it by last resort: the character the standard
    /// encoding gives a symbolic font's code, or a composite font's code of
    /// one byte.
    ///
    /// A code read so is reported once as a `TextWarning::MatchedByOutline`
    /// with the text it was read as. One whose outline known glyphs that
    /// stand for different text each draw is reported as a
    /// `TextWarning::OutlineAmbiguous`, and one whose search met a bound as a
    /// `TextWarning::OutlineSearchCapped`; these, and a code whose glyph no
    /// known one is, read as they do without this. `false`, the default,
    /// reads no outline.
    pub match_outlines: bool,
    /// Which box each character is reported with: its em box
    /// ([`CharBoxes::EmBox`], the default), the font's ascent and descent
    /// and the glyph's side bearings, or the glyph's outline. Every decision
    /// from geometry — lines, blocks, ruling 14's order — reads the em box
    /// whatever this says, so it changes the quads and nothing else.
    pub boxes: CharBoxes,
    /// Split each character whose text is several letters — a ligature its
    /// `/ToUnicode` spells out — or is a ligature presentation form into its
    /// letters, each with an equal share of the character's box along the
    /// baseline. `false`, the default, keeps ligatures as the page states
    /// them.
    pub split_ligatures: bool,
    /// Write every `White_Space` character of the text but U+0020 SPACE — a
    /// tab, a no-break space, an ideographic space — as U+0020, one for one.
    /// `false`, the default, keeps white space as the page states it.
    pub normalize_whitespace: bool,
    /// Read the glyphs an `/ActualText` on a marked-content property list
    /// encloses rather than its text (14.9.4): every unit is read as drawn
    /// and no stated text is placed, though each character still carries the
    /// span it is in ([`TextChar::stated`](crate::TextChar::stated)) and the
    /// page its spans' texts. `false`, the default, reads what the page
    /// states. [`crate::StructureTree::text_for_page_with`] reads it too.
    pub ignore_actual_text: bool,
    /// Insert a space where two glyphs on a horizontal line stand more than
    /// 0.15 of an em apart along it and no white space was drawn between
    /// them, so a producer that positions its words with `TJ` reads as
    /// words. The space spans the gap and is marked
    /// [`TextChar::inserted`](crate::TextChar::inserted). `false`, the
    /// default, inserts nothing: the text is what the page draws.
    pub insert_spaces: bool,
    /// Leave out each character outside a rectangle as it arrives: the
    /// page's crop box ([`TextClip::CropBox`]) or a caller's rectangle in
    /// default user space ([`TextClip::Rectangle`]). A character is inside
    /// where the centre of its box, the one it is reported with under
    /// [`TextOptions::boxes`], is, edges included. One left out joins no
    /// line, so the lines' and blocks' boxes cover what is kept.
    /// [`TextClip::None`], the default, keeps every character.
    pub clip: TextClip,
    /// Start a block at a line that opens a paragraph by its first-line
    /// indent, so paragraphs set at even leading are blocks of their own: in
    /// a block whose lines are all horizontal and upright, a line whose start
    /// — its left edge, or its right edge where it reads right to left —
    /// stands at least one em of its size in from the block's edge on that
    /// side is indented, and where the lines that are not indented outnumber
    /// the ones that are, the block is cut before each indented line below
    /// one that is not. A hanging indent and centred lines are kept whole.
    /// `false`, the default, groups lines into blocks by their vertical gap
    /// alone.
    pub indent_breaks: bool,
}

/// Which characters [`TextOptions::clip`] keeps.
///
/// What a printer wrote beside the page that is seen, left out:
///
/// ```
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.set_crop_box(0.0, 0.0, 300.0, 180.0);
/// #     page.text(b"F1", 12.0, 20.0, 186.0, "proof 3 cyan");
/// #     page.text(b"F1", 12.0, 20.0, 160.0, "Rates for 2026");
/// # });
/// # let document = tinker_pdf::Document::open(builder.finish())?;
/// use tinker_pdf::{TextClip, TextOptions};
///
/// let page = document.page(0).ok_or("a page")?;
/// assert_eq!(page.text().plain_text(), "proof 3 cyan\nRates for 2026\n");
/// let options = TextOptions { clip: TextClip::CropBox, ..TextOptions::default() };
/// assert_eq!(page.text_with(&options).plain_text(), "Rates for 2026\n");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TextClip {
    /// Every one: the default.
    #[default]
    None,
    /// Those inside the page's crop box ([`crate::Page::crop_box`]), the
    /// space text is reported in.
    CropBox,
    /// Those inside a rectangle in default user space.
    Rectangle(TextRect),
}

/// A rectangle in default user space ([`TextClip::Rectangle`]): its two
/// corners, each axis's smaller first. Two are equal exactly when each
/// coordinate is the same number, by its bits — `0` and `-0` apart, a NaN
/// equal to itself — so the type is `Copy` and `Eq`; no character is inside
/// a rectangle with a coordinate that is not a number.
///
/// The text in a corner of a page, whichever two of its corners a caller has:
///
/// ```
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.text(b"F1", 12.0, 20.0, 160.0, "Water board");
/// #     page.text(b"F1", 12.0, 220.0, 160.0, "No. 4711");
/// # });
/// # let document = tinker_pdf::Document::open(builder.finish())?;
/// use tinker_pdf::{TextClip, TextOptions, TextRect};
///
/// let corner = TextRect::new(300.0, 200.0, 200.0, 150.0);
/// assert_eq!(corner.bounds(), (200.0, 150.0, 300.0, 200.0));
/// let options = TextOptions { clip: TextClip::Rectangle(corner), ..TextOptions::default() };
/// let text = document.page(0).ok_or("a page")?.text_with(&options);
/// assert_eq!(text.plain_text(), "No. 4711\n");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct TextRect {
    /// `x0`, `y0`, `x1` and `y1`, by their bits.
    bits: [u64; 4],
}

impl TextRect {
    /// The rectangle with corners `(x0, y0)` and `(x1, y1)`, given in either
    /// order: each axis keeps its smaller and its larger.
    #[must_use]
    pub fn new(x0: f64, y0: f64, x1: f64, y1: f64) -> TextRect {
        let order = |a: f64, b: f64| if a <= b { (a, b) } else { (b, a) };
        let ((x0, x1), (y0, y1)) = (order(x0, x1), order(y0, y1));
        TextRect {
            bits: [x0, y0, x1, y1].map(f64::to_bits),
        }
    }

    /// `(x0, y0, x1, y1)`, each axis's smaller first.
    #[must_use]
    pub fn bounds(&self) -> (f64, f64, f64, f64) {
        let [x0, y0, x1, y1] = self.bits.map(f64::from_bits);
        (x0, y0, x1, y1)
    }
}

impl core::fmt::Debug for TextRect {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let (x0, y0, x1, y1) = self.bounds();
        write!(f, "TextRect({x0}, {y0}, {x1}, {y1})")
    }
}

impl TextClip {
    /// The rectangle this clips to on a page whose crop box is `crop_box`,
    /// or `None` for every character.
    pub(crate) fn rectangle(self, crop_box: (f64, f64, f64, f64)) -> Option<(f64, f64, f64, f64)> {
        match self {
            TextClip::None => None,
            TextClip::CropBox => Some(crop_box),
            TextClip::Rectangle(rect) => Some(rect.bounds()),
        }
    }
}

impl TextOptions {
    /// What `tinker-pdf-content`'s text device reads of these options, on a
    /// page whose crop box is `crop_box`.
    pub(crate) fn extraction(&self, crop_box: (f64, f64, f64, f64)) -> ExtractionOptions {
        ExtractionOptions {
            clip: self.clip.rectangle(crop_box),
            unmapped: self.unmapped,
            match_outlines: self.match_outlines,
            boxes: self.boxes,
            split_ligatures: self.split_ligatures,
            normalize_whitespace: self.normalize_whitespace,
            insert_spaces: self.insert_spaces,
            indent_breaks: self.indent_breaks,
            as_drawn: self.ignore_actual_text,
        }
    }
}

/// A template of named regions (`docs/features/content-and-text.md`,
/// "Templates"): fields, each a name and the place on a page its value is
/// read from, so that a family of documents that put their values in the
/// same places reads into the same names.
///
/// [`Template::apply`] reads each field of a page through
/// [`crate::Page::text_with`] under the template's options, its clip the
/// field's rectangle ([`TextClip::Rectangle`]): the characters the rectangle
/// rule keeps — the centre of each one's box inside the rectangle, edges
/// included — read as the page reads them, into a value ([`TemplateValue`]).
///
/// Every invoice of one office has its number in one corner and its sums in one
/// column, and what it comes to a little to the right of a word:
///
/// ```
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.text(b"F1", 12.0, 200.0, 170.0, "No. 4711");
/// #     page.text(b"F1", 12.0, 20.0, 130.0, "Water");
/// #     page.text(b"F1", 12.0, 200.0, 130.0, "31.20");
/// #     page.text(b"F1", 12.0, 20.0, 112.0, "Waste");
/// #     page.text(b"F1", 12.0, 200.0, 112.0, "12.00");
/// #     page.text(b"F1", 12.0, 20.0, 60.0, "Total");
/// #     page.text(b"F1", 12.0, 200.0, 60.0, "43.20");
/// # });
/// # let document = tinker_pdf::Document::open(builder.finish())?;
/// use tinker_pdf::{Template, TextOptions, TextRect};
///
/// let template = Template::new()
///     .region("number", TextRect::new(190.0, 160.0, 300.0, 190.0))
///     .columns("items", TextRect::new(10.0, 100.0, 290.0, 145.0), &[150.0])
///     .anchored("total", "Total", TextRect::new(100.0, -5.0, 260.0, 15.0));
/// let read = template.apply(&document.page(0).ok_or("a page")?);
/// assert_eq!(read.get("number"), Some("No. 4711"));
/// assert_eq!(read.get("total"), Some("43.20"));
/// assert_eq!(read.values[1].rows, [["Water", "31.20"], ["Waste", "12.00"]]);
///
/// // One whose words were written without spaces is read with them.
/// let options = TextOptions { insert_spaces: true, ..TextOptions::default() };
/// let template =
///     Template::with_options(options).region("all", TextRect::new(0.0, 0.0, 300.0, 200.0));
/// assert_eq!(template.apply(&document.page(0).ok_or("a page")?).values.len(), 1);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Template {
    /// How each field's region is read, its clip the field's rectangle.
    options: TextOptions,
    /// The fields, in the order their values are returned.
    fields: Vec<TemplateField>,
}

/// One field of a [`Template`]: its name, where its value is read, the
/// column guides its rows are split at, and the label it is placed against.
#[derive(Clone, Debug, PartialEq)]
struct TemplateField {
    name: String,
    /// In default user space, or, for a field placed against a label,
    /// measured from the lower-left corner of the label's box.
    region: TextRect,
    /// The guides' `x` positions in default user space, in order and each
    /// a number; none for a field read whole.
    guides: Vec<f64>,
    /// The label [`TemplateField::region`] is placed against
    /// ([`Template::anchored`]); `None` for a region in place.
    label: Option<String>,
}

/// How [`Template::anchored`] finds a label in a page's text: case for case,
/// as whole words, accents as they are.
const LABEL_SEARCH: tinker_pdf_content::SearchOptions = tinker_pdf_content::SearchOptions {
    case_sensitive: true,
    whole_word: true,
    diacritic_insensitive: false,
};

impl Template {
    /// A template of no fields, reading each region as
    /// [`TextOptions::default`] reads a page.
    #[must_use]
    pub fn new() -> Template {
        Template::default()
    }

    /// A template of no fields, reading each region as `options` reads a
    /// page, its clip replaced by the field's rectangle.
    #[must_use]
    pub fn with_options(options: TextOptions) -> Template {
        Template {
            options,
            fields: Vec::new(),
        }
    }

    /// This template with one more field, named `name`, read from `region`,
    /// a rectangle in default user space.
    #[must_use]
    pub fn region(self, name: &str, region: TextRect) -> Template {
        self.columns(name, region, &[])
    }

    /// This template with one more field, named `name`, read from `region`,
    /// a rectangle in default user space, and split at `guides`: `x`
    /// positions in default user space, the columns between them, so each
    /// row of the region reads as one value a column
    /// ([`TemplateValue::rows`]). A guide that is not a number is left out,
    /// and the rest are taken in order.
    #[must_use]
    pub fn columns(mut self, name: &str, region: TextRect, guides: &[f64]) -> Template {
        let mut guides: Vec<f64> = guides.iter().copied().filter(|x| x.is_finite()).collect();
        guides.sort_by(f64::total_cmp);
        guides.dedup();
        self.fields.push(TemplateField {
            name: name.to_owned(),
            region,
            guides,
            label: None,
        });
        self
    }

    /// This template with one more field, named `name`, read from `region`
    /// placed against a label, so a value is found wherever a member of a
    /// family moves its field: `region` is measured from the lower-left
    /// corner of the box of `label` where the page first reads it. The page
    /// is read whole under the template's options, and `label` found in its
    /// text as [`TextPage::search_with`] finds it, case for case and as whole
    /// words. Where it is not found the field reads no value, and
    /// [`TemplateWarning::LabelNotFound`] says so.
    #[must_use]
    pub fn anchored(mut self, name: &str, label: &str, region: TextRect) -> Template {
        self.fields.push(TemplateField {
            name: name.to_owned(),
            region,
            guides: Vec::new(),
            label: Some(label.to_owned()),
        });
        self
    }

    /// Every field's value on `page`, in the order the fields were added,
    /// and what reading them had to report.
    #[must_use]
    pub fn apply(&self, page: &crate::Page) -> TemplateValues {
        // The page read whole, once, where a field is placed against a label.
        let whole = self
            .fields
            .iter()
            .any(|field| field.label.is_some())
            .then(|| page.text_with(&self.options));
        let mut values = Vec::new();
        let mut warnings = Vec::new();
        for field in &self.fields {
            let region = match &field.label {
                None => field.region,
                Some(label) => {
                    let found = whole
                        .as_ref()
                        .and_then(|whole| whole.search_with(label, &LABEL_SEARCH).first().copied());
                    match found {
                        Some(quad) => placed_against(field.region, &quad),
                        None => {
                            warnings.push(TemplateWarning::LabelNotFound {
                                field: field.name.clone(),
                                label: label.clone(),
                            });
                            continue;
                        }
                    }
                }
            };
            let read = page.text_with(&TextOptions {
                clip: TextClip::Rectangle(region),
                ..self.options
            });
            let rows = rows(&read);
            let mut split = Vec::new();
            for row in &rows {
                let (columns, straddles) = split_row(row, &field.guides);
                if columns.iter().all(String::is_empty) {
                    continue;
                }
                warnings.extend(straddles.into_iter().map(|(guide, value)| {
                    TemplateWarning::Straddles {
                        field: field.name.clone(),
                        row: split.len(),
                        guide,
                        value,
                    }
                }));
                split.push(columns);
            }
            values.push(TemplateValue {
                name: field.name.clone(),
                region,
                text: text_of(&rows),
                rows: split,
            });
        }
        TemplateValues { values, warnings }
    }
}

/// `region`, measured from the lower-left corner of `label`'s box, in
/// default user space.
fn placed_against(region: TextRect, label: &Quad) -> TextRect {
    let (x, y, _, _) = label.bounds();
    let (x0, y0, x1, y1) = region.bounds();
    TextRect::new(x + x0, y + y0, x + x1, y + y1)
}

/// What a [`Template`] read from a page.
///
/// ```
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.text(b"F1", 12.0, 200.0, 170.0, "No. 4711");
/// # });
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.text(b"F1", 12.0, 200.0, 170.0, "No. 4712");
/// # });
/// # let document = tinker_pdf::Document::open(builder.finish())?;
/// use tinker_pdf::{Template, TemplateValues, TextRect};
///
/// let template = Template::new().region("number", TextRect::new(190.0, 160.0, 300.0, 190.0));
/// let read = document.pages().into_iter().map(|page| template.apply(&page));
/// let read: Vec<TemplateValues> = read.collect();
/// let numbers: Vec<Option<&str>> = read.iter().map(|values| values.get("number")).collect();
/// assert_eq!(numbers, [Some("No. 4711"), Some("No. 4712")]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TemplateValues {
    /// Each field's value, in the order the template's fields were added;
    /// a field placed against a label the page does not hold has none
    /// ([`TemplateWarning::LabelNotFound`]).
    pub values: Vec<TemplateValue>,
    /// What reading them had to report, field by field in the template's
    /// order.
    pub warnings: Vec<TemplateWarning>,
}

impl TemplateValues {
    /// The text of the first field named `name`, or `None` where no field
    /// so named has a value.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&str> {
        self.values
            .iter()
            .find(|value| value.name == name)
            .map(|value| value.text.as_str())
    }
}

/// One field's value, as [`Template::apply`] read it.
///
/// A table that no line is drawn round, as rows of a file of commas:
///
/// ```
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.text(b"F1", 12.0, 20.0, 130.0, "Water");
/// #     page.text(b"F1", 12.0, 200.0, 130.0, "31.20");
/// #     page.text(b"F1", 12.0, 20.0, 112.0, "Waste");
/// #     page.text(b"F1", 12.0, 200.0, 112.0, "12.00");
/// # });
/// # let document = tinker_pdf::Document::open(builder.finish())?;
/// use tinker_pdf::{Template, TemplateValue, TextRect};
///
/// let area = TextRect::new(10.0, 100.0, 290.0, 145.0);
/// let template = Template::new().columns("items", area, &[150.0]);
/// let read = template.apply(&document.page(0).ok_or("a page")?);
/// let items: &TemplateValue = &read.values[0];
/// let rows: Vec<String> = items.rows.iter().map(|row| row.join(",")).collect();
/// assert_eq!(rows, ["Water,31.20", "Waste,12.00"]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct TemplateValue {
    /// The field's name.
    pub name: String,
    /// The rectangle it was read from, in default user space: for a field
    /// placed against a label, where the label put it.
    pub region: TextRect,
    /// What the region holds: its rows — the lines read inside it on one
    /// baseline, each line's text with the white space at its ends left
    /// out, joined by a space — joined by line feeds, a row of nothing but
    /// white space left out. Empty where the region holds no character.
    pub text: String,
    /// The same rows, each split into one value a column of the field's
    /// guides ([`Template::columns`]) — a field with none has one column, a
    /// row's whole text — in the order of [`TemplateValue::text`]'s rows. A
    /// value is the row's characters whose word stands in its column, each
    /// line's with the white space at its ends left out, joined by a space;
    /// empty for a column the row holds nothing in.
    pub rows: Vec<Vec<String>>,
}

/// Something [`Template::apply`] reports beside the values it read.
///
/// A page of another kind among those that a template is for:
///
/// ```
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.text(b"F1", 12.0, 20.0, 160.0, "Dear reader");
/// # });
/// # let document = tinker_pdf::Document::open(builder.finish())?;
/// use tinker_pdf::{Template, TemplateWarning, TextRect};
///
/// let beside = TextRect::new(100.0, -5.0, 260.0, 15.0);
/// let read = Template::new().anchored("total", "Total", beside);
/// let read = read.apply(&document.page(0).ok_or("a page")?);
/// let (field, label) = ("total".to_owned(), "Total".to_owned());
/// assert_eq!(read.warnings, [TemplateWarning::LabelNotFound { field, label }]);
/// assert_eq!(read.get("total"), None);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
pub enum TemplateWarning {
    /// A value a column guide passes through, read whole into the column
    /// holding the centre of its box rather than split at the guide: a word
    /// — characters of one line with no white space between them and no
    /// more than a word space apart along it — whose box starts left of the
    /// guide and ends right of it.
    ///
    /// Remedy: move the guide, where the word is in the wrong column.
    Straddles {
        /// The field it was read for.
        field: String,
        /// Its row, an index into the field's [`TemplateValue::rows`].
        row: usize,
        /// The guide, an `x` position in default user space.
        guide: f64,
        /// The word.
        value: String,
    },
    /// A field placed against a label ([`Template::anchored`]) whose label
    /// the page does not hold: the field reads no value.
    ///
    /// Remedy: write the label as the page has it, or place the field by its
    /// area alone.
    LabelNotFound {
        /// The field.
        field: String,
        /// The label it is placed against.
        label: String,
    },
}

/// A region's text ([`TemplateValue::text`]): its rows' texts.
fn text_of(rows: &[Vec<&TextLine>]) -> String {
    rows.iter()
        .filter_map(|row| {
            let pieces: Vec<&str> = row
                .iter()
                .map(|line| line.text.trim())
                .filter(|piece| !piece.is_empty())
                .collect();
            (!pieces.is_empty()).then(|| pieces.join(" "))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// `row` split at `guides`, in order: one value a column, each the row's
/// characters whose word stands in that column — the column holding the
/// centre of the word's box along `x`, a guide's own place the column right
/// of it — each line's with the white space at its ends left out and the
/// lines' joined by a space; and each word a guide passes through, with the
/// guide, which is read whole into its column.
///
/// A word is a run of a line's characters in the line's order with no white
/// space among them, each no further along `x` from the one before than
/// [`INSERTED_SPACE_GAP`] of an em of the larger of their sizes — the gap
/// the inserted-space option reads as a space; a white-space character
/// stands in the column holding its own centre.
fn split_row(row: &[&TextLine], guides: &[f64]) -> (Vec<String>, Vec<(f64, String)>) {
    let column = |x: f64| guides.partition_point(|guide| *guide <= x);
    let mut columns: Vec<Vec<String>> = vec![Vec::new(); guides.len() + 1];
    let mut straddles = Vec::new();
    for line in row {
        let mut texts = vec![String::new(); guides.len() + 1];
        for word in words_along(&line.chars) {
            let (x0, x1) = word
                .iter()
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), c| {
                    let (cx0, _, cx1, _) = c.quad.bounds();
                    (lo.min(cx0), hi.max(cx1))
                });
            let text: String = word.iter().map(|c| c.text.as_str()).collect();
            if !text.trim().is_empty() {
                straddles.extend(
                    guides
                        .iter()
                        .filter(|guide| x0 < **guide && **guide < x1)
                        .map(|guide| (*guide, text.clone())),
                );
            }
            if let Some(at) = texts.get_mut(column((x0 + x1) / 2.0)) {
                at.push_str(&text);
            }
        }
        for (at, text) in columns.iter_mut().zip(texts) {
            let text = text.trim();
            if !text.is_empty() {
                at.push(text.to_owned());
            }
        }
    }
    let values = columns.into_iter().map(|pieces| pieces.join(" ")).collect();
    (values, straddles)
}

/// `chars` as [`split_row`]'s words, in their order: each white-space
/// character alone, and each run of the others no further apart along `x`
/// than [`INSERTED_SPACE_GAP`] of an em of the larger of two neighbours'
/// sizes.
fn words_along(chars: &[TextChar]) -> Vec<&[TextChar]> {
    let blank = |c: &TextChar| c.text.chars().all(char::is_whitespace);
    let mut words = Vec::new();
    let mut start = 0usize;
    for at in 1..=chars.len() {
        let joins = match (chars.get(at - 1), chars.get(at)) {
            (Some(a), Some(b)) if !blank(a) && !blank(b) => {
                let (ax0, _, ax1, _) = a.quad.bounds();
                let (bx0, _, bx1, _) = b.quad.bounds();
                let gap = (bx0 - ax1).max(ax0 - bx1);
                gap <= INSERTED_SPACE_GAP * a.size.max(b.size)
            }
            _ => false,
        };
        if !joins {
            if let Some(word) = chars.get(start..at) {
                words.push(word);
            }
            start = at;
        }
    }
    words
}

/// The lines of `page` as the rows a template reads them in, in the order
/// the page reads their first lines.
///
/// A row is the lines on one baseline: a table's cells drawn as text
/// objects of their own are lines apart to the text device, which cuts a
/// line at a gap a text object's end leaves. A horizontal line whose
/// characters stand on one baseline ([`row_baseline`]) joins the first row
/// before it whose first line is such a line with its baseline within half
/// the larger of the two lines' sizes of its own; every other line is a row
/// of its own. Each row's lines are put in order along it: by their left
/// edges, or by their right edges from the right where its first line reads
/// right to left ([`TextLine::rtl`]).
fn rows(page: &TextPage) -> Vec<Vec<&TextLine>> {
    let mut rows: Vec<Vec<&TextLine>> = Vec::new();
    for line in page.lines() {
        let at = row_baseline(line).and_then(|y| {
            rows.iter().position(|row| {
                row.first().is_some_and(|first| {
                    row_baseline(first)
                        .is_some_and(|their| (their - y).abs() <= 0.5 * first.size.max(line.size))
                })
            })
        });
        match at.and_then(|at| rows.get_mut(at)) {
            Some(row) => row.push(line),
            None => rows.push(vec![line]),
        }
    }
    for row in &mut rows {
        let rtl = row.first().is_some_and(|first| first.rtl);
        row.sort_by(|a, b| {
            let (ax0, _, ax1, _) = a.quad.bounds();
            let (bx0, _, bx1, _) = b.quad.bounds();
            if rtl {
                bx1.total_cmp(&ax1)
            } else {
                ax0.total_cmp(&bx0)
            }
        });
    }
    rows
}

/// Where `line` stands across the page, where it is horizontal and its
/// characters stand on one baseline — its first and last characters'
/// origins within half its size of each other along `y` — so that it can
/// share a row: its first character's origin's `y`.
fn row_baseline(line: &TextLine) -> Option<f64> {
    if line.wmode != WritingMode::Horizontal {
        return None;
    }
    let (first, last) = (line.chars.first()?, line.chars.last()?);
    ((first.origin.1 - last.origin.1).abs() <= 0.5 * line.size).then_some(first.origin.1)
}

/// What a page says of the direction its lines are read in (ISO 32000-2
/// §14.8.5.4.2): each marked sequence's, by `(stream, /MCID)`, where its
/// structure element declares one (`structure::declarations`), beside the
/// table cell it is in; or one for every line, the EPUB read-back's, which
/// reads one drawn line whose every run its structure declares alike.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Declared<'a> {
    /// Each sequence's, where its element declares one.
    BySequence(&'a Declarations),
    /// One for every line.
    Every(BaseDirection),
}

/// The table cell a piece of text is in, by its number, or none.
type Cell = Option<u64>;

impl Declared<'_> {
    /// The direction `chars` are read in: the one every character of them
    /// that draws something belongs to a sequence declaring, where all agree.
    fn of(self, chars: &[TextChar]) -> Option<BaseDirection> {
        match self {
            Declared::Every(direction) => Some(direction),
            Declared::BySequence(declared) => {
                let mut found = None;
                let declared = &declared.directions;
                for c in chars.iter().filter(|c| !c.text.trim().is_empty()) {
                    let direction = c.mcid.and_then(|mcid| declared.get(&(c.stream, mcid)))?;
                    if found.is_some_and(|seen| seen != *direction) {
                        return None;
                    }
                    found = Some(*direction);
                }
                found
            }
        }
    }

    /// The table cell each of `lines` is in ([`Declarations::cells`]): the one
    /// its first character is in that is known to be in one or in none. Nothing
    /// for a page that says of no sequence which cell it is in.
    fn cells(self, lines: &[TextLine]) -> Vec<Option<Cell>> {
        match self {
            Declared::BySequence(Declarations { cells, .. }) if !cells.is_empty() => {
                let of = |c: &TextChar| cells.get(&(c.stream, c.mcid?)).copied();
                let line = |line: &TextLine| line.chars.iter().find_map(of);
                lines.iter().map(line).collect()
            }
            _ => Vec::new(),
        }
    }
}

/// Puts every line of `page` into logical order, each in the direction its
/// page declares where it declares one, and returns how many lines it
/// changed.
pub(crate) fn into_logical_order(page: &mut TextPage, declared: Option<Declared<'_>>) -> usize {
    in_logical_order(page, None, declared, false).0
}

/// [`into_logical_order`], every unit read as drawn: no `/ActualText` span's
/// glyphs are kept on its first line alone and no span's text is placed
/// ([`TextOptions::ignore_actual_text`]); each character keeps its span.
pub(crate) fn into_logical_order_as_drawn(
    page: &mut TextPage,
    declared: Option<Declared<'_>>,
) -> usize {
    in_logical_order(page, None, declared, true).0
}

/// [`into_logical_order`], asking `known` for each line's reading before
/// [`drawn_reading`] searches for it, and keeping what that finds there
/// ([`Readings`]): for a caller that reads lines of the same characters over
/// and over.
pub(crate) fn into_logical_order_knowing(
    page: &mut TextPage,
    known: &mut Readings,
    declared: Option<Declared<'_>>,
) -> usize {
    in_logical_order(page, Some(known), declared, false).0
}

/// [`into_logical_order_knowing`], and each line it read in its paragraph
/// otherwise than alone.
#[cfg_attr(
    not(feature = "html"),
    allow(dead_code, reason = "a painter of what is laid out here asks it")
)]
pub(crate) fn into_logical_order_noting(
    page: &mut TextPage,
    known: &mut Readings,
    declared: Option<Declared<'_>>,
) -> Vec<InParagraph> {
    in_logical_order(page, Some(known), declared, false).1
}

/// A line read otherwise in the paragraph its page sets it in than by itself
/// ([`paragraph`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct InParagraph {
    /// What it reads as by itself.
    pub(crate) alone: String,
    /// What it reads as in its paragraph.
    pub(crate) read: String,
    /// The `(stream, /MCID)` sequences its characters are in.
    pub(crate) sequences: BTreeSet<(u64, u32)>,
}

/// The `(stream, /MCID)` sequences of the characters `page` holds with no
/// language of their own, which the structure tree is asked about
/// (`docs/design/structured-text.md`, "Language").
pub(crate) fn sequences_without_language(page: &TextPage) -> BTreeSet<(u64, u32)> {
    crate::sort::set(
        page.blocks()
            .iter()
            .flat_map(|block| block.lines.iter())
            .flat_map(|line| line.chars.iter())
            .filter(|c| c.lang.is_none())
            .filter_map(|c| c.mcid.map(|mcid| (c.stream, mcid))),
    )
}

/// The `(stream, /MCID)` of each character in a block of `page` that holds a
/// right-to-left character: the sequences whose declared direction
/// [`into_logical_order`] may read a line in. The whole block's, as the lines
/// it reads are joined within a block where the stream split them
/// ([`rejoin_split_lines`]), a piece with no right-to-left character among
/// them.
pub(crate) fn sequences_read(page: &TextPage) -> BTreeSet<(u64, u32)> {
    let rtl = stated_rtl(&page.stated);
    crate::sort::set(
        page.blocks()
            .iter()
            .filter(|block| block.lines.iter().any(|line| holds_rtl(&line.chars, &rtl)))
            .flat_map(|block| block.lines.iter())
            .flat_map(|line| line.chars.iter())
            .filter_map(|c| c.mcid.map(|mcid| (c.stream, mcid))),
    )
}

/// [`into_logical_order`], each line's reading asked of `known` where there
/// is one, and every unit read as drawn where `as_drawn` says so
/// ([`into_logical_order_as_drawn`]); and the lines read otherwise in their
/// paragraphs than alone, in the page's order.
fn in_logical_order(
    page: &mut TextPage,
    mut known: Option<&mut Readings>,
    declared: Option<Declared<'_>>,
    as_drawn: bool,
) -> (usize, Vec<InParagraph>) {
    let mut changed = 0usize;
    let cells_of = |lines: &[TextLine]| match declared {
        Some(declared) => declared.cells(lines),
        None => Vec::new(),
    };
    let mut in_paragraphs = Vec::new();
    // The stated texts are read beside the blocks as they change, so they
    // are taken out of the page for the walk and put back after it: a page
    // changes its blocks only through `blocks_mut`, which drops what a
    // search kept of them.
    let stated = std::mem::take(&mut page.stated);
    let nested = std::mem::take(&mut page.nested);
    let rtl = if as_drawn {
        Vec::new()
    } else {
        stated_rtl(&stated)
    };
    let blocks = page.blocks_mut();
    let mut reads: Vec<Vec<Option<Read>>> = Vec::with_capacity(blocks.len());
    for block in blocks.iter_mut() {
        let cells = cells_of(&block.lines);
        let (joined, read) = rejoin_split_lines(&mut block.lines, &rtl, &cells);
        changed += joined;
        reads.push(read);
    }
    let elsewhere = if stated.is_empty() || as_drawn {
        BTreeMap::new()
    } else {
        keep_stated_on_first_line(blocks, Some(&mut reads))
    };
    let texts = Stated {
        texts: &stated,
        rtl: &rtl,
        nested: Some(&nested),
        elsewhere: Some(&elsewhere),
        as_drawn,
    };
    for (block, mut read) in blocks.iter_mut().zip(reads) {
        let lines = &mut block.lines;
        // Nothing to put in order: each line stands as it was collected, but
        // for the text a page states of it.
        if !lines.iter().any(|line| holds_rtl(&line.chars, &rtl)) {
            for line in lines.iter_mut() {
                if put_in_order(line, How::AsDrawn, texts, None) {
                    changed += 1;
                }
            }
            continue;
        }
        let (mut how, directions): (Vec<How>, Vec<Option<BaseDirection>>) = lines
            .iter()
            .enumerate()
            .map(|(at, line)| {
                let read = read.get_mut(at).and_then(Option::take);
                let direction = declared.and_then(|declared| declared.of(&line.chars));
                let how = read_alone(line, read, texts, direction, |visual| {
                    match known.as_deref_mut() {
                        Some(known) => known.reading(visual, direction),
                        None => search(visual, direction),
                    }
                });
                (how, direction)
            })
            .unzip();
        let cells = cells_of(lines);
        let declared = (directions.as_slice(), cells.as_slice());
        read_in_paragraphs(lines, &mut how, texts, declared, &mut in_paragraphs);
        for ((line, how), direction) in lines.iter_mut().zip(how).zip(directions) {
            if put_in_order(line, how, texts, direction) {
                changed += 1;
            }
        }
    }
    page.stated = stated;
    page.nested = nested;
    (changed, in_paragraphs)
}

/// Puts each `/ActualText` span's text where its glyphs stand, on a page in
/// the order its content stream drew it ([`TextOptions::content_order`]): at
/// the span's first glyph, on the first line the page reads its glyphs on
/// (14.9.4, `TextChar::stated`).
pub(crate) fn state_in_content_order(page: &mut TextPage) {
    if page.stated.is_empty() {
        return;
    }
    // Taken out for the walk and put back, as `in_logical_order` does.
    let stated = std::mem::take(&mut page.stated);
    let nested = std::mem::take(&mut page.nested);
    let blocks = page.blocks_mut();
    let elsewhere = keep_stated_on_first_line(blocks, None);
    let texts = Stated {
        texts: &stated,
        rtl: &[],
        nested: Some(&nested),
        elsewhere: Some(&elsewhere),
        as_drawn: false,
    };
    for line in blocks.iter_mut().flat_map(|block| block.lines.iter_mut()) {
        state_in_place(line, texts);
    }
    page.stated = stated;
    page.nested = nested;
}

/// Drops each `/ActualText` span's glyphs from every line after the first the
/// page reads them on, where its text will stand; a line or a block left with
/// nothing goes, and so does its entry in `reads`. A line that loses glyphs
/// so is read again rather than as `reads` found it. Returns the glyphs
/// dropped, by span, a line's at a time in the order the page reads its
/// lines, which its text stands on as on the glyphs the first line keeps
/// ([`Stated::glyphs`]).
fn keep_stated_on_first_line(
    blocks: &mut Vec<TextBlock>,
    mut reads: Option<&mut Vec<Vec<Option<Read>>>>,
) -> BTreeMap<u32, Vec<Vec<TextChar>>> {
    let mut placed: BTreeSet<u32> = BTreeSet::new();
    let mut dropped: BTreeMap<u32, Vec<Vec<TextChar>>> = BTreeMap::new();
    for (b, block) in blocks.iter_mut().enumerate() {
        let mut at = 0usize;
        while at < block.lines.len() {
            let line = &mut block.lines[at];
            let here: BTreeSet<u32> = crate::sort::set(line.chars.iter().filter_map(|c| c.stated));
            if here.iter().any(|span| placed.contains(span)) {
                let (gone, kept): (Vec<TextChar>, Vec<TextChar>) = std::mem::take(&mut line.chars)
                    .into_iter()
                    .partition(|c| c.stated.is_some_and(|span| placed.contains(&span)));
                line.chars = kept;
                let mut here: BTreeMap<u32, Vec<TextChar>> = BTreeMap::new();
                for c in gone {
                    if let Some(span) = c.stated {
                        here.entry(span).or_default().push(c);
                    }
                }
                for (span, glyphs) in here {
                    dropped.entry(span).or_default().push(glyphs);
                }
                line.chars = between_words(std::mem::take(&mut line.chars));
                line.text = line.chars.iter().map(|c| c.text.as_str()).collect();
                if let Some(quad) = line.chars.iter().map(|c| c.quad).reduce(enclose) {
                    line.quad = quad;
                }
                if let Some(read) = reads.as_deref_mut().and_then(|reads| reads.get_mut(b)) {
                    if let Some(slot) = read.get_mut(at) {
                        *slot = None;
                    }
                }
            }
            placed.extend(here);
            if block.lines[at].chars.is_empty() {
                block.lines.remove(at);
                if let Some(read) = reads.as_deref_mut().and_then(|reads| reads.get_mut(b)) {
                    if at < read.len() {
                        read.remove(at);
                    }
                }
                continue;
            }
            at += 1;
        }
        if let Some(quad) = block.lines.iter().map(|l| l.quad).reduce(enclose) {
            block.quad = quad;
        }
    }
    let mut b = 0usize;
    blocks.retain(|block| {
        let keep = !block.lines.is_empty();
        if !keep {
            if let Some(reads) = reads.as_deref_mut() {
                if b < reads.len() {
                    reads.remove(b);
                }
            }
        } else {
            b += 1;
        }
        keep
    });
    dropped
}

/// `chars`, a line's in the order it reads in, once its spans' texts stand for
/// their glyphs, without the spaces put in between two words
/// ([`TextChar::inserted`]) that are between two no longer: one at the line's
/// end, where a span that says nothing was, and one next to white space, which a
/// span's text can begin or end with.
fn between_words(chars: Vec<TextChar>) -> Vec<TextChar> {
    let ends_put_in = |kept: &[TextChar]| kept.last().is_some_and(|last| last.inserted);
    let mut kept: Vec<TextChar> = Vec::with_capacity(chars.len());
    for c in chars {
        if c.inserted {
            let ends = |before: &TextChar| before.text.ends_with(char::is_whitespace);
            if kept.last().is_none_or(ends) {
                continue;
            }
        } else if c.text.starts_with(char::is_whitespace) && ends_put_in(&kept) {
            kept.pop();
        }
        kept.push(c);
    }
    if ends_put_in(&kept) {
        kept.pop();
    }
    kept
}

/// What a page states for its glyphs (14.9.4): each span's text
/// (`TextPage::stated`), and each span's glyphs [`keep_stated_on_first_line`]
/// dropped from the lines after the first the page reads it on.
#[derive(Clone, Copy, Debug, Default)]
struct Stated<'a> {
    /// Each span's text, by its index.
    texts: &'a [String],
    /// Whether each span's text holds a right-to-left character
    /// ([`stated_rtl`]).
    rtl: &'a [bool],
    /// The spans inside the outermost each glyph was shown in, by its place
    /// (`TextPage::nested`).
    nested: Option<&'a BTreeMap<u32, Vec<u32>>>,
    /// Each span's glyphs on lines after its first, a line's at a time.
    elsewhere: Option<&'a BTreeMap<u32, Vec<Vec<TextChar>>>>,
    /// Whether every unit is read as drawn and no span's text is placed
    /// ([`TextOptions::ignore_actual_text`]).
    as_drawn: bool,
}

impl<'a> Stated<'a> {
    /// Span `span`'s text, or nothing where the page records none.
    fn text(self, span: u32) -> &'a str {
        self.texts
            .get(usize::try_from(span).unwrap_or(usize::MAX))
            .map_or("", String::as_str)
    }

    /// The glyphs span `span`'s text stands on ([`stated_chars`]): `here`,
    /// those of the line it is read on, and then those on each line after,
    /// where it reads nothing, so that each character keeps the sequence,
    /// the font and the place of the glyph that draws it wherever that is;
    /// each line's in the order a line of them reads in `direction`
    /// ([`read_in`]), or as drawn where there is none, a vertical line's.
    fn glyphs<'g>(
        self,
        span: u32,
        here: Vec<&'g TextChar>,
        direction: Option<BaseDirection>,
    ) -> Vec<&'g TextChar>
    where
        'a: 'g,
    {
        let mut glyphs = read_in(here, direction);
        for line in self
            .elsewhere
            .and_then(|elsewhere| elsewhere.get(&span))
            .into_iter()
            .flatten()
        {
            glyphs.extend(read_in(line.iter().collect(), direction));
        }
        glyphs
    }

    /// The characters span `span`'s text stands as on `glyphs`
    /// ([`stated_chars`]), each span inside it put on its own glyphs first
    /// ([`Stated::inside`]).
    fn chars(self, span: u32, glyphs: &[&TextChar]) -> Vec<TextChar> {
        let text = self.text(span);
        match self.inside(span, glyphs, 0) {
            Some(resolved) => {
                let resolved: Vec<&TextChar> = resolved.iter().collect();
                stated_chars(text, &resolved, Some(span))
            }
            None => stated_chars(text, glyphs, Some(span)),
        }
    }

    /// `glyphs`, those of span `span`, with each span open inside it at
    /// `depth` below the outermost (`TextPage::nested`) put on its own
    /// glyphs: its text's characters, each on the glyph of its own that its
    /// text says draws it ([`stated_chars`]), the spans inside it put on
    /// theirs first, in place of those glyphs, where the first of them
    /// stands. `None` where no glyph of `glyphs` was shown inside one.
    ///
    /// The outer span's text replaces what it encloses (14.9.4), and it is
    /// put on these: so a letter whose glyph reads as another letter's,
    /// which an inner span states, stands on that glyph, and not on a box
    /// of no width beside the letter whose text the glyph gives back.
    fn inside(self, span: u32, glyphs: &[&TextChar], depth: usize) -> Option<Vec<TextChar>> {
        let nested = self.nested.filter(|nested| !nested.is_empty())?;
        let inner = |glyph: &TextChar| {
            glyph
                .glyph
                .and_then(|place| nested.get(&place))
                .and_then(|spans| spans.get(depth))
                .copied()
        };
        if !glyphs.iter().any(|glyph| inner(glyph).is_some()) {
            return None;
        }
        // Each inner span's glyphs, in the order given, and where in that
        // order its first one stands.
        let mut members: BTreeMap<u32, Vec<&TextChar>> = BTreeMap::new();
        let mut order: Vec<Result<&TextChar, u32>> = Vec::with_capacity(glyphs.len());
        for glyph in glyphs {
            match inner(glyph) {
                None => order.push(Ok(glyph)),
                Some(own) => {
                    let first = !members.contains_key(&own);
                    members.entry(own).or_default().push(glyph);
                    if first {
                        order.push(Err(own));
                    }
                }
            }
        }
        let mut out = Vec::with_capacity(glyphs.len());
        for item in order {
            match item {
                Ok(glyph) => out.push(glyph.clone()),
                Err(own) => {
                    let Some(group) = members.get(&own) else {
                        continue;
                    };
                    let placed = match self.inside(span, group, depth + 1) {
                        Some(resolved) => {
                            let resolved: Vec<&TextChar> = resolved.iter().collect();
                            stated_chars(self.text(own), &resolved, Some(span))
                        }
                        None => stated_chars(self.text(own), group, Some(span)),
                    };
                    out.extend(placed);
                }
            }
        }
        Some(out)
    }
}

/// `glyphs` in the order a line of them reads in `direction` (ruling 14,
/// [`logical_order`]), or as drawn where there is none: what a span's text
/// stands on in order ([`stated_chars`]), so that a character the text
/// repeats stands on the glyph that draws it in its place, where the order
/// the content stream drew them in hands a right-to-left word's first mark
/// the glyph of its last.
fn read_in(glyphs: Vec<&TextChar>, direction: Option<BaseDirection>) -> Vec<&TextChar> {
    let Some(direction) = direction.filter(|_| glyphs.len() > 1) else {
        return glyphs;
    };
    let owned: Vec<TextChar> = glyphs.iter().map(|glyph| (*glyph).clone()).collect();
    let units = drawn_units(&owned);
    let visual: Vec<&str> = units.texts.iter().map(String::as_str).collect();
    logical_order(&visual, direction)
        .iter()
        .filter_map(|unit| units.clusters.get(*unit))
        .flat_map(|cluster| cluster.iter().filter_map(|at| glyphs.get(*at).copied()))
        .collect()
}

/// The direction a stated text is read in: the one its line is declared in,
/// or else P2's, its first strong character's.
fn stated_direction(text: &str, declared: Option<BaseDirection>) -> BaseDirection {
    declared.unwrap_or(if first_strong_rtl(text) {
        BaseDirection::RightToLeft
    } else {
        BaseDirection::LeftToRight
    })
}

/// Puts each span `line` holds in its text, at the span's first glyph in the
/// line's order, and leaves the line's other characters where they are: on a
/// line in the content stream's order, and on one ruling 14 does not reorder.
/// Returns whether it put any.
fn state_in_place(line: &mut TextLine, stated: Stated<'_>) -> bool {
    let mut spans: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
    for (at, c) in line.chars.iter().enumerate() {
        if let Some(span) = c.stated {
            spans.entry(span).or_default().push(at);
        }
    }
    if spans.is_empty() {
        return false;
    }
    let chars = std::mem::take(&mut line.chars);
    let mut out = Vec::with_capacity(chars.len());
    for (at, c) in chars.iter().enumerate() {
        match c.stated {
            None => out.push(c.clone()),
            Some(span) => {
                if let Some(held) = spans.get(&span).filter(|held| held.first() == Some(&at)) {
                    let text = stated.text(span);
                    let direction = (line.wmode == WritingMode::Horizontal)
                        .then(|| stated_direction(text, None));
                    let here = held.iter().filter_map(|k| chars.get(*k)).collect();
                    let glyphs = stated.glyphs(span, here, direction);
                    out.extend(stated.chars(span, &glyphs));
                }
            }
        }
    }
    line.chars = between_words(out);
    line.text = line.chars.iter().map(|c| c.text.as_str()).collect();
    true
}

/// The longest glyph text, in characters, [`stated_chars`] asks for at each
/// step: a ligature's glyph is a few characters, and a longer text is no
/// glyph's a reader names one character at a time.
const MAX_GLYPH_TEXT: usize = 16;

/// The characters an `/ActualText` span's `text` stands as (14.9.4): each on a
/// glyph of the span that draws it — the first of `glyphs`, in the order the
/// content stream drew them, not yet taken, whose text `text` continues with
/// — with that glyph's quad, `/MCID`, stream and font, so that search finds
/// the text where it is drawn and the structure tree's order holds; and a
/// character no glyph's text gives back in the sequence of the character
/// before it, on a glyph left untaken at its place, its letter's box or the
/// span's ([`stand_on_glyphs_left`]). A span across several marked-content
/// sequences is cut into each sequence's characters first, where their
/// counts allow ([`stated_by_sequence`]). Each step asks each length of
/// glyph text up to [`MAX_GLYPH_TEXT`] once, so it is linear in the text.
///
/// `span` is the page's number for the span, which each character carries
/// as [`TextChar::stated`]; `None` for a text the page did not number, an
/// element's `/ActualText` a table cell stands on its glyphs, where each
/// character keeps its glyph's own.
pub(crate) fn stated_chars(text: &str, glyphs: &[&TextChar], span: Option<u32>) -> Vec<TextChar> {
    if let Some(placed) = stated_by_sequence(text, glyphs, span) {
        return placed;
    }
    stated_chars_matched(text, glyphs, span)
}

/// [`stated_chars`]'s placing of `text` on `glyphs` by their texts.
///
/// A span none of whose glyphs reads (`TextChar::text` empty) has its text on
/// them by their number alone ([`stand_on_glyphs_left`]).
fn stated_chars_matched(text: &str, glyphs: &[&TextChar], span: Option<u32>) -> Vec<TextChar> {
    let Some(first) = glyphs.first() else {
        return Vec::new();
    };
    let mut by_text: BTreeMap<&str, VecDeque<usize>> = BTreeMap::new();
    let mut longest = 0usize;
    for (at, glyph) in glyphs.iter().enumerate() {
        // An inserted space draws nothing a span's text could stand on: what
        // the span encloses, its text replaces.
        if glyph.text.is_empty() || glyph.inserted {
            continue;
        }
        longest = longest.max(glyph.text.chars().count());
        by_text
            .entry(glyph.text.as_str())
            .or_default()
            .push_back(at);
    }
    let longest = longest.min(MAX_GLYPH_TEXT);
    let whole = glyphs
        .iter()
        .map(|g| g.quad)
        .reduce(enclose)
        .unwrap_or(first.quad);
    let mut out = Vec::with_capacity(text.len());
    // The glyph each character of `out` stands on, where its text gave one.
    let mut placed: Vec<Option<usize>> = Vec::with_capacity(text.len());
    let mut taken = vec![false; glyphs.len()];
    let mut rest = text;
    while let Some(next) = rest.chars().next() {
        let mut best: Option<(usize, usize)> = None;
        let mut end = 0usize;
        for c in rest.chars().take(longest) {
            end += c.len_utf8();
            if let Some(&at) = rest
                .get(..end)
                .and_then(|p| by_text.get(p))
                .and_then(VecDeque::front)
            {
                if best.is_none_or(|(taken, _)| at < taken) {
                    best = Some((at, end));
                }
            }
        }
        match best.and_then(|(at, end)| Some((at, glyphs.get(at)?, end))) {
            Some((at, glyph, end)) => {
                if let Some(queue) = rest.get(..end).and_then(|p| by_text.get_mut(p)) {
                    queue.pop_front();
                }
                if let Some(slot) = taken.get_mut(at) {
                    *slot = true;
                }
                let mut c = (*glyph).clone();
                if span.is_some() {
                    c.stated = span;
                }
                out.push(c);
                placed.push(Some(at));
                rest = rest.get(end..).unwrap_or_default();
            }
            None => {
                // Typed after the character before it, so read in that
                // one's marked-content sequence where there is one.
                let (mcid, stream) = out
                    .last()
                    .map_or((first.mcid, first.stream), |before: &TextChar| {
                        (before.mcid, before.stream)
                    });
                out.push(TextChar {
                    inserted: false,
                    show: None,
                    text: next.to_string(),
                    quad: whole,
                    size: first.size,
                    origin: first.origin,
                    mcid,
                    stream,
                    font: first.font.clone(),
                    stated: span.or(first.stated),
                    artifact: first.artifact,
                    // No glyph draws it: a box option's box for it is its
                    // span's (`HeldBoxes::apply`), and it reads as the span's
                    // first glyph is drawn.
                    glyph: None,
                    flags: first.flags,
                    lang: first.lang.clone(),
                });
                placed.push(None);
                rest = rest.get(next.len_utf8()..).unwrap_or_default();
            }
        }
    }
    stand_on_glyphs_left(&mut out, &placed, glyphs, &taken, span);
    out
}

/// Each stretch of [`stated_chars`]' characters no glyph's text gave back,
/// `placed` saying which glyph each of `out` stands on, put on the glyphs
/// left untaken between the glyphs of the characters either side of it,
/// where its letters are as many as those glyphs: each letter on the glyph
/// at its place, in order, with its quad, sequence and font, each mark
/// after a letter on that letter's box, white space on the span's box, and
/// any other character on a box of no width at the edge of the character
/// before it, or of the one after it where it opens the stretch. So
/// a glyph a face draws several letters with, which reads as the first
/// letter drawn with it, stands for the letter drawn at its place, rather
/// than the span's box standing over its neighbours. Any other stretch
/// stays on the span's box. A glyph with no text is no letter's to stand on,
/// but in a span none of whose glyphs has one ([`unread`]), where the text
/// has no other to stand on.
fn stand_on_glyphs_left(
    out: &mut [TextChar],
    placed: &[Option<usize>],
    glyphs: &[&TextChar],
    taken: &[bool],
    span: Option<u32>,
) {
    let letter = |c: &TextChar| {
        c.text.chars().next().is_some_and(|first| {
            bidi_class(first) != BidiClass::NSM
                && !tinker_pdf_shape::unicode::default_ignorable(first)
        })
    };
    let textless = unread(glyphs);
    let mut at = 0usize;
    while at < out.len() {
        if placed.get(at).copied().flatten().is_some() {
            at += 1;
            continue;
        }
        let start = at;
        while at < out.len() && placed.get(at).copied().flatten().is_none() {
            at += 1;
        }
        let low = start
            .checked_sub(1)
            .and_then(|before| placed.get(before).copied().flatten())
            .map_or(0, |glyph| glyph + 1);
        let high = placed.get(at).copied().flatten().unwrap_or(glyphs.len());
        let untaken = |glyph: &usize| {
            !taken.get(*glyph).copied().unwrap_or(true)
                && glyphs
                    .get(*glyph)
                    .is_some_and(|g| (textless || !g.text.is_empty()) && !g.inserted)
        };
        let letters: Vec<usize> = (start..at)
            .filter(|k| out.get(*k).is_some_and(letter))
            .collect();
        // The glyphs left between its neighbours' glyphs, or, where they are
        // not as many as its letters, every glyph of the span left where
        // those are: a right-to-left run draws a letter's marks before it.
        let mut left: Vec<usize> = (low..high.max(low)).filter(untaken).collect();
        if left.len() != letters.len() {
            let all: Vec<usize> = (0..glyphs.len()).filter(untaken).collect();
            if all.len() == letters.len() {
                left = all;
            }
        }
        // The character before the stretch, which a glyph draws.
        let mut stands: Option<TextChar> = start
            .checked_sub(1)
            .filter(|before| placed.get(*before).copied().flatten().is_some())
            .and_then(|before| out.get(before).cloned());
        let after: Option<Quad> = placed
            .get(at)
            .copied()
            .flatten()
            .and_then(|_| out.get(at).map(|c| c.quad));
        let mut next = (!left.is_empty() && left.len() == letters.len()).then(|| left.iter());
        for k in start..at {
            let Some(c) = out.get(k) else {
                continue;
            };
            let glyph = if letter(c) {
                next.as_mut()
                    .and_then(|next| next.next())
                    .and_then(|g| glyphs.get(*g))
            } else {
                None
            };
            if let Some(glyph) = glyph {
                let mut on = (*glyph).clone();
                on.text = c.text.clone();
                if span.is_some() {
                    on.stated = span;
                }
                stands = Some(on.clone());
                if let Some(slot) = out.get_mut(k) {
                    *slot = on;
                }
            } else if let Some(letter) = stands.as_ref().filter(|_| {
                c.text
                    .chars()
                    .next()
                    .is_some_and(|first| bidi_class(first) == BidiClass::NSM)
            }) {
                // A mark rides on its letter's box.
                let (quad, origin, mcid, stream) =
                    (letter.quad, letter.origin, letter.mcid, letter.stream);
                if let Some(slot) = out.get_mut(k) {
                    slot.quad = quad;
                    slot.origin = origin;
                    slot.mcid = mcid;
                    slot.stream = stream;
                }
            } else if !c.text.chars().all(char::is_whitespace) {
                // No glyph of its own: a box of no width where the
                // character before it ends, toward what follows, or where
                // the one after it starts, which stands over nothing. White
                // space stands on the span's box, as a reader's inserted
                // space would.
                let (quad, mcid, stream) = match (&stands, after) {
                    (Some(before), after) => {
                        (edge_of(before.quad, after), before.mcid, before.stream)
                    }
                    (None, Some(after)) => (start_edge(after), c.mcid, c.stream),
                    (None, None) => continue,
                };
                let text = c.text.clone();
                if let Some(slot) = out.get_mut(k) {
                    slot.quad = quad;
                    slot.origin = (quad.ll.0, quad.ll.1);
                    slot.mcid = mcid;
                    slot.stream = stream;
                    slot.text = text;
                }
            }
        }
    }
}

/// The edge `quad` starts at along its baseline, as a quad of no width
/// there.
fn start_edge(quad: Quad) -> Quad {
    Quad {
        ul: quad.ul,
        ur: quad.ul,
        ll: quad.ll,
        lr: quad.ll,
    }
}

/// The edge of `quad` nearer `toward`'s centre, the far edge along its
/// baseline where there is none, as a quad of no width there.
fn edge_of(quad: Quad, toward: Option<Quad>) -> Quad {
    let start = start_edge(quad);
    let end = Quad {
        ul: quad.ur,
        ur: quad.ur,
        ll: quad.lr,
        lr: quad.lr,
    };
    let Some(toward) = toward else {
        return end;
    };
    let (x0, y0, x1, y1) = toward.bounds();
    let centre = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    // By its square, which no two targets round apart (ruling 4).
    let distance = |q: &Quad| {
        let (x, y) = (q.ll.0 - centre.0, q.ll.1 - centre.1);
        x * x + y * y
    };
    if distance(&start) < distance(&end) {
        start
    } else {
        end
    }
}

/// Whether no glyph of a span reads: every one of `glyphs` a glyph whose code
/// maps to no text, which the text device keeps for the span's text to stand
/// on (`TextChar::text`).
fn unread(glyphs: &[&TextChar]) -> bool {
    glyphs
        .iter()
        .all(|glyph| glyph.text.is_empty() || glyph.inserted)
}

/// Whether `c` begins a typographic character [`stated_by_sequence`]
/// counts: one that is no white space, which a reader may insert or a
/// drawing leave out, no nonspacing mark (`Bidi_Class` `NSM`), which rides
/// on its base, and no default-ignorable character, which no glyph draws.
fn counted(c: char) -> bool {
    !c.is_whitespace()
        && bidi_class(c) != BidiClass::NSM
        && !tinker_pdf_shape::unicode::default_ignorable(c)
}

/// How many typographic characters `text` holds ([`counted`]).
fn typographic_count(text: &str) -> usize {
    text.chars().filter(|c| counted(*c)).count()
}

/// [`stated_chars`] for a span across several marked-content sequences —
/// a line stated whole, its runs each an element's — whose glyphs give back
/// as many typographic characters ([`typographic_count`]) as `text` holds:
/// the sequences in the order the content stream opened them, `text` cut
/// into a stretch for each that is as many typographic characters as its
/// glyphs give back, and each stretch placed on its sequence's glyphs. So
/// each element keeps its own characters where a glyph of it reads
/// otherwise than the letter it draws, as a face that draws several
/// letters with one glyph draws them. In a span none of whose glyphs reads
/// ([`unread`]) each counts as one typographic character. `None` for a span
/// of one sequence, and where the counts differ.
fn stated_by_sequence(
    text: &str,
    glyphs: &[&TextChar],
    span: Option<u32>,
) -> Option<Vec<TextChar>> {
    type Sequence = (Option<u32>, u64);
    let mut sequences: Vec<(Sequence, u32, Vec<&TextChar>, usize)> = Vec::new();
    let textless = unread(glyphs);
    for glyph in glyphs.iter().copied() {
        if (glyph.text.is_empty() && !textless) || glyph.inserted {
            continue;
        }
        let key = (glyph.mcid, glyph.stream);
        let place = glyph.glyph.unwrap_or(u32::MAX);
        let count = if textless {
            1
        } else {
            typographic_count(&glyph.text)
        };
        match sequences.iter_mut().find(|(seen, ..)| *seen == key) {
            Some((_, first, members, given)) => {
                *first = (*first).min(place);
                members.push(glyph);
                *given += count;
            }
            None => sequences.push((key, place, vec![glyph], count)),
        }
    }
    if sequences.len() < 2 {
        return None;
    }
    crate::sort::by_key(&mut sequences, |(_, first, ..)| *first);
    let total: usize = sequences.iter().map(|(.., given)| *given).sum();
    if total != typographic_count(text) {
        return None;
    }
    // Each sequence's stretch: up to its count of typographic characters,
    // and the white space, marks and default-ignorable characters after the
    // last.
    let mut out = Vec::with_capacity(text.len());
    let mut rest = text;
    let last = sequences.len() - 1;
    for (at, (_, _, members, given)) in sequences.iter().enumerate() {
        let mut taken = 0usize;
        let mut end = 0usize;
        for (offset, c) in rest.char_indices() {
            if counted(c) {
                if taken == *given && at != last {
                    break;
                }
                taken += 1;
            }
            end = offset + c.len_utf8();
        }
        let stretch = rest.get(..end).unwrap_or_default();
        out.extend(stated_chars_matched(stretch, members, span));
        rest = rest.get(end..).unwrap_or_default();
    }
    Some(out)
}

/// `units` with each `/ActualText` span's clusters one unit, where the first
/// of them is drawn, read as the first strong character of the text it
/// states (14.9.4), `Bidi_Class` `L`, `R` or `AL`, as P2 reads a span's text
/// whole ([`first_strong_rtl`]): a span stating a letter of a right-to-left
/// word, or the word, stands in the line as that word's letters do, and one
/// stating a Latin word as Latin letters do. A span whose text holds no
/// strong character is read as U+FFFC OBJECT REPLACEMENT CHARACTER: a
/// neutral, which takes its level from the letters either side.
fn stated_units(units: Units, chars: &[TextChar], stated: Stated<'_>) -> Units {
    let mut first: BTreeMap<u32, usize> = BTreeMap::new();
    let mut clusters: Vec<Vec<usize>> = Vec::with_capacity(units.clusters.len());
    let mut texts: Vec<String> = Vec::with_capacity(units.texts.len());
    for (cluster, text) in units.clusters.into_iter().zip(units.texts) {
        let span = cluster
            .first()
            .and_then(|at| chars.get(*at))
            .and_then(|c| c.stated);
        match span {
            Some(span) => match first.get(&span) {
                Some(&unit) => {
                    if let Some(held) = clusters.get_mut(unit) {
                        held.extend(cluster);
                    }
                }
                None => {
                    first.insert(span, clusters.len());
                    clusters.push(cluster);
                    let strong = stated.text(span).chars().find(|c| {
                        matches!(bidi_class(*c), BidiClass::L | BidiClass::R | BidiClass::AL)
                    });
                    texts.push(strong.unwrap_or('\u{FFFC}').to_string());
                }
            },
            None => {
                clusters.push(cluster);
                texts.push(text);
            }
        }
    }
    Units { clusters, texts }
}

/// Whether `text`'s first strong character reads right to left: P2 of a text
/// a span states in logical order.
fn first_strong_rtl(text: &str) -> bool {
    text.chars()
        .find_map(|c| match bidi_class(c) {
            BidiClass::L => Some(false),
            BidiClass::R | BidiClass::AL => Some(true),
            _ => None,
        })
        .unwrap_or(false)
}

/// The readings [`drawn_reading`] found of lines of units, kept for a caller
/// that reads lines of the same characters over and over
/// ([`into_logical_order_knowing`]).
///
/// A line's reading is a function of its units alone, the text of each of
/// its characters with its marks in the order drawn ([`drawn_units`]): a
/// line of the units of one read before is read as that one was, wherever
/// its characters lie. The read-back of an EPUB page reads a line in every
/// drawing it tries, and under a transform on the page and in its runs' own
/// space as well (`epub::paint::Fonts::set_readings`), and a reader parts a
/// letter-spaced line at every text object into pieces of a word or two that
/// the line repeats: each line of units [`read_alone`] reads is searched
/// once, and found again wherever it is met again. A chain of pieces
/// [`turned_whole`] reads, to ask whether the bracket tie-break turns it, is
/// searched each time.
#[derive(Clone, Debug, Default)]
pub(crate) struct Readings {
    /// Each line of units searched, by its [`fingerprint`].
    found: BTreeMap<u64, Vec<Searched>>,
}

/// A line of units [`Readings`] searched: its units' text, where each unit
/// ends in that text, the direction declared for it, and its reading.
type Searched = (String, Vec<usize>, Option<BaseDirection>, DrawnReading);

impl Readings {
    /// What [`search`] finds for `visual` read in `declared`: what it found
    /// for these units so before, or else what it finds now, kept.
    fn reading(&mut self, visual: &[&str], declared: Option<BaseDirection>) -> DrawnReading {
        let lines = self.found.entry(fingerprint(visual)).or_default();
        if let Some((_, _, _, reading)) = lines.iter().find(|(text, ends, direction, _)| {
            *direction == declared && holds_units(text, ends, visual)
        }) {
            return reading.clone();
        }
        let reading = search(visual, declared);
        let mut text = String::new();
        let mut ends = Vec::with_capacity(visual.len());
        for unit in visual {
            text.push_str(unit);
            ends.push(text.len());
        }
        lines.push((text, ends, declared, reading.clone()));
        reading
    }
}

/// FNV-1a over `visual`'s units, each followed by a byte no UTF-8 text holds,
/// so that the same text parted into other units prints otherwise.
fn fingerprint(visual: &[&str]) -> u64 {
    let mut print = 0xcbf2_9ce4_8422_2325_u64;
    for unit in visual {
        for byte in unit.bytes().chain(core::iter::once(0xff)) {
            print = (print ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    print
}

/// Whether `visual` is the units `text` holds, each ending where `ends` says.
fn holds_units(text: &str, ends: &[usize], visual: &[&str]) -> bool {
    ends.len() == visual.len()
        && ends
            .iter()
            .zip(visual)
            .try_fold(0usize, |start, (end, unit)| {
                (text.get(start..*end) == Some(*unit)).then_some(*end)
            })
            .is_some()
}

/// [`drawn_reading`]'s search for a line's reading, or in a direction the
/// page declares, [`logical_order`]'s for it, no tie-break asked: the page's
/// word, not P2 read off the line. Counted only under `cfg(test)`, where the
/// tests hold how often the read-back searches by count ([`Readings`]), not
/// by a clock.
fn search(visual: &[&str], declared: Option<BaseDirection>) -> DrawnReading {
    #[cfg(test)]
    SEARCHES.with(|searches| searches.set(searches.get().saturating_add(1)));
    match declared {
        Some(direction) => DrawnReading {
            direction,
            order: logical_order(visual, direction),
            turned_by_brackets: false,
        },
        None => drawn_reading(visual),
    }
}

/// Joins consecutive lines of one block that the content stream's order split
/// and that are one line on the page: on one baseline, end to end, a
/// right-to-left character among them. Returns how many joins it made, and,
/// for each line it leaves, the reading [`drawn_reading`] found for it where
/// choosing whether to join it read it already — so [`read_alone`] does not
/// read it again.
///
/// # Why a line drawn in reading order can arrive in pieces
///
/// `TextDevice` resumes a line after an `ET` only where the last glyph
/// stopped, give or take half an em — which is what keeps two cells of a table
/// row two lines. A producer that draws a right-to-left word in reading order
/// moves its pen left, and when that word is several text objects inside a
/// left-to-right line — `a ب<span>ح</span>م b`, each span its own object — the
/// object drawn first is the rightmost: `a ` ends at one place and `ب` starts
/// two letters further on, so the device cuts the line there, and again
/// after `م`, which ends at the word's left edge while ` b` starts at its
/// right: three lines on one baseline, and the reading order below, which
/// never trusts the stream's order, would be handed three lines to order
/// instead of one. Ruling 14 says the content stream's order decides
/// nothing; this is that sentence applied to where a line ends as well as to
/// how one is read.
///
/// So a line in a row is the rest of the one before it — a **chain** of
/// pieces — when their baselines agree to half an em and their extents along
/// it meet to within the same half em the device's own rule allows; and a
/// chain is joined into one line when **any** of its pieces holds a
/// right-to-left character. A chain with none is left exactly as it was
/// collected — a left-to-right page is not touched — and so is a vertical
/// line. Within a chain, a piece joins the one before it where either holds
/// a right-to-left character: those pieces are the chain's **groups**, and
/// each is one line.
///
/// # And the chain, not the pair, holds a bracket the line pairs
///
/// A right-to-left paragraph's line that opens with a left-to-right run in
/// brackets — `(histone deacetylase). وقد أصبحنا`, a paragraph narrowed so
/// the line breaks before the bracket — is three runs at three levels, and an
/// EPUB writes each as its own text object in reading order: the `(` at the
/// line's right end, then the Latin words left of it, then the Arabic left
/// of those. The device cuts the line twice. A join that asks whether either
/// of the **two** lines it joins holds a right-to-left character leaves the
/// `(` and the Latin words apart, since they hold none, and joins only the
/// Latin and the Arabic: the `(` reads as a line of its own, and the rest as
/// a line with no bracket to pair. So a chain of more than one group is read
/// whole too, and joined whole where the bracket tie-break turns it read so
/// ([`DrawnReading::turned_by_brackets`]): a pair drawn facing outward
/// across its groups, which only the whole chain pairs. That reading is the
/// one handed on.
///
/// Only there. Joined whole wherever any piece holds a right-to-left
/// character, a chain whose groups each read right would fall into other
/// limits: a line that opens with the end of a bracketed Latin run, its `(`
/// on the line before, `deacetylase). מִלְחָמָה סֵפֶר בַּיִת.`, is three
/// pieces too, and two groups — `deacetylase` and `). מִלְחָמָה …` — that
/// each read right; whole, it is a bracket a line break parted, its Latin
/// letters as many as its Hebrew ones, and reads
/// `.מִלְחָמָה סֵפֶר בַּיִת .)deacetylase`. A chain the tie-break does not
/// turn is joined group by group.
///
/// # And two lines on top of each other are two drawings
///
/// **Meeting is not overlapping.** The pieces of a split line lie end to end,
/// touching or a kerned hair into each other; text overdrawn in a second text
/// object — a fake bold, a hand-made shadow, a word stroked twice — lies over
/// the first copy. Joined, the two copies would become one line whose
/// characters [`read_alone`] interleaves: `אבג` drawn twice half a point
/// apart would read back `אאבבגג`, where read apart they are two lines of
/// `אבג`. So a line overlapping the chain so far by more than half the
/// shorter one's extent is not its rest. A zero-width mark in an object of
/// its own overlaps nothing and still joins its base's line.
///
/// # And a join costs the piece it joins
///
/// What a join asks of the chain so far — where it lies along its baseline,
/// which way that baseline runs, whether it holds a right-to-left character —
/// is kept in a [`Reach`] and grown by each piece, never read again from the
/// chain's first character; and a chain is joined once, when it ends. Read
/// again, a line rejoined from `n` pieces would cost `n²`: a right-to-left
/// word drawn as one text object per letter or two is all a page needs to be
/// that line, and this runs on every PDF's default extraction. A chain of
/// more than one group is asked for the bracket tie-break's shape
/// ([`faces_outward`]), linear in its characters, and read only where it has
/// it — a reading [`read_alone`] is handed where the chain is joined whole,
/// and that a group joined on its own would have read in part anyway.
///
/// `stated` says which spans' texts hold a right-to-left character
/// ([`stated_rtl`]), which a piece holding a glyph of one holds; and `cells`
/// which table cell the piece at each place is in, where the page says so: the
/// pieces of a line are of one cell, however near the next one's text stands.
fn rejoin_split_lines(
    lines: &mut Vec<TextLine>,
    stated: &[bool],
    cells: &[Option<Cell>],
) -> (usize, Vec<Option<Read>>) {
    // First, where each chain starts, whether it holds a right-to-left
    // character, and where each of its groups starts: read off the pieces
    // where they lie, nothing moved yet.
    let mut chains: Vec<Chain> = Vec::new();
    let mut reach: Option<Reach> = None;
    // The group being gathered: its reach, and whether it holds a
    // right-to-left character.
    let mut group: Option<(Reach, bool)> = None;
    for (at, line) in lines.iter().enumerate() {
        let rtl = holds_rtl(&line.chars, stated);
        let cell = cells.get(at).copied().flatten();
        if let (Some(reached), Some(chain)) = (reach.as_mut(), chains.last_mut()) {
            if let Some(along) = continues_on_page(reached, line, cell) {
                reached.grow(lines.get(chain.start..=at).unwrap_or_default(), along, cell);
                chain.holds |= rtl;
                let from = chain.groups.last().copied().unwrap_or(chain.start);
                let grouped = match group.as_mut() {
                    Some((gathered, holds)) if *holds || rtl => {
                        continues_on_page(gathered, line, cell).is_some_and(|along| {
                            gathered.grow(lines.get(from..=at).unwrap_or_default(), along, cell);
                            *holds |= rtl;
                            true
                        })
                    }
                    _ => false,
                };
                if !grouped {
                    chain.groups.push(at);
                    group = Some((Reach::of(line, cell), rtl));
                }
                continue;
            }
        }
        let started = Reach::of(line, cell);
        group = Some((started.clone(), rtl));
        reach = Some(started);
        chains.push(Chain {
            start: at,
            holds: rtl,
            groups: vec![at],
        });
    }

    // Then each chain of more than one piece that holds a right-to-left
    // character becomes one line where its groups are one, or where the
    // bracket tie-break turns it whole; otherwise each of its groups does.
    // Every other piece is kept as collected.
    let mut joined = 0usize;
    let mut out: Vec<TextLine> = Vec::with_capacity(chains.len());
    let mut read: Vec<Option<Read>> = Vec::with_capacity(chains.len());
    let mut taken = std::mem::take(lines).into_iter().enumerate().peekable();
    let mut ends = chains.iter().skip(1).map(|chain| chain.start);
    for chain in &chains {
        let end = ends.next();
        let mut pieces: Vec<TextLine> = Vec::new();
        while let Some((_, piece)) = taken.next_if(|(at, _)| end.is_none_or(|end| *at < end)) {
            pieces.push(piece);
        }
        if !chain.holds || pieces.len() < 2 {
            read.extend(pieces.iter().map(|_| None));
            out.extend(pieces);
            continue;
        }
        let whole = if chain.groups.len() < 2 {
            Some(None)
        } else {
            turned_whole(&pieces).map(Some)
        };
        if let Some(found) = whole {
            joined += pieces.len() - 1;
            out.push(join(pieces));
            read.push(found);
            continue;
        }
        // The groups, as the pairwise rule joined them.
        let mut starts = chain
            .groups
            .iter()
            .skip(1)
            .map(|at| at - chain.start)
            .peekable();
        let mut gathered: Vec<TextLine> = Vec::new();
        for (at, piece) in pieces.into_iter().enumerate() {
            if starts.next_if(|start| *start == at).is_some() {
                joined += gathered.len().saturating_sub(1);
                out.push(join(std::mem::take(&mut gathered)));
                read.push(None);
            }
            gathered.push(piece);
        }
        joined += gathered.len().saturating_sub(1);
        out.push(join(gathered));
        read.push(None);
    }
    *lines = out;
    (joined, read)
}

/// A chain of pieces [`rejoin_split_lines`] found where they lie: its first piece's
/// index, whether any piece holds a right-to-left character, and where each
/// of its groups starts — the pieces the pairwise rule joins: a piece joins
/// the group before it where either holds a right-to-left character.
struct Chain {
    start: usize,
    holds: bool,
    groups: Vec<usize>,
}

/// The reading of a chain's pieces joined whole, where the bracket tie-break
/// turns it — a pair of brackets drawn facing outward across the pieces,
/// which only the chain read whole pairs — and `None` otherwise, where the
/// chain's groups are joined as the pairwise rule joined them. See
/// [`rejoin_split_lines`].
fn turned_whole(pieces: &[TextLine]) -> Option<Read> {
    let chars: Vec<TextChar> = pieces
        .iter()
        .flat_map(|piece| piece.chars.iter().cloned())
        .collect();
    let units = drawn_units(&chars);
    let visual: Vec<&str> = units.texts.iter().map(String::as_str).collect();
    if !faces_outward(&visual) {
        return None;
    }
    let reading = search(&visual, None);
    let turned = reading.turned_by_brackets;
    turned.then_some(Read { units, reading })
}

/// `pieces` as one line, in their order: its text its characters', made from
/// them once.
fn join(pieces: Vec<TextLine>) -> TextLine {
    let mut pieces = pieces.into_iter();
    let Some(mut line) = pieces.next() else {
        return TextLine {
            chars: Vec::new(),
            text: String::new(),
            quad: Quad {
                ll: (0.0, 0.0),
                lr: (0.0, 0.0),
                ul: (0.0, 0.0),
                ur: (0.0, 0.0),
            },
            wmode: WritingMode::Horizontal,
            rtl: false,
            size: 0.0,
        };
    };
    let Some(first) = pieces.next() else {
        return line;
    };
    line.text.clear();
    push_text(&mut line.text, &line.chars);
    for piece in core::iter::once(first).chain(pieces) {
        push_text(&mut line.text, &piece.chars);
        line.chars.extend(piece.chars);
        line.size = line.size.max(piece.size);
        line.quad = enclose(line.quad, piece.quad);
    }
    line
}

/// What [`continues_on_page`] asks of the chain a piece might continue, kept
/// as pieces join it — so that a join looks at the piece and not at the
/// chain so far. See [`rejoin_split_lines`].
#[derive(Clone)]
struct Reach {
    /// The chain's [`baseline`].
    axis: (f64, f64),
    /// Whether a character of the chain gave `axis` — until one does, it is
    /// the page's `x` axis standing in, and a piece joined later may give
    /// the chain its first, as `baseline` over the joined characters would.
    settled: bool,
    /// Where the chain's characters start and end along `axis`.
    span: (f64, f64),
    /// Where the chain's first character stands, which a piece's first is
    /// measured across the baseline from; `None` for a chain whose first
    /// piece holds no character, which nothing continues.
    first: Option<(f64, f64)>,
    /// The largest size of the chain's pieces.
    size: f64,
    /// Whether the chain's first piece is vertical, which nothing continues.
    vertical: bool,
    /// The table cell the chain is in, once a piece of it says which.
    cell: Option<Cell>,
}

impl Reach {
    /// The reach of a chain of one piece, `line`, in `cell`.
    fn of(line: &TextLine, cell: Option<Cell>) -> Reach {
        let found = found_baseline(&line.chars);
        let axis = found.unwrap_or((1.0, 0.0));
        Reach {
            axis,
            settled: found.is_some(),
            span: span(&line.chars, axis),
            first: line.chars.first().map(|c| c.origin),
            size: line.size,
            vertical: line.wmode == WritingMode::Vertical,
            cell,
        }
    }

    /// The reach of the chain `chain` once its last piece, whose extent along
    /// `axis` is `along` and which is in `cell`, has joined it.
    fn grow(&mut self, chain: &[TextLine], along: (f64, f64), cell: Option<Cell>) {
        self.cell = self.cell.or(cell);
        self.span = (self.span.0.min(along.0), self.span.1.max(along.1));
        let Some(piece) = chain.last() else {
            return;
        };
        self.size = self.size.max(piece.size);
        if !self.settled {
            if let Some(axis) = found_baseline(&piece.chars) {
                // The chain's first baseline, from this piece: the extent is
                // measured again along it — once for the chain, since a
                // settled axis never moves.
                self.axis = axis;
                self.settled = true;
                self.span = chain
                    .iter()
                    .map(|line| span(&line.chars, axis))
                    .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), (a, b)| {
                        (lo.min(a), hi.max(b))
                    });
            }
        }
    }
}

/// Whether two pieces of text may be of one line or of one paragraph by the
/// table cells they are in: not where the page says that these are two.
fn may_share(one: Option<Cell>, other: Option<Cell>) -> bool {
    match (one, other) {
        (Some(one), Some(other)) => one == other,
        _ => true,
    }
}

/// Whether `next`, in `cell`, is the rest of the chain whose [`Reach`] is
/// `reach`, and if it is, `next`'s extent along that chain's baseline. See
/// [`rejoin_split_lines`].
fn continues_on_page(reach: &Reach, next: &TextLine, cell: Option<Cell>) -> Option<(f64, f64)> {
    if reach.vertical || next.wmode == WritingMode::Vertical || !may_share(reach.cell, cell) {
        return None;
    }
    let (Some(first), Some(other)) = (reach.first, next.chars.first()) else {
        return None;
    };
    let axis = reach.axis;
    let theirs = baseline(&next.chars);
    if axis.0 * theirs.0 + axis.1 * theirs.1 < 0.999 {
        return None;
    }
    let slack = reach.size.max(next.size).max(1.0) * 0.5;
    // Across the baseline: the two first glyphs' origins, on the normal.
    let normal = (-axis.1, axis.0);
    let across = (other.origin.0 - first.0) * normal.0 + (other.origin.1 - first.1) * normal.1;
    if !across.is_finite() || across.abs() > slack {
        return None;
    }
    // Along it: the gap between the two extents, zero where they overlap.
    let (lo1, hi1) = reach.span;
    let (lo2, hi2) = span(&next.chars, axis);
    let gap = (lo2 - hi1).max(lo1 - hi2).max(0.0);
    let overlap = (hi1.min(hi2) - lo1.max(lo2)).max(0.0);
    let shorter = (hi1 - lo1).min(hi2 - lo2);
    (gap.is_finite() && gap <= slack && overlap <= shorter * 0.5).then_some((lo2, hi2))
}

/// Whether any of `chars` holds a right-to-left character: its text does, or
/// the text of the `/ActualText` span it stands for, which is what is read
/// there whatever the glyph's code maps to — nothing, or another letter
/// where a font says nothing of what its codes mean — `stated` saying which
/// spans' texts do ([`stated_rtl`]).
fn holds_rtl(chars: &[TextChar], stated: &[bool]) -> bool {
    chars.iter().any(|c| {
        c.text.chars().any(right_to_left)
            || c.stated
                .and_then(|span| stated.get(usize::try_from(span).ok()?))
                .copied()
                .unwrap_or(false)
    })
}

/// Whether each of a page's spans' texts holds a right-to-left character.
fn stated_rtl(texts: &[String]) -> Vec<bool> {
    texts
        .iter()
        .map(|text| text.chars().any(right_to_left))
        .collect()
}

/// Adds the text of `chars`, in their order, to `text`.
fn push_text(text: &mut String, chars: &[TextChar]) {
    for c in chars {
        look();
        text.push_str(&c.text);
    }
}

/// Where `chars` start and end along `axis`: the outermost of their
/// [`extent`]s.
fn span(chars: &[TextChar], axis: (f64, f64)) -> (f64, f64) {
    chars
        .iter()
        .map(|c| extent(c, axis))
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), (a, b)| {
            (lo.min(a), hi.max(b))
        })
}

/// The smallest upright box around two quads.
fn enclose(a: Quad, b: Quad) -> Quad {
    let (ax0, ay0, ax1, ay1) = a.bounds();
    let (bx0, by0, bx1, by1) = b.bounds();
    let (x0, y0, x1, y1) = (ax0.min(bx0), ay0.min(by0), ax1.max(bx1), ay1.max(by1));
    Quad {
        ul: (x0, y1),
        ur: (x1, y1),
        ll: (x0, y0),
        lr: (x1, y0),
    }
}

/// Whether a character reads right to left, or may open a right-to-left
/// level, by its `Bidi_Class`.
///
/// The trigger for touching a line at all. `AN` is not in it: an Arabic-Indic
/// number in a left-to-right line resolves to level 2, which L2 reverses twice
/// and so leaves where it was.
pub(crate) fn right_to_left(c: char) -> bool {
    look();
    matches!(
        bidi_class(c),
        BidiClass::R | BidiClass::AL | BidiClass::RLE | BidiClass::RLO | BidiClass::RLI
    )
}

/// Whether a character is a nonspacing mark, which rides on a base glyph.
fn is_mark(text: &str) -> bool {
    text.chars()
        .next()
        .is_some_and(|c| bidi_class(c) == BidiClass::NSM)
}

/// The unit vector along the line's baseline, from the first character whose
/// quad has one; the page's own `x` axis when none does.
fn baseline(chars: &[TextChar]) -> (f64, f64) {
    found_baseline(chars).unwrap_or((1.0, 0.0))
}

/// The unit vector along the baseline of the first of `chars` whose quad has
/// one, if any does.
fn found_baseline(chars: &[TextChar]) -> Option<(f64, f64)> {
    chars.iter().find_map(|c| {
        let (dx, dy) = (c.quad.lr.0 - c.quad.ll.0, c.quad.lr.1 - c.quad.ll.1);
        let length = (dx * dx + dy * dy).sqrt();
        (length.is_finite() && length > 1e-9).then(|| (dx / length, dy / length))
    })
}

/// Where a character's box starts and ends along `axis`.
fn extent(c: &TextChar, (ux, uy): (f64, f64)) -> (f64, f64) {
    look();
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for (x, y) in [c.quad.ll, c.quad.lr, c.quad.ul, c.quad.ur] {
        let s = x * ux + y * uy;
        lo = lo.min(s);
        hi = hi.max(s);
    }
    (lo, hi)
}

#[cfg(test)]
thread_local! {
    /// [`look`]'s count, on this thread.
    static LOOKS: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
    /// How many lines [`drawn_reading`] searched for a reading, on this
    /// thread ([`search`]).
    pub(crate) static SEARCHES: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
}

/// One look at one character: its extent along a baseline ([`extent`]), its
/// `Bidi_Class` ([`right_to_left`]) or its text added to a line's
/// ([`push_text`]) — the three things a join asks of every character of a
/// line, and so the three a crafted page could make it ask over and over.
/// Counted only under `cfg(test)`, where the tests below hold a page's total
/// to a small multiple of its characters, so that a lookup over the whole
/// line so far put back **fails** rather than runs slowly — which
/// `cargo test`, having no timeout, would not notice. Everywhere else it is
/// nothing.
#[inline]
fn look() {
    #[cfg(test)]
    LOOKS.with(|looks| looks.set(looks.get().saturating_add(1)));
}

/// How far `at` lies outside `(lo, hi)`; zero inside it.
fn outside(at: f64, (lo, hi): (f64, f64)) -> f64 {
    if at < lo {
        lo - at
    } else if at > hi {
        at - hi
    } else {
        0.0
    }
}

/// A line's characters as ruling 14 reads them: each base glyph with the
/// marks that ride on it — a cluster, as indices into the line's
/// characters — in the order drawn, and each cluster's text.
struct Units {
    clusters: Vec<Vec<usize>>,
    texts: Vec<String>,
}

/// A line's [`Units`] and how they are read, found once ([`rejoin_split_lines`]).
struct Read {
    units: Units,
    reading: DrawnReading,
}

/// Steps 1 and 2 of [`read_alone`] over `chars`: each mark kept with its
/// base, and the clusters in visual order. A cluster that reads as nothing —
/// a glyph an `/ActualText` span's text stands on ([`unread`]) — reads as
/// U+FFFC OBJECT REPLACEMENT CHARACTER, a neutral, which takes its place
/// from the letters either side and from the direction it is read in.
fn drawn_units(chars: &[TextChar]) -> Units {
    let count = chars.len();
    let axis = baseline(chars);
    let extents: Vec<(f64, f64)> = chars.iter().map(|c| extent(c, axis)).collect();
    let marks: Vec<bool> = chars.iter().map(|c| is_mark(&c.text)).collect();

    // The nearest base on each side of every position, in two linear passes —
    // a line of nothing but marks is hostile input, and a search per mark
    // would make it quadratic.
    let mut before: Vec<Option<usize>> = vec![None; count];
    let mut last = None;
    for at in 0..count {
        before[at] = last;
        if !marks[at] {
            last = Some(at);
        }
    }
    let mut after: Vec<Option<usize>> = vec![None; count];
    let mut next = None;
    for at in (0..count).rev() {
        after[at] = next;
        if !marks[at] {
            next = Some(at);
        }
    }

    // Step 1: each mark's base. A mark with no base at all stands alone.
    let mut owner: Vec<usize> = (0..count).collect();
    for at in 0..count {
        if !marks[at] {
            continue;
        }
        let (lo, hi) = extents[at];
        let centre = (lo + hi) / 2.0;
        owner[at] = match (before[at], after[at]) {
            (Some(p), Some(q)) => {
                if outside(centre, extents[q]) < outside(centre, extents[p]) {
                    q
                } else {
                    p
                }
            }
            (Some(p), None) => p,
            (None, Some(q)) => q,
            (None, None) => at,
        };
    }
    let mut cluster_of: Vec<Option<usize>> = vec![None; count];
    let mut clusters: Vec<Vec<usize>> = Vec::new();
    for at in 0..count {
        if owner[at] == at {
            cluster_of[at] = Some(clusters.len());
            clusters.push(vec![at]);
        }
    }
    for at in 0..count {
        if owner[at] == at {
            continue;
        }
        if let Some(cluster) = cluster_of[owner[at]].and_then(|c| clusters.get_mut(c)) {
            cluster.push(at);
        }
    }

    // Step 2: visual order, by where each base starts. `sort_by` is stable.
    crate::sort::by(&mut clusters, |a, b| {
        let start = |cluster: &Vec<usize>| cluster.first().map_or(0.0, |at| extents[*at].0);
        start(a).total_cmp(&start(b))
    });
    let texts: Vec<String> = clusters
        .iter()
        .map(|cluster| {
            let text: String = cluster
                .iter()
                .filter_map(|at| chars.get(*at))
                .map(|c| c.text.as_str())
                .collect();
            if text.is_empty() {
                String::from('\u{FFFC}')
            } else {
                text
            }
        })
        .collect();
    Units { clusters, texts }
}

/// How a line is read.
enum How {
    /// As it stands: a vertical line, or one with no right-to-left character.
    AsDrawn,
    /// As the text of the span that holds it whole, which is in logical order
    /// already (14.9.4).
    Stated(u32),
    /// Its units, in the order its reading gives them.
    Units(Read),
}

/// How `line` is read by itself: as `read` says where [`rejoin_split_lines`]
/// already read it, in `declared` where its page declares a direction for it,
/// and each `/ActualText` span that holds part of it as one unit (`stated`);
/// a line it reads read by `reading_of`, which finds what [`search`] finds
/// ([`Readings`]).
fn read_alone(
    line: &TextLine,
    read: Option<Read>,
    stated: Stated<'_>,
    declared: Option<BaseDirection>,
    reading_of: impl FnOnce(&[&str]) -> DrawnReading,
) -> How {
    if line.wmode == WritingMode::Vertical || !holds_rtl(&line.chars, stated.rtl) {
        return How::AsDrawn;
    }
    let held = holds_stated(line, stated);
    let whole = line
        .chars
        .first()
        .and_then(|c| c.stated)
        .filter(|_| held)
        .filter(|span| line.chars.iter().all(|c| c.stated == Some(*span)));
    if let Some(span) = whole {
        return How::Stated(span);
    }
    // Steps 3 and 4: the paragraph's direction, and the order the visual line
    // is read in — found together, one search in the direction chosen. A span
    // holding part of the line is one unit of it, read as its text's first
    // strong character, or as U+FFFC where it holds none. A reading
    // the join found reads off the line, which a declared direction is not.
    let read = if held || declared.is_some() {
        None
    } else {
        read
    };
    How::Units(read.unwrap_or_else(|| {
        let mut units = drawn_units(&line.chars);
        if held {
            units = stated_units(units, &line.chars, stated);
        }
        let visual: Vec<&str> = units.texts.iter().map(String::as_str).collect();
        let reading = reading_of(&visual);
        Read { units, reading }
    }))
}

/// Whether `line` holds a glyph an `/ActualText` span encloses, whose text is
/// read in its place: read as drawn, a span is its glyphs, which are read as
/// any are.
fn holds_stated(line: &TextLine, stated: Stated<'_>) -> bool {
    !stated.as_drawn && line.chars.iter().any(|c| c.stated.is_some())
}

/// Reads the lines of a block their page sets as paragraphs ([`Paragraphs`])
/// each in its own: `how` holds each line's reading alone, `declared` the
/// direction its page declares and `cells` the table cell it is in. A line that
/// its paragraph would draw otherwise than from the order it reads in alone is
/// given the order the paragraph draws it from ([`Round::order`]), and noted in
/// `otherwise`. Read from the first line of a paragraph to the last, each with
/// the lines before it as they were read and the lines after it as they read
/// alone.
fn read_in_paragraphs(
    lines: &[TextLine],
    how: &mut [How],
    stated: Stated<'_>,
    (declared, cells): (&[Option<BaseDirection>], &[Option<Cell>]),
    otherwise: &mut Vec<InParagraph>,
) {
    if lines.len() < 2 || !how.iter().any(|how| matches!(how, How::Units(_))) {
        return;
    }
    // Each line's paragraph direction: what its page declares, or what it is
    // read in where a letter of it says so ([`paragraph`]).
    let directions: Vec<Option<BaseDirection>> = lines
        .iter()
        .zip(how.iter())
        .zip(declared)
        .map(|((line, how), declared)| {
            let read = match how {
                How::AsDrawn => BaseDirection::LeftToRight,
                How::Stated(span) => stated_direction(stated.text(*span), None),
                How::Units(read) => read.reading.direction,
            };
            declared.or_else(|| {
                let text = match how {
                    How::Stated(span) => stated.text(*span),
                    _ => &line.text,
                };
                paragraph::holds_letter_of(text, read).then_some(read)
            })
        })
        .collect();
    for paragraph in Paragraphs::of(lines, &directions, cells).iter() {
        let mut texts: Vec<String> = paragraph
            .iter()
            .map(|at| {
                let direction = directions.get(*at).copied().flatten();
                match (lines.get(*at), how.get(*at), direction) {
                    (Some(line), Some(how), Some(direction)) => {
                        text_read(line, how, stated, direction)
                    }
                    _ => String::new(),
                }
            })
            .collect();
        // What each line says to the ones before it, as it reads alone.
        let said: Vec<String> = texts.iter().map(|text| paragraph::said(text)).collect();
        let mut before = String::new();
        for (nth, at) in paragraph.iter().enumerate() {
            if let (Some(How::Units(Read { units, reading })), Some(own)) =
                (how.get_mut(*at), texts.get(nth))
            {
                let after = said.iter().skip(nth + 1).map(String::as_str);
                let visual: Vec<&str> = units.texts.iter().map(String::as_str).collect();
                let found = Round::of(&before, own, after).order(
                    &visual,
                    &reading.order,
                    reading.direction,
                    paragraph.len(),
                );
                if let (Some(order), Some(own)) = (found, texts.get_mut(nth)) {
                    reading.order = order;
                    let read = in_order(units, &reading.order);
                    let chars = lines.get(*at).map(|line| line.chars.as_slice());
                    otherwise.push(InParagraph {
                        alone: std::mem::replace(own, read.clone()),
                        read,
                        sequences: crate::sort::set(
                            chars
                                .unwrap_or_default()
                                .iter()
                                .filter_map(|c| c.mcid.map(|mcid| (c.stream, mcid))),
                        ),
                    });
                }
            }
            if let Some(own) = texts.get(nth) {
                paragraph::add_line(&mut before, own);
            }
        }
    }
}

/// The text `line`, one of a paragraph of `direction`, says to the lines round
/// it, read as `how` says: in logical order, a line with no right-to-left
/// character among them, which the page keeps as it is drawn and a
/// right-to-left paragraph draws `(5)` as `)5(`.
fn text_read(line: &TextLine, how: &How, stated: Stated<'_>, direction: BaseDirection) -> String {
    match how {
        How::AsDrawn if holds_stated(line, stated) => {
            let mut line = line.clone();
            state_in_place(&mut line, stated);
            line.text
        }
        How::AsDrawn if direction == BaseDirection::RightToLeft => {
            let units = drawn_units(&line.chars);
            let visual: Vec<&str> = units.texts.iter().map(String::as_str).collect();
            in_order(&units, &logical_order(&visual, direction))
        }
        How::AsDrawn => line.text.clone(),
        How::Stated(span) => stated.text(*span).to_owned(),
        How::Units(read) => in_order(&read.units, &read.reading.order),
    }
}

/// The text of `units` read in `order`.
fn in_order(units: &Units, order: &[usize]) -> String {
    order
        .iter()
        .filter_map(|at| units.texts.get(*at))
        .map(String::as_str)
        .collect()
}

/// Puts `line` into the order `how` reads it in, each `/ActualText` span it
/// holds in its text (`stated`), `declared` the direction its page declares.
/// Returns whether anything moved.
fn put_in_order(
    line: &mut TextLine,
    how: How,
    stated: Stated<'_>,
    declared: Option<BaseDirection>,
) -> bool {
    let held = holds_stated(line, stated);
    let Read { units, reading } = match how {
        How::AsDrawn => return held && state_in_place(line, stated),
        How::Stated(span) => {
            let text = stated.text(span);
            let direction = stated_direction(text, declared);
            let glyphs = stated.glyphs(span, line.chars.iter().collect(), Some(direction));
            let chars = stated.chars(span, &glyphs);
            line.chars = chars;
            line.text = line.chars.iter().map(|c| c.text.as_str()).collect();
            line.rtl = declared.map_or_else(
                || first_strong_rtl(&line.text),
                |direction| direction == BaseDirection::RightToLeft,
            );
            return true;
        }
        How::Units(read) => read,
    };
    let count = line.chars.len();
    line.rtl = reading.direction == BaseDirection::RightToLeft;
    if held {
        let chars = std::mem::take(&mut line.chars);
        let mut out = Vec::with_capacity(count);
        for unit in &reading.order {
            let Some(cluster) = units.clusters.get(*unit) else {
                continue;
            };
            match cluster
                .first()
                .and_then(|at| chars.get(*at))
                .and_then(|c| c.stated)
            {
                Some(span) => {
                    let mut at = cluster.clone();
                    crate::sort::ascending(&mut at);
                    let here = at.iter().filter_map(|k| chars.get(*k)).collect();
                    let glyphs = stated.glyphs(span, here, Some(reading.direction));
                    out.extend(stated.chars(span, &glyphs));
                }
                None => out.extend(cluster.iter().filter_map(|at| chars.get(*at)).cloned()),
            }
        }
        line.chars = between_words(out);
        line.text = line.chars.iter().map(|c| c.text.as_str()).collect();
        return true;
    }

    let sequence: Vec<usize> = reading
        .order
        .iter()
        .filter_map(|k| units.clusters.get(*k))
        .flat_map(|cluster| cluster.iter().copied())
        .collect();
    if sequence.len() != count || sequence.iter().enumerate().all(|(i, at)| i == *at) {
        return false;
    }
    let mut taken: Vec<Option<TextChar>> = std::mem::take(&mut line.chars)
        .into_iter()
        .map(Some)
        .collect();
    line.chars = sequence
        .iter()
        .filter_map(|at| taken.get_mut(*at).and_then(Option::take))
        .collect();
    line.text = line.chars.iter().map(|c| c.text.as_str()).collect();
    true
}

// ---- synthetic bold from an overprinted copy (FT-18.5) ----------------------

/// How far from a character's origin a copy of it stands and still emboldens
/// it, in ems of the larger of their sizes (`docs/design/structured-text.md`,
/// "Synthetic bold from an overprinted copy"): a bold face's stems are about
/// 0.05 em wider than its regular's, and a copy further off doubles each stem
/// rather than thickening it — a shadow or a misregistration, not a weight.
const COPY_REACH: f64 = 0.05;

/// How near a copy stands that is drawn in place, in ems: one this near
/// thickens nothing, a producer showing one text twice, and is no weight.
const COPY_IN_PLACE: f64 = 0.001;

/// The most characters [`flag_overprinted_copies`] compares each with,
/// nearest first along its block's first baseline: a fake bold draws two to
/// four copies, and a page drawing thousands of glyphs at one place compares
/// this many a glyph, not all of them.
const COPY_COMPARISONS: usize = 8;

#[cfg(test)]
thread_local! {
    /// The characters [`flag_overprinted_copies`] compared, pair by pair, on
    /// this thread.
    static COPIES_COMPARED: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
}

/// Flags as [`CharFlags::SYNTHETIC_BOLD`] every character of `page` that has
/// a copy (`docs/design/structured-text.md`, "Synthetic bold from an
/// overprinted copy"): a character of its block that a glyph drew with the
/// same text, the same font name, the same size to a thousandth as the
/// writers print it, a baseline parallel to its own and an origin more than
/// [`COPY_IN_PLACE`] and at most [`COPY_REACH`] of an em from its own, the em
/// the larger size. Both copies are flagged, and both stay in the text.
///
/// The pass reads characters, not lines: a copy drawn in a text object of its
/// own lands in a line of its own, which [`continues_on_page`] declines to
/// join to its original as text drawn over itself, and one drawn by moving
/// the pen back inside one object lands in its original's line; both are
/// found. Each block's drawn characters are swept in order of their origins
/// along its first baseline, each compared with those after it within the
/// reach along that baseline, at most [`COPY_COMPARISONS`] of them, so a
/// block makes at most that many comparisons a character.
pub(crate) fn flag_overprinted_copies(page: &mut TextPage) {
    for block in page.blocks_mut().iter_mut() {
        flag_copies_in(block);
    }
}

/// [`flag_overprinted_copies`] of one block.
fn flag_copies_in(block: &mut TextBlock) {
    let axis = match block.lines.first() {
        Some(first) => baseline(&first.chars),
        None => return,
    };
    // Where each drawn character stands along the block's first baseline, and
    // where it is in the block.
    let mut places: Vec<(f64, usize, usize)> = Vec::new();
    for (l, line) in block.lines.iter().enumerate() {
        for (i, c) in line.chars.iter().enumerate() {
            let along = c.origin.0 * axis.0 + c.origin.1 * axis.1;
            if c.glyph.is_some() && !c.inserted && along.is_finite() {
                places.push((along, l, i));
            }
        }
    }
    crate::sort::by(&mut places, |a, b| a.0.total_cmp(&b.0));
    let mut copies: Vec<(usize, usize)> = Vec::new();
    for (k, &(along, l, i)) in places.iter().enumerate() {
        let Some(c) = block.lines.get(l).and_then(|line| line.chars.get(i)) else {
            continue;
        };
        // A copy is the same size to a thousandth, so its em is at most a
        // thousandth larger than this one's.
        let reach = COPY_REACH * (c.size.abs() + 0.001);
        for &(further, m, j) in places.iter().skip(k + 1).take(COPY_COMPARISONS) {
            if further - along > reach {
                break;
            }
            let Some(other) = block.lines.get(m).and_then(|line| line.chars.get(j)) else {
                continue;
            };
            #[cfg(test)]
            COPIES_COMPARED.with(|compared| compared.set(compared.get().saturating_add(1)));
            if is_copy(c, other) {
                copies.push((l, i));
                copies.push((m, j));
            }
        }
    }
    for (l, i) in copies {
        if let Some(c) = block
            .lines
            .get_mut(l)
            .and_then(|line| line.chars.get_mut(i))
        {
            c.flags.insert(CharFlags::SYNTHETIC_BOLD);
        }
    }
}

/// Whether `b` is a copy of `a`: see [`flag_overprinted_copies`].
fn is_copy(a: &TextChar, b: &TextChar) -> bool {
    if a.text != b.text || a.font != b.font || !same_number(a.size, b.size) {
        return false;
    }
    let direction = |c: &TextChar| {
        let (dx, dy) = (c.quad.lr.0 - c.quad.ll.0, c.quad.lr.1 - c.quad.ll.1);
        let length = (dx * dx + dy * dy).sqrt();
        (length.is_finite() && length > 1e-9).then(|| (dx / length, dy / length))
    };
    let (Some(da), Some(db)) = (direction(a), direction(b)) else {
        return false;
    };
    if da.0 * db.0 + da.1 * db.1 < 0.999 {
        return false;
    }
    let em = a.size.abs().max(b.size.abs());
    let (dx, dy) = (a.origin.0 - b.origin.0, a.origin.1 - b.origin.1);
    let apart = (dx * dx + dy * dy).sqrt();
    apart.is_finite() && apart > COPY_IN_PLACE * em && apart <= COPY_REACH * em
}

#[cfg(test)]
mod tests {
    /// Puts one line, read by itself, into logical order, as `read` says
    /// where that is given. Returns whether anything moved.
    fn logical_line(
        line: &mut TextLine,
        read: Option<Read>,
        stated: Stated<'_>,
        declared: Option<BaseDirection>,
    ) -> bool {
        let how = read_alone(line, read, stated, declared, |visual| {
            search(visual, declared)
        });
        put_in_order(line, how, stated, declared)
    }

    use super::*;

    /// A character `width` wide whose box starts at `x` on the baseline.
    fn ch(text: &str, x: f64, width: f64) -> TextChar {
        TextChar {
            flags: Default::default(),
            inserted: false,
            show: None,
            text: text.to_string(),
            quad: Quad {
                ll: (x, -2.0),
                lr: (x + width, -2.0),
                ul: (x, 8.0),
                ur: (x + width, 8.0),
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
    }

    fn line(chars: Vec<TextChar>, rtl: bool) -> TextLine {
        let text = chars.iter().map(|c| c.text.as_str()).collect();
        TextLine {
            quad: chars[0].quad,
            chars,
            text,
            wmode: WritingMode::Horizontal,
            rtl,
            size: 10.0,
        }
    }

    /// **The copy pass compares at most eight a character** (FT-18.5): a
    /// block of a thousand glyphs drawn at one place makes at most eight
    /// comparisons a glyph, counted under `cfg(test)`, and flags none, a copy
    /// drawn in place being no weight; and a glyph and its copy a quarter
    /// point on, at ten points, are flagged together and nothing beside them.
    #[test]
    fn the_copy_pass_compares_at_most_eight_a_character() {
        let drawn = |text: &str, x: f64, at: u32| TextChar {
            glyph: Some(at),
            ..ch(text, x, 6.0)
        };
        let block = |chars: Vec<TextChar>| TextBlock {
            quad: chars[0].quad,
            lines: vec![line(chars, false)],
            align: None,
        };
        let flagged = |page: &TextPage| -> Vec<bool> {
            page.blocks()[0].lines[0]
                .chars
                .iter()
                .map(|c| c.flags.contains(CharFlags::SYNTHETIC_BOLD))
                .collect()
        };

        let mut page = TextPage::default();
        page.blocks_mut()
            .push(block((0..1000).map(|at| drawn("A", 50.0, at)).collect()));
        COPIES_COMPARED.with(|compared| compared.set(0));
        flag_overprinted_copies(&mut page);
        let compared = COPIES_COMPARED.with(core::cell::Cell::get);
        assert!(
            (1..=8 * 1000).contains(&compared),
            "{compared} comparisons for a thousand glyphs"
        );
        assert!(flagged(&page).iter().all(|bold| !bold), "drawn in place");

        let mut page = TextPage::default();
        page.blocks_mut().push(block(vec![
            drawn("A", 50.0, 0),
            drawn("A", 50.25, 1),
            drawn("B", 56.0, 2),
            drawn("B", 58.0, 3),
        ]));
        flag_overprinted_copies(&mut page);
        assert_eq!(flagged(&page), [true, true, false, false]);
    }

    /// Hebrew alef, bet, gimel.
    const ALEF: &str = "\u{5D0}";
    const BET: &str = "\u{5D1}";
    const GIMEL: &str = "\u{5D2}";
    /// Hebrew point qamats, a nonspacing mark.
    const QAMATS: &str = "\u{5B8}";

    #[test]
    fn a_visual_hebrew_line_reads_forwards() {
        // Drawn left to right as the eye sees it: gimel, bet, alef.
        let mut l = line(
            vec![ch(GIMEL, 0.0, 5.0), ch(BET, 5.0, 5.0), ch(ALEF, 10.0, 5.0)],
            true,
        );
        assert!(logical_line(&mut l, None, Stated::default(), None));
        assert_eq!(l.text, format!("{ALEF}{BET}{GIMEL}"));
    }

    #[test]
    fn a_line_drawn_in_reading_order_is_already_right() {
        // Alef drawn first at the right, the pen moving left.
        let mut l = line(
            vec![ch(ALEF, 10.0, 5.0), ch(BET, 5.0, 5.0), ch(GIMEL, 0.0, 5.0)],
            true,
        );
        assert!(
            !logical_line(&mut l, None, Stated::default(), None),
            "nothing should have moved"
        );
        assert_eq!(l.text, format!("{ALEF}{BET}{GIMEL}"));
    }

    #[test]
    fn a_mark_stays_with_its_base_whichever_side_it_was_written() {
        // Qamats sits on bet, in the middle of the box bet occupies. A
        // producer that writes the mark after its base, and one that writes
        // it before, describe the same page.
        let after = vec![
            ch(GIMEL, 0.0, 5.0),
            ch(BET, 5.0, 5.0),
            ch(QAMATS, 7.0, 0.0),
            ch(ALEF, 10.0, 5.0),
        ];
        let before = vec![
            ch(GIMEL, 0.0, 5.0),
            ch(QAMATS, 7.0, 0.0),
            ch(BET, 5.0, 5.0),
            ch(ALEF, 10.0, 5.0),
        ];
        for chars in [after, before] {
            let mut l = line(chars, true);
            logical_line(&mut l, None, Stated::default(), None);
            assert_eq!(l.text, format!("{ALEF}{BET}{QAMATS}{GIMEL}"));
        }
    }

    #[test]
    fn digits_inside_a_right_to_left_line_keep_their_own_order() {
        // Visual: "12 בא" — the number reads left to right, the letters
        // right to left, and the line is right to left.
        let mut l = line(
            vec![
                ch("1", 0.0, 5.0),
                ch("2", 5.0, 5.0),
                ch(" ", 10.0, 5.0),
                ch(BET, 15.0, 5.0),
                ch(ALEF, 20.0, 5.0),
            ],
            true,
        );
        logical_line(&mut l, None, Stated::default(), None);
        assert_eq!(l.text, format!("{ALEF}{BET} 12"));
    }

    #[test]
    fn a_left_to_right_line_is_not_touched() {
        // Out of order on purpose: a line with no right-to-left character is
        // left as collected, even where its geometry disagrees with its order.
        let mut l = line(vec![ch("b", 5.0, 5.0), ch("a", 0.0, 5.0)], false);
        assert!(!logical_line(&mut l, None, Stated::default(), None));
        assert_eq!(l.text, "ba");
    }

    /// The direction comes from the drawn line, not from the flag it arrived
    /// with: `TextDevice`'s count of letters by block took this line as right
    /// to left, and it is read as left to right and says so.
    #[test]
    fn the_direction_is_read_off_the_line_and_reported() {
        let mut l = line(
            vec![
                ch("a", 0.0, 5.0),
                ch(" ", 5.0, 5.0),
                ch(GIMEL, 10.0, 5.0),
                ch(BET, 15.0, 5.0),
                ch(ALEF, 20.0, 5.0),
                ch(" ", 25.0, 5.0),
                ch("b", 30.0, 5.0),
            ],
            true,
        );
        assert!(logical_line(&mut l, None, Stated::default(), None));
        assert_eq!(l.text, format!("a {ALEF}{BET}{GIMEL} b"));
        assert!(!l.rtl, "the line was read left to right");
    }

    /// **The comma tie-break** (ruling 14, amended 10 October 2026): a word
    /// and the comma after it, alone on a line, drawn by a left-to-right
    /// paragraph — the comma at the right — read as that paragraph, and the
    /// line says so. The same word with its comma drawn at the left, as a
    /// right-to-left paragraph draws a trailing one, is still right to left.
    #[test]
    fn a_word_and_its_comma_alone_read_as_their_paragraph_drew_them() {
        let mut quoted = line(
            vec![
                ch(GIMEL, 0.0, 5.0),
                ch(BET, 5.0, 5.0),
                ch(ALEF, 10.0, 5.0),
                ch(",", 15.0, 3.0),
            ],
            true,
        );
        assert!(logical_line(&mut quoted, None, Stated::default(), None));
        assert_eq!(quoted.text, format!("{ALEF}{BET}{GIMEL},"));
        assert!(!quoted.rtl, "the line was read left to right");

        let mut own = line(
            vec![
                ch(",", 0.0, 3.0),
                ch(GIMEL, 3.0, 5.0),
                ch(BET, 8.0, 5.0),
                ch(ALEF, 13.0, 5.0),
            ],
            false,
        );
        assert!(logical_line(&mut own, None, Stated::default(), None));
        assert_eq!(own.text, format!("{ALEF}{BET}{GIMEL},"));
        assert!(own.rtl, "the line was read right to left");
    }

    /// A percentage after Arabic digits, the `%` drawn on the number's left.
    #[test]
    fn a_percentage_reads_back_as_typed() {
        let typed = "\u{646}\u{633} 50%";
        let drawn: Vec<TextChar> = ["%", "5", "0", " ", "\u{633}", "\u{646}"]
            .iter()
            .enumerate()
            .map(|(i, t)| ch(t, i as f64 * 5.0, 5.0))
            .collect();
        let mut l = line(drawn, false);
        logical_line(&mut l, None, Stated::default(), None);
        assert_eq!(l.text, typed);
        assert!(l.rtl);
    }

    #[test]
    fn a_line_of_nothing_but_marks_is_linear_and_whole() {
        let chars: Vec<TextChar> = (0..20_000)
            .map(|i| ch(QAMATS, f64::from(i), 0.0))
            .chain(std::iter::once(ch(ALEF, 0.0, 5.0)))
            .collect();
        let mut l = line(chars, true);
        logical_line(&mut l, None, Stated::default(), None);
        assert_eq!(l.chars.len(), 20_001, "no character may be lost");
    }

    /// `a ב<span>ג</span>א b`-shaped, as an EPUB draws it: each span its own
    /// text object, in reading order, so the word's objects are drawn right to
    /// left and the device cut the line at both ends of the word.
    fn split_in_three() -> Vec<TextLine> {
        // Each line's quad encloses its characters, as the device's do.
        let whole = |chars: Vec<TextChar>, rtl: bool| {
            let mut l = line(chars, rtl);
            l.quad = l.chars.iter().fold(l.quad, |q, c| enclose(q, c.quad));
            l
        };
        vec![
            whole(vec![ch("a", 0.0, 5.0), ch(" ", 5.0, 5.0)], false),
            whole(
                vec![
                    ch(ALEF, 20.0, 5.0),
                    ch(BET, 15.0, 5.0),
                    ch(GIMEL, 10.0, 5.0),
                ],
                true,
            ),
            whole(vec![ch(" ", 25.0, 5.0), ch("b", 30.0, 5.0)], false),
        ]
    }

    #[test]
    fn a_line_the_stream_split_on_one_baseline_is_read_as_one() {
        let mut page = TextPage::default();
        page.blocks_mut().push(tinker_pdf_content::TextBlock {
            lines: split_in_three(),
            quad: ch("a", 0.0, 35.0).quad,
            align: None,
        });
        into_logical_order(&mut page, None);
        let lines = &page.blocks()[0].lines;
        assert_eq!(lines.len(), 1, "the three pieces are one line");
        assert_eq!(lines[0].text, format!("a {ALEF}{BET}{GIMEL} b"));
        let (x0, _, x1, _) = lines[0].quad.bounds();
        assert_eq!((x0, x1), (0.0, 35.0), "the joined line encloses all three");
    }

    #[test]
    fn lines_apart_on_one_baseline_stay_apart() {
        // Two table cells: the second starts a whole em past the first.
        let mut lines = vec![
            line(vec![ch(ALEF, 0.0, 5.0)], true),
            line(vec![ch(BET, 15.0, 5.0)], true),
        ];
        assert_eq!(rejoin_split_lines(&mut lines, &[], &[]).0, 0);
        assert_eq!(lines.len(), 2);
    }

    /// Three pieces that meet are one line of one cell, or of a page that says
    /// nothing of cells, and the pieces of two cells are of two lines, however
    /// near they stand: a piece whose cell is not known goes with those before
    /// it, and what comes after it is held to the cell they are in.
    #[test]
    fn pieces_of_two_cells_stay_apart_however_near_they_stand() {
        let pieces = [(BET, 10.0), (ALEF, 5.0), (GIMEL, 0.0)];
        let joined = |cells: &[Option<Cell>]| -> Vec<String> {
            let mut lines: Vec<TextLine> = pieces
                .iter()
                .map(|(text, x)| line(vec![ch(text, *x, 5.0)], true))
                .collect();
            rejoin_split_lines(&mut lines, &[], cells);
            let text = |line: &TextLine| line.chars.iter().map(|c| c.text.as_str()).collect();
            lines.iter().map(text).collect()
        };
        let one = |at: u64| Some(Some(at));
        let whole = [BET, ALEF, GIMEL].concat();
        for cells in [
            vec![],
            vec![one(7); 3],
            vec![Some(None); 3],
            vec![None, one(7), None],
        ] {
            assert_eq!(joined(&cells), [whole.as_str()], "{cells:?}");
        }
        let last_apart = [[BET, ALEF].concat(), GIMEL.to_owned()];
        for cells in [
            vec![one(7), one(7), one(8)],
            vec![one(7), None, one(8)],
            vec![one(7), one(7), Some(None)],
            vec![Some(None), None, one(7)],
        ] {
            assert_eq!(joined(&cells), last_apart, "{cells:?}");
        }
    }

    #[test]
    fn lines_on_two_baselines_stay_apart() {
        let mut lower = ch(BET, 5.0, 5.0);
        lower.origin.1 = -12.0;
        let mut lines = vec![
            line(vec![ch(ALEF, 0.0, 5.0)], true),
            line(vec![lower], true),
        ];
        assert_eq!(rejoin_split_lines(&mut lines, &[], &[]).0, 0);
    }

    /// **A line drawn twice is two lines, not one line of each letter
    /// twice** (review of lane 8C): `אבג` in reading order, and the same again
    /// half a point to the right in a second text object — a fake bold. Each
    /// copy reads back whole.
    #[test]
    fn a_line_drawn_over_itself_is_not_joined_to_its_copy() {
        let copy = |dx: f64| {
            line(
                vec![
                    ch(ALEF, 20.0 + dx, 5.0),
                    ch(BET, 15.0 + dx, 5.0),
                    ch(GIMEL, 10.0 + dx, 5.0),
                ],
                true,
            )
        };
        let mut page = TextPage::default();
        page.blocks_mut().push(tinker_pdf_content::TextBlock {
            lines: vec![copy(0.0), copy(0.5)],
            quad: ch(ALEF, 10.0, 15.5).quad,
            align: None,
        });
        into_logical_order(&mut page, None);
        let texts: Vec<&str> = page.blocks()[0]
            .lines
            .iter()
            .map(|line| line.text.as_str())
            .collect();
        let word = format!("{ALEF}{BET}{GIMEL}");
        assert_eq!(texts, [word.as_str(), word.as_str()]);
    }

    /// A mark in a text object of its own, with no width, lies inside its
    /// base's extent and overlaps nothing: it is still the base's line.
    #[test]
    fn a_zero_width_mark_drawn_apart_still_joins_its_line() {
        let mut lines = vec![
            line(vec![ch(BET, 15.0, 5.0), ch(ALEF, 10.0, 5.0)], true),
            line(vec![ch(QAMATS, 17.0, 0.0)], true),
        ];
        assert_eq!(rejoin_split_lines(&mut lines, &[], &[]).0, 1);
        assert_eq!(lines.len(), 1);
    }

    /// **A line rejoined from many pieces costs its characters, not their
    /// square** (review of lane 8C). A right-to-left word drawn as one text
    /// object per two letters, in reading order, after a long left-to-right
    /// run: every piece meets the line so far end to end and is joined to
    /// it. Each join used to rebuild the line's text from every character
    /// joined so far, measure its extent over all of them and look for a
    /// right-to-left character from its start — past the whole left-to-right
    /// run — so the page cost the square of its pieces, on every PDF's
    /// default extraction.
    ///
    /// Held by count, not by a clock: [`look`] counts every character's
    /// extent, `Bidi_Class` and text looked at, under `cfg(test)`, and a page
    /// of `C` characters is held to `8 C`, 49 152 here, where a join that
    /// looks at the line so far took 12 595 201 (its text rebuilt from every
    /// character at every join, uncounted then, besides). And the line is
    /// whole: one line, every character in it once, read in logical order.
    #[test]
    fn a_line_rejoined_from_many_pieces_costs_its_characters() {
        const RUN: usize = 2048;
        const PIECES: usize = 2048;
        let start = -5.0 * RUN as f64;
        let mut lines = vec![line(
            (0..RUN)
                .map(|i| ch("a", start + 5.0 * i as f64, 5.0))
                .collect(),
            false,
        )];
        // Piece `k` spans `[10k, 10k + 10]`: alef drawn first on the right,
        // the pen moving left to bet. The next piece starts where it ends.
        lines.extend((0..PIECES).map(|k| {
            let x = 10.0 * k as f64;
            line(vec![ch(ALEF, x + 5.0, 5.0), ch(BET, x, 5.0)], true)
        }));
        let characters = RUN + 2 * PIECES;
        let mut page = TextPage::default();
        page.blocks_mut().push(tinker_pdf_content::TextBlock {
            lines,
            quad: ch("a", start, 5.0 * characters as f64).quad,
            align: None,
        });

        LOOKS.with(|looks| looks.set(0));
        into_logical_order(&mut page, None);
        let looks = LOOKS.with(core::cell::Cell::get);

        let bound = 8 * characters;
        assert!(
            looks <= bound,
            "{looks} characters looked at to rejoin and read a page of {characters}; \
             a join that costs its piece looks at no more than {bound}"
        );
        let lines = &page.blocks()[0].lines;
        assert_eq!(lines.len(), 1, "every piece is the one line");
        assert_eq!(lines[0].chars.len(), characters, "no character lost");
        let word = format!("{ALEF}{BET}").repeat(PIECES);
        assert_eq!(lines[0].text, format!("{word}{}", "a".repeat(RUN)));
        assert_eq!(
            lines[0].text,
            lines[0]
                .chars
                .iter()
                .map(|c| c.text.as_str())
                .collect::<String>(),
            "the text is its characters'"
        );
    }

    /// The join without [`Reach`]: everything about the chain so far, and
    /// about the group so far, read again from its characters at every
    /// piece; a chain that holds a right-to-left character joined whole where
    /// its groups are one or the bracket tie-break turns it, and group by
    /// group otherwise. Quadratic, and kept only to say what the kept reach
    /// must answer.
    fn rejoin_by_rereading(lines: &mut Vec<TextLine>) -> usize {
        fn continues(previous: &TextLine, next: &TextLine) -> bool {
            if previous.wmode == WritingMode::Vertical || next.wmode == WritingMode::Vertical {
                return false;
            }
            let (Some(first), Some(other)) = (previous.chars.first(), next.chars.first()) else {
                return false;
            };
            let axis = baseline(&previous.chars);
            let theirs = baseline(&next.chars);
            if axis.0 * theirs.0 + axis.1 * theirs.1 < 0.999 {
                return false;
            }
            let slack = previous.size.max(next.size).max(1.0) * 0.5;
            let normal = (-axis.1, axis.0);
            let across = (other.origin.0 - first.origin.0) * normal.0
                + (other.origin.1 - first.origin.1) * normal.1;
            if !across.is_finite() || across.abs() > slack {
                return false;
            }
            let (lo1, hi1) = span(&previous.chars, axis);
            let (lo2, hi2) = span(&next.chars, axis);
            let gap = (lo2 - hi1).max(lo1 - hi2).max(0.0);
            let overlap = (hi1.min(hi2) - lo1.max(lo2)).max(0.0);
            let shorter = (hi1 - lo1).min(hi2 - lo2);
            gap.is_finite() && gap <= slack && overlap <= shorter * 0.5
        }
        fn grown(whole: &mut TextLine, line: &TextLine) {
            whole.chars.extend(line.chars.iter().cloned());
            whole.text = whole.chars.iter().map(|c| c.text.as_str()).collect();
            whole.size = whole.size.max(line.size);
            whole.quad = enclose(whole.quad, line.quad);
        }
        // Each chain as its pieces, as the one line they make, and as its
        // groups, each the one line its pieces make and how many they are.
        type Groups = Vec<(TextLine, usize)>;
        let mut chains: Vec<(Vec<TextLine>, TextLine, Groups)> = Vec::new();
        for line in std::mem::take(lines) {
            match chains.last_mut() {
                Some((pieces, whole, groups)) if continues(whole, &line) => {
                    grown(whole, &line);
                    match groups.last_mut() {
                        Some((group, count))
                            if (holds_rtl(&group.chars, &[]) || holds_rtl(&line.chars, &[]))
                                && continues(group, &line) =>
                        {
                            grown(group, &line);
                            *count += 1;
                        }
                        _ => groups.push((line.clone(), 1)),
                    }
                    pieces.push(line);
                }
                _ => chains.push((vec![line.clone()], line.clone(), vec![(line, 1)])),
            }
        }
        let mut joined = 0usize;
        for (pieces, whole, groups) in chains {
            if pieces.len() < 2 || !pieces.iter().any(|piece| holds_rtl(&piece.chars, &[])) {
                lines.extend(pieces);
            } else if groups.len() < 2 || turned_whole(&pieces).is_some() {
                joined += pieces.len() - 1;
                lines.push(whole);
            } else {
                for (group, count) in groups {
                    joined += count - 1;
                    lines.push(group);
                }
            }
        }
        joined
    }

    /// **The kept reach answers what reading the line again answered**, to
    /// the bit, on 2 000 made-up blocks of pieces that meet, miss, overlap,
    /// sit a hair or a line apart, run along baselines a degree, two and
    /// thirty off the page's, and start with characters whose quads have no
    /// baseline at all — so that a line's axis is first the page's and then
    /// its first real piece's, and a piece a degree off is measured along
    /// whichever the line has. The lines are compared by their `Debug`
    /// form, every coordinate in it exact.
    #[test]
    fn the_kept_reach_joins_exactly_what_rereading_the_line_joined() {
        // (cos, sin) of 0, 1, 2 and 30 degrees: within the join's 0.999 of
        // each other but for the last.
        const AXES: [(f64, f64); 4] = [
            (1.0, 0.0),
            (0.999_847_695_156_391_3, 0.017_452_406_437_283_51),
            (0.999_390_827_019_095_8, 0.034_899_496_702_500_97),
            (0.866_025_403_784_438_6, 0.5),
        ];
        const TEXTS: [&str; 5] = ["a", ALEF, BET, QAMATS, " "];
        let mut state = 0x2545_f491_4f6c_dd1du64;
        let mut next = |below: u64| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) % below
        };
        let mut joins = 0usize;
        for _ in 0..2000 {
            let mut lines = Vec::new();
            let mut along = 0.0f64;
            for _ in 0..1 + next(10) {
                let (ux, uy) = AXES[next(4) as usize];
                let rise = [0.0, 0.3, 20.0][next(3) as usize];
                // Where this piece starts against where the last one ended:
                // overlapping, touching, a hair apart, or an em.
                along += [-4.0, -1.0, 0.0, 0.5, 2.0, 12.0][next(6) as usize];
                let mut chars = Vec::new();
                for _ in 0..1 + next(4) {
                    let width = [0.0, 5.0, 5.0, 3.0][next(4) as usize];
                    let at =
                        |s: f64, up: f64| (s * ux - (rise + up) * uy, s * uy + (rise + up) * ux);
                    chars.push(TextChar {
                        flags: Default::default(),
                        inserted: false,
                        show: None,
                        text: TEXTS[next(5) as usize].to_string(),
                        quad: Quad {
                            ll: at(along, -2.0),
                            lr: at(along + width, -2.0),
                            ul: at(along, 8.0),
                            ur: at(along + width, 8.0),
                        },
                        size: [10.0, 12.0][next(2) as usize],
                        origin: at(along, 0.0),
                        mcid: None,
                        stream: 0,
                        font: None,
                        stated: None,
                        artifact: false,
                        glyph: None,
                        lang: None,
                    });
                    along += width;
                }
                let mut piece = line(chars, false);
                piece.size = piece.chars.iter().map(|c| c.size).fold(0.0, f64::max);
                piece.quad = piece
                    .chars
                    .iter()
                    .fold(piece.quad, |q, c| enclose(q, c.quad));
                lines.push(piece);
            }
            let mut kept = lines.clone();
            let mut reread = lines;
            let joined = rejoin_split_lines(&mut kept, &[], &[]).0;
            assert_eq!(joined, rejoin_by_rereading(&mut reread));
            assert_eq!(format!("{kept:?}"), format!("{reread:?}"));
            joins += joined;
        }
        assert!(
            joins > 1000,
            "only {joins} joins: the blocks test too little"
        );
    }

    /// **The chain, not the pair, holds a bracket the line pairs.**
    /// `(ab) אב`-shaped, as an EPUB draws a right-to-left line that opens
    /// with a bracketed Latin run: the `(` at the right end drawn first, then
    /// the Latin, then the Hebrew and the `)` at the left — three pieces,
    /// each meeting the next. The first two hold nothing right to left, and a
    /// join that asks that of each pair leaves the `(` a line of its own.
    /// Read whole, the pair faces outward and the bracket tie-break turns the
    /// line: all three are one line, read in logical order.
    #[test]
    fn a_chain_the_bracket_tie_break_turns_is_joined_whole() {
        let mut page = TextPage::default();
        page.blocks_mut().push(tinker_pdf_content::TextBlock {
            lines: vec![
                line(vec![ch("(", 25.0, 5.0)], false),
                line(vec![ch("a", 15.0, 5.0), ch("b", 20.0, 5.0)], false),
                line(
                    vec![ch(BET, 0.0, 5.0), ch(ALEF, 5.0, 5.0), ch(")", 10.0, 5.0)],
                    true,
                ),
            ],
            quad: ch("a", 0.0, 30.0).quad,
            align: None,
        });
        into_logical_order(&mut page, None);
        let lines = &page.blocks()[0].lines;
        assert_eq!(lines.len(), 1, "the three pieces are one line");
        assert_eq!(lines[0].text, format!("(ab){ALEF}{BET}"));
        assert!(lines[0].rtl, "and it reads right to left");
    }

    /// **A chain whose groups each read right is joined group by group.** A
    /// right-to-left line that opens with the end of a bracketed Latin run,
    /// its `(` on the line before, `de). אב.`-shaped: the Latin at the right
    /// end, then the `)` left of it, then the Hebrew and its stops — three
    /// pieces, each meeting the next, and two groups, `de` and `). אב.`.
    /// Read whole, its strong characters' ends disagree and its Latin letters
    /// are as many as its Hebrew ones, so it is read left to right and the
    /// `)` lands after the Hebrew; no bracket faces outward for the tie-break
    /// to turn it. Each group is read on its own.
    #[test]
    fn a_chain_the_bracket_tie_break_does_not_turn_is_joined_group_by_group() {
        let pieces = vec![
            line(vec![ch("d", 30.0, 5.0), ch("e", 35.0, 5.0)], false),
            line(vec![ch(")", 25.0, 5.0)], false),
            line(
                vec![
                    ch(".", 0.0, 5.0),
                    ch(BET, 5.0, 5.0),
                    ch(ALEF, 10.0, 5.0),
                    ch(" ", 15.0, 5.0),
                    ch(".", 20.0, 5.0),
                ],
                true,
            ),
        ];
        let whole = join(pieces.clone());
        let mut read_whole = whole.clone();
        logical_line(&mut read_whole, None, Stated::default(), None);
        assert!(
            !read_whole.text.starts_with(')'),
            "read whole, the `)` does not open the line: {:?}",
            read_whole.text
        );
        let mut page = TextPage::default();
        page.blocks_mut().push(tinker_pdf_content::TextBlock {
            lines: pieces,
            quad: whole.quad,
            align: None,
        });
        into_logical_order(&mut page, None);
        let lines = &page.blocks()[0].lines;
        let texts: Vec<&str> = lines.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(texts, ["de".to_string(), format!("). {ALEF}{BET}.")]);
        assert!(lines[1].rtl, "the Hebrew group reads right to left");
    }

    /// And a chain with no right-to-left character anywhere is left exactly
    /// as collected, however many pieces it has.
    #[test]
    fn a_chain_with_no_right_to_left_character_is_left_as_collected() {
        let mut lines = vec![
            line(vec![ch("(", 25.0, 5.0)], false),
            line(vec![ch("a", 15.0, 5.0), ch("b", 20.0, 5.0)], false),
            line(vec![ch("c", 5.0, 5.0), ch(")", 10.0, 5.0)], false),
        ];
        let collected = format!("{lines:?}");
        assert_eq!(rejoin_split_lines(&mut lines, &[], &[]).0, 0);
        assert_eq!(format!("{lines:?}"), collected);
    }

    #[test]
    fn left_to_right_lines_are_never_joined() {
        // The same shape as the split word, with no right-to-left character:
        // the device's lines stand exactly as it collected them.
        let mut lines = vec![
            line(vec![ch("a", 0.0, 5.0)], false),
            line(vec![ch("c", 10.0, 5.0)], false),
            line(vec![ch("b", 5.0, 5.0)], false),
        ];
        assert_eq!(rejoin_split_lines(&mut lines, &[], &[]).0, 0);
        assert_eq!(lines.len(), 3);
    }

    /// **A line of units read before is read as it was, and no other line
    /// is** (round 6, lane F:search): [`Readings`] hands back what
    /// [`drawn_reading`] found for the same units, and searches every other
    /// line, among them the same units in another order and the same text
    /// parted into other units.
    #[test]
    fn a_line_of_units_read_before_is_read_as_it_was_and_no_other_is() {
        let lines: [&[&str]; 4] = [
            &[ALEF, BET, " ", "1", "2", "."],
            &["1", "2", " ", ALEF, BET, "."],
            &["\u{5D0}\u{5D1}", " ", "12", "."],
            &[GIMEL, QAMATS, BET, " ", "(", "1", ")"],
        ];
        let mut known = Readings::default();
        SEARCHES.with(|searches| searches.set(0));
        for visual in lines.iter().chain(lines.iter()) {
            assert_eq!(
                known.reading(visual, None),
                drawn_reading(visual),
                "{visual:?}"
            );
        }
        assert_eq!(
            SEARCHES.with(core::cell::Cell::get),
            lines.len(),
            "each line of units searched once"
        );
    }

    /// **A line read in a direction its page declares is kept apart from
    /// the same units read off the line** (ruling 14, *What a page says*):
    /// [`Readings`] hands back, for each direction asked, what [`search`]
    /// found in it, so a line a page declares and the same line on a page
    /// that declares nothing are each read their own way, and each searched
    /// once.
    #[test]
    fn a_line_read_in_a_declared_direction_is_kept_apart() {
        // `— אב` as a right-to-left paragraph draws it, `בא —`, which read
        // off the line keeps its dash last.
        let visual: &[&str] = &[BET, ALEF, " ", "\u{2014}"];
        let declared = logical_order(visual, BaseDirection::RightToLeft);
        assert_ne!(drawn_reading(visual).order, declared);
        let mut known = Readings::default();
        SEARCHES.with(|searches| searches.set(0));
        for _ in 0..2 {
            assert_eq!(known.reading(visual, None), drawn_reading(visual));
            let reading = known.reading(visual, Some(BaseDirection::RightToLeft));
            assert_eq!(reading.direction, BaseDirection::RightToLeft);
            assert_eq!(reading.order, declared);
        }
        assert_eq!(
            SEARCHES.with(core::cell::Cell::get),
            2,
            "each direction searched once"
        );
    }

    /// And a page put in logical order knowing the readings of lines read
    /// before, on another page and on itself, reads as one put in order
    /// afresh, line for line.
    #[test]
    fn a_page_read_knowing_lines_read_before_reads_as_one_read_afresh() {
        let word = |x: f64| {
            line(
                vec![
                    ch(GIMEL, x, 5.0),
                    ch(BET, x + 5.0, 5.0),
                    ch(ALEF, x + 10.0, 5.0),
                ],
                true,
            )
        };
        let page = |lines: Vec<TextLine>| {
            let mut page = TextPage::default();
            for (at, line) in lines.into_iter().enumerate() {
                let quad = line.quad;
                let mut line = line;
                let shift = |(x, y): (f64, f64)| (x, y - 20.0 * at as f64);
                for c in &mut line.chars {
                    c.origin = shift(c.origin);
                    c.quad = Quad {
                        ll: shift(c.quad.ll),
                        lr: shift(c.quad.lr),
                        ul: shift(c.quad.ul),
                        ur: shift(c.quad.ur),
                    };
                }
                page.blocks_mut().push(tinker_pdf_content::TextBlock {
                    lines: vec![line],
                    quad,
                    align: None,
                });
            }
            page
        };
        let numbers = || {
            line(
                vec![
                    ch("1", 0.0, 5.0),
                    ch("2", 5.0, 5.0),
                    ch(" ", 10.0, 5.0),
                    ch(BET, 15.0, 5.0),
                    ch(ALEF, 20.0, 5.0),
                ],
                true,
            )
        };
        let marked = || {
            line(
                vec![
                    ch(GIMEL, 0.0, 5.0),
                    ch(QAMATS, 1.0, 0.0),
                    ch(BET, 5.0, 5.0),
                    ch(ALEF, 10.0, 5.0),
                ],
                true,
            )
        };
        let pages = [
            page(vec![word(0.0), numbers(), marked()]),
            page(vec![marked(), word(100.0), numbers(), word(0.0)]),
        ];
        let mut known = Readings::default();
        for page in &pages {
            let mut afresh = page.clone();
            let mut knowing = page.clone();
            assert_eq!(
                into_logical_order_knowing(&mut knowing, &mut known, None),
                into_logical_order(&mut afresh, None)
            );
            assert_eq!(
                format!("{:?}", knowing.blocks()),
                format!("{:?}", afresh.blocks())
            );
        }
    }

    /// **A span's text never stands on an inserted space** (FT-17.7): the
    /// text `a b` of a span over the glyphs `a` and `b` and a space inserted
    /// between them stands its `a` and its `b` on their glyphs, and its
    /// space, which no glyph draws, on the span's box, as a character the
    /// page states and not one inserted.
    #[test]
    fn a_span_s_text_never_stands_on_an_inserted_space() {
        let a = ch("a", 0.0, 5.0);
        let mut space = ch(" ", 5.0, 2.0);
        space.inserted = true;
        let b = ch("b", 7.0, 5.0);
        let chars = stated_chars("a b", &[&a, &space, &b], Some(0));
        let texts: Vec<&str> = chars.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(texts, ["a", " ", "b"]);
        assert!(
            chars.iter().all(|c| !c.inserted),
            "the page states them all"
        );
        let boxes: Vec<_> = chars.iter().map(|c| c.quad.bounds()).collect();
        assert_eq!(
            boxes,
            [
                (0.0, -2.0, 5.0, 8.0),
                (0.0, -2.0, 12.0, 8.0),
                (7.0, -2.0, 12.0, 8.0)
            ]
        );
        assert!(chars.iter().all(|c| c.stated == Some(0)));
    }

    /// **A space put in between two words is left out where a span's text brings one**
    /// (FT-17.7), whichever way the line reads: beside a text that ends or begins in
    /// white space there is one, beside a span that says nothing there is one between its
    /// neighbours and none at the line's end, and beside any other text it stays.
    #[test]
    fn a_space_put_in_is_left_out_beside_a_stated_one() {
        let put_in = |x: f64| TextChar {
            inserted: true,
            ..ch(" ", x, 5.0)
        };
        let of = |text: &str, x: f64| TextChar {
            stated: Some(0),
            ..ch(text, x, 5.0)
        };
        let read = |chars: Vec<TextChar>, text: &str, in_order: bool| {
            let rtl = chars.iter().any(|c| c.text == ALEF);
            let line = line(chars, rtl);
            let mut page = TextPage::default();
            page.stated = vec![text.to_owned()];
            page.blocks_mut().push(TextBlock {
                quad: line.quad,
                lines: vec![line],
                align: None,
            });
            if in_order {
                into_logical_order(&mut page, None);
            } else {
                state_in_content_order(&mut page);
            }
            page.lines()
                .iter()
                .map(|line| line.text.clone())
                .collect::<Vec<_>>()
        };
        let last = || vec![ch("a", 0.0, 5.0), put_in(5.0), of("b", 10.0)];
        let first = || vec![of("b", 0.0), put_in(5.0), ch("a", 10.0, 5.0)];
        let within = || {
            let mut chars = last();
            chars.extend([put_in(15.0), ch("c", 20.0, 5.0)]);
            chars
        };
        for in_order in [false, true] {
            for (chars, text, expected) in [
                (last(), "x", "a x"),
                (last(), " x", "a x"),
                (last(), "", "a"),
                (first(), "x", "x a"),
                (first(), "x ", "x a"),
                (first(), "x\u{A0}", "x\u{A0}a"),
                (first(), "", "a"),
                (within(), " x ", "a x c"),
                (within(), "", "a c"),
            ] {
                assert_eq!(
                    read(chars, text, in_order),
                    [expected],
                    "{text:?}, {in_order}"
                );
            }
        }
        // Drawn from the left, `ALEF` and the span on its right: the span is read first.
        let hebrew = || vec![ch(ALEF, 0.0, 5.0), put_in(5.0), of(BET, 10.0)];
        for text in ["\u{5D2}\u{5D3} ", "\u{5D2}\u{5D3}"] {
            let expected = format!("\u{5D2}\u{5D3} {ALEF}");
            assert_eq!(read(hebrew(), text, true), [expected], "{text:?}");
        }
        let hebrew = || vec![of(BET, 0.0), put_in(5.0), ch(ALEF, 10.0, 5.0)];
        for text in [" \u{5D2}\u{5D3}", "\u{5D2}\u{5D3}"] {
            let expected = format!("{ALEF} \u{5D2}\u{5D3}");
            assert_eq!(read(hebrew(), text, true), [expected], "{text:?}");
        }

        // A span on two lines is read on the first: what it leaves of the second begins
        // with what is drawn there.
        let mut page = TextPage::default();
        page.stated = vec!["one two".to_owned()];
        let under = vec![of("t", 0.0), put_in(5.0), ch("z", 10.0, 5.0)];
        page.blocks_mut().push(TextBlock {
            quad: under[0].quad,
            lines: vec![line(vec![of("o", 0.0)], false), line(under, false)],
            align: None,
        });
        into_logical_order(&mut page, None);
        assert_eq!(page.plain_text(), "one two\nz\n");
    }

    /// **An outer span's text stands on the glyphs its inner spans state**
    /// (`Stated::inside`): three glyphs that each read `a`, the second
    /// inside a span stating `b`, inside one stating `aba` — a cluster a
    /// writer states because its glyph is the one another letter's text
    /// claimed, and a line stated round it — put each letter on the glyph
    /// that draws it, where by the glyphs' own texts alone the second `a`
    /// would take the second glyph and the `b` the third. So too two spans
    /// deep: `xacb` round `ac` round `c`.
    #[test]
    fn an_outer_spans_text_stands_on_the_glyphs_its_inner_spans_state() {
        let glyph = |text: &str, place: u32| {
            let mut c = ch(text, 5.0 * f64::from(place), 5.0);
            c.glyph = Some(place);
            c.stated = Some(0);
            c
        };
        let starts = |chars: &[TextChar]| -> Vec<(String, f64)> {
            chars
                .iter()
                .map(|c| (c.text.clone(), c.quad.bounds().0))
                .collect()
        };
        let one = [glyph("a", 0), glyph("a", 1), glyph("a", 2)];
        let texts = ["aba".to_owned(), "b".to_owned()];
        let nested = BTreeMap::from([(1, vec![1])]);
        let stated = Stated {
            texts: &texts,
            rtl: &[],
            nested: Some(&nested),
            elsewhere: None,
            as_drawn: false,
        };
        let refs: Vec<&TextChar> = one.iter().collect();
        assert_eq!(
            starts(&stated.chars(0, &refs)),
            [("a".into(), 0.0), ("b".into(), 5.0), ("a".into(), 10.0)]
        );
        assert_eq!(
            starts(&stated_chars("aba", &refs, Some(0))),
            [("a".into(), 0.0), ("b".into(), 10.0), ("a".into(), 5.0)],
            "the glyphs' own texts alone put the b on the third glyph"
        );

        let two = [glyph("x", 0), glyph("a", 1), glyph("b", 2), glyph("b", 3)];
        let texts = ["xacb".to_owned(), "ac".to_owned(), "c".to_owned()];
        let nested = BTreeMap::from([(1, vec![1]), (2, vec![1, 2])]);
        let stated = Stated {
            texts: &texts,
            rtl: &[],
            nested: Some(&nested),
            elsewhere: None,
            as_drawn: false,
        };
        let refs: Vec<&TextChar> = two.iter().collect();
        let chars = stated.chars(0, &refs);
        assert_eq!(
            starts(&chars),
            [
                ("x".into(), 0.0),
                ("a".into(), 5.0),
                ("c".into(), 10.0),
                ("b".into(), 15.0)
            ]
        );
        assert!(
            chars.iter().all(|c| c.stated == Some(0)),
            "the outer span's"
        );
    }

    /// A line of `text` read `rtl` or not, its characters five wide from
    /// `x` on the baseline `y`, ten tall.
    fn placed(text: &str, x: f64, y: f64, rtl: bool) -> TextLine {
        let chars: Vec<TextChar> = text
            .chars()
            .enumerate()
            .map(|(at, c)| {
                let x = x + 5.0 * at as f64;
                TextChar {
                    quad: Quad {
                        ll: (x, y - 2.0),
                        lr: (x + 5.0, y - 2.0),
                        ul: (x, y + 8.0),
                        ur: (x + 5.0, y + 8.0),
                    },
                    origin: (x, y),
                    ..ch(&c.to_string(), x, 5.0)
                }
            })
            .collect();
        let (x1, y1) = (x + 5.0 * chars.len() as f64, y + 8.0);
        TextLine {
            quad: Quad {
                ll: (x, y - 2.0),
                lr: (x1, y - 2.0),
                ul: (x, y1),
                ur: (x1, y1),
            },
            ..line(chars, rtl)
        }
    }

    /// **A region's value is its rows** (`Template`): the lines on one
    /// baseline are one row, put in order along it — left to right, or from
    /// the right for a row that reads right to left — each piece's white
    /// space at its ends left out and the pieces joined by a space; the rows
    /// joined by line feeds, one of nothing but white space left out.
    #[test]
    fn a_regions_value_is_its_rows_each_piece_trimmed() {
        let page = TextPage::new(
            vec![TextBlock {
                quad: placed("x", 0.0, 100.0, false).quad,
                lines: vec![
                    placed("EUR ", 60.0, 100.0, false),
                    placed("  Total", 0.0, 101.0, false),
                    placed("   ", 0.0, 88.0, false),
                    placed("next row", 0.0, 76.0, false),
                    placed(GIMEL, 0.0, 64.0, true),
                    placed(&format!("{ALEF}{BET}"), 50.0, 64.0, true),
                ],
                align: None,
            }],
            BTreeMap::new(),
            Vec::new(),
            Vec::new(),
        );
        assert_eq!(rows(&page).len(), 4, "the blank line is a row");
        assert_eq!(
            text_of(&rows(&page)),
            format!("Total EUR\nnext row\n{ALEF}{BET} {GIMEL}")
        );
    }

    /// **A row splits into one value a column** (`Template::columns`): each
    /// word goes whole to the column holding its centre, a guide's own
    /// place reading as the column right of it, and a word a guide passes
    /// through is reported with the guide and kept whole; a gap wider than
    /// a word space parts two words with no white space between them, and
    /// the pieces of one column from two lines of the row are joined by a
    /// space.
    #[test]
    fn a_row_splits_into_one_value_a_column_and_reports_a_word_a_guide_crosses() {
        // `05-01` from 0 to 25, `Coffee` 15 points on from 40, `12.50` from
        // 100: one line with no space drawn, and `EUR` a line of its own.
        let mut one = placed("05-01", 0.0, 100.0, false);
        let mut rest = placed("Coffee", 40.0, 100.0, false).chars;
        rest.extend(placed("12.50", 100.0, 100.0, false).chars);
        one.chars.extend(rest);
        let eur = placed("EUR", 130.0, 100.0, false);
        let row = [&one, &eur];
        let (values, straddles) = split_row(&row, &[30.0, 95.0]);
        assert_eq!(values, ["05-01", "Coffee", "12.50 EUR"]);
        assert!(straddles.is_empty(), "{straddles:?}");

        // A guide at 110 passes through `12.50` (100 to 125), whose centre
        // is right of it: kept whole there, and said; one at 25, the end of
        // `05-01`'s box, passes through nothing.
        let (values, straddles) = split_row(&row, &[25.0, 110.0]);
        assert_eq!(values, ["05-01", "Coffee", "12.50 EUR"]);
        assert_eq!(straddles, [(110.0, "12.50".to_string())]);

        // A centre on a guide reads in the column right of it.
        let lone = placed("ab", 0.0, 100.0, false);
        let (values, _) = split_row(&[&lone], &[5.0]);
        assert_eq!(values, ["", "ab"]);

        // White space parts words, and stands where its own centre does.
        let spaced = placed("ab cd", 0.0, 100.0, false);
        let words: Vec<String> = words_along(&spaced.chars)
            .iter()
            .map(|word| word.iter().map(|c| c.text.as_str()).collect())
            .collect();
        assert_eq!(words, ["ab", " ", "cd"]);
        let (values, straddles) = split_row(&[&spaced], &[12.0]);
        assert_eq!(values, ["ab", "cd"]);
        assert!(straddles.is_empty());
    }

    /// **A region placed against a label** (`Template::anchored`) is
    /// measured from the lower-left corner of the label's box, its corners
    /// still each axis's smaller first.
    #[test]
    fn a_region_placed_against_a_label_is_measured_from_its_lower_left_corner() {
        let label = Quad {
            ll: (100.0, 48.0),
            lr: (140.0, 48.0),
            ul: (100.0, 58.0),
            ur: (140.0, 58.0),
        };
        assert_eq!(
            placed_against(TextRect::new(55.0, -1.0, 158.0, 11.0), &label),
            TextRect::new(155.0, 47.0, 258.0, 59.0)
        );
        assert_eq!(
            placed_against(TextRect::new(-5.0, -4.0, 200.0, -32.0), &label),
            TextRect::new(95.0, 16.0, 300.0, 44.0)
        );
    }
}
