//! Watermarks and backgrounds.
//!
//! Feature documentation: `docs/features/editing.md`, *Watermarks and
//! backgrounds*.
//!
//! A word across every page, a seal in a corner, the letter paper a letter
//! stands on: one text, picture or page ([`WatermarkSource`]) drawn on the
//! pages of a document, over what they draw or under it. [`Watermark`] says
//! where and how, and puts it there.
//!
//! # Three forms
//!
//! What is shown is drawn once, on a form XObject (8.10) as large as it is by
//! itself. Where it is to be seen through, a second form makes a transparency
//! group of that (11.4), so that what is drawn twice in it is no darker. And
//! each page has a form that puts it in its place, the same one for pages that
//! are shown alike. That last one is what a page's content or a watermark
//! annotation (12.5.6.22) draws, and what carries the record
//! (`crate::marks`): so a watermark can be found again
//! ([`Watermark::recorded`]), laid otherwise with what it shows as it was, and
//! taken off, which leaves the page as it was.

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use tinker_pdf_cos::pages::{self, Page};
use tinker_pdf_cos::{
    jpeg_shape, ArchivalPart, ArchivalRefusal, CosDocument, Date, Dict, DocumentBuilder,
    DocumentEditor, ImageData, LayerUsage, ObjRef, Object, OpenError, PageElement, PageForm,
    PrintElement, Resolve, StampPlacement,
};

use crate::analysis::drawn_box;
use crate::marks::{self, DrawnBy, Entries, Mark, RecordedStyle, Said, Set};
use crate::pagination::PageSet;
use crate::pdfua::{self, UaPart};
use crate::placing::{are_parts, turn, Placing};
use crate::stamps::{
    alike, builder_for, form_around, part_pages, profile_of, shown_in, stamp_over, turned, InPlace,
    SHOWN,
};
use crate::typeset::TextStyle;
use crate::{Alignment, Artwork, Document, RenderOptions};

pub use crate::placing::Scale;

/// Where and how a watermark or a background is drawn on a document's pages.
///
/// ```
/// use tinker_pdf::typeset::{TextFont, TextStyle};
/// use tinker_pdf::watermark::{Scale, Watermark, WatermarkSource};
/// use tinker_pdf::{Date, Document, WriteOptions};
///
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
/// # let font = TextFont::new(std::fs::read(path)?)?;
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # for _ in 0..2 {
/// #     builder.add_page(300.0, 400.0, |_| {});
/// # }
/// # let document = Document::open(builder.finish())?;
/// let mut editor = document.editor();
///
/// let today = Date { year: 2026, month: 3, day: 9, ..Date::default() };
/// let mut watermark = Watermark::new(today);
/// watermark.rotation = 45.0;
/// watermark.scale = Scale::Within(0.8);
/// watermark.opacity = 0.25;
/// let source = WatermarkSource::Text {
///     text: "DRAFT",
///     style: &TextStyle::new(&font, 72.0),
///     color: Some([0.8, 0.1, 0.1]),
/// };
/// assert_eq!(watermark.add(&mut editor, source)?.pages, [0, 1]);
/// let draft = editor.save(&WriteOptions::default());
/// # assert!(Document::open(draft).is_ok());
/// # Ok(())
/// # }
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Watermark {
    /// The pages it is on.
    pub pages: PageSet,
    /// What of a page draws it.
    pub carrier: Carrier,
    /// When it is seen.
    pub occasion: Occasion,
    /// How large it is.
    pub scale: Scale,
    /// How far it is turned about its middle, in degrees, against the clock.
    pub rotation: f64,
    /// Where on the page it stands, as parts of the page's width and height
    /// from zero to one: at `[0.0, 0.0]` its lower left corner is the page's,
    /// at `[1.0, 1.0]` its upper right one, and at `[0.5, 0.5]` its middle.
    /// The corners of one that is turned are those of the box around it.
    pub at: [f64; 2],
    /// How far it is moved from there, in points: to the right, and up.
    pub offset: [f64; 2],
    /// How much of it is seen where it is drawn, from `0.0` for nothing to
    /// `1.0` for all.
    pub opacity: f64,
    /// The day it is put there, which its record says: nothing here asks a
    /// clock.
    pub date: Date,
}

/// What of a page draws a watermark.
///
/// A word that a reader of the document can hide, in a layer of its own:
///
/// ```
/// # use tinker_pdf::typeset::{TextFont, TextStyle};
/// # use tinker_pdf::watermark::{Carrier, Watermark, WatermarkSource};
/// # use tinker_pdf::{Date, Document, DocumentBuilder, StampPlacement};
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
/// # let font = TextFont::new(std::fs::read(path)?)?;
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(300.0, 400.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # let style = TextStyle::new(&font, 48.0);
/// # let draft = WatermarkSource::Text { text: "DRAFT", style: &style, color: None };
/// let mut watermark = Watermark::new(Date::default());
/// watermark.carrier = Carrier::Content {
///     placement: StampPlacement::Over,
///     layer: Some("Status".to_string()),
/// };
/// watermark.add(&mut editor, draft)?;
/// let document = Document::open(editor.save(&Default::default()))?;
/// let layers = document.layers();
/// assert_eq!((layers.len(), layers[0].name.as_str()), (1, "Status"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Carrier {
    /// The page's content, as an artifact of its own (14.8.2.2), which is no
    /// part of what the page says.
    Content {
        /// Whether it is over what the page draws or under it.
        placement: StampPlacement,
        /// The name of the layer (8.11) it is in, which a reader can hide and
        /// show: one for all the pages. `None` for no layer, but for a
        /// watermark that is seen on one [`Occasion`] alone, whose layer is
        /// then named `Watermark`.
        layer: Option<String>,
    },
    /// A watermark annotation of the page (12.5.6.22), over what it draws.
    ///
    /// It says how it is to be placed on paper of any size (`/FixedPrint`):
    /// as large as it is, however the page is scaled to fit, and at the same
    /// part of the paper as of the page.
    Annotation,
}

/// When a watermark is seen.
///
/// ```
/// # use tinker_pdf::watermark::{Occasion, Watermark, WatermarkSource};
/// # use tinker_pdf::{Date, Document, DocumentBuilder, ImageData, RenderOptions, Usage};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(30.0, 40.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # let seal = ImageData::Gray8 { width: 2, height: 1, data: &[0, 128] };
/// // A seal for the printed copies, which nobody sees on a screen.
/// let mut watermark = Watermark::new(Date::default());
/// watermark.occasion = Occasion::Printed;
/// watermark.add(&mut editor, WatermarkSource::Image(&seal))?;
/// let document = Document::open(editor.save(&Default::default()))?;
/// let page = document.page(0).ok_or("no page")?;
/// let is_seen = |usage: Usage| {
///     let options = RenderOptions { usage: Some(usage), ..RenderOptions::default() };
///     page.render(&options).data.iter().any(|sample| *sample != 255)
/// };
/// assert!(is_seen(Usage::Print) && !is_seen(Usage::View));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Occasion {
    /// On a screen and on paper.
    #[default]
    Always,
    /// On a screen, and not on paper.
    Viewed,
    /// On paper, and not on a screen.
    Printed,
}

