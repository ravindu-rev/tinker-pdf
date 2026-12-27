//! A printer's marks round the pages of a document (14.11.3): what the paper is cut
//! by, what the plates are laid on each other by, and what is measured on it.
//!
//! Feature documentation: `docs/features/editing.md`, *Printer's marks*.
//!
//! A page that goes to a press is printed on paper that is larger than it, and cut:
//! its trim box is what is left of it, and its bleed box is as far as what it draws
//! goes past that, so that no paper is seen where a cut is not exact (14.11.2.1). The
//! marks stand outside both. [`PrintMarks`] says which, and [`PrintMarks::add`] works
//! out where each one is from the boxes of every page and puts it there.
//!
//! ```
//! use tinker_pdf::pagination::Tokens;
//! use tinker_pdf::print_marks::{PrintMark, PrintMarks};
//! use tinker_pdf::{Date, Document, DocumentBuilder, WriteOptions};
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let mut builder = DocumentBuilder::new();
//! builder.add_page(200.0, 300.0, |page| page.fill_rect(0.0, 0.0, 200.0, 40.0, 0.5));
//! let document = Document::open(builder.finish())?;
//! let mut editor = document.editor();
//!
//! let today = Date { year: 2026, month: 3, day: 9, ..Date::default() };
//! let marked = PrintMarks::new(Tokens::new(today)).add(&mut editor)?;
//! let page = &marked.pages[0];
//! // Eight lines, two at each corner, and the paper is larger by what they need.
//! assert_eq!(page.marks.iter().filter(|mark| mark.kind == PrintMark::Crop).count(), 8);
//! assert_eq!((page.trim.width(), page.trim.height()), (200.0, 300.0));
//! assert!(page.media.width() > 200.0 && page.media.height() > 300.0);
//! let printed = editor.save(&WriteOptions::default());
//! # assert!(Document::open(printed).is_ok());
//! # Ok(())
//! # }
//! ```

use std::collections::{BTreeSet, HashMap};
use std::fmt::Write as _;
use std::sync::Arc;

use tinker_pdf_cos::outline;
use tinker_pdf_cos::pages::{self, Page};
use tinker_pdf_cos::write::StreamData;
use tinker_pdf_cos::{
    ArchivalRefusal, CosDocument, DeviceSpace, Dict, DocumentEditor, Function, ObjRef, Object,
    OpenError, PageBoundary, PageForm, PageLayout, Rect, StampPlacement,
};

use crate::marks::{self, Entries};
use crate::pagination::{PageSet, TokenError, Tokens};
use crate::separations::{SpotDefinition, PROCESS_COLORANTS};
use crate::stamps::{as_shown, builder_for, part_pages, profile_of, stamp_over, to_shown, turned};
use crate::typeset::{TextBox, TextStyle};
use crate::{pdfx, Alignment};

mod inks;
mod plan;

use inks::Ink;
use plan::{around, Bounds, Drawing, Planned, Sheet};

/// The marks that pages are given, and how.
#[derive(Clone, Debug)]
pub struct PrintMarks {
    /// Which pages have them, and what the tokens of [`PrintMarks::information`] stand
    /// for.
    pub tokens: Tokens,
    /// What of a page they are.
    pub carrier: MarkCarrier,
    /// Two lines at each corner of the trim box, in line with its sides: what the
    /// paper is cut along.
    pub crop: bool,
    /// The same of the bleed box, half as long, on each side where that is not the
    /// trim box's.
    pub bleed: bool,
    /// A circle and a cross in the middle of each side, in every ink (8.6.6.4): what
    /// the plates are laid on each other by.
    pub registration: bool,
    /// Squares over the page in each ink that it is printed with: each ink by itself,
    /// what every two of cyan, magenta and yellow make and what the three do, and
    /// each ink in three quarters, a half and a quarter of its tint.
    pub color_bars: bool,
    /// A text under the page, or `None` for none.
    pub information: Option<MarkInformation>,
    /// How far outside the bleed box the marks begin, in points.
    pub offset: f64,
    /// How long a crop mark is, how large a target is, and how wide the squares of the
    /// colour bars are, in points. On a page that is narrower than three or four of
    /// them the last two are as much smaller.
    pub length: f64,
    /// How wide the lines are, in points.
    pub weight: f64,
}

/// What of a page a printer's marks are.
///
/// Marks for a program that prints pages without their annotations:
///
/// ```
/// # use tinker_pdf::pagination::Tokens;
/// # use tinker_pdf::print_marks::{MarkCarrier, PrintMarks};
/// # use tinker_pdf::{annotate, Date, Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 300.0, |_| {});
/// # let document = Document::open(builder.finish())?;
/// let annotations = |carrier: MarkCarrier| -> Result<usize, Box<dyn std::error::Error>> {
///     let mut editor = document.editor();
///     let marks = PrintMarks { carrier, ..PrintMarks::new(Tokens::new(Date::default())) };
///     assert!(!marks.add(&mut editor)?.pages[0].marks.is_empty());
///     Ok(annotate::on_page(&editor, 0).ok_or("no page")?.annotations.len())
/// };
/// assert!(annotations(MarkCarrier::Annotations)? > 0);
/// assert_eq!(annotations(MarkCarrier::Content)?, 0);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MarkCarrier {
    /// Annotations of the page (12.5.6.20), one for each mark, which is how PDF keeps
    /// them apart from what the page draws. They are printed, and they are drawn by
    /// whatever draws annotations.
    #[default]
    Annotations,
    /// The page's content, as an artifact of its own (14.8.2.2.2): for whatever draws
    /// no annotations.
    Content,
}

