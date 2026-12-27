//! A table of contents made of a document's outline.
//!
//! Feature documentation: `docs/features/editing.md`, *A table of contents*.
//!
//! An outline (12.3.3) is what a reader's side panel shows of a document's
//! parts. [`TableOfContents::insert`] sets the same on pages of the document
//! itself: an entry a line, set in as far as the level it is on, a row of dots
//! from its title to the number of the page it goes to, the whole of it a link
//! to where the outline's own entry goes.
//!
//! # The number of a page
//!
//! Is its label, where the document has labels (12.4.2), and its place in the
//! document otherwise, counted with the pages of the contents in it. How many
//! those are depends on how wide the numbers are, so the entries are laid for
//! a number of pages and laid again until they come to as many. Every page
//! keeps the label it had.

use std::collections::BTreeSet;
use std::iter::Peekable;
use std::ops::Range;

use tinker_pdf_cos::build::{DocumentBuilder, LineCap, PageBuilder, Path, PathStyle, Stroke};
use tinker_pdf_cos::outline::{self, OutlineItem};
use tinker_pdf_cos::{
    encode_text_string, pages, Action, ArchivalRefusal, CosDocument, Destination, Dict,
    DocumentEditor, Name, ObjRef, Object, OpenError, PageLabelError, Rect, Resolver,
};

use crate::elements::{self, Element, Kid};
use crate::sheets::{self, Area, Laid, NotMade, Piece, Sheets};
use crate::typeset::{BaseDirection, BoxLine, Line, TextStyle};
use crate::Alignment;

/// How far apart the dots of a leader are, in parts of the entries' size.
const PITCH: f64 = 0.5;

/// How wide a dot is, in parts of the size: a full stop's.
const DOT: f64 = 0.1;

/// How long the dash is that a dot is the round ends of, in parts of the size:
/// too short to be seen, and not nothing, since a reader may draw nothing for
/// a dash of no length.
const DASH: f64 = 0.001;

/// How far a leader stays from the title and the number, in parts of the
/// size.
const CLEAR: f64 = 0.35;

/// How a document's outline is set on pages of its own.
///
/// ```
/// use tinker_pdf::toc::TableOfContents;
/// use tinker_pdf::typeset::{TextFont, TextStyle};
/// use tinker_pdf::{Document, WriteOptions};
///
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// # let japanese = tinker_pdf::CharacterCollection {
/// #     registry: "Adobe".to_owned(),
/// #     ordering: "Japan1".to_owned(),
/// #     supplement: Some(6),
/// # };
/// # let font = TextFont::cjk(tinker_pdf::CjkFont::new("Ryumin-Light", &japanese)?);
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # for _ in 0..3 {
/// #     builder.add_page(400.0, 600.0, |_| {});
/// # }
/// # let outline = "Rivers\tpage 2\nLakes\tpage 3\n";
/// # let form = tinker_pdf::bookmarks::OutlineFormat::Text;
/// # builder.set_outline(tinker_pdf::bookmarks::import(outline, form)?);
/// # let document = Document::open(builder.finish())?;
/// // A handbook of three pages, whose contents go behind its cover.
/// let mut editor = document.editor();
/// let mut contents = TableOfContents::new(&TextStyle::new(&font, 11.0));
/// contents.heading = Some(("Contents".to_string(), TextStyle::new(&font, 18.0)));
/// let inserted = contents.insert(&mut editor, 1)?;
/// assert_eq!((inserted.pages, inserted.entries), (1..2, 2));
///
/// let document = Document::open(editor.save(&WriteOptions::default()))?;
/// let page = document.page(1).expect("the contents");
/// let text = page.text().plain_text();
/// assert!(text.starts_with("Contents") && text.contains("Lakes"));
/// assert_eq!(page.links().len(), 2);
/// # Ok(())
/// # }
/// ```
#[derive(Clone, Debug)]
pub struct TableOfContents {
    /// What the entries of each level are set in, the outermost level's first.
    /// A level deeper than the last style is set in the last.
    pub styles: Vec<TextStyle>,
    /// What stands above the first entry, and what it is set in.
    pub heading: Option<(String, TextStyle)>,
    /// How wide and how high the pages are, in points: `None`, unless it is
    /// set, for as large as the page they are put before is shown.
    pub size: Option<(f64, f64)>,
    /// How much of a page is left free, in points: at its left side, its
    /// bottom, its right side and its top.
    pub margins: [f64; 4],
    /// How much further in than the level above it a level starts, in points.
    /// None starts further in than the middle.
    pub indent: f64,
    /// How many levels of the outline there are entries of: `None`, unless it
    /// is set, for all.
    pub levels: Option<u32>,
    /// How far apart two entries are, in points, beside what their lines ask.
    pub spacing: f64,
}

