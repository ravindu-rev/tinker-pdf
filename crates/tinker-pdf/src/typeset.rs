//! Text set on a page: shaped, measured, and drawn in fonts the document
//! embeds or, for CJK text, names.
//!
//! Feature documentation: `docs/features/creation.md`, *Shaped text*.
//!
//! `DocumentBuilder` draws strings of codes and glyphs a caller positioned,
//! and [`crate::shaping`] turns one shaped run into those. This is the call a
//! caller with a string, a font file and a place on a page makes: a
//! [`TextStyle`] names the fonts and the size, [`TextStyle::line`] shapes a
//! line in them and measures it, and [`Line::draw`] draws it on a page being
//! built — [`SetText::set_text`] the three at once. What a caller drawing a
//! header, a label, a contents entry or a field's value needs beyond the
//! string is the line's width before it is drawn, so a line is a value of its
//! own. A text of several lines is laid in a box the same way: measured by
//! [`TextStyle::fill`], and drawn by [`TextBox::draw`], or the two in
//! [`SetText::set_text_box`].
//!
//! A title is measured, and then drawn against the right margin. Its font is
//! one that the document names and leaves to its reader:
//!
//! ```
//! use tinker_pdf::typeset::{Line, TextFont, TextStyle};
//! use tinker_pdf::{CharacterCollection, CjkFont, Document, DocumentBuilder};
//!
//! # let japanese = CharacterCollection {
//! #     registry: "Adobe".to_owned(),
//! #     ordering: "Japan1".to_owned(),
//! #     supplement: Some(6),
//! # };
//! let font = TextFont::cjk(CjkFont::new("Ryumin-Light", &japanese)?);
//! let title: Line = TextStyle::new(&font, 24.0).line("請求書");
//! // Three letters, each an em wide.
//! assert_eq!(title.width(), 72.0);
//!
//! let mut builder = DocumentBuilder::new();
//! let mut page = builder.begin_page(200.0, 100.0);
//! let (x, y) = (200.0 - 20.0 - title.width(), 100.0 - 20.0 - title.ascent());
//! assert!(title.draw(&mut builder, &mut page, [1.0, 0.0, 0.0, 1.0, x, y]));
//! builder.push_page(page);
//! let document = Document::open(builder.finish())?;
//! let read = document.page(0).ok_or("a page")?.text().plain_text();
//! assert_eq!(read.trim_end(), title.text());
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! A number that is the same on every page is written once, and each page has
//! what was written:
//!
//! ```
//! # use tinker_pdf::typeset::TextFont;
//! # let japanese = tinker_pdf::CharacterCollection {
//! #     registry: "Adobe".to_owned(),
//! #     ordering: "Japan1".to_owned(),
//! #     supplement: Some(6),
//! # };
//! # let font = TextFont::cjk(tinker_pdf::CjkFont::new("Ryumin-Light", &japanese)?);
//! use tinker_pdf::typeset::TextStyle;
//! use tinker_pdf::{Document, DocumentBuilder};
//!
//! let mut builder = DocumentBuilder::new();
//! let number = TextStyle::new(&font, 9.0).line("No. 1047");
//! let mut content = Vec::new();
//! assert!(number.write(&mut builder, &mut content, [1.0, 0.0, 0.0, 1.0, 20.0, 12.0]));
//! for _ in 0..2 {
//!     builder.add_page(200.0, 100.0, |page| page.raw(&content));
//! }
//! let document = Document::open(builder.finish())?;
//! let texts: Vec<String> = document.pages().iter().map(|page| page.text().plain_text()).collect();
//! assert_eq!(texts, ["No. 1047\n", "No. 1047\n"]);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! A text in two columns of three lines, the second going on where the first
//! ends:
//!
//! ```
//! # use tinker_pdf::typeset::TextFont;
//! # let japanese = tinker_pdf::CharacterCollection {
//! #     registry: "Adobe".to_owned(),
//! #     ordering: "Japan1".to_owned(),
//! #     supplement: Some(6),
//! # };
//! # let font = TextFont::cjk(tinker_pdf::CjkFont::new("Ryumin-Light", &japanese)?);
//! use tinker_pdf::typeset::TextStyle;
//! use tinker_pdf::{Alignment, DocumentBuilder};
//!
//! let text = "三月九日までにお支払いください。\nありがとうございます。";
//! let style = TextStyle::new(&font, 10.0).with_leading(15.0);
//! let first = style.fill(text, 60.0, 45.0, Alignment::Justify);
//! let rest = first.overflow().ok_or("more than one column has")?;
//! let second = style.fill_from(text, rest, 60.0, 45.0, Alignment::Justify);
//! assert_eq!((first.lines().len(), second.lines().len()), (3, 2));
//! assert_eq!(second.lines()[0].line().text(), "ありがとうご");
//!
//! let (mut builder, mut content) = (DocumentBuilder::new(), Vec::new());
//! for (column, x) in [(&first, 20.0), (&second, 100.0)] {
//!     assert!(column.write(&mut builder, &mut content, [1.0, 0.0, 0.0, 1.0, x, 80.0]));
//! }
//! builder.add_page(180.0, 100.0, |page| page.raw(&content));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # What is embedded
//!
//! Nothing is registered by hand. What a line draws in one font is drawn in a
//! simple font over it, one byte a glyph, where every glyph has a name a
//! reader finds it by, as Latin, Greek and Cyrillic text's have
//! (`DocumentBuilder::simple_text_font`), and otherwise in a composite one
//! under `/Identity-H` (`DocumentBuilder::text_font`). Either is registered
//! the first time a line draws in it, and every line after that, on any page,
//! draws in the same one; the two embed one program between them, so a
//! document embeds a font once and cuts it down to the glyphs its lines draw.
//!
//! A font may also be one the document names and does not embed, by the
//! character collection its glyphs are numbered in ([`CjkFont`],
//! [`TextFont::cjk`]): its text is set a character to a glyph, each as far on
//! as the collection says, since there is no program to shape a run by.
//!
//! # A line in several fonts
//!
//! A [`TextStyle`] holds its fonts in order, and each grapheme cluster (UAX
//! #29) is set in the first that has it, so a letter and its marks are never
//! drawn in two. A cluster none of them has is set in the first, which draws
//! its `.notdef` glyph, and the line names the characters it could not set
//! ([`Line::missing`], ruling 10). The line is cut into runs of one script,
//! one embedding level and one font, and they are laid in the order UAX #9's
//! rule L2 gives them. A run cut where the font changes, or a line ends,
//! inside a word is shaped with its letters joined as the word's are
//! ([`Shaper::shape_part`]).
//!
//! # Each line is read back
//!
//! A page says where its glyphs are and what each stands for, not the order a
//! line of them is read in nor the direction of its paragraph, so a line
//! drawn as it should be may still read otherwise than it was typed: `Page
//! 5.` in a right-to-left paragraph is drawn `.Page 5`, and nothing on the
//! page says so. Each line is therefore read back as it is written — its own
//! operators run through the reader's interpreter and put in logical order as
//! `Page::text` puts them (ruling 14), each code's text and width the
//! finished document's — and one that does not read as typed is drawn inside
//! a span stating its text (14.9.4), which is what a reader reads in place of
//! its glyphs.

use core::fmt;
use core::ops::Range;
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::Arc;