/// The text that [`PrintMarks::information`] puts under a page.
///
/// ```
/// # use tinker_pdf::pagination::Tokens;
/// # use tinker_pdf::print_marks::{MarkInformation, PrintMark, PrintMarks};
/// # use tinker_pdf::typeset::{TextFont, TextStyle};
/// # use tinker_pdf::{Date, Document, DocumentBuilder};
/// # let japanese = tinker_pdf::CharacterCollection {
/// #     registry: "Adobe".to_owned(),
/// #     ordering: "Japan1".to_owned(),
/// #     supplement: Some(6),
/// # };
/// # let font = TextFont::cjk(tinker_pdf::CjkFont::new("Ryumin-Light", &japanese)?);
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 300.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// // Under each page which file it is of, and which of its pages.
/// let mut tokens = Tokens::new(Date { year: 2026, month: 3, day: 9, ..Date::default() });
/// tokens.file = Some("cover.pdf".to_string());
/// let mut marks = PrintMarks::new(tokens);
/// let (text, style) = ("{file} {date} {page}/{pages}".to_string(), TextStyle::new(&font, 6.0));
/// marks.information = Some(MarkInformation { text, style });
/// let marked = marks.add(&mut editor)?;
/// let of = |kind: PrintMark| marked.pages[0].marks.iter().filter(move |mark| mark.kind == kind);
/// assert_eq!(of(PrintMark::PageInformation).count(), 1);
/// assert!(marked.missing.is_empty(), "the font has every letter of it");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug)]
pub struct MarkInformation {
    /// What it says: a text with the tokens of [`Tokens`] in it, `{file} {date}
    /// {page}/{pages}`.
    pub text: String,
    /// What it is set in. One that is longer than the page is wide goes on on the next
    /// line.
    pub style: TextStyle,
}

/// A kind of printer's mark.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PrintMark {
    /// A line that the paper is cut along.
    Crop,
    /// A line that says how far what the page draws goes past that.
    Bleed,
    /// A target that the plates are laid on each other by.
    RegistrationTarget,
    /// Squares of ink beside each other.
    ColorBar,
    /// The text that says what the page is.
    PageInformation,
}

impl PrintMark {
    /// What `/MN` calls it (Table 362).
    fn name(self) -> &'static [u8] {
        match self {
            PrintMark::Crop => b"CropMark",
            PrintMark::Bleed => b"BleedMark",
            PrintMark::RegistrationTarget => b"RegistrationTarget",
            PrintMark::ColorBar => b"ColorBar",
            PrintMark::PageInformation => b"PageInformation",
        }
    }

    /// The same for a person, as `/MarkStyle` has it (Table 363).
    fn style(self) -> &'static str {
        match self {
            PrintMark::Crop => "Crop mark",
            PrintMark::Bleed => "Bleed mark",
            PrintMark::RegistrationTarget => "Registration target",
            PrintMark::ColorBar => "Colour bar",
            PrintMark::PageInformation => "Page information",
        }
    }
}

/// What [`PrintMarks::add`] put on a document's pages.
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct Marked {
    /// The pages that have marks, in their order.
    pub pages: Vec<MarkedPage>,
    /// The characters of the information that no font of its style has a glyph for,
    /// each once: each is drawn as its font's `.notdef` glyph.
    pub missing: Vec<char>,
}

/// A page that was given marks, its boxes as they are now. Everything is in its default
/// user space.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct MarkedPage {
    /// Its place in the document, counted from zero.
    pub page: u32,
    /// Its media box, which holds every mark.
    pub media: Rect,
    /// Its crop box, which does too, so that they are seen.
    pub crop: Rect,
    /// Its bleed box, which is where it was.
    pub bleed: Rect,
    /// What the marks are round: its trim box, which is where it was, or the art box
    /// of a page of PDF/X that has one in its place.
    pub trim: Rect,
    /// The marks.
    pub marks: Vec<PlacedMark>,
}

/// A mark on a page.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct PlacedMark {
    /// What it is.
    pub kind: PrintMark,
    /// The box of what it draws, in the page's default user space.
    pub rect: Rect,
}

/// Why no page was given marks, and nothing was changed.
///
/// ```
/// # use tinker_pdf::pagination::Tokens;
/// # use tinker_pdf::print_marks::{PrintMarks, PrintMarksError};
/// # use tinker_pdf::{Date, Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 300.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// let mut marks = PrintMarks::new(Tokens::new(Date::default()));
/// marks.length = f64::INFINITY;
/// let refused = marks.add(&mut editor).err();
/// assert!(matches!(refused, Some(PrintMarksError::Setting("length"))));
/// assert!(!editor.is_dirty());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug)]
#[non_exhaustive]
pub enum PrintMarksError {
    /// A setting, which this names, is no number a mark can be drawn by.
    ///
    /// Remedy: give the setting that is named a finite number that a mark can
    /// have.
    Setting(&'static str),
    /// A token in the information stands for nothing.
    Token(TokenError),
    /// The size of the information's style or its leading is none text can be set
    /// with, or a document cannot embed one of its fonts.
    ///
    /// Remedy: give a finite size and leading of more than 0, and a font that
    /// may be embedded.
    Style,
    /// The document claims to be PDF/A, and a mark is not allowed in one: colour bars
    /// where nothing says what its inks look like.
    Refused(Vec<ArchivalRefusal>),
    /// The document as the editor has it could not be read.
    Unreadable(OpenError),
    /// A page could not be changed.
    ///
    /// Remedy: repair the document first (`Document::repaired`), or open a
    /// whole copy of it.
    Page,
}

impl core::fmt::Display for PrintMarksError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            PrintMarksError::Setting(which) => {
                write!(f, "no mark can be drawn with this {which}")
            }
            PrintMarksError::Token(error) => write!(f, "in the information: {error}"),
            PrintMarksError::Style => {
                f.write_str("the information cannot be drawn in its style's size or fonts")
            }
            PrintMarksError::Refused(refusals) => {
                f.write_str("the document's archival profile refuses the marks")?;
                for refusal in refusals {
                    write!(f, "; {refusal}")?;
                }
                Ok(())
            }
            PrintMarksError::Unreadable(error) => {
                write!(f, "the document cannot be read: {error}")
            }
            PrintMarksError::Page => f.write_str("a page cannot be changed"),
        }
    }
}