/// What a watermark shows.
///
/// A picture, as large as covers the page and nearly white, and another document's page in a
/// corner:
///
/// ```
/// # use tinker_pdf::watermark::{Scale, Watermark, WatermarkSource};
/// # use tinker_pdf::{Artwork, Date, Document, DocumentBuilder, ImageData};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(300.0, 400.0, |page| page.fill_rect(20.0, 20.0, 100.0, 100.0, 0.5));
/// # let document = Document::open(builder.finish())?;
/// # let mut editor = document.editor();
/// # let photo = ImageData::Gray8 { width: 2, height: 1, data: &[0, 128] };
/// # let seal = Artwork::page(&document, 0).ok_or("no page")?;
/// let today = Date { year: 2026, month: 3, day: 9, ..Date::default() };
/// let mut watermark = Watermark { opacity: 0.1, ..Watermark::background(today) };
/// watermark.add(&mut editor, WatermarkSource::Image(&photo))?;
///
/// watermark = Watermark { at: [1.0, 1.0], ..Watermark::new(today) };
/// watermark.scale = Scale::Within(0.2);
/// watermark.add(&mut editor, WatermarkSource::Artwork(&seal))?;
/// assert_eq!(Watermark::recorded(&editor).len(), 2);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy)]
#[non_exhaustive]
pub enum WatermarkSource<'a> {
    /// A text, a line for each paragraph in it, the lines set to the middle.
    Text {
        /// The text.
        text: &'a str,
        /// What it is set in.
        style: &'a TextStyle,
        /// Its colour, as red, green and blue from zero to one: `None` for
        /// black.
        color: Option<[f64; 3]>,
    },
    /// An image.
    Image(&'a ImageData<'a>),
    /// A page of a document, or an SVG.
    Artwork(&'a Artwork),
}

/// What a watermark that is on a document's pages shows, as its record says.
///
/// What the watermarks of a document say, of one that anybody may have put there:
///
/// ```
/// # use tinker_pdf::typeset::{TextFont, TextStyle};
/// # use tinker_pdf::watermark::{RecordedSource, Watermark, WatermarkSource};
/// # use tinker_pdf::{Date, Document, DocumentBuilder};
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
/// # let font = TextFont::new(std::fs::read(path)?)?;
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(300.0, 400.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # let style = TextStyle::new(&font, 48.0);
/// # let draft = WatermarkSource::Text { text: "DRAFT", style: &style, color: None };
/// # Watermark::new(Date::default()).add(&mut editor, draft)?;
/// # let document = Document::open(editor.save(&Default::default()))?;
/// let marks = Watermark::recorded(&document.editor());
/// let words = marks.into_iter().filter_map(|mark| match mark.shows {
///     RecordedSource::Text { text, style, .. } => Some((text, style.size)),
///     _ => None,
/// });
/// assert_eq!(words.collect::<Vec<_>>(), [("DRAFT".to_string(), 48.0)]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum RecordedSource {
    /// A text.
    Text {
        /// The text.
        text: String,
        /// What it is set in.
        style: RecordedStyle,
        /// Its colour, where it is not black.
        color: Option<[f64; 3]>,
    },
    /// An image.
    Image,
    /// A page, or an SVG.
    Artwork,
}

/// What [`Watermark::add`] put on a document's pages.
///
/// ```
/// # use tinker_pdf::typeset::{TextFont, TextStyle};
/// # use tinker_pdf::watermark::{Watermark, WatermarkSource, Watermarked};
/// # use tinker_pdf::{Date, Document, DocumentBuilder};
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
/// # let font = TextFont::new(std::fs::read(path)?)?;
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(300.0, 400.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// // `font` has an A, and no other letter.
/// let style = TextStyle::new(&font, 48.0);
/// let source = WatermarkSource::Text { text: "A B", style: &style, color: None };
/// let done: Watermarked = Watermark::new(Date::default()).add(&mut editor, source)?;
/// assert_eq!((done.pages, done.missing), (vec![0], vec!['B']));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Watermarked {
    /// The pages that have it, by their places.
    pub pages: Vec<u32>,
    /// The characters of a text no font of its style has a glyph for, each
    /// once: each is drawn as its font's `.notdef` glyph.
    pub missing: Vec<char>,
}

/// Why nothing was put on a document's pages, and nothing of it was changed.
///
/// ```
/// # use tinker_pdf::watermark::{Watermark, WatermarkError, WatermarkSource};
/// # use tinker_pdf::{Date, Document, DocumentBuilder, ImageData};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(300.0, 400.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # let seal = ImageData::Gray8 { width: 2, height: 1, data: &[0, 128] };
/// let mut watermark = Watermark::new(Date::default());
/// watermark.opacity = 25.0; // of a hundred, where 1.0 is all there is
/// let refused = watermark.add(&mut editor, WatermarkSource::Image(&seal));
/// assert!(matches!(refused, Err(WatermarkError::Setting("opacity"))));
/// // Two samples said, and one given.
/// let cut = ImageData::Gray8 { width: 2, height: 1, data: &[0] };
/// let refused = Watermark::new(Date::default()).add(&mut editor, WatermarkSource::Image(&cut));
/// assert!(matches!(refused, Err(WatermarkError::Source)));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug)]
#[non_exhaustive]
pub enum WatermarkError {
    /// A setting is no number a watermark can be drawn with, or outside what
    /// it may be: which one.
    ///
    /// Remedy: give the setting that is named a value that a watermark can
    /// have.
    Setting(&'static str),
    /// There is nothing to draw: a text without a letter, a size nothing can be
    /// set at, an image that is not what it says it is, or a record that no
    /// longer has what it showed.
    ///
    /// Remedy: give a text with letters in it, or a whole picture.
    Source,
    /// The document claims to be PDF/A, and what was to be drawn is not
    /// allowed in one: what the builder refuses.
    Refused(Vec<ArchivalRefusal>),
    /// The document claims to keep to a standard that does not allow a
    /// watermark by this [`Carrier`], or on this [`Occasion`].
    ///
    /// Remedy: draw the watermark another way (`watermark::Carrier`,
    /// `watermark::Occasion`), or take the claim out of the document's
    /// metadata.
    Claim {
        /// The standard, `ISO 19005-2`.
        standard: &'static str,
        /// The clause of it that says so, `6.9`.
        clause: &'static str,
    },
    /// The document as the editor has it could not be read, or something of the artwork
    /// has not arrived ([`OpenError::SourceUnavailable`]).
    Unreadable(OpenError),
    /// A page could not be drawn on.
    ///
    /// Remedy: repair the document first (`Document::repaired`), or open a
    /// whole copy of it.
    Page,
}

impl core::fmt::Display for WatermarkError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            WatermarkError::Setting(which) => {
                write!(f, "a watermark cannot be drawn with this {which}")
            }
            WatermarkError::Source => f.write_str("there is nothing to draw as a watermark"),
            WatermarkError::Refused(refusals) => {
                f.write_str("the document's archival profile refuses the watermark")?;
                for refusal in refusals {
                    write!(f, "; {refusal}")?;
                }
                Ok(())
            }
            WatermarkError::Claim { standard, clause } => write!(
                f,
                "the document claims to keep to {standard}, whose {clause} does not allow such a \
                 watermark"
            ),
            WatermarkError::Unreadable(error) => {
                write!(f, "the document cannot be read: {error}")
            }
            WatermarkError::Page => f.write_str("a page cannot be drawn on"),
        }
    }
}