/// What [`TableOfContents::insert`] put into a document.
///
/// ```
/// # use tinker_pdf::bookmarks::{self, OutlineFormat};
/// # use tinker_pdf::toc::{InsertedContents, TableOfContents};
/// # use tinker_pdf::typeset::{TextFont, TextStyle};
/// # use tinker_pdf::{Document, DocumentBuilder};
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
/// # let font = TextFont::new(std::fs::read(path)?)?;
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(400.0, 600.0, |_| {});
/// # builder.set_outline(bookmarks::import("AAA\tpage 1\nAB\tpage 1\n", OutlineFormat::Text)?);
/// # let mut editor = Document::open(builder.finish())?.editor();
/// // `font` has an A, a space, and no other letter.
/// let contents = TableOfContents::new(&TextStyle::new(&font, 11.0));
/// let done: InsertedContents = contents.insert(&mut editor, 0)?;
/// assert_eq!((done.pages, done.entries), (0..1, 2));
/// assert!(done.missing.contains(&'B') && !done.missing.contains(&'A'));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InsertedContents {
    /// The pages of the contents, by their places in the document they are
    /// now in.
    pub pages: Range<u32>,
    /// How many entries they have.
    pub entries: usize,
    /// The characters no font of their style has a glyph for, each once: each
    /// is drawn as its font's `.notdef` glyph.
    pub missing: Vec<char>,
}

/// Why a document was given no table of contents. Nothing of it was changed.
///
/// ```
/// # use tinker_pdf::toc::{TableOfContents, TocError};
/// # use tinker_pdf::typeset::{TextFont, TextStyle};
/// # use tinker_pdf::{Document, DocumentBuilder};
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
/// # let font = TextFont::new(std::fs::read(path)?)?;
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(400.0, 600.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// let contents = TableOfContents::new(&TextStyle::new(&font, 11.0));
/// assert!(matches!(contents.insert(&mut editor, 0), Err(TocError::NoOutline)));
/// assert_eq!(editor.page_count(), 1);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug)]
#[non_exhaustive]
pub enum TocError {
    /// The document has no outline, or one with no title in it.
    ///
    /// Remedy: write the document an outline first, with
    /// `DocumentEditor::set_outline`.
    NoOutline,
    /// The document has no such place: it is past its last page.
    ///
    /// Remedy: name a place from 0 to the number of pages, which is the end.
    NoSuchPlace {
        /// The place asked for.
        index: u32,
        /// How many pages the document has.
        pages: u32,
    },
    /// The margins, or the size of the pages or of the text, leave no room for
    /// a line of an entry.
    ///
    /// Remedy: make the margins or the text smaller, or the page larger.
    NoRoom,
    /// The document claims to be PDF/A, and what was to be drawn is not
    /// allowed in one: what the builder refused.
    Refused(Vec<ArchivalRefusal>),
    /// The document as the editor has it could not be read.
    Unreadable(OpenError),
    /// The document's page labels could not be written.
    Labels(PageLabelError),
}

impl core::fmt::Display for TocError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            TocError::NoOutline => f.write_str("the document has no outline to make contents of"),
            TocError::NoSuchPlace { index, pages } => {
                write!(f, "no place {index} in a document of {pages} pages")
            }
            TocError::NoRoom => f.write_str("the pages have no room for a line of an entry"),
            TocError::Refused(refusals) => {
                f.write_str("the document's archival profile refuses the contents")?;
                for refusal in refusals {
                    write!(f, "; {refusal}")?;
                }
                Ok(())
            }
            TocError::Unreadable(error) => write!(f, "the document cannot be read: {error}"),
            TocError::Labels(error) => write!(f, "the page labels cannot be kept: {error}"),
        }
    }
}

impl std::error::Error for TocError {}

impl From<NotMade> for TocError {
    fn from(why: NotMade) -> TocError {
        match why {
            NotMade::NoRoom => TocError::NoRoom,
            NotMade::Refused(refusals) => TocError::Refused(refusals),
            NotMade::Unreadable(error) => TocError::Unreadable(error),
        }
    }
}

/// One entry of the contents.
struct Entry {
    title: String,
    /// How many entries it is under.
    depth: u32,
    /// The page it goes to, by its place before the contents are put in.
    page: Option<u32>,
    /// The outline entry's own `/Dest` or `/A`.
    goes_to: Option<(Name, Object)>,
}