impl std::error::Error for PrintMarksError {}

/// What the marks of a page are by their record (`crate::marks`).
const KIND: &[u8] = b"PrintMarks";

/// The colour space of what is on every plate, in the resources of what draws it.
const EVERY_PLATE: &[u8] = b"All";

impl PrintMarks {
    /// Crop marks, bleed marks, targets and colour bars for the pages `tokens` says,
    /// and no text: a quarter of an inch long, an eighth of one outside the bleed box,
    /// and a quarter of a point wide.
    #[must_use]
    pub fn new(tokens: Tokens) -> PrintMarks {
        PrintMarks {
            tokens,
            carrier: MarkCarrier::Annotations,
            crop: true,
            bleed: true,
            registration: true,
            color_bars: true,
            information: None,
            offset: 9.0,
            length: 18.0,
            weight: 0.25,
        }
    }

    /// Puts the marks on the pages of `editor`'s document, in the place of those that
    /// this put there before.
    ///
    /// They are worked out from the page's boxes, on the page as it is shown, whatever
    /// its `/Rotate`, and in points, whatever its `/UserUnit`:
    ///
    /// - every one stands [`PrintMarks::offset`] outside the bleed box, or further, and
    ///   so clear of what the page draws past where it is cut;
    /// - a **crop mark** is a line in line with a side of the trim box, two at each
    ///   corner, and a **bleed mark** the same of the bleed box;
    /// - a **target** stands in the middle of each side of the trim box;
    /// - the **colour bars** stand over the page, from its left side on, and in rows one
    ///   over the other where there are more squares than fit beside each other;
    /// - the **information** hangs under the page from its left side.
    ///
    /// A page that has no trim box or no bleed box has the crop box for it, as
    /// 14.11.2.1 has it, and states it from then on. In a document that claims to be
    /// PDF/X a page may have an art box in place of a trim box, which is then what it is
    /// cut to, and none is added.
    ///
    /// The media box and the crop box take the marks in, so that they are printed and
    /// seen, and are as they were where they had room for them. Nothing the page draws
    /// is moved. What it draws outside the crop box it had, but for its bleed, is cut
    /// off, since it is on the paper now and was not shown before.
    ///
    /// Lines, targets and the information are in every ink there is, `/All` (8.6.6.4).
    /// The colour bars are in the inks that a print of the page has something in, each
    /// spot colour as the page itself has it; a page that is printed with none has none.
    ///
    /// # Errors
    ///
    /// [`PrintMarksError`], and then nothing was changed.
    pub fn add(&self, editor: &mut DocumentEditor) -> Result<Marked, PrintMarksError> {
        let _entry = editor.enter("print_marks::PrintMarks::add");
        self.check()?;
        editor.transaction(|editor| Laying::of(self, editor)?.lay(editor))
    }

    fn check(&self) -> Result<(), PrintMarksError> {
        let settings = [
            ("offset", self.offset, self.offset >= 0.0),
            ("length", self.length, self.length > 0.0),
            ("weight", self.weight, self.weight > 0.0),
        ];
        for (which, setting, is_one) in settings {
            if !(setting.is_finite() && is_one) {
                return Err(PrintMarksError::Setting(which));
            }
        }
        let style = self.information.as_ref().map(|text| &text.style);
        let sizes = style.map(|style| [style.size, style.leading.unwrap_or(style.size)]);
        if sizes.is_some_and(|[size, leading]| !(size > 0.0 && (size + leading).is_finite())) {
            return Err(PrintMarksError::Style);
        }
        Ok(())
    }
}

/// Takes the marks that [`PrintMarks::add`] put there off those of `pages` that have
/// any, and returns their places. Each keeps the paper that it was given for them, and
/// its trim box says what of it is the page.
///
/// ```
/// # use tinker_pdf::pagination::{PageSet, Tokens};
/// # use tinker_pdf::print_marks::{self, PrintMarks};
/// # use tinker_pdf::{annotate, Date, Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 300.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// PrintMarks::new(Tokens::new(Date::default())).add(&mut editor)?;
///
/// // Back from the press: the marks go, and the paper stays as large as they took.
/// assert_eq!(print_marks::remove(&mut editor, PageSet::default()), [0]);
/// assert!(annotate::on_page(&editor, 0).is_some_and(|list| list.annotations.is_empty()));
/// let document = Document::open(editor.save(&Default::default()))?;
/// let page = document.page(0).ok_or("no page")?;
/// assert_eq!(page.trim_box(), (0.0, 0.0, 200.0, 300.0));
/// assert!(page.crop_box().2 > 200.0);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn remove(editor: &mut DocumentEditor, pages: PageSet) -> Vec<u32> {
    let _entry = editor.enter("print_marks::remove");
    let on = marked(editor, &pages);
    part_pages(editor, &on);
    lift(editor, &pages);
    on
}