impl std::error::Error for WatermarkError {}

/// A watermark a document's pages have, as it was put there:
/// [`Watermark::recorded`].
///
/// What says that a contract is a draft says that it is signed, and is then taken off:
///
/// ```
/// # use tinker_pdf::typeset::{TextFont, TextStyle};
/// # use tinker_pdf::watermark::{RecordedWatermark, Watermark, WatermarkSource};
/// # use tinker_pdf::{Date, Document, DocumentBuilder};
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
/// # let font = TextFont::new(std::fs::read(path)?)?;
/// # let style = TextStyle::new(&font, 48.0);
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(300.0, 400.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # let draft = WatermarkSource::Text { text: "DRAFT", style: &style, color: None };
/// # Watermark::new(Date::default()).add(&mut editor, draft)?;
/// let was: RecordedWatermark = Watermark::recorded(&editor).pop().ok_or("no watermark")?;
/// let settings = Watermark { rotation: 30.0, ..was.settings.clone() };
/// let signed = WatermarkSource::Text { text: "SIGNED", style: &style, color: None };
/// assert_eq!(was.replace(&mut editor, &settings, Some(signed))?.pages, [0]);
///
/// let now = Watermark::recorded(&editor).pop().ok_or("no watermark")?;
/// assert_eq!(now.settings.rotation, 30.0);
/// now.remove(&mut editor);
/// assert!(Watermark::recorded(&editor).is_empty());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct RecordedWatermark {
    /// Where and how it is drawn.
    pub settings: Watermark,
    /// What it shows.
    pub shows: RecordedSource,
    /// The pages that have it, by their places when this was read.
    pub pages: Vec<u32>,
    set: Set,
}

impl Watermark {
    /// A watermark over what every page draws: upright in the middle, as large
    /// as it is by itself, hiding what is under it, and in no layer.
    #[must_use]
    pub fn new(date: Date) -> Watermark {
        Watermark {
            pages: PageSet::default(),
            carrier: Carrier::Content {
                placement: StampPlacement::Over,
                layer: None,
            },
            occasion: Occasion::Always,
            scale: Scale::Times(1.0),
            rotation: 0.0,
            at: [0.5; 2],
            offset: [0.0; 2],
            opacity: 1.0,
            date,
        }
    }