use tinker_pdf_content::{interpret, FontSource, Matrix, TextDevice};
use tinker_pdf_cos::build::{CjkFont, DocumentBuilder, Glyph, PageBuilder};
use tinker_pdf_font::container::{face_program, FaceRefusal, MAX_UNPACKED_FACE};
use tinker_pdf_font::{Cff, Sfnt, Type1};
pub use tinker_pdf_shape::bidi::BaseDirection;
use tinker_pdf_shape::bidi::{mirror, reorder, Level, Paragraph};
use tinker_pdf_shape::shape::{itemize, Plans, Run};
use tinker_pdf_shape::unicode::{bidi_class, canonical_composite, default_ignorable, BidiClass};
use tinker_pdf_shape::Shaper;
use tinker_pdf_unicode::grapheme;

use crate::shaping::{self, Placed, Setting};
use crate::{Alignment, FontInstance};

mod text_box;
pub use text_box::{BoxLine, TextBox};

const TAG_GLYF: u32 = u32::from_be_bytes(*b"glyf");
const TAG_CFF: u32 = u32::from_be_bytes(*b"CFF ");
const TAG_CFF2: u32 = u32::from_be_bytes(*b"CFF2");
const TAG_FVAR: u32 = u32::from_be_bytes(*b"fvar");
const TAG_HHEA: u32 = u32::from_be_bytes(*b"hhea");

/// The ascent and descent of a face that states neither, in ems: the em box
/// text is read back with.
const PLAIN_ASCENT: f64 = 0.8;
const PLAIN_DESCENT: f64 = 0.2;

/// The em box an ideograph is drawn in, in ems: 9.7.4.3 puts its top 880
/// thousandths above the baseline.
const IDEOGRAPH_ASCENT: f64 = 0.88;
const IDEOGRAPH_DESCENT: f64 = 0.12;

/// The gap between two lines of ideographs, in ems: the least of the half em
/// to an em Japanese is set with (JLREQ, *Line gap*), the glyphs filling
/// their boxes.
const IDEOGRAPH_GAP: f64 = 0.5;

/// Where a word may be divided, and drawn as nothing where it is not.
const SOFT_HYPHEN: char = '\u{AD}';

/// A font text is set in: an OpenType face, read once, or a CJK font a
/// document names.
///
/// Cheap to clone, and its clones share what shaping a run in it resolves
/// ([`Plans`]), so one is made for a face and kept for every line set in it.
///
/// What a font file says of itself, and whether a text can be set in it:
///
/// ```
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
/// # let file = std::fs::read(path)?;
/// use tinker_pdf::typeset::TextFont;
///
/// // `file` is a font of one letter, an A.
/// let font = TextFont::new(file)?;
/// assert_eq!(font.name(), "TwoColours-Regular");
/// assert!(font.covers("A A") && !font.covers("A B"));
/// // How far two lines of it are apart where nothing else is asked for, in ems.
/// assert_eq!(font.ascent() + font.descent() + font.line_gap(), 1.0);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone)]
pub struct TextFont {
    face: Arc<Face>,
}

/// What a [`TextFont`] holds.
struct Face {
    source: Source,
    /// The `/BaseFont` it is embedded under, or named by.
    base_font: Vec<u8>,
    /// How far the face reaches above its baseline and below it, and the gap
    /// it asks for between two lines, in ems, none negative.
    ascent: f64,
    descent: f64,
    gap: f64,
}

/// What a [`Face`] draws its glyphs from.
enum Source {
    /// A program, embedded.
    Program(Program),
    /// The reader's own font of a character collection.
    Named(CjkFont),
}

/// A program a document embeds and a line is shaped against.
struct Program {
    /// An sfnt with `glyf` or `CFF ` outlines, a variable face's static
    /// instance.
    bytes: Arc<[u8]>,
    /// Where in its design space the instance was written
    /// ([`shaping::at_instance`]); empty for a face that does not vary.
    coordinates: Vec<i16>,
    /// The face's shaping plans, for every run set in it.
    plans: Plans,
}

/// A [`TextFont`] read for a call.
enum Reader<'a> {
    /// A program and its tables; none where they do not read, which
    /// [`TextFont::at`] lets no font be.
    Program(&'a Program, Option<Sfnt<'a>>),
    /// A font of a character collection.
    Named(&'a CjkFont),
}

impl fmt::Debug for TextFont {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut out = f.debug_struct("TextFont");
        out.field("name", &self.name());
        match &self.face.source {
            Source::Program(program) => out.field("bytes", &program.bytes.len()),
            Source::Named(font) => out.field("collection", &font.collection()),
        };
        out.finish_non_exhaustive()
    }
}

/// Why bytes are no font text can be set in.
///
/// Of three files that a caller may choose, only one is a font, and it does not
/// vary:
///
/// ```
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
/// # let file = std::fs::read(path)?;
/// use tinker_pdf::typeset::{TextFont, TextFontError};
/// use tinker_pdf::FontInstance;
///
/// let why = |file: &[u8]| TextFont::new(file.to_vec()).err();
/// assert_eq!(why(b"%PDF-1.7"), Some(TextFontError::NotAFont));
/// assert_eq!(why(b"wOF2, and cut off there"), Some(TextFontError::Container));
/// assert_eq!(why(&file), None);
/// let bold = TextFont::at(file, 0, &FontInstance::Named(1)).err();
/// assert_eq!(bold, Some(TextFontError::Instance));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TextFontError {
    /// No reader of this engine takes the bytes as a font program.
    ///
    /// Remedy: give a TrueType or an OpenType font.
    NotAFont,
    /// A collection has no face of the index asked for.
    ///
    /// Remedy: ask for a face that the collection has. Faces count from 0.
    NoSuchFace {
        /// How many faces it has.
        faces: u32,
    },
    /// A WOFF or WOFF 2.0 container that does not decode within its limit.
    ///
    /// Remedy: get the font again from where it came, or unpack it to TrueType
    /// or OpenType.
    Container,
    /// A bare CFF or a Type 1 program, which carries no `cmap` to find a
    /// character's glyph in and no layout tables to shape a run by.
    ///
    /// Remedy: give the font as OpenType, with the characters that each of its
    /// glyphs is for.
    NotOpenType,
    /// A face with no `glyf`, `CFF ` or `CFF2` outlines, as one of bitmaps
    /// alone: a document has no way to embed it.
    ///
    /// Remedy: give a font with outlines.
    NoOutlines,
    /// The face does not have the instance asked for, or its variation
    /// tables do not give one.
    ///
    /// Remedy: ask for an instance that the font has, or give a static font.
    Instance,
}

impl fmt::Display for TextFontError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TextFontError::NotAFont => f.write_str("no reader takes the bytes as a font program"),
            TextFontError::NoSuchFace { faces } => {
                write!(f, "the collection has no such face; it has {faces}")
            }
            TextFontError::Container => {
                f.write_str("the WOFF container does not decode within its limit")
            }
            TextFontError::NotOpenType => {
                f.write_str("the program is no OpenType face text can be shaped through")
            }
            TextFontError::NoOutlines => f.write_str("the face has no outlines to embed"),
            TextFontError::Instance => f.write_str("the face does not give the instance"),
        }
    }
}

impl std::error::Error for TextFontError {}

impl TextFont {
    /// The font in `bytes`: an sfnt with `glyf`, `CFF ` or `CFF2` outlines —
    /// a collection's first face, a variable face at its default instance —
    /// or one in a WOFF, WOFF 2.0 or Type 42 container.
    ///
    /// # Errors
    ///
    /// [`TextFontError`], for bytes that are none of these.
    pub fn new(bytes: Vec<u8>) -> Result<TextFont, TextFontError> {
        TextFont::at(bytes, 0, &FontInstance::default())
    }