/// What a text on a page of the contents is: the title of the entry with this place, or the
/// heading.
type Of = Option<usize>;

/// A page of the contents, laid.
type Sheet = Vec<Laid<Of>>;

/// The number of the page an entry goes to, set.
struct Number {
    digits: Line,
    /// The space between it and the title, or nothing where the fonts have
    /// none.
    space: Line,
}

/// Where the contents are laid, and how.
struct Setting {
    area: Area,
    /// What is left free for the numbers, the space before them included.
    numbers: f64,
    /// Whether the numbers are at the left and the titles start at the right.
    mirrored: bool,
}

impl TableOfContents {
    /// The whole outline with every level in `style`, set in 18 points a
    /// level, on pages as large as the document's with an inch free at each
    /// side.
    #[must_use]
    pub fn new(style: &TextStyle) -> TableOfContents {
        TableOfContents {
            styles: vec![style.clone()],
            heading: None,
            size: None,
            margins: [72.0; 4],
            indent: 18.0,
            levels: None,
            spacing: 0.0,
        }
    }

    /// Sets the outline `editor`'s document has now on new pages, and puts
    /// them before page `index`, or after the last page where `index` is how
    /// many there are.
    ///
    /// Where the outline's entry goes somewhere, the whole of the entry here,
    /// from its title to its number, is a link that goes there. A title too
    /// long for a line goes on under where it started; an entry a page has no
    /// more room for starts the next, and one longer than a page is broken
    /// between its lines. An outline entry with no title is left out, and
    /// those under it take its place.
    ///
    /// Where the style's direction is right to left, or is left to the text in
    /// a document whose viewer preferences say it reads so (12.2), the titles
    /// start at the right and the numbers are at the left.
    ///
    /// In a tagged document the contents are read where they stand: a `TOC`
    /// (14.8.4.4.1) with a `TOCI` an entry, its text and its link in it, and
    /// the leaders artifacts.
    ///
    /// # Errors
    ///
    /// [`TocError`], and then nothing was changed.
    pub fn insert(
        &self,
        editor: &mut DocumentEditor,
        index: u32,
    ) -> Result<InsertedContents, TocError> {
        let _entry = editor.enter("toc::TableOfContents::insert");
        let view = editor.view().map_err(TocError::Unreadable)?;
        let had = pages::count(&view);
        if index > had {
            return Err(TocError::NoSuchPlace { index, pages: had });
        }
        let entries = self.entries(&view);
        if entries.is_empty() {
            return Err(TocError::NoOutline);
        }
        let beside = pages::at(&view, index.min(had.saturating_sub(1)));
        let letter = (Rect::US_LETTER.width(), Rect::US_LETTER.height());
        let size = self
            .size
            .or_else(|| beside.map(|page| page.size()))
            .unwrap_or(letter);
        let labels = outline::page_labels(&view, had);
        let numbered = |count: u32| -> Vec<Option<String>> {
            let number = |page: u32| match labels.get(page as usize) {
                Some(label) => Some(label.clone()).filter(|label| !label.is_empty()),
                None if page < index => Some((page + 1).to_string()),
                None => Some((u64::from(page) + u64::from(count) + 1).to_string()),
            };
            entries.iter().map(|entry| number(entry.page?)).collect()
        };

        // Laid for one page of contents, and again for as many as that comes
        // to while the widest number they could have grows. It grows with how
        // many digits it has, and is never taken back, so this ends.
        let direction = self.styles.first().map(|style| style.direction);
        let mirrored = sheets::is_mirrored(direction.unwrap_or(BaseDirection::Auto), &view);
        let area = Area::within(size, self.margins)
            .filter(|_| self.indent.is_finite() && self.spacing.is_finite());
        let area = area.ok_or(TocError::NoRoom)?;
        let mut count = 1;
        let mut numbers = 0.0f64;
        let mut laid: Option<(f64, Vec<Sheet>)> = None;
        let (setting, sheets) = loop {
            let wanted = self.room_for_numbers(&entries, &numbered(count), labels.is_empty());
            numbers = numbers.max(wanted);
            let setting = Setting {
                area,
                numbers,
                mirrored,
            };
            let sheets = match laid.take() {
                Some((room, sheets)) if room == numbers => sheets,
                _ => self.lay(&entries, &setting).ok_or(TocError::NoRoom)?,
            };
            let came_to = u32::try_from(sheets.len()).unwrap_or(u32::MAX);
            if came_to == count {
                break (setting, sheets);
            }
            count = came_to;
            laid = Some((numbers, sheets));
        };
        let numbers: Vec<Option<Number>> = numbered(count)
            .iter()
            .zip(&entries)
            .map(|(number, entry)| Some(Number::of(self.style(entry.depth)?, number.as_deref()?)))
            .collect();

        let tagged = elements::has_tree(editor);
        let drawing = Drawing {
            entries: &entries,
            numbers: &numbers,
            setting: &setting,
            size: self.styles.first().map_or(0.0, |style| style.size),
            tagged,
        };
        let made = sheets::made(&view, size, &sheets, |builder, page, sheet| {
            drawing.draw(builder, page, sheet)
        })?;
        let texts = sheets.iter().flatten();
        let mut missing: Vec<char> = texts.flat_map(|laid| laid.text.missing()).collect();
        for number in numbers.iter().flatten() {
            missing.extend(number.digits.missing());
        }
        let mut seen = BTreeSet::new();
        missing.retain(|c| seen.insert(*c));

        editor.transaction(|editor| {
            editor
                .shift_page_labels(index, count)
                .map_err(TocError::Labels)?;
            let wanted: Vec<u32> = (0..count).collect();
            let pages = editor
                .import_pages(&made, &wanted, index)
                .ok_or(TocError::NoSuchPlace { index, pages: had })?;
            let placed = Placed {
                entries: &entries,
                setting: &setting,
                sheets: &sheets,
                pages: &pages,
                index,
            };
            let held = placed.link(editor);
            if tagged {
                placed.tag(editor, held);
            }
            Ok::<(), TocError>(())
        })?;
        Ok(InsertedContents {
            pages: index..index + count,
            entries: entries.len(),
            missing,
        })
    }