/// Those of `pages` that have marks from here.
fn marked(editor: &DocumentEditor, pages: &PageSet) -> Vec<u32> {
    let sets = marks::sets(editor, KIND).into_iter();
    let places = sets.flat_map(|set| set.marks).map(|mark| mark.index);
    let places: BTreeSet<u32> = places.filter(|index| pages.contains(*index)).collect();
    places.into_iter().collect()
}

/// Takes the marks from here off `pages`, each of which is at one place.
fn lift(editor: &mut DocumentEditor, pages: &PageSet) {
    let sets = marks::sets(editor, KIND).into_iter();
    let theirs = sets.flat_map(|set| set.marks);
    let theirs: Vec<marks::Mark> = theirs.filter(|mark| pages.contains(mark.index)).collect();
    if !theirs.is_empty() {
        let gone = marks::lift(editor, &theirs);
        editor.delete_unreached(&gone);
    }
}

/// A mark that is drawn: a form, in the space of the page that is to draw it.
#[derive(Clone)]
struct Made {
    kind: PrintMark,
    /// The box of what it draws.
    ink: Bounds,
    /// The box of the form.
    bounds: Bounds,
    form: ObjRef,
}

/// What two pages have in common whose marks are the same but for the information:
/// their boxes, how they are turned and measured, and their inks.
#[derive(PartialEq, Eq, Hash)]
struct Alike {
    numbers: Vec<u64>,
    inks: Vec<Vec<u8>>,
}

/// A page, and what is known of it before its marks are drawn.
struct Paged {
    page: Page,
    /// The box it is cut to, in its own space, and whether it is its trim box.
    cut: Rect,
    is_trimmed: bool,
    inks: Vec<Ink>,
    text: Option<TextBox>,
    /// Its marks, on the page as it is shown.
    plan: Vec<Planned>,
}

/// A square of a colour bar.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Patch {
    /// So much of each process colorant.
    Process([f64; 4]),
    /// So much of the page's ink at this place, a spot.
    Spot(usize, f64),
}

/// The squares of the colour bars of a page that has `inks`: each by itself, what every
/// two of the first three process colorants make and what all of them do, and three
/// lighter ones of each.
fn patches(inks: &[Ink]) -> Vec<Patch> {
    let of = |place: usize, tint: f64| match inks.get(place) {
        Some(Ink::Process(colorant)) => {
            Patch::Process([0, 1, 2, 3].map(|at| if at == *colorant { tint } else { 0.0 }))
        }
        _ => Patch::Spot(place, tint),
    };
    let mut patches: Vec<Patch> = (0..inks.len()).map(|place| of(place, 1.0)).collect();
    let has = |colorant: usize| {
        let is_it = |ink: &Ink| matches!(ink, Ink::Process(place) if *place == colorant);
        inks.iter().any(is_it)
    };
    for over in [[0, 1, 1], [1, 2, 2], [0, 2, 2], [0, 1, 2]] {
        if over.iter().all(|colorant| has(*colorant)) {
            let ink = [0, 1, 2, 3].map(|at| if over.contains(&at) { 1.0 } else { 0.0 });
            patches.push(Patch::Process(ink));
        }
    }
    for place in 0..inks.len() {
        patches.extend([0.75, 0.5, 0.25].map(|tint| of(place, tint)));
    }
    patches
}

/// Marks being put on pages.
struct Laying<'a> {
    settings: &'a PrintMarks,
    view: Arc<CosDocument>,
    /// The dictionary that the record of every mark names.
    set: ObjRef,
    /// The colour space of every plate.
    every_plate: ObjRef,
    /// What a colour is for whoever has no plates: ink, or grey where the document
    /// claims to be PDF/A and has given ink no meaning.
    alternate: DeviceSpace,
    is_archival: bool,
    /// Whether the document claims to be PDF/X.
    is_for_press: bool,
    /// The marks of pages, for those that are alike.
    made: HashMap<Alike, Vec<Made>>,
}

impl<'a> Laying<'a> {
    fn of(settings: &'a PrintMarks, editor: &mut DocumentEditor) -> Result<Self, PrintMarksError> {
        let pages: Vec<u32> = settings.tokens.pages.of(editor.page_count()).collect();
        part_pages(editor, &pages);
        lift(editor, &settings.tokens.pages);
        let view = editor.view().map_err(PrintMarksError::Unreadable)?;
        let profile = profile_of(&view);
        let destination = profile.as_ref().map(|profile| profile.destination_space);
        let has_ink = destination.is_none_or(|space| space == DeviceSpace::Cmyk);
        if settings.color_bars && !has_ink {
            let space = DeviceSpace::Cmyk;
            let refusal = ArchivalRefusal::DeviceColour { space };
            return Err(PrintMarksError::Refused(vec![refusal]));
        }
        Ok(Laying {
            settings,
            set: editor.allocate(),
            every_plate: editor.allocate(),
            alternate: match has_ink {
                true => DeviceSpace::Cmyk,
                false => DeviceSpace::Gray,
            },
            is_archival: profile.is_some(),
            is_for_press: pdfx::claim_of(&*view).is_some(),
            made: HashMap::new(),
            view,
        })
    }