    /// Face `face` of the collection in `bytes`, by its index in the `ttcf`
    /// header, or the one face of any other program as face 0; a variable
    /// face at `instance`, whose static instance is what a line is shaped
    /// against and a document embeds. A coordinate on an axis the face does
    /// not have is ignored.
    ///
    /// The names of all the faces that a file has, which is one unless it is a
    /// collection:
    ///
    /// ```
    /// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
    /// # let file = std::fs::read(path)?;
    /// use tinker_pdf::typeset::{TextFont, TextFontError};
    /// use tinker_pdf::FontInstance;
    ///
    /// let mut names = Vec::new();
    /// for face in 0.. {
    ///     match TextFont::at(file.clone(), face, &FontInstance::default()) {
    ///         Ok(font) => names.push(font.name().into_owned()),
    ///         Err(TextFontError::NoSuchFace { faces }) => {
    ///             assert_eq!(faces, face);
    ///             break;
    ///         }
    ///         Err(error) => return Err(error.into()),
    ///     }
    /// }
    /// assert_eq!(names, ["TwoColours-Regular"]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// [`TextFont::new`]'s; [`TextFontError::NoSuchFace`] for an index past
    /// the faces; and [`TextFontError::Instance`] for a named instance the
    /// face does not have, or variation tables that give none.
    pub fn at(
        bytes: Vec<u8>,
        face: u32,
        instance: &FontInstance,
    ) -> Result<TextFont, TextFontError> {
        let program =
            face_program(bytes, face, MAX_UNPACKED_FACE).map_err(|refusal| match refusal {
                FaceRefusal::Container(_) => TextFontError::Container,
                FaceRefusal::NoSuchFace { faces } => TextFontError::NoSuchFace { faces },
                _ => TextFontError::NotAFont,
            })?;
        let Some(sfnt) = Sfnt::parse(&program) else {
            let outlines_alone = Cff::parse(&program).is_some() || Type1::parse(&program).is_some();
            return Err(if outlines_alone {
                TextFontError::NotOpenType
            } else {
                TextFontError::NotAFont
            });
        };
        let holds = |tag: u32| sfnt.table(tag).is_some();
        let embeds = holds(TAG_GLYF) || holds(TAG_CFF);
        if !embeds && !holds(TAG_CFF2) {
            return Err(TextFontError::NoOutlines);
        }
        // No document embeds `CFF2` outlines (9.9 Table 126): a face with no
        // others is embedded as an instance too, whose outlines are `CFF `.
        let (program, coordinates) =
            if holds(TAG_FVAR) || !embeds || matches!(instance, FontInstance::Named(_)) {
                let made =
                    shaping::at_instance(&program, instance).ok_or(TextFontError::Instance)?;
                (made.program, made.coordinates)
            } else {
                (program, Vec::new())
            };
        Face::read(program, coordinates).map(|face| TextFont {
            face: Arc::new(face),
        })
    }

    /// The CJK font `font`, which a document names and does not embed: the
    /// document is a few hundred bytes the larger for it, and its text is
    /// drawn in the font of that name, or of that collection, its reader has.
    ///
    /// A character is set as one glyph, the pen moving as far as
    /// [`CjkFont::advance`] says. No archival document can be drawn in one.
    #[must_use]
    pub fn cjk(font: CjkFont) -> TextFont {
        TextFont {
            face: Arc::new(Face {
                base_font: font.name().as_bytes().to_vec(),
                source: Source::Named(font),
                ascent: IDEOGRAPH_ASCENT,
                descent: IDEOGRAPH_DESCENT,
                gap: IDEOGRAPH_GAP,
            }),
        }
    }

    /// The name the font is embedded under: its PostScript name, or one made
    /// of its family's where it states none. A CJK font's is the one it is
    /// named by.
    #[must_use]
    pub fn name(&self) -> Cow<'_, str> {
        String::from_utf8_lossy(&self.face.base_font)
    }

    /// How far the font reaches above the baseline, in ems: `hhea`'s
    /// ascender, else `OS/2`'s, and a CJK font's em box.
    #[must_use]
    pub fn ascent(&self) -> f64 {
        self.face.ascent
    }

    /// How far it reaches below the baseline, in ems, as a positive number.
    #[must_use]
    pub fn descent(&self) -> f64 {
        self.face.descent
    }

    /// The gap the font asks for between two lines, in ems: `hhea`'s
    /// `lineGap`, and half an em for a CJK font.
    #[must_use]
    pub fn line_gap(&self) -> f64 {
        self.face.gap
    }

    /// Whether the font has a glyph for every character of `text`, a
    /// character that is drawn as nothing (`Default_Ignorable_Code_Point`)
    /// aside.
    #[must_use]
    pub fn covers(&self, text: &str) -> bool {
        let reader = self.face.reader();
        let mut from = 0usize;
        grapheme::boundaries(text).into_iter().all(|to| {
            let cluster = text.get(from..to).unwrap_or("");
            from = to;
            reader.covers(cluster)
        })
    }
}

impl Face {
    /// `program`, an sfnt with outlines a document embeds, and what it states
    /// of itself.
    fn read(program: Vec<u8>, coordinates: Vec<i16>) -> Result<Face, TextFontError> {
        let sfnt = Sfnt::parse(&program).ok_or(TextFontError::NotAFont)?;
        let facts = tinker_pdf_font::face_facts(&program).unwrap_or_default();
        let em = |thousandths: Option<f64>| {
            thousandths
                .map(|value| value / 1000.0)
                .filter(|value| value.is_finite())
        };
        let gap = sfnt
            .table(TAG_HHEA)
            .and_then(|hhea| hhea.get(8..10))
            .map_or(0.0, |bytes| {
                f64::from(i16::from_be_bytes([bytes[0], bytes[1]]))
                    / f64::from(sfnt.units_per_em.max(1))
            });
        let base_font = facts.base_font(&program);
        let ascent = em(facts.ascent).unwrap_or(PLAIN_ASCENT).max(0.0);
        let descent = em(facts.descent).map_or(PLAIN_DESCENT, |depth| (-depth).max(0.0));
        Ok(Face {
            source: Source::Program(Program {
                bytes: program.into(),
                coordinates,
                plans: Plans::new(),
            }),
            base_font,
            ascent,
            descent,
            gap: gap.max(0.0),
        })
    }

    /// The face, read for a call.
    fn reader(&self) -> Reader<'_> {
        match &self.source {
            Source::Program(program) => Reader::Program(program, Sfnt::parse(&program.bytes)),
            Source::Named(font) => Reader::Named(font),
        }
    }
}

impl Program {
    /// A shaper over `sfnt`, this program read, at `size` points.
    fn shaper<'a>(&'a self, sfnt: &'a Sfnt<'a>, size: f64) -> Shaper<'a> {
        let shaper = Shaper::new(sfnt).with_plans(&self.plans);
        let shaper = if self.coordinates.is_empty() {
            shaper
        } else {
            shaper.with_coordinates(&self.coordinates)
        };
        shaping::at_size(shaper, size)
    }
}