    /// What the outline comes to: each entry with a title, as far in as those
    /// with one that it is under.
    fn entries(&self, view: &CosDocument) -> Vec<Entry> {
        let resolver = Resolver::new(view);
        let (items, references) = outline::outline_with_references(view);
        let mut out = Vec::new();
        // For each level of the outline down to the entry in hand, how many
        // entries with a title the ones under it are under.
        let mut under: Vec<u32> = Vec::new();
        for ((level, item), reference) in OutlineItem::flatten(&items).into_iter().zip(references) {
            under.truncate(level as usize);
            let depth = under.last().copied().unwrap_or(0);
            let title = sheets::on_one_line(&item.title);
            under.push(depth + u32::from(!title.is_empty()));
            if title.is_empty() || self.levels.is_some_and(|levels| depth >= levels) {
                continue;
            }
            let (page, goes_to) = target(view, &resolver, reference);
            out.push(Entry {
                title,
                depth,
                page,
                goes_to,
            });
        }
        out
    }

    /// The style of the entries `depth` levels in.
    fn style(&self, depth: u32) -> Option<&TextStyle> {
        self.styles.get(depth as usize).or(self.styles.last())
    }

    /// How wide the column of the numbers is, and the space before it: as
    /// wide as the widest label, or as any number of as many digits as the
    /// longest has.
    fn room_for_numbers(
        &self,
        entries: &[Entry],
        numbers: &[Option<String>],
        digits_only: bool,
    ) -> f64 {
        let mut widest = 0.0f64;
        let mut digits: Vec<usize> = Vec::new();
        for (number, entry) in numbers.iter().zip(entries) {
            let (Some(number), Some(style)) = (number, self.style(entry.depth)) else {
                continue;
            };
            if digits_only {
                let level = (entry.depth as usize).min(self.styles.len().saturating_sub(1));
                if digits.len() <= level {
                    digits.resize(level + 1, 0);
                }
                if let Some(longest) = digits.get_mut(level) {
                    *longest = number.len().max(*longest);
                }
            } else {
                widest = widest.max(style.line(number).width());
            }
        }
        for (style, digits) in self.styles.iter().zip(digits) {
            let digit = ('0'..='9')
                .map(|digit| style.line(digit.encode_utf8(&mut [0; 4])).width())
                .fold(0.0, f64::max);
            widest = widest.max(digit * digits as f64);
        }
        if widest > 0.0 {
            widest + self.styles.first().map_or(0.0, |style| style.size)
        } else {
            0.0
        }
    }