    /// A background: the same under what every page draws, and as large as
    /// covers it.
    ///
    /// ```
    /// # use tinker_pdf::watermark::{Watermark, WatermarkSource};
    /// # use tinker_pdf::{Artwork, Date, Document, DocumentBuilder};
    /// # let made = |high: f64, grey: f64| {
    /// #     let mut builder = DocumentBuilder::new();
    /// #     builder.add_page(30.0, 40.0, |page| page.fill_rect(0.0, 0.0, 30.0, high, grey));
    /// #     Document::open(builder.finish())
    /// # };
    /// # let (letter, paper) = (made(20.0, 0.0)?, made(40.0, 0.5)?);
    /// // A letter whose lower half is black, on grey paper.
    /// let paper = Artwork::page(&paper, 0).ok_or("no page")?;
    /// let mut editor = letter.editor();
    /// Watermark::background(Date::default()).add(&mut editor, WatermarkSource::Artwork(&paper))?;
    /// let document = Document::open(editor.save(&Default::default()))?;
    /// let picture = document.page(0).ok_or("no page")?.render(&Default::default());
    /// let (above, below) = (picture.data[0], picture.data[picture.data.len() - 4]);
    /// assert!(above > 100 && above < 160, "the paper is seen where the letter is bare");
    /// assert_eq!(below, 0, "and is under it where it is not");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn background(date: Date) -> Watermark {
        Watermark {
            carrier: Carrier::Content {
                placement: StampPlacement::Under,
                layer: None,
            },
            scale: Scale::Cover,
            ..Watermark::new(date)
        }
    }

    /// Draws what `source` shows on the pages of `editor`'s document.
    ///
    /// It stands as the page is shown, whatever its `/Rotate` and its crop box
    /// are, and what it shows is written once for all of them. Under a page
    /// that paints a ground of its own, as a scanned one does, nothing of it
    /// is seen.
    ///
    /// # Errors
    ///
    /// [`WatermarkError`], and then nothing was changed.
    pub fn add(
        &self,
        editor: &mut DocumentEditor,
        source: WatermarkSource<'_>,
    ) -> Result<Watermarked, WatermarkError> {
        let _entry = editor.enter("watermark::Watermark::add");
        editor.transaction(|editor| lay(editor, self, Some(source), None))
    }

    /// The watermarks and backgrounds [`Watermark::add`] has put on the pages
    /// of `editor`'s document, whichever editor's that was: one for each time
    /// it did, in the order of the first pages they are on.
    ///
    /// ```
    /// # use tinker_pdf::watermark::{Watermark, WatermarkSource};
    /// # use tinker_pdf::{Date, Document, DocumentBuilder, ImageData};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(300.0, 400.0, |_| {});
    /// # let mut editor = Document::open(builder.finish())?.editor();
    /// # let seal = ImageData::Gray8 { width: 2, height: 1, data: &[0, 128] };
    /// # for day in [9, 12] {
    /// #     let date = Date { year: 2026, month: 3, day, ..Date::default() };
    /// #     Watermark::new(date).add(&mut editor, WatermarkSource::Image(&seal))?;
    /// # }
    /// // Every watermark that was put on the document before the tenth of March goes.
    /// for mark in Watermark::recorded(&editor) {
    ///     if (mark.settings.date.month, mark.settings.date.day) < (3, 10) {
    ///         mark.remove(&mut editor);
    ///     }
    /// }
    /// let left = Watermark::recorded(&editor);
    /// assert_eq!(left.iter().map(|mark| mark.settings.date.day).collect::<Vec<_>>(), [12]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn recorded(editor: &DocumentEditor) -> Vec<RecordedWatermark> {
        let sets = marks::sets(editor, KIND).into_iter();
        let read = sets.map(|set| {
            let said = Said::of(editor, &set.made);
            RecordedWatermark {
                settings: Watermark::of(&said),
                shows: said
                    .within(b"Shows", RecordedSource::of)
                    .unwrap_or(RecordedSource::Artwork),
                pages: set.pages(),
                set,
            }
        });
        read.collect()
    }

    /// Whether every setting is a number it can be drawn with, and which is
    /// not.
    fn check(&self) -> Result<(), WatermarkError> {
        let settings = [
            ("opacity", (0.0..=1.0).contains(&self.opacity)),
            ("rotation", self.rotation.is_finite()),
            ("place", are_parts(self.at)),
            ("offset", self.offset.iter().all(|by| by.is_finite())),
            ("scale", self.scale.is_a_size()),
        ];
        match settings.into_iter().find(|(_, usable)| !usable) {
            Some((which, _)) => Err(WatermarkError::Setting(which)),
            None => Ok(()),
        }
    }

    /// Whether what `document` claims of itself allows a watermark like this.
    fn allowed(&self, document: &Arc<CosDocument>) -> Result<(), WatermarkError> {
        let claim = |standard, clause| Err(WatermarkError::Claim { standard, clause });
        let limited = self.occasion != Occasion::Always;
        let annotation = self.carrier == Carrier::Annotation;
        if let Some(profile) = profile_of(document) {
            // Without an output intent nothing says what colours a page of
            // these parts is blended in (ISO 19005-2, 6.2.10), and part 1 has
            // no blending at all.
            let unblended =
                profile.part == ArchivalPart::One || profile.destination_profile.is_empty();
            if self.opacity < 1.0 && unblended {
                let feature = "ca";
                let refusal = ArchivalRefusal::Transparency { feature };
                return Err(WatermarkError::Refused(vec![refusal]));
            }
            // An annotation is on every occasion or it is none of an archival
            // document's (6.3.2), which has no layer that comes and goes by
            // itself before its part 4.
            match (profile.part, annotation) {
                (ArchivalPart::One, true) => return claim("ISO 19005-1", "6.5.2"),
                (ArchivalPart::One, false) if self.layer().is_some() => {
                    let refusal = ArchivalRefusal::OptionalContent;
                    return Err(WatermarkError::Refused(vec![refusal]));
                }
                (ArchivalPart::Two, true) if limited => return claim("ISO 19005-2", "6.3.2"),
                (ArchivalPart::Three, true) if limited => return claim("ISO 19005-3", "6.3.2"),
                (ArchivalPart::Four, true) if limited => return claim("ISO 19005-4", "6.3.2"),
                (ArchivalPart::Two, false) if limited => return claim("ISO 19005-2", "6.9"),
                (ArchivalPart::Three, false) if limited => return claim("ISO 19005-3", "6.9"),
                _ => {}
            }
        }
        // ISO 14289-1 wants every annotation in the document's structure,
        // where what is no part of its content has no place.
        if annotation && pdfua::claimed_part(document) == Some(UaPart::One) {
            return claim("ISO 14289-1", "7.18.1");
        }
        Ok(())
    }

    /// The layer it is in, where it is in one.
    fn layer(&self) -> Option<Layer> {
        let Carrier::Content { placement, layer } = &self.carrier else {
            return None;
        };
        let states = match self.occasion {
            Occasion::Always => None,
            Occasion::Viewed => Some((true, false)),
            Occasion::Printed => Some((false, true)),
        };
        if layer.is_none() && states.is_none() {
            return None;
        }
        Some(Layer {
            name: layer.clone().unwrap_or_else(|| "Watermark".to_owned()),
            visible: states.is_none_or(|(viewed, _)| viewed),
            usage: LayerUsage {
                view: states.map(|(viewed, _)| viewed),
                print: states.map(|(_, printed)| printed),
                element: Some(match placement {
                    StampPlacement::Over => PageElement::Foreground,
                    StampPlacement::Under => PageElement::Background,
                }),
                printed: states.map(|_| PrintElement::Watermark),
                ..LayerUsage::default()
            },
        })
    }

    /// Whether what drew `before`, `by` of a page's, can draw this.
    fn draws_as(&self, before: &Watermark, by: &DrawnBy) -> bool {
        let placement = |carrier: &Carrier| match carrier {
            Carrier::Content { placement, .. } => Some(*placement),
            Carrier::Annotation => None,
        };
        let now = placement(&self.carrier);
        now == placement(&before.carrier)
            && match by {
                DrawnBy::Content(_) => now.is_some(),
                DrawnBy::Annotation(_) => now.is_none(),
            }
    }

    /// Whether it is a background: under all that a page draws, and as large.
    fn is_background(&self) -> bool {
        let under = |carrier: &Carrier| match carrier {
            Carrier::Content { placement, .. } => *placement == StampPlacement::Under,
            Carrier::Annotation => false,
        };
        self.scale == Scale::Cover && under(&self.carrier)
    }

    /// What the dictionary of a set says of itself, but for what it shows.
    fn made(&self, editor: &DocumentEditor) -> Dict {
        let mut made = Entries::new(editor);
        made.name(b"Kind", KIND);
        self.pages.write(&mut made);
        match &self.carrier {
            Carrier::Annotation => made.name(b"Carrier", b"Annotation"),
            Carrier::Content { placement, layer } => {
                made.name(
                    b"Carrier",
                    match placement {
                        StampPlacement::Over => b"Over",
                        StampPlacement::Under => b"Under",
                    },
                );
                if let Some(layer) = layer {
                    made.text(b"Layer", layer);
                }
            }
        }
        match self.occasion {
            Occasion::Always => {}
            Occasion::Viewed => made.name(b"Occasion", b"View"),
            Occasion::Printed => made.name(b"Occasion", b"Print"),
        }
        match self.scale {
            Scale::Times(factor) => made.put(b"Times", Object::Real(factor)),
            Scale::Within(part) => made.put(b"Within", Object::Real(part)),
            Scale::Cover => made.name(b"Scale", b"Cover"),
        }
        made.put(b"Rotation", Object::Real(self.rotation));
        made.numbers(b"At", &self.at);
        made.numbers(b"Offset", &self.offset);
        made.put(b"Opacity", Object::Real(self.opacity));
        made.date(b"Date", self.date);
        made.dict
    }

    /// The same read back.
    fn of(said: &Said<'_>) -> Watermark {
        let mut settings = Watermark::new(said.date(b"Date").unwrap_or_default());
        settings.pages = PageSet::read(said);
        let content = |placement| Carrier::Content {
            placement,
            layer: said.text(b"Layer"),
        };
        settings.carrier = match said.name(b"Carrier").as_deref() {
            Some(b"Annotation") => Carrier::Annotation,
            Some(b"Under") => content(StampPlacement::Under),
            _ => content(StampPlacement::Over),
        };
        settings.occasion = match said.name(b"Occasion").as_deref() {
            Some(b"View") => Occasion::Viewed,
            Some(b"Print") => Occasion::Printed,
            _ => Occasion::Always,
        };
        let part = said.number(b"Within").map(Scale::Within);
        settings.scale = match (said.number(b"Times"), said.name(b"Scale").as_deref()) {
            (Some(factor), _) => Scale::Times(factor),
            (None, Some(b"Cover")) => Scale::Cover,
            _ => part.unwrap_or(settings.scale),
        };
        settings.rotation = said.number(b"Rotation").unwrap_or_default();
        settings.at = said.numbers(b"At").unwrap_or(settings.at);
        settings.offset = said.numbers(b"Offset").unwrap_or_default();
        settings.opacity = said.number(b"Opacity").unwrap_or(settings.opacity);
        settings
    }
}