impl Reader<'_> {
    /// Whether the font has a glyph for `c`.
    fn has(&self, c: char) -> bool {
        match self {
            Reader::Program(_, sfnt) => sfnt
                .as_ref()
                .and_then(|sfnt| sfnt.glyph_for_char(c))
                .is_some_and(|glyph| glyph != 0),
            Reader::Named(font) => font.glyph(c).is_some(),
        }
    }

    /// Whether the font draws `cluster`, one grapheme cluster: each character
    /// of it that is drawn at all has a glyph, or the character canonically
    /// equivalent to the whole has, which such a cluster is drawn as.
    fn covers(&self, cluster: &str) -> bool {
        cluster.chars().all(|c| default_ignorable(c) || self.has(c)) || {
            let whole: Vec<char> = cluster.chars().collect();
            whole.len() > 1 && canonical_composite(&whole).is_some_and(|c| self.has(c))
        }
    }

    /// Shapes `part` of `run`, whose text is `text`'s, at `size` points and
    /// places its glyphs in the order they are drawn, from `pen` on, which is
    /// left where the part ends.
    fn place(
        &self,
        text: &str,
        run: &Run,
        part: Range<usize>,
        size: f64,
        pen: &mut f64,
    ) -> Vec<Placed> {
        let mut placed = Vec::new();
        match self {
            Reader::Program(program, Some(sfnt)) => {
                let shaped = program.shaper(sfnt, size).shape_part(text, run, part);
                shaping::place_as_drawn(text, &shaped, size, pen, &mut placed);
            }
            Reader::Program(_, None) => {}
            Reader::Named(font) => {
                let run = Run {
                    text: part,
                    ..run.clone()
                };
                place_named(font, text, &run, size, pen, &mut placed);
            }
        }
        placed
    }

    /// How far each glyph of the same part moves the pen, by the byte its
    /// cluster starts at, in the text's order.
    fn advances(&self, text: &str, run: &Run, part: Range<usize>, size: f64) -> Vec<(usize, f64)> {
        let at = |cluster: u32| usize::try_from(cluster).unwrap_or(usize::MAX);
        match self {
            Reader::Program(program, Some(sfnt)) => {
                let shaped = program.shaper(sfnt, size).shape_part(text, run, part);
                let units = f64::from(shaped.units_per_em().max(1));
                shaped
                    .glyphs()
                    .iter()
                    .map(|glyph| {
                        let advance = f64::from(glyph.x_advance) * size / units;
                        (at(glyph.cluster), advance)
                    })
                    .collect()
            }
            Reader::Program(_, None) => Vec::new(),
            Reader::Named(font) => {
                let mut glyphs = self.place(text, run, part, size, &mut 0.0);
                if run.level.is_rtl() {
                    glyphs.reverse();
                }
                glyphs
                    .iter()
                    .map(|glyph| (at(glyph.cluster), font.advance(glyph.id) / 1000.0 * size))
                    .collect()
            }
        }
    }
}

/// [`Reader::place`] in a font the document names: a glyph a character, or a
/// grapheme cluster where one character is canonically the whole of it, each
/// as far on as the font's collection says. A character the font has no glyph
/// for is set as its `.notdef`.
fn place_named(
    font: &CjkFont,
    text: &str,
    run: &Run,
    size: f64,
    pen: &mut f64,
    placed: &mut Vec<Placed>,
) {
    let slice = text.get(run.text.clone()).unwrap_or("");
    let mut glyphs: Vec<Placed> = Vec::new();
    let mut set = |id: u16, at: usize, drawn: &str| {
        glyphs.push(Placed {
            id,
            text: drawn.to_owned(),
            x: 0.0,
            rise: 0.0,
            inserted: false,
            cluster: u32::try_from(run.text.start + at).unwrap_or(u32::MAX),
        });
    };
    // Where the text no glyph was set for yet starts: characters drawn as
    // nothing, which belong to the glyph before them, or to the first.
    let mut from = 0usize;
    for to in grapheme::boundaries(slice) {
        let cluster = slice.get(from..to).unwrap_or("");
        let whole: Vec<char> = cluster.chars().filter(|c| !default_ignorable(*c)).collect();
        let composed = canonical_composite(&whole)
            .filter(|_| whole.len() > 1)
            .and_then(|c| font.glyph(c));
        if let Some(id) = composed {
            set(id, from, cluster);
        } else {
            for (at, c) in cluster
                .char_indices()
                .filter(|(_, c)| !default_ignorable(*c))
            {
                // Rule L4: a bracket is drawn as the other of its pair.
                let id = font.glyph(mirror(c, run.level).unwrap_or(c)).unwrap_or(0);
                set(id, from + at, c.encode_utf8(&mut [0; 4]));
            }
        }
        from = to;
    }
    // Each glyph's text runs up to the next one's, and the first's from the
    // start of the run.
    let starts: Vec<usize> = glyphs
        .iter()
        .map(|glyph| usize::try_from(glyph.cluster).unwrap_or(usize::MAX))
        .collect();
    for (index, glyph) in glyphs.iter_mut().enumerate() {
        let from = if index == 0 {
            run.text.start
        } else {
            starts.get(index).copied().unwrap_or(run.text.end)
        };
        let to = starts.get(index + 1).copied().unwrap_or(run.text.end);
        if let Some(own) = text.get(from..to) {
            own.clone_into(&mut glyph.text);
        }
    }
    if run.level.is_rtl() {
        glyphs.reverse();
    }
    for mut glyph in glyphs {
        glyph.x = *pen;
        *pen += font.advance(glyph.id) / 1000.0 * size;
        placed.push(glyph);
    }
}

/// What text is set in: its fonts, its size and its direction.
///
/// A text in two fonts, each letter in the first of them that has it:
///
/// ```
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
/// # let house = tinker_pdf::typeset::TextFont::new(std::fs::read(path)?)?;
/// # let japanese = tinker_pdf::CharacterCollection {
/// #     registry: "Adobe".to_owned(),
/// #     ordering: "Japan1".to_owned(),
/// #     supplement: Some(6),
/// # };
/// # let japanese = tinker_pdf::CjkFont::new("Ryumin-Light", &japanese)?;
/// # let japanese = tinker_pdf::typeset::TextFont::cjk(japanese);
/// use tinker_pdf::typeset::TextStyle;
///
/// // `house` has an A and nothing else, eight tenths of an em wide.
/// let style = TextStyle::new(&house, 10.0).or(&japanese);
/// let line = style.line("A請求書");
/// assert_eq!((line.width(), line.missing()), (38.0, &[][..]));
/// // The other way round the A is the second font's as well.
/// let style = TextStyle::of(vec![japanese, house], 10.0);
/// assert_ne!(style.line("A請求書").width(), 38.0);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct TextStyle {
    /// The fonts, the first choice first: each grapheme cluster is set in the
    /// first that has it.
    pub fonts: Vec<TextFont>,
    /// The size, in points.
    pub size: f64,
    /// The direction of a paragraph: which side it starts at and what UAX #9
    /// resolves its embedding levels from. [`BaseDirection::Auto`], the first
    /// strong character's, unless it is set.
    pub direction: BaseDirection,
    /// How far apart the baselines of two lines of a box are, in points:
    /// `None`, unless it is set, for as far as the fonts drawn on them ask,
    /// the descent and the gap of the upper and the ascent of the lower.
    pub leading: Option<f64>,
}

impl TextStyle {
    /// Text in `font` at `size` points.
    #[must_use]
    pub fn new(font: &TextFont, size: f64) -> TextStyle {
        TextStyle::of(vec![font.clone()], size)
    }