    /// Lays the entries on as many pages as they take. `None` where a line of
    /// one has no room on a page to itself.
    fn lay(&self, entries: &[Entry], setting: &Setting) -> Option<Vec<Sheet>> {
        let alignment = if setting.mirrored {
            Alignment::Right
        } else {
            Alignment::Left
        };
        let area = &setting.area;
        let mut sheets = Sheets::new(area.height);
        let mut apart = 0.0;
        if let Some((heading, style)) = &self.heading {
            let heading = Piece {
                text: heading,
                style,
                left: area.left,
                width: area.width,
                alignment,
            };
            sheets.add(None, 0.0, &[heading])?;
            apart = style.size;
        }
        for (index, entry) in entries.iter().enumerate() {
            let start = area.start(entry.depth, self.indent);
            let title = Piece {
                text: &entry.title,
                style: self.style(entry.depth)?,
                left: area.left
                    + if setting.mirrored {
                        setting.numbers
                    } else {
                        start
                    },
                width: area.width - start - setting.numbers,
                alignment,
            };
            sheets.add(Some(index), apart, &[title])?;
            apart = self.spacing;
        }
        Some(sheets.pages())
    }
}

impl Number {
    /// `text` in `style`.
    fn of(style: &TextStyle, text: &str) -> Number {
        let spaced = style.fonts.iter().any(|font| font.covers(" "));
        Number {
            digits: style.line(text),
            space: style.line(if spaced { " " } else { "" }),
        }
    }

    /// The number at the side of the page that ends `row`, whose last line is
    /// `between` the two places across the page: one line with the space next
    /// to the title, and where across the page it starts.
    ///
    /// A title and a number with nothing between them are two columns of a
    /// table to whoever reads the page by where things are. With a space that
    /// starts where the title ends, and the number drawn on after it in the
    /// same text object, they are one line.
    fn beside(&self, [from, to]: [f64; 2], setting: &Setting) -> (Line, f64) {
        let side = setting.numbers_at();
        if setting.mirrored {
            let space = from - self.space.width() - side;
            (self.digits.clone().beside(&self.space, space), side)
        } else {
            let digits = side - self.digits.width() - to;
            (self.space.clone().beside(&self.digits, digits), to)
        }
    }
}

impl Setting {
    /// The side of the area the numbers stand at.
    fn numbers_at(&self) -> f64 {
        if self.mirrored {
            self.area.left
        } else {
            self.area.left + self.area.width
        }
    }

    /// From where to where along the page a line of `laid` is, and how far up
    /// the page its baseline.
    fn line(&self, laid: &Laid<Of>, line: &BoxLine) -> ([f64; 2], f64) {
        let from = laid.left + line.x();
        let baseline = self.area.top - laid.top - line.baseline();
        ([from, from + line.width()], baseline)
    }
}

/// Draws the pages of the contents.
struct Drawing<'a> {
    entries: &'a [Entry],
    /// The number of each entry's page.
    numbers: &'a [Option<Number>],
    setting: &'a Setting,
    /// The size the dots are measured by, one for every line, so that they
    /// stand in columns.
    size: f64,
    tagged: bool,
}