    fn lay(mut self, editor: &mut DocumentEditor) -> Result<Marked, PrintMarksError> {
        let count = pages::count(&self.view);
        let labels = outline::page_labels(&self.view, count);
        let mut paged = Vec::new();
        for index in self.settings.tokens.pages.of(count) {
            if let Some(page) = pages::at(&self.view, index) {
                paged.push(self.paged(page, count, &labels)?);
            }
        }
        let missing = paged.iter().filter_map(|page| page.text.as_ref());
        let missing: BTreeSet<char> = missing.flat_map(TextBox::missing).collect();
        let texts = self.texts(editor, &paged)?;
        let mut made = Vec::with_capacity(paged.len());
        for (page, text) in paged.iter().zip(texts) {
            let mut marks = self.marks(editor, page);
            marks.extend(text);
            made.push(marks);
        }

        // The paper of every page, before anything is drawn on what is new of it.
        let pages: Vec<(MarkedPage, Option<PageLayout>)> = paged
            .iter()
            .zip(&made)
            .map(|(page, made)| page.on_paper(made))
            .collect();
        let layouts: Vec<PageLayout> = pages.iter().filter_map(|(_, new)| new.clone()).collect();
        if !editor.lay_out_pages(&layouts) {
            return Err(PrintMarksError::Page);
        }
        let mut marked = Marked {
            pages: Vec::with_capacity(pages.len()),
            missing: missing.into_iter().collect(),
        };
        let mut gone = Vec::new();
        for ((page, _), made) in pages.into_iter().zip(&made) {
            if !made.is_empty() {
                let left = self.put(editor, page.page, made);
                gone.extend(left.ok_or(PrintMarksError::Page)?);
                marked.pages.push(page);
            }
        }
        if !marked.pages.is_empty() {
            let mut set = Entries::new(editor);
            set.name(b"Kind", KIND);
            set.date(b"Date", self.settings.tokens.date);
            let set = set.dict;
            editor.put(self.set, Object::Dict(set));
        }
        let marks = made.iter().flatten();
        let outlined = [
            PrintMark::Crop,
            PrintMark::Bleed,
            PrintMark::RegistrationTarget,
        ];
        if marks.into_iter().any(|mark| outlined.contains(&mark.kind)) {
            let space = separation(editor, EVERY_PLATE, self.alternate, [1.0; 4]);
            editor.put(self.every_plate, space);
        }
        editor.delete_unreached(&gone);
        Ok(marked)
    }

    fn paged(&self, page: Page, count: u32, labels: &[String]) -> Result<Paged, PrintMarksError> {
        let stated = |key: &[u8]| {
            let object = self.view.get(page.reference).ok();
            let dict = object.as_deref().and_then(Object::as_dict);
            dict.is_some_and(|dict| dict.get(self.view.intern(key)).is_some())
        };
        // A page of PDF/X has one of the two and not both.
        let is_trimmed = !(self.is_for_press && stated(b"ArtBox") && !stated(b"TrimBox"));
        let cut = match is_trimmed {
            true => page.trim_box,
            false => page.art_box,
        };
        let shown = |rect: Rect| {
            let bounds = turned(sides(rect), to_shown(page.crop_box, page.rotation));
            bounds.map(|side| side * page.user_unit)
        };
        let sheet = Sheet {
            trim: shown(cut),
            bleed: shown(page.bleed_box),
        };
        let inks = match self.settings.color_bars {
            true => inks::of_page(&self.view, page.index, around(sheet.trim, sheet.bleed)),
            false => Vec::new(),
        };
        let width = sheet.trim[2] - sheet.trim[0];
        let mut text = None;
        if let Some(MarkInformation { text: says, style }) = &self.settings.information {
            let tokens = &self.settings.tokens;
            let says = tokens.expand(says, page.index, count, labels);
            let says = says.map_err(PrintMarksError::Token)?.unwrap_or_default();
            let filled = style.fill(&says, width, f64::INFINITY, Alignment::Left);
            text = (filled.width() > 0.0 && filled.height() > 0.0).then_some(filled);
        }
        let size = text.as_ref().map(|text| [text.width(), text.height()]);
        let plan = self.settings.plan(&sheet, patches(&inks).len(), size);
        Ok(Paged {
            page,
            cut,
            is_trimmed,
            inks,
            text,
            plan,
        })
    }