    /// Text at `size` points in the first of `fonts` that has each character.
    /// With none of them no character has a font.
    #[must_use]
    pub fn of(fonts: Vec<TextFont>, size: f64) -> TextStyle {
        TextStyle {
            fonts,
            size,
            direction: BaseDirection::Auto,
            leading: None,
        }
    }

    /// The same, with `font` for what no font before it has.
    #[must_use]
    pub fn or(mut self, font: &TextFont) -> TextStyle {
        self.fonts.push(font.clone());
        self
    }

    /// The same, with every paragraph's direction `direction`.
    ///
    /// A price at the end of a paragraph that is read from the right, whose
    /// full stop is at the left of it:
    ///
    /// ```
    /// # use tinker_pdf::typeset::TextFont;
    /// # let japanese = tinker_pdf::CharacterCollection {
    /// #     registry: "Adobe".to_owned(),
    /// #     ordering: "Japan1".to_owned(),
    /// #     supplement: Some(6),
    /// # };
    /// # let font = TextFont::cjk(tinker_pdf::CjkFont::new("Ryumin-Light", &japanese)?);
    /// use tinker_pdf::typeset::{BaseDirection, SetText, TextStyle};
    /// use tinker_pdf::{Document, DocumentBuilder};
    ///
    /// let style = TextStyle::new(&font, 10.0).with_direction(BaseDirection::RightToLeft);
    /// let mut builder = DocumentBuilder::new();
    /// let mut page = builder.begin_page(200.0, 100.0);
    /// let line = builder.set_text(&mut page, &style, 20.0, 60.0, "12.").ok_or("it is drawn")?;
    /// builder.push_page(page);
    /// let document = Document::open(builder.finish())?;
    /// let text = document.page(0).ok_or("a page")?.text();
    /// let read = text.lines()[0];
    /// assert_eq!(read.text, line.text());
    /// let stop = read.chars.iter().find(|letter| letter.text == ".").ok_or("a full stop")?;
    /// assert_eq!(stop.origin.0, 20.0);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn with_direction(mut self, direction: BaseDirection) -> TextStyle {
        self.direction = direction;
        self
    }

    /// The same, with the baselines of a box's lines `points` apart.
    #[must_use]
    pub fn with_leading(mut self, points: f64) -> TextStyle {
        self.leading = Some(points);
        self
    }

    /// `text` set on one line: shaped and measured, and drawn by
    /// [`Line::draw`]. A line has no tab stops and does not break, so a tab
    /// and each line or paragraph separator is set as a space.
    #[must_use]
    pub fn line(&self, text: &str) -> Line {
        let text = on_one_line(text);
        let readers = self.readers();
        Runs::of(self, &readers, &text).line(0..text.len())
    }

    /// Each font, read for a call.
    fn readers(&self) -> Vec<Reader<'_>> {
        self.fonts.iter().map(|font| font.face.reader()).collect()
    }
}

/// `text` with each tab and each line or paragraph separator, CR LF as one,
/// a space.
fn on_one_line(text: &str) -> Cow<'_, str> {
    let ends = |c: char| {
        matches!(
            c,
            '\t'..='\r' | '\u{1C}'..='\u{1F}' | '\u{85}' | '\u{2028}' | '\u{2029}'
        )
    };
    if !text.contains(ends) {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut after_return = false;
    for c in text.chars() {
        if !(c == '\n' && after_return) {
            out.push(if ends(c) { ' ' } else { c });
        }
        after_return = c == '\r';
    }
    Cow::Owned(out)
}

/// One paragraph cut into runs of one script, one embedding level and one
/// font, each line of which is shaped from them.
struct Runs<'a> {
    style: &'a TextStyle,
    readers: &'a [Reader<'a>],
    text: &'a str,
    paragraph: Paragraph,
    /// The runs, in logical order.
    runs: Vec<Stretch>,
}

/// Text of one script, one embedding level and one font.
#[derive(Clone, Debug)]
struct Stretch {
    text: Range<usize>,
    /// The run of one script and one level it is of: the text its letters
    /// join within, whatever fonts it is set in.
    run: Run,
    /// The font, by its place in the style's.
    font: usize,
}

impl<'a> Runs<'a> {
    /// `text`, one paragraph with no separator in it, cut for `style`, whose
    /// fonts `readers` read.
    fn of(style: &'a TextStyle, readers: &'a [Reader<'a>], text: &'a str) -> Runs<'a> {
        let paragraph = Paragraph::new(text, style.direction);
        let fonts = font_runs(readers, text);
        let mut runs = Vec::new();
        let mut font = fonts.iter().peekable();
        for item in itemize(text, &paragraph) {
            let mut at = item.text.start;
            while at < item.text.end {
                while font.next_if(|(range, _)| range.end <= at).is_some() {}
                let (end, index) = font.peek().map_or((item.text.end, 0), |(range, index)| {
                    (range.end.min(item.text.end), *index)
                });
                runs.push(Stretch {
                    text: at..end,
                    run: item.clone(),
                    font: index,
                });
                at = end;
            }
        }
        Runs {
            style,
            readers,
            text,
            paragraph,
            runs,
        }
    }

    /// Where the white space and the isolate characters that end the line
    /// `range` start, which rule L1 sets at the paragraph's own level,
    /// whatever level they resolved to. A character rule X9 removes neither
    /// begins them nor ends them: a joiner after the line's last letter is
    /// that letter's.
    fn line_end(&self, range: &Range<usize>) -> usize {
        let mut end = range.end;
        for (at, c) in self
            .text
            .get(range.clone())
            .unwrap_or("")
            .char_indices()
            .rev()
        {
            match bidi_class(c) {
                BidiClass::WS
                | BidiClass::S
                | BidiClass::B
                | BidiClass::FSI
                | BidiClass::LRI
                | BidiClass::RLI
                | BidiClass::PDI => end = range.start + at,
                class if class.is_removed_by_x9() => {}
                _ => break,
            }
        }
        end
    }

    /// The stretches `range` holds some of.
    fn within(&self, range: &Range<usize>) -> impl Iterator<Item = &Stretch> {
        let first = self
            .runs
            .partition_point(|stretch| stretch.text.end <= range.start);
        let end = range.end;
        self.runs
            .iter()
            .skip(first)
            .take_while(move |stretch| stretch.text.start < end)
    }

    /// How far on the pen is at each cluster of `range`, set in the text's
    /// order: the byte the cluster starts at and the pen there, and last the
    /// end of `range` and the pen after it all.
    fn pens(&self, range: Range<usize>) -> Vec<(usize, f64)> {
        let mut pen = 0.0;
        let mut pens = Vec::new();
        for stretch in self.within(&range) {
            let text = stretch.text.start.max(range.start)..stretch.text.end.min(range.end);
            let Some(reader) = self.readers.get(stretch.font) else {
                continue;
            };
            for (at, advance) in reader.advances(self.text, &stretch.run, text, self.style.size) {
                pens.push((at, pen));
                pen += advance;
            }
        }
        pens.push((range.end, pen));
        pens
    }

    /// The line `range` of the paragraph, its runs laid in visual order.
    fn line(&self, range: Range<usize>) -> Line {
        self.lay(range, false)
    }