impl Drawing<'_> {
    /// Draws `sheet`: its text first, in a tagged document each piece the
    /// marked content of its place on the page ([`Placed::link`] counts them
    /// the same way), and then the leaders.
    fn draw(&self, builder: &mut DocumentBuilder, page: &mut PageBuilder, sheet: &Sheet) -> bool {
        let mut mark = 0;
        let mut leaders = Path::new();
        for laid in sheet {
            let Some(place) = laid.of else {
                self.open(page, "Caption", &mut mark);
                let corner = self.setting.area.corner(laid);
                if !laid.text.draw(builder, page, corner) {
                    return false;
                }
                self.close(page);
                continue;
            };
            let linked = self.entries.get(place);
            let linked = linked.is_some_and(|entry| entry.goes_to.is_some());
            let mut content = Vec::new();
            let Some(drawn) = self.row(builder, &mut content, (place, laid), leaders) else {
                return false;
            };
            leaders = drawn;
            self.open(page, if linked { "Link" } else { "P" }, &mut mark);
            if !content.is_empty() && !builder.draw_on(page, &content) {
                return false;
            }
            self.close(page);
        }
        if leaders.is_empty() {
            return true;
        }
        let mut stroke = Stroke::of_width(DOT * self.size);
        stroke.cap = LineCap::Round;
        stroke.dashes = vec![DASH * self.size, (PITCH - DASH) * self.size];
        if self.tagged {
            page.raw(b"/Artifact BMC\n");
        }
        let drawn = page.draw(&leaders, &PathStyle::stroked(stroke));
        self.close(page);
        drawn
    }

    /// Writes the title `row`, the entry `place`'s, each line as it stands on
    /// the page from left to right, and adds its dots to `leaders`. `None`
    /// where the builder refuses a line.
    fn row(
        &self,
        builder: &mut DocumentBuilder,
        out: &mut Vec<u8>,
        (place, row): (usize, &Laid<Of>),
        leaders: Path,
    ) -> Option<Path> {
        let corner = self.setting.area.corner(row);
        let (last, before) = row.text.lines().split_last()?;
        if !before.iter().all(|line| line.write(builder, out, corner)) {
            return None;
        }
        let number = self.numbers.get(place).and_then(Option::as_ref);
        let Some(number) = number.filter(|_| row.last) else {
            return last.write(builder, out, corner).then_some(leaders);
        };
        let (ends, baseline) = self.setting.line(row, last);
        let (line, at) = number.beside(ends, self.setting);
        let beside = [1.0, 0.0, 0.0, 1.0, at, baseline];
        let side = self.setting.numbers_at();
        let width = number.digits.width();
        let (drawn, between) = if self.setting.mirrored {
            let drawn = line.write(builder, out, beside) && last.write(builder, out, corner);
            (drawn, [side + width, ends[0]])
        } else {
            let drawn = last.write(builder, out, corner) && line.write(builder, out, beside);
            (drawn, [ends[1], side - width])
        };
        drawn.then(|| self.leader(leaders, between, baseline))
    }

    /// Adds a line of dots `between` a title and its number: those of the
    /// page's columns, which are counted from the side the numbers are at,
    /// that are clear of both.
    fn leader(&self, leaders: Path, [from, to]: [f64; 2], baseline: f64) -> Path {
        let (clear, pitch) = (CLEAR * self.size, PITCH * self.size);
        let side = self.setting.numbers_at();
        let ends = [from + clear - side, to - clear - side];
        let (near, far) = if self.setting.mirrored {
            (ends[0], ends[1])
        } else {
            (-ends[1], -ends[0])
        };
        let (first, last) = ((near / pitch).ceil(), (far / pitch).floor());
        if last < first {
            return leaders;
        }
        let towards = if self.setting.mirrored { pitch } else { -pitch };
        let y = baseline + DOT * self.size / 2.0;
        // Half a step past the last dot, which a length the dots just fill
        // could lose.
        leaders.line(
            [side + first * towards, y],
            [side + (last + 0.5) * towards, y],
        )
    }

    /// Opens the marked content `mark` counts, in a tagged document.
    fn open(&self, page: &mut PageBuilder, role: &str, mark: &mut u32) {
        if self.tagged {
            page.raw(format!("/{role} <</MCID {mark}>> BDC\n").as_bytes());
            *mark += 1;
        }
    }

    fn close(&self, page: &mut PageBuilder) {
        if self.tagged {
            page.raw(b"EMC\n");
        }
    }
}

/// The contents, on the pages of the document they were put in.
struct Placed<'a> {
    entries: &'a [Entry],
    setting: &'a Setting,
    sheets: &'a [Sheet],
    pages: &'a [ObjRef],
    /// The place of the first of the pages.
    index: u32,
}

/// What the structure of a tagged document has to hold of the contents.
struct Held {
    heading: Vec<Kid>,
    /// The marked content of each entry, and its links.
    entries: Vec<Vec<Kid>>,
}