    /// The information of each of the pages that has any, drawn: with one document made
    /// for all of it, so that what it is set in is embedded once.
    fn texts(
        &self,
        editor: &mut DocumentEditor,
        paged: &[Paged],
    ) -> Result<Vec<Option<Made>>, PrintMarksError> {
        let mut builder = builder_for(&self.view);
        let components = self.alternate.components() as usize;
        let ramp = Function::Exponential {
            domain: [0.0, 1.0],
            c0: no_ink(self.alternate, components),
            c1: all_ink(self.alternate, components),
            n: 1.0,
        };
        builder.add_separation_color_space(EVERY_PLATE, EVERY_PLATE, self.alternate, &ramp);
        let mut wanted = Vec::new();
        let mut made = Vec::with_capacity(paged.len());
        for of in paged {
            let drawing = of.text.as_ref().zip(of.plan.last());
            let Some((text, mark)) = drawing else {
                made.push(None);
                continue;
            };
            let Drawing::Text([left, top]) = mark.drawing else {
                made.push(None);
                continue;
            };
            let [x0, y0, x1, y1] = mark.bounds;
            let mut page = builder.begin_page(x1 - x0, y1 - y0);
            let at = [1.0, 0.0, 0.0, 1.0, left - x0, top - y0];
            let drawn =
                page.set_fill_tint(EVERY_PLATE, &[1.0]) && text.draw(&mut builder, &mut page, at);
            builder.push_page(page);
            if !drawn {
                return Err(match builder.refusals() {
                    [] => PrintMarksError::Style,
                    refusals => PrintMarksError::Refused(refusals.to_vec()),
                });
            }
            let space = as_shown(&of.page);
            let [a, b, c, d, _, _] = space;
            let [e, f] = through([x0, y0], space);
            wanted.push(PageForm {
                page: wanted.len() as u32,
                matrix: Some([a, b, c, d, e, f]),
                entries: self.entries(editor, mark.kind),
            });
            made.push(Some(Made {
                kind: mark.kind,
                ink: turned(mark.ink, space),
                bounds: turned(mark.bounds, space),
                // Its form, once there is one.
                form: self.set,
            }));
        }
        if wanted.is_empty() {
            return Ok(made);
        }
        let texts = CosDocument::open(builder.finish()).ok();
        let forms = texts.and_then(|texts| editor.import_pages_as_forms(&texts, &wanted));
        let mut forms = forms.ok_or(PrintMarksError::Page)?.into_iter();
        for text in made.iter_mut().flatten() {
            text.form = forms.next().ok_or(PrintMarksError::Page)?;
        }
        Ok(made)
    }

    /// The marks of a page but for its information: those of a page before it that is
    /// alike, or drawn now.
    fn marks(&mut self, editor: &mut DocumentEditor, of: &Paged) -> Vec<Made> {
        let page = &of.page;
        let boxes = [page.crop_box, of.cut, page.bleed_box];
        let numbers = boxes.iter().flat_map(|of| sides(*of));
        let numbers = numbers.chain([f64::from(page.rotation), page.user_unit]);
        let alike = Alike {
            numbers: numbers.map(f64::to_bits).collect(),
            inks: of.inks.iter().map(|ink| ink.name().to_vec()).collect(),
        };
        if let Some(made) = self.made.get(&alike) {
            return made.clone();
        }
        let space = as_shown(page);
        let mut made = Vec::new();
        for mark in &of.plan {
            let bounds = turned(mark.bounds, space);
            let form = match mark.drawing {
                Drawing::Text(_) => continue,
                Drawing::Patches { first, count } => {
                    let row = first..first + count;
                    self.bar(editor, of, mark, row, bounds)
                }
                Drawing::Line(..) | Drawing::Target { .. } => {
                    let content = self.outline(&mark.drawing, space, page.user_unit);
                    let spaces = [(EVERY_PLATE.to_vec(), Object::Ref(self.every_plate))];
                    self.form(editor, mark.kind, bounds, content, &spaces, None)
                }
            };
            made.push(Made {
                kind: mark.kind,
                ink: turned(mark.ink, space),
                bounds,
                form,
            });
        }
        self.made.insert(alike, made.clone());
        made
    }

    /// The operators of a line or a target, in the space of a page that `space` takes
    /// what is shown to, a unit of which is `unit` points.
    fn outline(&self, drawing: &Drawing, space: [f64; 6], unit: f64) -> String {
        let mut content = format!("/All CS 1 SCN {} w", number(self.settings.weight / unit));
        let line = |content: &mut String, from: [f64; 2], to: [f64; 2]| {
            for (point, operator) in [(from, "m"), (to, "l")] {
                let [x, y] = through(point, space).map(number);
                let _ = write!(content, " {x} {y} {operator}");
            }
        };
        match *drawing {
            Drawing::Line(from, to) => line(&mut content, from, to),
            Drawing::Target {
                center,
                radius,
                reach,
            } => {
                circle(&mut content, through(center, space), radius / unit);
                let [x, y] = center;
                line(&mut content, [x - reach, y], [x + reach, y]);
                line(&mut content, [x, y - reach], [x, y + reach]);
            }
            Drawing::Patches { .. } | Drawing::Text(_) => {}
        }
        content.push_str(" S");
        content
    }