    /// The line `range`, and where it is `divided`, ending at a soft hyphen
    /// inside a word, with a hyphen drawn after its last letter.
    fn lay(&self, range: Range<usize>, divided: bool) -> Line {
        let end = self.line_end(&range);
        let base = self.paragraph.base_level();
        let mut cut: Vec<Stretch> = Vec::new();
        for stretch in self.within(&range) {
            let from = stretch.text.start.max(range.start);
            let to = stretch.text.end.min(range.end);
            // The stretch's text at its level, and what of the white space
            // that ends the line is in it at the paragraph's (L1).
            let split = end.clamp(from, to);
            for (text, level) in [(from..split, stretch.run.level), (split..to, base)] {
                if text.start < text.end {
                    cut.push(Stretch {
                        text,
                        run: Run {
                            level,
                            ..stretch.run.clone()
                        },
                        font: stretch.font,
                    });
                }
            }
        }
        let levels: Vec<Level> = cut.iter().map(|stretch| stretch.run.level).collect();
        let mut line = Line::empty(self.style, self.text.get(range.clone()).unwrap_or(""));
        line.rtl = base.is_rtl();
        for index in reorder(&levels) {
            let Some(stretch) = cut.get(index) else {
                continue;
            };
            let (Some(face), Some(reader)) = (
                self.style.fonts.get(stretch.font),
                self.readers.get(stretch.font),
            ) else {
                continue;
            };
            // The hyphen stands past the last letter, where its run ends.
            let hyphen = (divided && index + 1 == cut.len())
                .then(|| self.hyphen(stretch, range.end))
                .flatten();
            let rtl = stretch.run.level.is_rtl();
            if let Some(hyphen) = hyphen.as_ref().filter(|_| rtl) {
                line.add_after(hyphen);
            }
            let start = line.width;
            let mut placed = reader.place(
                self.text,
                &stretch.run,
                stretch.text.clone(),
                self.style.size,
                &mut line.width,
            );
            if hyphen.is_some() {
                release_soft_hyphen(&mut placed);
            }
            if stretch.text.start >= end {
                line.ending.glyphs += placed.len();
                line.ending.width += line.width - start;
            }
            line.add(face, placed);
            if let Some(hyphen) = hyphen.as_ref().filter(|_| !rtl) {
                line.add_after(hyphen);
            }
        }
        line
    }

    /// The hyphen drawn for the soft hyphen before `end`, which ends a line
    /// in `stretch`: in its font, or the first that has one, and reading as
    /// the soft hyphen. `None` where no font has a hyphen.
    fn hyphen(&self, stretch: &Stretch, end: usize) -> Option<Hyphen<'a>> {
        let (font, reader, hyphen) = core::iter::once(stretch.font)
            .chain(0..self.readers.len())
            .find_map(|font| {
                let reader = self.readers.get(font)?;
                let hyphen = ["-", "\u{2010}"]
                    .into_iter()
                    .find(|hyphen| reader.covers(hyphen))?;
                Some((self.style.fonts.get(font)?, reader, hyphen))
            })?;
        let run = Run {
            text: 0..hyphen.len(),
            ..stretch.run.clone()
        };
        let mut width = 0.0;
        let size = self.style.size;
        let mut glyphs = reader.place(hyphen, &run, 0..hyphen.len(), size, &mut width);
        let cluster = end.saturating_sub(SOFT_HYPHEN.len_utf8());
        for (index, glyph) in glyphs.iter_mut().enumerate() {
            glyph.cluster = u32::try_from(cluster).unwrap_or(u32::MAX);
            glyph.text.clear();
            if index == 0 {
                glyph.text.push(SOFT_HYPHEN);
            }
        }
        Some(Hyphen {
            font,
            glyphs,
            width,
        })
    }
}

/// A hyphen drawn where a line divides a word, placed from its own origin.
struct Hyphen<'a> {
    font: &'a TextFont,
    glyphs: Vec<Placed>,
    width: f64,
}

/// Takes the soft hyphen that ends a line off the glyph of the letter before
/// it, which stands for the characters drawn as nothing after its own: the
/// hyphen drawn there stands for it.
fn release_soft_hyphen(placed: &mut [Placed]) {
    let last = placed
        .iter_mut()
        .filter(|glyph| glyph.text.ends_with(SOFT_HYPHEN))
        .max_by_key(|glyph| glyph.cluster);
    if let Some(glyph) = last {
        glyph.text.pop();
    }
}