impl RecordedWatermark {
    /// Has it drawn as `with` says, showing `source`, or what it shows now
    /// where that is `None`: on a page that has it, where it was in the order
    /// the page is drawn in, if it is still over or under what the page draws;
    /// on the pages of `with` that had none, as [`Watermark::add`] does; and on
    /// no other page.
    ///
    /// # Errors
    ///
    /// [`WatermarkError`], and then nothing was changed.
    pub fn replace(
        self,
        editor: &mut DocumentEditor,
        with: &Watermark,
        source: Option<WatermarkSource<'_>>,
    ) -> Result<Watermarked, WatermarkError> {
        let _entry = editor.enter("watermark::RecordedWatermark::replace");
        editor.transaction(|editor| lay(editor, with, source, Some(&self)))
    }

    /// Takes it off the pages, which are then what they were without it, and
    /// its layer out of the document, unless something else is in it by now.
    pub fn remove(self, editor: &mut DocumentEditor) {
        let _entry = editor.enter("watermark::RecordedWatermark::remove");
        self.set.remove(editor);
        if let Some(group) = self.group(editor) {
            without_layer(editor, group);
        }
    }

    /// The optional content group of the layer it is in.
    fn group(&self, editor: &DocumentEditor) -> Option<ObjRef> {
        self.set.made.get_ref(editor.intern(b"Group"))
    }
}

impl RecordedSource {
    fn of(said: &Said<'_>) -> RecordedSource {
        match said.name(b"Kind").as_deref() {
            Some(b"Text") => RecordedSource::Text {
                text: said.text(b"Text").unwrap_or_default(),
                style: said.style(),
                color: said.numbers(b"Color"),
            },
            Some(b"Image") => RecordedSource::Image,
            _ => RecordedSource::Artwork,
        }
    }
}

/// What a set of watermarks is by its record.
const KIND: &[u8] = b"Watermark";

/// How much paper is left around a text it is not known yet how much of its
/// letters cover, in ems: more than any letter leans out of its line, or marks
/// stand on one another.
const ROOM: f64 = 100.0;

/// The layer a watermark is in.
#[derive(PartialEq)]
struct Layer {
    name: String,
    /// Whether it is shown where a reader knows of no occasion.
    visible: bool,
    usage: LayerUsage,
}

/// Takes the layer whose group is `group` out of the document, where nothing
/// but its lists of layers names it.
fn without_layer(editor: &mut DocumentEditor, group: ObjRef) {
    let _ = editor.transaction(|editor| {
        let alone = editor.remove_layer(group) && editor.delete_unreached(&[group]) > 0;
        alone.then_some(()).ok_or(())
    });
}

/// What is shown, as it is by itself: its lower left corner at the origin.
struct Shown {
    drawn: Drawn,
    /// How wide and how high it is.
    size: [f64; 2],
    /// The box of the forms that draw it: a left, a bottom, a right and a top.
    /// It is larger than what is in it, whose own edges are then the only ones
    /// a pixel is parted by.
    bounds: [f64; 4],
    /// What the record says of it.
    says: Dict,
}

/// Where what is shown was drawn.
enum Drawn {
    /// On the one page of a document made for it, so far from its lower left
    /// corner.
    Apart {
        made: Document,
        room: f64,
        /// Whether it is an encrypted document's.
        encrypted: bool,
    },
    /// On a form of the document's own.
    Here(ObjRef),
}

impl Shown {
    /// Draws `source` with `builder`, which is one for the pages of `editor`'s
    /// document.
    fn new(
        editor: &DocumentEditor,
        mut builder: DocumentBuilder,
        source: WatermarkSource<'_>,
        missing: &mut Vec<char>,
    ) -> Result<Shown, WatermarkError> {
        let refused = |builder: &DocumentBuilder| match builder.refusals() {
            [] => WatermarkError::Source,
            refusals => WatermarkError::Refused(refusals.to_vec()),
        };
        let mut says = Entries::new(editor);
        let mut text_size = None;
        let (width, height) = match source {
            WatermarkSource::Text { text, style, color } => {
                let sizes = [style.size, style.leading.unwrap_or(style.size)];
                if !(style.size > 0.0 && sizes.iter().all(|size| size.is_finite())) {
                    return Err(WatermarkError::Source);
                }
                let endless = f64::INFINITY;
                let width = style.fill(text, endless, endless, Alignment::Left).width();
                let filled = style.fill(text, width, endless, Alignment::Center);
                let height = filled.height();
                // Paper no letter leans out of, wherever it is to be cut.
                let room = ROOM * style.size;
                let paper = [width + 2.0 * room, height + 2.0 * room];
                let drawn = width > 0.0 && height > 0.0;
                if !(drawn && paper.iter().all(|side| side.is_finite())) {
                    return Err(WatermarkError::Source);
                }
                *missing = filled.missing();
                says.name(b"Kind", b"Text");
                says.text(b"Text", text);
                says.style(style);
                if let Some(color) = color {
                    says.numbers(b"Color", &color);
                }
                text_size = Some(style.size);
                let mut page = builder.begin_page(paper[0], paper[1]);
                let colored = color.is_none_or(|[r, g, b]| page.set_fill_rgb(r, g, b));
                let at = [1.0, 0.0, 0.0, 1.0, room, room + height];
                let drawn = colored && filled.draw(&mut builder, &mut page, at);
                builder.push_page(page);
                if !drawn {
                    return Err(refused(&builder));
                }
                (width, height)
            }
            WatermarkSource::Image(image) => {
                says.name(b"Kind", b"Image");
                let (width, height) = pixels(image).ok_or(WatermarkError::Source)?;
                if !builder.add_image(SHOWN, image) {
                    return Err(refused(&builder));
                }
                (width, height)
            }
            WatermarkSource::Artwork(artwork) => {
                says.name(b"Kind", b"Artwork");
                let read = artwork.read_from_now();
                if !artwork.add_to(&mut builder, SHOWN) {
                    let miss = read.missed().map(OpenError::SourceUnavailable);
                    let miss = miss.map(WatermarkError::Unreadable);
                    return Err(miss.unwrap_or_else(|| refused(&builder)));
                }
                artwork.size()
            }
        };
        if !(width > 0.0 && height > 0.0) {
            return Err(WatermarkError::Source);
        }
        let (room, beyond) = match text_size {
            Some(size) => (ROOM * size, size),
            None => {
                let beyond = width.max(height) / 8.0;
                let mut page = builder.begin_page(width + 2.0 * beyond, height + 2.0 * beyond);
                page.image(SHOWN, beyond, beyond, width, height);
                builder.push_page(page);
                (beyond, beyond)
            }
        };
        let encrypted = builder.holds_encrypted();
        let made = Document::open(builder.finish()).map_err(|_| WatermarkError::Source)?;
        let mut bounds = [0.0, 0.0, width, height];
        if text_size.is_some() {
            // What its letters cover, some of which may lean out of the box
            // their advances make, and which is nothing where all are spaces.
            // One that no face is at hand for covers its em: a reader that has
            // the face draws it.
            let page = made.page(0).ok_or(WatermarkError::Source)?;
            let drawn = drawn_box(&page, &RenderOptions::default());
            let [x0, y0, x1, y1] = drawn.ok_or(WatermarkError::Source)?;
            let [left, bottom, right, top] = bounds;
            bounds = [
                left.min(x0 - room),
                bottom.min(y0 - room),
                right.max(x1 - room),
                top.max(y1 - room),
            ];
        }
        let [left, bottom, right, top] = bounds;
        let bounds = [left - beyond, bottom - beyond, right + beyond, top + beyond];
        says.numbers(b"Extent", &[width, height]);
        says.numbers(b"Bounds", &bounds);
        Ok(Shown {
            drawn: Drawn::Apart {
                made,
                room,
                encrypted,
            },
            size: [width, height],
            bounds,
            says: says.dict,
        })
    }