    /// The form of a row of squares of a page's colour bars.
    fn bar(
        &self,
        editor: &mut DocumentEditor,
        of: &Paged,
        mark: &Planned,
        row: std::ops::Range<usize>,
        bounds: Bounds,
    ) -> ObjRef {
        let space = as_shown(&of.page);
        let [left, bottom, _, top] = mark.ink;
        let side = top - bottom;
        let mut content = String::new();
        let mut spaces: Vec<(Vec<u8>, Object)> = Vec::new();
        let mut colorants = Entries::new(editor);
        let patches = patches(&of.inks);
        for (at, patch) in patches.get(row).unwrap_or_default().iter().enumerate() {
            match *patch {
                Patch::Process(ink) => {
                    for (tint, name) in ink.iter().zip(PROCESS_COLORANTS) {
                        let _ = write!(content, "{} ", number(*tint));
                        if *tint > 0.0 {
                            let alone = PROCESS_COLORANTS.map(|other| f64::from(other == name));
                            let space = separation(editor, name, DeviceSpace::Cmyk, alone);
                            colorants.put(name, space);
                        }
                    }
                    content.push('k');
                }
                Patch::Spot(place, tint) => {
                    let Some(Ink::Spot(name, definition)) = of.inks.get(place) else {
                        continue;
                    };
                    let resource = format!("Ink{place}");
                    let (space, component) = definition.space();
                    let mut tints = vec![tint];
                    if let SpotDefinition::DeviceN(..) = definition {
                        // The others of its space at none.
                        tints = vec![0.0; components(&self.view, space).max(component + 1)];
                        tints[component] = tint;
                    } else {
                        colorants.put(name, space.clone());
                    }
                    let _ = write!(content, "/{resource} cs ");
                    for tint in tints {
                        let _ = write!(content, "{} ", number(tint));
                    }
                    content.push_str("scn");
                    if !spaces.iter().any(|(had, _)| *had == resource.as_bytes()) {
                        spaces.push((resource.into_bytes(), space.clone()));
                    }
                }
            }
            let from = left + side * at as f64;
            let [x0, y0, x1, y1] = turned([from, bottom, from + side, top], space);
            let [x, y, width, height] = [x0, y0, x1 - x0, y1 - y0].map(number);
            let _ = writeln!(content, " {x} {y} {width} {height} re f");
        }
        // Every space of one name in an archival document has to be the same one (ISO
        // 19005-2, 6.2.4.4), and what the document has for a process colorant is not
        // looked for.
        let colorants = (!self.is_archival).then_some(colorants.dict);
        self.form(editor, mark.kind, bounds, content, &spaces, colorants)
    }

    /// What the dictionary of a mark's form has besides what makes it one.
    fn entries(&self, editor: &DocumentEditor, kind: PrintMark) -> Dict {
        let date = self.settings.tokens.date;
        let mut entries = marks::record(editor, self.set, kind.name(), date);
        let mut style = Entries::new(editor);
        style.text(b"MarkStyle", kind.style());
        for (key, value) in style.dict.iter() {
            entries.insert(*key, value.clone());
        }
        entries
    }

    /// The form of a mark that `content` draws within `bounds`, in the colour `spaces`
    /// it names.
    fn form(
        &self,
        editor: &mut DocumentEditor,
        kind: PrintMark,
        bounds: Bounds,
        content: String,
        spaces: &[(Vec<u8>, Object)],
        colorants: Option<Dict>,
    ) -> ObjRef {
        let mut form = Entries::new(editor);
        form.name(b"Type", b"XObject");
        form.name(b"Subtype", b"Form");
        form.numbers(b"BBox", &bounds);
        form.within(b"Resources", |resources| {
            if !spaces.is_empty() {
                resources.within(b"ColorSpace", |entries| {
                    for (name, space) in spaces {
                        entries.put(name, space.clone());
                    }
                });
            }
        });
        if let Some(colorants) = colorants {
            form.put(b"Colorants", Object::Dict(colorants));
        }
        let mut dict = form.dict;
        for (key, value) in self.entries(editor, kind).iter() {
            dict.insert(*key, value.clone());
        }
        let form = editor.allocate();
        let data = content.into_bytes();
        editor.put_stream(form, StreamData { dict, data });
        form
    }

    /// Has the page at `index` draw `made`, by what of it the marks are. Returns what
    /// of that the page may have no use for, or `None` where it does not draw them.
    fn put(&self, editor: &mut DocumentEditor, index: u32, made: &[Made]) -> Option<Vec<ObjRef>> {
        match self.settings.carrier {
            MarkCarrier::Annotations => {
                let annotations = made.iter().map(|mark| {
                    let mut annotation = Entries::new(editor);
                    annotation.name(b"Type", b"Annot");
                    annotation.name(b"Subtype", b"PrinterMark");
                    annotation.name(b"MN", mark.kind.name());
                    annotation.numbers(b"Rect", &mark.bounds);
                    // Print and ReadOnly, and no other (14.11.3).
                    annotation.put(b"F", Object::Int(4 | 64));
                    annotation.date(b"M", self.settings.tokens.date);
                    annotation.within(b"AP", |states| states.put(b"N", Object::Ref(mark.form)));
                    annotation.dict
                });
                let annotations = annotations.collect();
                editor
                    .add_annotations(index, annotations)
                    .map(|_| Vec::new())
            }
            MarkCarrier::Content => {
                // One form that draws them all, so that the page draws one thing more.
                let bounds = made.iter().map(|mark| mark.bounds).reduce(around)?;
                let mut content = String::new();
                let mut forms = Entries::new(editor);
                for (at, mark) in made.iter().enumerate() {
                    let _ = write!(content, "/Mark{at} Do ");
                    forms.put(format!("Mark{at}").as_bytes(), Object::Ref(mark.form));
                }
                let forms = forms.dict;
                let date = self.settings.tokens.date;
                let mut form = Entries::new(editor);
                form.name(b"Type", b"XObject");
                form.name(b"Subtype", b"Form");
                form.numbers(b"BBox", &bounds);
                form.within(b"Resources", |resources| {
                    resources.put(b"XObject", Object::Dict(forms));
                });
                let mut dict = form.dict;
                for (key, value) in marks::record(editor, self.set, KIND, date).iter() {
                    dict.insert(*key, value.clone());
                }
                // What the page is printed with and is no part of it (14.8.2.2.2).
                let mut list = Entries::new(editor);
                list.name(b"Type", b"Page");
                list.numbers(b"BBox", &bounds);
                let list = list.dict;
                let form = editor.allocate();
                let data = content.into_bytes();
                editor.put_stream(form, StreamData { dict, data });
                let marked = Some((&b"Artifact"[..], &list));
                stamp_over(editor, index, form, None, (StampPlacement::Over, marked))?;
                Some(vec![form])
            }
        }
    }
}