impl Placed<'_> {
    /// Links each entry to where the outline's goes, and says which marked
    /// content and which annotations each is.
    fn link(&self, editor: &mut DocumentEditor) -> Held {
        let mut held = Held {
            heading: Vec::new(),
            entries: self.entries.iter().map(|_| Vec::new()).collect(),
        };
        for ((place, sheet), page) in (self.index..).zip(self.sheets).zip(self.pages) {
            let page = *page;
            for (mcid, laid) in (0..).zip(sheet) {
                let content = Kid::Content { page, mcid };
                let Some(at) = laid.of else {
                    held.heading.push(content);
                    continue;
                };
                let entry = self.entries.get(at);
                let (Some(entry), Some(held)) = (entry, held.entries.get_mut(at)) else {
                    continue;
                };
                held.push(content);
                let Some(link) = self.annotation(editor, laid, entry) else {
                    continue;
                };
                if let Some(annotation) = editor.add_annotation(place, link) {
                    held.push(Kid::Annotation { page, annotation });
                }
            }
        }
        held
    }

    /// The link `row` is, from its title to the side its number is at.
    fn annotation(&self, editor: &DocumentEditor, row: &Laid<Of>, entry: &Entry) -> Option<Dict> {
        let (key, target) = entry.goes_to.as_ref()?;
        let lines = row.text.lines().iter();
        let ends = lines.map(|line| self.setting.line(row, line).0);
        let title = ends.reduce(|[a, b], [c, d]| [a.min(c), b.max(d)])?;
        let mut across = title;
        if entry.page.is_some() {
            let side = self.setting.numbers_at();
            across = [across[0].min(side), across[1].max(side)];
        }
        let top = self.setting.area.top - row.top;
        let corners = [across[0], top - row.text.height(), across[1], top];
        let name = |bytes: &[u8]| Object::Name(editor.intern(bytes));
        let mut link = Dict::new();
        link.insert(Name::TYPE, name(b"Annot"));
        link.insert(editor.intern(b"Subtype"), name(b"Link"));
        let corners = corners.iter().map(|value| Object::Real(*value));
        link.insert(editor.intern(b"Rect"), Object::Array(corners.collect()));
        // Drawn without the border one has unless it says otherwise (12.5.2),
        // printed, and with the words of the entry for who cannot see it.
        let none = vec![Object::Int(0); 3];
        link.insert(editor.intern(b"Border"), Object::Array(none));
        link.insert(editor.intern(b"F"), Object::Int(4));
        let title = encode_text_string(&entry.title, (1, 7));
        link.insert(editor.intern(b"Contents"), Object::String(title));
        link.insert(*key, target.clone());
        Some(link)
    }

    /// Puts what the contents are into the structure of the document, read
    /// before the pages they stand before.
    fn tag(&self, editor: &mut DocumentEditor, held: Held) {
        let mut kids = Vec::new();
        if !held.heading.is_empty() {
            kids.push(Kid::Element(Element {
                role: b"Caption",
                kids: held.heading,
            }));
        }
        let mut entries = self.entries.iter().zip(held.entries).peekable();
        kids.extend(items(&mut entries, 0));
        let contents = Element { role: b"TOC", kids };
        let after = (self.index..).nth(self.pages.len()).unwrap_or(u32::MAX);
        elements::insert(editor, &contents, after);
        elements::tab_as_read(editor, self.pages);
    }
}