    /// The form of `editor`'s document that draws it.
    fn form(&mut self, editor: &mut DocumentEditor) -> Option<ObjRef> {
        let form = match &self.drawn {
            Drawn::Here(form) => return Some(*form),
            Drawn::Apart {
                made,
                room,
                encrypted,
            } => {
                if *encrypted {
                    editor.note_encrypted_source();
                }
                let mut entries = Entries::new(editor);
                entries.numbers(b"BBox", &self.bounds.map(|side| side + room));
                let page = PageForm {
                    page: 0,
                    matrix: Some([1.0, 0.0, 0.0, 1.0, -room, -room]),
                    entries: entries.dict,
                };
                editor.import_pages_as_forms(made.cos(), &[page])?.pop()?
            }
        };
        self.says.insert(editor.intern(b"Form"), Object::Ref(form));
        self.drawn = Drawn::Here(form);
        Some(form)
    }

    /// What the watermark `had` shows, as it was drawn then.
    fn kept(editor: &DocumentEditor, had: &RecordedWatermark) -> Option<Shown> {
        let says = Resolve::resolve_key(editor, &had.set.made, editor.intern(b"Shows"));
        let says = says.as_dict()?.clone();
        let said = Said::of(editor, &says);
        let size: [f64; 2] = said.numbers(b"Extent")?;
        let bounds: [f64; 4] = said.numbers(b"Bounds")?;
        let numbers = size.iter().chain(&bounds).all(|number| number.is_finite());
        if !numbers || size.iter().any(|extent| *extent <= 0.0) {
            return None;
        }
        let form = says.get_ref(editor.intern(b"Form"))?;
        let object = Resolve::get(editor, form).ok()?;
        let dict = match object.as_ref() {
            Object::Stream(stream) => &stream.dict,
            other => other.as_dict()?,
        };
        let kind = Said::of(editor, dict).name(b"Subtype");
        (kind.as_deref() == Some(b"Form")).then_some(Shown {
            drawn: Drawn::Here(form),
            size,
            bounds,
            says,
        })
    }
}

/// How many pixels an image has across and down.
fn pixels(image: &ImageData<'_>) -> Option<(f64, f64)> {
    let (width, height) = match image {
        ImageData::Jpeg(bytes) => {
            let (width, height, _) = jpeg_shape(bytes)?;
            (width, height)
        }
        ImageData::Rgb8 { width, height, .. } | ImageData::Gray8 { width, height, .. } => {
            (*width, *height)
        }
        ImageData::Compressed(image) => (image.width, image.height),
        ImageData::Jbig2(image) => (image.width, image.height),
        _ => return None,
    };
    Some((f64::from(width), f64::from(height)))
}

/// Where a watermark is on a page as it is shown, from the corner at its lower
/// left.
struct Place {
    /// What takes it there from where it was drawn by itself.
    matrix: [f64; 6],
    /// The box around it: its left, bottom, right and top.
    bounds: [f64; 4],
    /// The box around the one its forms have.
    around: [f64; 4],
}

impl Place {
    /// `None` where a number does not say where it is.
    fn usable(self) -> Option<Place> {
        let mut numbers = self.matrix.iter().chain(&self.around);
        let usable = numbers.all(|number| number.is_finite());
        usable.then_some(self)
    }
}

impl Watermark {
    /// Where one of `shown`'s size is on `page`, in the units of the page's own
    /// space, each of which is `/UserUnit` points.
    fn place_on(&self, shown: &Shown, page: &Page) -> Option<Place> {
        let place = self.place(shown, page.size())?;
        let in_units = |points: f64| points / page.user_unit;
        let place = Place {
            matrix: place.matrix.map(in_units),
            bounds: place.bounds.map(in_units),
            around: place.around.map(in_units),
        };
        place.usable()
    }

    /// Where one of `shown`'s size is on a page shown as large as `page`, in
    /// points.
    fn place(&self, shown: &Shown, page: (f64, f64)) -> Option<Place> {
        let placing = Placing {
            scale: self.scale,
            turn: turn(self.rotation),
            at: self.at,
            offset: self.offset,
        };
        let matrix = placing.matrix(shown.size, [page.0, page.1]);
        let [width, height] = shown.size;
        let place = Place {
            matrix,
            bounds: turned([0.0, 0.0, width, height], matrix),
            around: turned(shown.bounds, matrix),
        };
        place.usable()
    }

    /// The property list of the artifact it is on a page (14.8.2.2.2), in
    /// `bounds` of the page's own space.
    fn artifact(&self, editor: &DocumentEditor, bounds: [f64; 4]) -> Dict {
        let mut list = Entries::new(editor);
        if self.is_background() {
            list.name(b"Type", b"Background");
            let edges = [&b"Left"[..], b"Bottom", b"Right", b"Top"];
            let edges = edges.map(|edge| Object::Name(editor.intern(edge)));
            list.put(b"Attached", Object::Array(edges.to_vec()));
        } else {
            list.name(b"Type", b"Pagination");
            list.name(b"Subtype", b"Watermark");
        }
        list.numbers(b"BBox", &bounds);
        list.dict
    }