/// `text` cut where the font its clusters are set in changes: each grapheme
/// cluster's the first of `readers` that draws it. One that is drawn as
/// nothing takes the font of the one before it, and one no font draws the
/// first.
fn font_runs(readers: &[Reader<'_>], text: &str) -> Vec<(Range<usize>, usize)> {
    let mut out: Vec<(Range<usize>, usize)> = Vec::new();
    let mut from = 0usize;
    for to in grapheme::boundaries(text) {
        let cluster = text.get(from..to).unwrap_or("");
        let font = if cluster.chars().all(default_ignorable) {
            out.last().map(|(_, font)| *font)
        } else {
            readers.iter().position(|reader| reader.covers(cluster))
        }
        .unwrap_or(0);
        match out.last_mut() {
            Some((range, last)) if *last == font => range.end = to,
            _ => out.push((from..to, font)),
        }
        from = to;
    }
    out
}

/// One line of text, shaped, measured and ready to draw.
#[derive(Clone, Debug)]
pub struct Line {
    /// The text as it was set, which is what the page says the line reads.
    text: String,
    /// The line's glyphs in the order they are drawn, left to right, cut
    /// where the font changes, each placed from the line's own origin.
    segments: Vec<Segment>,
    size: f64,
    width: f64,
    ascent: f64,
    descent: f64,
    /// The most any of its fonts asks for between this line and the next.
    gap: f64,
    /// Whether its paragraph reads right to left.
    rtl: bool,
    /// The white space that ends it, on the side it ends at.
    ending: Ending,
    missing: Vec<char>,
}

/// The white space that ends a line: how many glyphs it is, the last a
/// left-to-right line draws or the first a right-to-left one does, and how
/// wide.
#[derive(Clone, Copy, Debug, Default)]
struct Ending {
    glyphs: usize,
    width: f64,
}

/// The glyphs of a line that one font draws in one go.
#[derive(Clone, Debug)]
struct Segment {
    font: TextFont,
    glyphs: Vec<Placed>,
}

impl Line {
    /// A line of `text` in `style` with nothing in it yet: as high as its
    /// first font is.
    fn empty(style: &TextStyle, text: &str) -> Line {
        let (ascent, descent, gap) = style.fonts.first().map_or((0.0, 0.0, 0.0), |font| {
            (font.ascent(), font.descent(), font.line_gap())
        });
        Line {
            text: text.to_owned(),
            segments: Vec::new(),
            size: style.size,
            width: 0.0,
            ascent: ascent * style.size,
            descent: descent * style.size,
            gap: gap * style.size,
            rtl: false,
            ending: Ending::default(),
            missing: Vec::new(),
        }
    }

    /// Adds the glyphs of a run in `font`, already placed along the line.
    fn add(&mut self, font: &TextFont, glyphs: Vec<Placed>) {
        if glyphs.is_empty() {
            return;
        }
        for glyph in glyphs
            .iter()
            .filter(|glyph| glyph.id == 0 && !glyph.inserted)
        {
            for c in glyph.text.chars().filter(|c| !default_ignorable(*c)) {
                if !self.missing.contains(&c) {
                    self.missing.push(c);
                }
            }
        }
        self.ascent = self.ascent.max(font.ascent() * self.size);
        self.descent = self.descent.max(font.descent() * self.size);
        self.gap = self.gap.max(font.line_gap() * self.size);
        match self.segments.last_mut() {
            Some(last) if Arc::ptr_eq(&last.font.face, &font.face) => last.glyphs.extend(glyphs),
            _ => self.segments.push(Segment {
                font: font.clone(),
                glyphs,
            }),
        }
    }

    /// Adds a hyphen where the line's glyphs end so far.
    fn add_after(&mut self, hyphen: &Hyphen<'_>) {
        let mut glyphs = hyphen.glyphs.clone();
        for glyph in &mut glyphs {
            glyph.x += self.width;
        }
        self.width += hyphen.width;
        self.add(hyphen.font, glyphs);
    }

    /// This line and `other` on one baseline, `other` starting `at` points
    /// right of where this one does: one line, which reads as the text of the
    /// two. Glyphs of one font are drawn as one text object however far apart
    /// they are, which says that they are one line, where two pieces of text
    /// as far apart are two columns.
    pub(crate) fn beside(mut self, other: &Line, at: f64) -> Line {
        let read = u32::try_from(self.text.len()).unwrap_or(u32::MAX);
        for segment in &other.segments {
            let mut glyphs = segment.glyphs.clone();
            for glyph in &mut glyphs {
                glyph.x += at;
                glyph.cluster = glyph.cluster.saturating_add(read);
            }
            self.add(&segment.font, glyphs);
        }
        self.text.push_str(&other.text);
        self.width = self.width.max(at + other.width);
        self.ending = Ending::default();
        self
    }

    /// The text the line sets, and reads as: what was typed, a tab or a
    /// separator in it the space it is set as.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// How long the line is, in points: the advances of its glyphs, white
    /// space at its ends included.
    #[must_use]
    pub fn width(&self) -> f64 {
        self.width
    }

    /// How far above the baseline the line reaches, in points: the most any
    /// of its fonts does, whatever its letters.
    #[must_use]
    pub fn ascent(&self) -> f64 {
        self.ascent
    }

    /// How far below the baseline it reaches, in points, as a positive
    /// number.
    #[must_use]
    pub fn descent(&self) -> f64 {
        self.descent
    }

    /// The characters none of the style's fonts has a glyph for, each once,
    /// in the order they are drawn: each is drawn as its font's `.notdef`
    /// glyph.
    ///
    /// A name with a letter in it that its font does not have:
    ///
    /// ```
    /// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
    /// # let font = tinker_pdf::typeset::TextFont::new(std::fs::read(path)?)?;
    /// use tinker_pdf::typeset::TextStyle;
    ///
    /// // `font` has an A and nothing else.
    /// let name = TextStyle::new(&font, 12.0).line("ANNA");
    /// assert_eq!(name.missing(), ['N']);
    /// assert_eq!(name.descent(), 12.0 * font.descent());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn missing(&self) -> &[char] {
        &self.missing
    }

    /// Draws the line on a page being built, in the page's fill colour,
    /// `matrix` 9.4.2's text matrix: where its baseline starts, and how it is
    /// turned or scaled. A page's open structure element holds it.
    ///
    /// Returns false, drawing nothing, for a matrix or a size that is no
    /// number a content stream can carry, a page of another builder, and a
    /// font the builder refuses (`DocumentBuilder::text_font`,
    /// `DocumentBuilder::cjk_font`). A line of no glyphs is drawn as nothing.
    pub fn draw(
        &self,
        builder: &mut DocumentBuilder,
        page: &mut PageBuilder,
        matrix: [f64; 6],
    ) -> bool {
        let mut content = Vec::new();
        self.write(builder, &mut content, matrix)
            && (content.is_empty() || builder.draw_on(page, &content))
    }

    /// Writes the line into a content stream the caller assembles, as
    /// [`Line::draw`] draws it on a page: one a form, or a page begun after
    /// it, shows.
    ///
    /// Returns false, writing nothing, as [`Line::draw`] does.
    pub fn write(
        &self,
        builder: &mut DocumentBuilder,
        out: &mut Vec<u8>,
        matrix: [f64; 6],
    ) -> bool {
        // Refused before a font is registered for it.
        let drawable = self.size.is_finite() && self.size > 0.0;
        if !self.segments.is_empty() && !(drawable && matrix.iter().all(|value| value.is_finite()))
        {
            return false;
        }
        let mut written = Vec::new();
        let mut reads = Reads::default();
        for segment in &self.segments {
            let face = &segment.font.face;
            let claims = Setting::Simple.claims(&segment.glyphs);
            let glyphs: Vec<Glyph<'_>> = segment
                .glyphs
                .iter()
                .zip(&claims)
                .map(|(placed, text)| Glyph {
                    id: placed.id,
                    text,
                })
                .collect();
            // A named font's codes say what they draw as a simple font's do.
            let found = match &face.source {
                Source::Named(font) => builder.cjk_font(font).map(|name| (name, Setting::Simple)),
                Source::Program(program) => builder
                    .simple_text_font(&face.base_font, &program.bytes, &glyphs)
                    .map(|name| (name, Setting::Simple))
                    .or_else(|| {
                        builder
                            .text_font(&face.base_font, &program.bytes)
                            .map(|name| (name, Setting::Composite))
                    }),
            };
            let Some((resource, setting)) = found else {
                return false;
            };
            if !shaping::draw(
                builder,
                &mut written,
                &resource,
                self.size,
                matrix,
                &segment.glyphs,
                setting,
            ) {
                return false;
            }
            reads.learn(builder, &resource, &glyphs);
        }
        if written.is_empty() || reads.line(&written) == self.text {
            out.extend_from_slice(&written);
        } else {
            builder.write_stated(out, &self.text, &written);
        }
        true
    }
}

/// How the finished document gives back the codes a line is drawn with: the
/// text and the width of each, by the resource it is shown in and its bytes.
#[derive(Default)]
struct Reads {
    fonts: BTreeMap<Vec<u8>, Codes>,
}

/// One font's codes, by their bytes: what each reads as, and its width.
type Codes = BTreeMap<Vec<u8>, (String, f64)>;

impl Reads {
    /// Learns what `glyphs`, drawn in the font `resource`, read as.
    fn learn(&mut self, builder: &DocumentBuilder, resource: &[u8], glyphs: &[Glyph<'_>]) {
        let codes = self.fonts.entry(resource.to_vec()).or_default();
        for reading in builder
            .glyph_readings(resource, glyphs)
            .into_iter()
            .flatten()
        {
            codes.insert(reading.code, (reading.text, reading.width));
        }
    }

    /// What a reader of the page reads off `content`, one line's operators,
    /// each line it makes of them on a line of its own.
    fn line(&self, content: &[u8]) -> String {
        let mut device = TextDevice::new();
        interpret(content, Matrix::IDENTITY, &mut device, self);
        let mut page = device.finish();
        crate::text_order::into_logical_order(&mut page, None);
        let mut text = page.plain_text();
        if text.ends_with('\n') {
            text.pop();
        }
        text
    }
}

impl FontSource for Reads {
    /// Every code of the string is one the line learnt, and no font has codes
    /// of two lengths where one begins another.
    fn decode(&self, font: &[u8], bytes: &[u8]) -> Vec<(u32, String, f64)> {
        let Some(codes) = self.fonts.get(font) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut rest = bytes;
        while let Some((code, (text, width))) =
            (1..=rest.len().min(4)).find_map(|len| codes.get_key_value(rest.get(..len)?))
        {
            let number = code
                .iter()
                .fold(0, |number, byte| number << 8 | u32::from(*byte));
            out.push((number, text.clone(), *width));
            rest = rest.get(code.len()..).unwrap_or_default();
        }
        out
    }