/// The entries next that are `depth` levels in, each a `TOCI` with the `TOC`
/// of those under it.
fn items<'a, I>(entries: &mut Peekable<I>, depth: u32) -> Vec<Kid>
where
    I: Iterator<Item = (&'a Entry, Vec<Kid>)>,
{
    let mut items = Vec::new();
    while let Some((entry, kids)) = entries.next_if(|(entry, _)| entry.depth >= depth) {
        let text = if entry.goes_to.is_some() {
            let link = Element {
                role: b"Link",
                kids,
            };
            Element {
                role: b"Reference",
                kids: vec![Kid::Element(link)],
            }
        } else {
            Element { role: b"P", kids }
        };
        let mut kids = vec![Kid::Element(text)];
        let under = self::items(entries, entry.depth.saturating_add(1));
        if !under.is_empty() {
            kids.push(Kid::Element(Element {
                role: b"TOC",
                kids: under,
            }));
        }
        items.push(Kid::Element(Element {
            role: b"TOCI",
            kids,
        }));
    }
    items
}

/// Where the outline entry at `reference` goes: the place of the page, and
/// what a link has to say to go there too, the entry's own `/Dest` or `/A`
/// (12.3.3, 12.5.6.5). Nothing for one that goes to a page the document does
/// not have.
fn target(
    view: &CosDocument,
    resolver: &Resolver<'_>,
    reference: ObjRef,
) -> (Option<u32>, Option<(Name, Object)>) {
    let nowhere = (None, None);
    let Ok(object) = view.get(reference) else {
        return nowhere;
    };
    let Some(entry) = object.as_dict() else {
        return nowhere;
    };
    let place = |destination: Destination| -> Option<(u32, bool)> {
        let explicit = match destination {
            Destination::Named(name) => resolver.resolve_named(&name)?,
            other => other,
        };
        match explicit {
            Destination::Explicit {
                page_index: Some(page),
                page_ref,
                ..
            } if pages::at(view, page).is_some() => Some((page, page_ref.is_some())),
            _ => None,
        }
    };
    let (dest, action) = (view.intern(b"Dest"), view.intern(b"A"));
    let going = |key: Name, value: &Object, array: Option<&Object>| {
        let Some((page, by_reference)) = array
            .and_then(|array| resolver.destination(array))
            .and_then(&place)
        else {
            return nowhere.clone();
        };
        // A page given by its number is another page once pages come in before
        // it, so a link names the page itself.
        let fixed = match (by_reference, array.map(|array| view.resolve(array))) {
            (false, Some(array)) => array.as_array().and_then(|array| {
                let mut array = array.to_vec();
                *array.first_mut()? = Object::Ref(pages::at(view, page)?.reference);
                Some((dest, Object::Array(array)))
            }),
            _ => None,
        };
        (Some(page), fixed.or_else(|| Some((key, value.clone()))))
    };
    if let Some(value) = entry.get(dest) {
        return going(dest, value, Some(value));
    }
    let Some(value) = entry.get(action) else {
        return nowhere;
    };
    let does = view.resolve(value);
    let Some(does) = does.as_dict() else {
        return nowhere;
    };
    match resolver.action(does) {
        Some(Action::GoTo(_)) => going(action, value, does.get(view.intern(b"D"))),
        Some(_) => (None, Some((action, value.clone()))),
        None => nowhere,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An entry with no title is none, and those under it are under what it is
    /// under; the levels are counted without it.
    #[test]
    fn an_entry_with_no_title_is_left_out() {
        let document = CosDocument::open(
            b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R /Outlines 3 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n\
3 0 obj\n<< /First 4 0 R /Last 8 0 R >>\nendobj\n\
4 0 obj\n<< /Title ( ) /First 5 0 R /Next 8 0 R >>\nendobj\n\
5 0 obj\n<< /Title (One) /First 6 0 R /Next 7 0 R >>\nendobj\n\
6 0 obj\n<< /Title (One a) >>\nendobj\n\
7 0 obj\n<< /First 9 0 R >>\nendobj\n\
9 0 obj\n<< /Title (Two) /First 10 0 R >>\nendobj\n\
10 0 obj\n<< /Title (Two a) /First 11 0 R >>\nendobj\n\
11 0 obj\n<< /Title (Two a i) >>\nendobj\n\
8 0 obj\n<< /Title (Three) >>\nendobj\n\
trailer\n<< /Size 12 /Root 1 0 R >>\n%%EOF\n"
                .to_vec(),
        )
        .expect("it opens");
        let read = |levels: Option<u32>| -> Vec<String> {
            let mut contents = TableOfContents::new(&TextStyle {
                fonts: Vec::new(),
                size: 10.0,
                direction: BaseDirection::Auto,
                leading: None,
            });
            contents.levels = levels;
            let entries = contents.entries(&document).into_iter();
            let said = entries.map(|entry| format!("{} {}", entry.depth, entry.title));
            said.collect()
        };
        let all = [
            "0 One",
            "1 One a",
            "0 Two",
            "1 Two a",
            "2 Two a i",
            "0 Three",
        ];
        assert_eq!(read(None), all);
        let two: Vec<&str> = all
            .into_iter()
            .filter(|entry| !entry.starts_with('2'))
            .collect();
        assert_eq!(read(Some(2)), two);
        assert_eq!(read(Some(1)), ["0 One", "0 Two", "0 Three"]);
        assert!(read(Some(0)).is_empty());
    }

    /// The dots of every line stand at the same steps from the side the
    /// numbers are at, and keep clear of the words.
    #[test]
    fn leaders_stand_in_columns() {
        for mirrored in [false, true] {
            let setting = Setting {
                area: Area {
                    left: 50.0,
                    top: 700.0,
                    width: 300.0,
                    height: 600.0,
                },
                numbers: 30.0,
                mirrored,
            };
            let drawing = Drawing {
                entries: &[],
                numbers: &[],
                setting: &setting,
                size: 10.0,
                tagged: false,
            };
            // Five points a step, three and a half clear of either end: from
            // 103.5 to 166.5, the steps at 105 and 165 the outermost.
            let one = drawing.leader(Path::new(), [100.0, 170.0], 500.0);
            let (from, to) = if mirrored {
                (105.0, 167.5)
            } else {
                (165.0, 102.5)
            };
            assert_eq!(one, Path::new().line([from, 500.5], [to, 500.5]));
            // No step is clear of both.
            assert!(drawing
                .leader(Path::new(), [100.0, 108.0], 500.0)
                .is_empty());
            assert!(drawing
                .leader(Path::new(), [110.0, 100.0], 500.0)
                .is_empty());
        }
    }
}