    /// The annotation that draws `form` in `rect` of `page`, which is in the
    /// page's own space, and says `text`.
    fn annotation(
        &self,
        editor: &DocumentEditor,
        (form, rect): (ObjRef, [f64; 4]),
        page: &Page,
        text: Option<&str>,
    ) -> Dict {
        let mut annotation = Entries::new(editor);
        annotation.name(b"Type", b"Annot");
        annotation.name(b"Subtype", b"Watermark");
        annotation.numbers(b"Rect", &rect);
        // Table 165: 4 prints it, and 32 keeps it off the screen.
        let flags = match self.occasion {
            Occasion::Always => 4,
            Occasion::Viewed => 0,
            Occasion::Printed => 4 | 32,
        };
        annotation.put(b"F", Object::Int(flags));
        annotation.date(b"M", self.date);
        if let Some(text) = text {
            annotation.text(b"Contents", text);
        }
        annotation.within(b"AP", |states| states.put(b"N", Object::Ref(form)));
        // Which part of the paper it is at, across and up, as the page's own
        // space has them, and how far its corner is from there: what has it
        // where `/Rect` says on paper as large as the page's media.
        let [x, y] = self.at;
        let [across, up] = match page.rotation {
            90 => [1.0 - y, x],
            180 => [1.0 - x, 1.0 - y],
            270 => [y, 1.0 - x],
            _ => [x, y],
        };
        let media = page.media_box;
        let off = [
            rect[0] - media.x0 - across * (media.x1 - media.x0),
            rect[1] - media.y0 - up * (media.y1 - media.y0),
        ];
        annotation.within(b"FixedPrint", |print| {
            print.name(b"Type", b"FixedPrint");
            print.numbers(b"Matrix", &[1.0, 0.0, 0.0, 1.0, off[0], off[1]]);
            print.put(b"H", Object::Real(across));
            print.put(b"V", Object::Real(up));
        });
        annotation.dict
    }
}

/// A set of watermarks being laid.
struct Laying<'a> {
    settings: &'a Watermark,
    /// Where its dictionary is to be.
    set: ObjRef,
    /// What every page's form draws: the form of what is shown, or the group
    /// of it that is seen through.
    drawn: ObjRef,
    /// The text it is, where it is one.
    text: Option<String>,
    /// The optional content group of its layer.
    group: Option<ObjRef>,
    /// The form of every page that is shown as another is ([`alike`]).
    forms: HashMap<[u64; 6], ObjRef>,
    /// What the pages name no longer.
    gone: Vec<ObjRef>,
}

impl Laying<'_> {
    /// The form that has it in its `place` on `page`.
    fn form(&mut self, editor: &mut DocumentEditor, page: &Page, place: &Place) -> ObjRef {
        let shown = alike(page);
        if let Some(form) = self.forms.get(&shown) {
            return *form;
        }
        let place = InPlace {
            shown: self.drawn,
            matrix: place.matrix,
            bounds: place.around,
            opacity: self.settings.opacity,
            group: self.group,
            entries: marks::record(editor, self.set, KIND, self.settings.date),
        };
        let form = place.form(editor, page);
        self.forms.insert(shown, form);
        form
    }

    /// Has the page at `index` draw it, in the place of `old` where that is
    /// given. Returns whether it does.
    fn put(
        &mut self,
        editor: &mut DocumentEditor,
        index: u32,
        (page, place): &(Page, Place),
        old: Option<Mark>,
    ) -> bool {
        let form = self.form(editor, page, place);
        let own = shown_in(page.crop_box, page.rotation);
        match &self.settings.carrier {
            Carrier::Content { placement, .. } => {
                let bounds = turned(place.bounds, own);
                let list = self.settings.artifact(editor, bounds);
                let marked = Some((&b"Artifact"[..], &list));
                let over = old.and_then(|old| match old.by {
                    DrawnBy::Content(name) => Some(name),
                    DrawnBy::Annotation(_) => None,
                });
                let how = (*placement, marked);
                let old = stamp_over(editor, index, form, over.as_deref(), how);
                let drawn = old.is_some();
                self.gone.extend(old.into_iter().flatten());
                drawn
            }
            Carrier::Annotation => {
                let rect = turned(place.around, own);
                let text = self.text.as_deref();
                let dict = self.settings.annotation(editor, (form, rect), page, text);
                let Some((DrawnBy::Annotation(at), old)) = old.map(|old| (old.by, old.form)) else {
                    return editor.add_annotation(index, dict).is_some();
                };
                editor.put(at, Object::Dict(dict));
                self.gone.push(old);
                true
            }
        }
    }
}