    /// 9.7.4.3's defaults, which no line asks for: none is vertical.
    fn vertical_metrics(&self, _: &[u8], _: u32) -> (f64, f64, f64) {
        (500.0, 880.0, -1000.0)
    }

    fn font_id(&self, font: &[u8]) -> u64 {
        self.fonts
            .keys()
            .position(|held| held == font)
            .map_or(0, |at| at as u64 + 1)
    }
}

/// Text set on the pages a [`DocumentBuilder`] builds, in one call.
///
/// A trait, because the builder's own crate sees no shaper (ruling 8,
/// `docs/architecture.md`): the join of the two is this facade, as it is for
/// [`crate::FromHtml`].
///
/// A heading and a text under it, as far as the page has room:
///
/// ```
/// # use tinker_pdf::typeset::TextFont;
/// # let japanese = tinker_pdf::CharacterCollection {
/// #     registry: "Adobe".to_owned(),
/// #     ordering: "Japan1".to_owned(),
/// #     supplement: Some(6),
/// # };
/// # let font = TextFont::cjk(tinker_pdf::CjkFont::new("Ryumin-Light", &japanese)?);
/// use tinker_pdf::typeset::{SetText, TextStyle};
/// use tinker_pdf::{Alignment, Document, DocumentBuilder};
///
/// let text = "三月九日までにお支払いください。ありがとうございます。";
/// let (heading, body) = (TextStyle::new(&font, 18.0), TextStyle::new(&font, 10.0));
/// let mut builder = DocumentBuilder::new();
/// let mut page = builder.begin_page(140.0, 100.0);
/// builder.set_text(&mut page, &heading, 20.0, 70.0, "請求書").ok_or("it is drawn")?;
/// let set =
///     builder.set_text_box(&mut page, &body, [20.0, 20.0, 120.0, 60.0], Alignment::Left, text);
/// builder.push_page(page);
/// assert_eq!(set.ok_or("it is drawn")?.overflow(), None);
/// let document = Document::open(builder.finish())?;
/// let read = document.page(0).ok_or("a page")?.text().plain_text();
/// assert_eq!(read.split_whitespace().collect::<String>(), format!("請求書{text}"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub trait SetText {
    /// Sets `text` on one line of `page`, its baseline starting at `(x, y)`:
    /// shaped in `style`'s fonts, each embedded and subset, and read back as
    /// typed (`crate::shaping`'s rules). What was set, for its width and the
    /// characters no font had; `None`, drawing nothing, where [`Line::draw`]
    /// refuses.
    fn set_text(
        &mut self,
        page: &mut PageBuilder,
        style: &TextStyle,
        x: f64,
        y: f64,
        text: &str,
    ) -> Option<Line>;

    /// Sets `text` in the box between the corners `(x0, y0)` and `(x1, y1)`
    /// of `page`, from its top, its lines as [`TextStyle::fill`] breaks them
    /// and `alignment` sets them. What was set, which says where the text the
    /// box had no room for starts ([`TextBox::overflow`]); `None`, drawing
    /// nothing, where [`Line::draw`] refuses a line.
    fn set_text_box(
        &mut self,
        page: &mut PageBuilder,
        style: &TextStyle,
        corners: [f64; 4],
        alignment: Alignment,
        text: &str,
    ) -> Option<TextBox>;
}

impl SetText for DocumentBuilder {
    fn set_text(
        &mut self,
        page: &mut PageBuilder,
        style: &TextStyle,
        x: f64,
        y: f64,
        text: &str,
    ) -> Option<Line> {
        let line = style.line(text);
        line.draw(self, page, [1.0, 0.0, 0.0, 1.0, x, y])
            .then_some(line)
    }

    fn set_text_box(
        &mut self,
        page: &mut PageBuilder,
        style: &TextStyle,
        [x0, y0, x1, y1]: [f64; 4],
        alignment: Alignment,
        text: &str,
    ) -> Option<TextBox> {
        let (left, top) = (x0.min(x1), y0.max(y1));
        let filled = style.fill(text, (x1 - x0).abs(), (y1 - y0).abs(), alignment);
        filled
            .draw(self, page, [1.0, 0.0, 0.0, 1.0, left, top])
            .then_some(filled)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::subset::tests_support::written_support::authored;
    use crate::{FontKind, TextOptions};

    /// **A letter its face draws in pieces is drawn as the pieces and stated
    /// whole**: a c and a cedilla, each a code of the simple font that reads
    /// as what it is, in a span that says which letter the two make. So a
    /// reader of the span reads the letter, and one of the codes alone the
    /// letter's canonical decomposition.
    #[test]
    fn a_letter_drawn_in_pieces_is_stated_whole() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../tinker-pdf-font/data/liberation/LiberationSans-Regular.ttf"
        );
        let program = std::fs::read(path).expect("the face is committed");
        let font = TextFont::new(program.clone()).expect("a face");
        let sfnt = Sfnt::parse(&program).expect("a face");
        let glyph = |c: char| sfnt.glyph_for_char(c).expect("a glyph");
        let mut line = TextStyle::new(&font, 10.0).line("un \u{E7}a c");
        // As a face whose `ccmp` takes the letter apart shapes it.
        let glyphs = &mut line.segments[0].glyphs;
        let letter = glyphs[3].clone();
        assert_eq!(
            (letter.id, letter.text.as_str()),
            (glyph('\u{E7}'), "\u{E7}")
        );
        let base = Placed {
            id: glyph('c'),
            ..letter.clone()
        };
        let mark = Placed {
            id: glyph('\u{327}'),
            text: String::new(),
            ..letter
        };
        glyphs.splice(3..4, [base, mark]);

        let mut builder = DocumentBuilder::new();
        let mut page = builder.begin_page(100.0, 40.0);
        assert!(line.draw(&mut builder, &mut page, [1.0, 0.0, 0.0, 1.0, 10.0, 15.0]));
        builder.push_page(page);
        let doc = authored("a letter in pieces", builder.finish());
        let kinds: Vec<FontKind> = doc.fonts().iter().map(|font| font.kind).collect();
        assert_eq!(kinds, [FontKind::TrueType]);
        let page = doc.page(0).expect("a page");
        assert_eq!(page.text().plain_text(), "un \u{E7}a c\n");
        let codes = TextOptions {
            ignore_actual_text: true,
            ..TextOptions::default()
        };
        assert_eq!(page.text_with(&codes).plain_text(), "un c\u{327}a c\n");
    }

    /// **A line has no separators and no tabs**: each is a space, CR LF one.
    #[test]
    fn a_separator_on_one_line_is_a_space() {
        assert_eq!(
            on_one_line("a\tb\r\nc\n\nd\u{2028}e\u{2029}f\r"),
            "a b c  d e f "
        );
        assert!(matches!(on_one_line("plain"), Cow::Borrowed("plain")));
    }

    /// Bytes that are no font, and programs with no way to shape or embed
    /// text, are told apart.
    #[test]
    fn bytes_that_set_no_text_are_refused_by_name() {
        assert_eq!(
            TextFont::new(b"not a font".to_vec()).err(),
            Some(TextFontError::NotAFont)
        );
        assert_eq!(
            TextFont::new(Vec::new()).err(),
            Some(TextFontError::NotAFont)
        );
    }
}