impl Paged {
    /// The page with `made` on it, and how it is laid out for that where it has no room.
    fn on_paper(&self, made: &[Made]) -> (MarkedPage, Option<PageLayout>) {
        let page = &self.page;
        let holding = |had: Rect| {
            let bounds = made.iter().map(|mark| mark.bounds);
            rect(bounds.fold(sides(had), around))
        };
        let (media, crop) = (holding(page.media_box), holding(page.crop_box));
        let marked = MarkedPage {
            page: page.index,
            media,
            crop,
            bleed: page.bleed_box,
            trim: self.cut,
            marks: made
                .iter()
                .map(|mark| PlacedMark {
                    kind: mark.kind,
                    rect: rect(mark.ink),
                })
                .collect(),
        };
        let has_room = media == page.media_box && crop == page.crop_box;
        let layout = (!has_room).then(|| {
            // Those that go by the crop box where nothing is stated stay where they are.
            let mut boxes = vec![
                (PageBoundary::MediaBox, media),
                (PageBoundary::CropBox, crop),
                (PageBoundary::BleedBox, page.bleed_box),
            ];
            if self.is_trimmed {
                boxes.push((PageBoundary::TrimBox, self.cut));
            }
            PageLayout {
                page: page.index,
                matrix: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
                boxes,
                cut: Some(rect(around(sides(page.crop_box), sides(page.bleed_box)))),
            }
        });
        (marked, layout)
    }
}

fn sides(rect: Rect) -> Bounds {
    [rect.x0, rect.y0, rect.x1, rect.y1]
}

fn rect([x0, y0, x1, y1]: Bounds) -> Rect {
    Rect { x0, y0, x1, y1 }
}

/// Where `matrix` takes a point.
fn through([x, y]: [f64; 2], [a, b, c, d, e, f]: [f64; 6]) -> [f64; 2] {
    [a * x + c * y + e, b * x + d * y + f]
}

/// A number as a content stream has it: to six decimals, and no zero with a sign.
fn number(value: f64) -> f64 {
    (value * 1e6).round() / 1e6 + 0.0
}

/// How far along a tangent the control points of a quarter of a circle of radius 1 are.
const QUARTER: f64 = 0.552_284_749_830_793_6;

/// Adds a circle, from its right side against the clock.
fn circle(content: &mut String, [x, y]: [f64; 2], radius: f64) {
    let at = |across: f64, up: f64| {
        let [x, y] = [x + across * radius, y + up * radius].map(number);
        format!(" {x} {y}")
    };
    let _ = write!(content, "{} m", at(1.0, 0.0));
    for [(a, b), (c, d), (e, f)] in [
        [(1.0, QUARTER), (QUARTER, 1.0), (0.0, 1.0)],
        [(-QUARTER, 1.0), (-1.0, QUARTER), (-1.0, 0.0)],
        [(-1.0, -QUARTER), (-QUARTER, -1.0), (0.0, -1.0)],
        [(QUARTER, -1.0), (1.0, -QUARTER), (1.0, 0.0)],
    ] {
        let _ = write!(content, "{}{}{} c", at(a, b), at(c, d), at(e, f));
    }
    content.push_str(" h");
}

/// A `space` with no ink.
fn no_ink(space: DeviceSpace, components: usize) -> Vec<f64> {
    vec![f64::from(space != DeviceSpace::Cmyk); components]
}

/// A `space` with all the ink there is.
fn all_ink(space: DeviceSpace, components: usize) -> Vec<f64> {
    vec![f64::from(space == DeviceSpace::Cmyk); components]
}

/// The space of `colorant` (8.6.6.4), whose tint is as much of `solid` for whoever has
/// no plate of it, or of black in a grey one.
fn separation(
    editor: &DocumentEditor,
    colorant: &[u8],
    alternate: DeviceSpace,
    solid: [f64; 4],
) -> Object {
    let components = alternate.components() as usize;
    let (from, to) = match alternate {
        DeviceSpace::Cmyk => (no_ink(alternate, components), solid.to_vec()),
        _ => (
            no_ink(alternate, components),
            all_ink(alternate, components),
        ),
    };
    let mut tint = Entries::new(editor);
    tint.put(b"FunctionType", Object::Int(2));
    tint.numbers(b"Domain", &[0.0, 1.0]);
    tint.numbers(b"C0", &from);
    tint.numbers(b"C1", &to);
    tint.put(b"N", Object::Int(1));
    let name = |name: &[u8]| Object::Name(editor.intern(name));
    Object::Array(vec![
        name(b"Separation"),
        name(colorant),
        name(match alternate {
            DeviceSpace::Cmyk => b"DeviceCMYK",
            DeviceSpace::Rgb => b"DeviceRGB",
            DeviceSpace::Gray => b"DeviceGray",
        }),
        Object::Dict(tint.dict),
    ])
}

/// How many colorants the `/DeviceN` space `space` has.
fn components(doc: &CosDocument, space: &Object) -> usize {
    let space = doc.resolve(space);
    let names = space.as_array().and_then(|space| space.get(1));
    let names = names.map(|names| doc.resolve(names));
    names
        .as_deref()
        .and_then(Object::as_array)
        .map_or(0, |names| names.len())
}