/// Lays a watermark as `settings` say on the pages of `editor`'s document, in
/// the place of `had`, an older one: showing `source`, or what `had` shows.
fn lay(
    editor: &mut DocumentEditor,
    settings: &Watermark,
    source: Option<WatermarkSource<'_>>,
    had: Option<&RecordedWatermark>,
) -> Result<Watermarked, WatermarkError> {
    settings.check()?;
    let view = editor.view().map_err(WatermarkError::Unreadable)?;
    settings.allowed(&view)?;
    let mut laid = Watermarked::default();
    let mut shown = match source {
        Some(source) => Shown::new(editor, builder_for(&view), source, &mut laid.missing)?,
        None => had
            .and_then(|had| Shown::kept(editor, had))
            .ok_or(WatermarkError::Source)?,
    };

    // Where it is on each page, before any page is changed.
    let mut placed: BTreeMap<u32, (Page, Place)> = BTreeMap::new();
    for index in settings.pages.of(pages::count(&view)) {
        let Some(page) = pages::at(&view, index) else {
            continue;
        };
        let place = settings.place_on(&shown, &page);
        let place = place.ok_or(WatermarkError::Setting("scale"))?;
        placed.insert(index, (page, place));
    }
    laid.pages = placed.keys().copied().collect();
    part_pages(editor, &laid.pages);

    // What draws the older one on each page now: the first, where another
    // writer has made two of one.
    let mut over: HashMap<u32, Mark> = HashMap::new();
    let mut rest: Vec<Mark> = Vec::new();
    let before = had.map(|had| &had.settings);
    for mark in had.map(|had| had.set.again(editor)).unwrap_or_default() {
        let stays = before.is_some_and(|before| settings.draws_as(before, &mark.by));
        match over.entry(mark.index) {
            Entry::Vacant(free) if stays && placed.contains_key(&mark.index) => {
                free.insert(mark);
            }
            _ => rest.push(mark),
        }
    }

    // Its layer, which is the older one's where nothing about it is new.
    let layer = settings.layer().filter(|_| !placed.is_empty());
    let old = had.and_then(|had| had.group(editor));
    let same = before.is_some_and(|before| before.layer() == layer);
    let kept = old.filter(|group| {
        let held = Resolve::get(editor, *group).ok();
        same && held.is_some_and(|held| held.as_dict().is_some())
    });
    let group = layer.map(|layer| {
        kept.unwrap_or_else(|| editor.add_layer(&layer.name, layer.visible, &layer.usage))
    });

    let mut gone = Vec::new();
    if !placed.is_empty() {
        let form = shown.form(editor).ok_or(WatermarkError::Source)?;
        let drawn = match settings.opacity < 1.0 {
            true => {
                let group = |form: &mut Entries<'_>| {
                    form.within(b"Group", |group| {
                        group.name(b"S", b"Transparency");
                        group.put(b"I", Object::Bool(true));
                    });
                };
                form_around(editor, form, shown.bounds, Vec::new(), group, |_| {})
            }
            false => form,
        };
        let mut laying = Laying {
            settings,
            set: editor.allocate(),
            drawn,
            text: Said::of(editor, &shown.says).text(b"Text"),
            group,
            forms: HashMap::new(),
            gone: Vec::new(),
        };
        for (index, page) in &placed {
            if !laying.put(editor, *index, page, over.remove(index)) {
                return Err(WatermarkError::Page);
            }
        }
        let mut made = settings.made(editor);
        made.insert(editor.intern(b"Shows"), Object::Dict(shown.says));
        if let Some(group) = group {
            made.insert(editor.intern(b"Group"), Object::Ref(group));
        }
        editor.put(laying.set, Object::Dict(made));
        gone = laying.gone;
    }
    gone.extend(marks::lift(editor, &rest));
    editor.delete_unreached(&gone);
    if let Some(old) = old.filter(|old| group != Some(*old)) {
        without_layer(editor, old);
    }
    Ok(laid)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn editor() -> DocumentEditor {
        let bytes = b"%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
            2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n\
            trailer\n<< /Size 3 /Root 1 0 R >>\n%%EOF\n";
        let document = Document::open(bytes.to_vec()).expect("it opens");
        document.editor()
    }

    /// A quarter of a turn is one exactly, from whichever side it is come to.
    #[test]
    fn a_quarter_of_a_turn_is_exact() {
        for (degrees, turned) in [
            (0.0, (1.0, 0.0)),
            (-1e-20, (1.0, 0.0)),
            (720.0, (1.0, 0.0)),
            (90.0, (0.0, 1.0)),
            (-270.0, (0.0, 1.0)),
            (540.0, (-1.0, 0.0)),
            (-90.0, (0.0, -1.0)),
        ] {
            assert_eq!(turn(degrees), turned, "{degrees}");
        }
        let (cos, sin) = turn(-330.0);
        assert!((cos * cos - 0.75).abs() < 1e-12 && (sin - 0.5).abs() < 1e-12);
    }

    /// **However it is turned, what covers a page leaves no corner of it**, and
    /// what is to be within a part of the page is as large as that and no
    /// larger, and off the page at no side, wherever it stands.
    #[test]
    fn what_covers_a_page_covers_its_corners() {
        const NEAR: f64 = 1e-6;
        let sizes = [[300.0, 400.0], [400.0, 300.0], [90.0, 1000.0]];
        let turns = (0..24).map(|step| f64::from(step) * 15.0);
        for rotation in turns.chain([1.0, 89.5, 200.25]) {
            for (page, size, at) in sizes.iter().flat_map(|page| {
                let shapes = [[10.0, 10.0], [200.0, 20.0], [5.0, 500.0]].into_iter();
                let places = [[0.0, 0.0], [0.3, 0.9], [1.0, 1.0]];
                shapes.flat_map(move |size| places.map(|at| (*page, size, at)))
            }) {
                let why = format!("{size:?} at {at:?} of {page:?}, turned {rotation}");
                let [width, height] = size;
                let shown = Shown {
                    drawn: Drawn::Here(ObjRef::new(1, 0)),
                    size,
                    bounds: [-1.0, -1.0, width + 1.0, height + 1.0],
                    says: Dict::new(),
                };
                let place = |scale| {
                    let mut mark = Watermark::new(Date::default());
                    (mark.scale, mark.rotation, mark.at) = (scale, rotation, at);
                    mark.place(&shown, (page[0], page[1])).expect("a place")
                };

                let [a, b, c, d, e, f] = place(Scale::Cover).matrix;
                let area = a * d - b * c;
                for (x, y) in [
                    (0.0, 0.0),
                    (page[0], 0.0),
                    (0.0, page[1]),
                    (page[0], page[1]),
                ] {
                    // Where the corner is in what is shown.
                    let across = (d * (x - e) - c * (y - f)) / area;
                    let up = (a * (y - f) - b * (x - e)) / area;
                    let inside = |value: f64, extent: f64| {
                        (-NEAR * extent..=extent * (1.0 + NEAR)).contains(&value)
                    };
                    assert!(inside(across, width) && inside(up, height), "{why}");
                }

                let within = place(Scale::Within(0.5));
                let [left, bottom, right, top] = within.bounds;
                let parts = [(right - left) / page[0], (top - bottom) / page[1]];
                let larger = parts[0].max(parts[1]);
                assert!((larger - 0.5).abs() < NEAR, "{why}: {parts:?}");
                assert!(left > -NEAR && bottom > -NEAR, "{why}");
                assert!(right < page[0] + NEAR && top < page[1] + NEAR, "{why}");
                let [outer, under, beyond, over] = within.around;
                assert!(outer < left && under < bottom, "{why}");
                assert!(beyond > right && over > top, "{why}");
            }
        }
    }

    /// Only what covers the page under all it draws is its background.
    #[test]
    fn a_background_is_an_artifact_of_its_own_kind() {
        let editor = editor();
        let kinds = |mark: &Watermark| {
            let list = mark.artifact(&editor, [0.0, 0.0, 9.0, 9.0]);
            let said = Said::of(&editor, &list);
            let edges = Resolve::resolve_key(&editor, &list, editor.intern(b"Attached"));
            let edges = edges.as_array().map_or(0, <[Object]>::len);
            (said.name(b"Type"), said.name(b"Subtype"), edges)
        };
        let watermark = (Some(b"Pagination".to_vec()), Some(b"Watermark".to_vec()), 0);
        let mut mark = Watermark::background(Date::default());
        assert_eq!(kinds(&mark), (Some(b"Background".to_vec()), None, 4));
        mark.scale = Scale::Within(1.0);
        assert_eq!(kinds(&mark), watermark, "smaller than the page");
        mark = Watermark::new(Date::default());
        mark.scale = Scale::Cover;
        assert_eq!(kinds(&mark), watermark, "over the page");
    }

    /// A record is read for what it says, and what it does not say, or says
    /// in no way it is said in, is as a new watermark has it.
    #[test]
    fn a_record_is_read_for_what_it_says() {
        let editor = editor();
        let mut dict = Entries::new(&editor);
        let new = Watermark::new(Date::default());
        assert_eq!(Watermark::of(&Said::of(&editor, &dict.dict)), new);
        dict.name(b"Carrier", b"Under");
        dict.numbers(b"At", &[0.25]);
        dict.name(b"Scale", b"Large");
        dict.put(b"Opacity", Object::Bool(true));
        dict.put(b"Rotation", Object::Int(45));
        let content = Carrier::Content {
            placement: StampPlacement::Under,
            layer: None,
        };
        let read = Watermark {
            carrier: content,
            rotation: 45.0,
            ..new
        };
        assert_eq!(Watermark::of(&Said::of(&editor, &dict.dict)), read);
    }

    /// An image is as large as what it holds says, and none that says nothing.
    #[test]
    fn an_image_is_as_large_as_it_says() {
        let gray = ImageData::Gray8 {
            width: 3,
            height: 2,
            data: &[0; 6],
        };
        assert_eq!(pixels(&gray), Some((3.0, 2.0)));
        assert_eq!(pixels(&ImageData::Jpeg(b"no picture")), None);
    }
}
