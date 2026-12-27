//! The comments of a document set on pages of its own.

use std::collections::{BTreeSet, HashSet};
use std::iter::Peekable;
use std::ops::Range;

use tinker_pdf_cos::{
    outline, pages, ArchivalRefusal, CosDocument, Date, DocumentEditor, ObjRef, OpenError,
    PageLabelError, Rect, Target,
};

use super::{over, Comment, Filter, Review, SortBy, State};
use crate::annotate;
use crate::annotations::{Annotation, AnnotationKind};
use crate::elements::{self, Element, Kid};
use crate::placing::view_from;
use crate::sheets::{self, Area, Laid, NotMade, Piece, Sheets};
use crate::typeset::TextStyle;
use crate::Alignment;

/// How many levels the replies of a thread are set in, and the lists of a structure go down:
/// one further down is set as one at the last is.
const DEEPEST: u32 = 16;

/// How the comments of a document are set on pages of its own: thread after thread, each
/// comment with its page, who made it and when, what it says, the states it is in and then
/// the replies to it, and all of it a link to its place.
///
/// ```
/// use tinker_pdf::review::{SortBy, SortKey, Summary};
/// use tinker_pdf::typeset::{TextFont, TextStyle};
/// use tinker_pdf::{Document, WriteOptions};
///
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// # use tinker_pdf::{annotate, Annotation, Date, DocumentBuilder};
/// # let japanese = tinker_pdf::CharacterCollection {
/// #     registry: "Adobe".to_owned(),
/// #     ordering: "Japan1".to_owned(),
/// #     supplement: Some(6),
/// # };
/// # let font = TextFont::cjk(tinker_pdf::CjkFont::new("Ryumin-Light", &japanese)?);
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(300.0, 400.0, |_| {});
/// # builder.add_page(300.0, 400.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # let day = |day: u8| Date { year: 2026, month: 3, day, ..Date::default() };
/// # let mut add = |page: u32, who: &str, on: u8, mut note: Annotation| {
/// #     note.title = Some(who.to_string());
/// #     note.set_modified(day(on));
/// #     annotate::add(&mut editor, page, &note)
/// # };
/// # let place = (72.0, 300.0, 92.0, 320.0);
/// # let figure = add(0, "Ada", 2, Annotation::text(place, "Check this figure."))?;
/// # add(0, "Ben", 3, Annotation::reply(figure, "It is 42."))?;
/// # add(1, "Ben", 4, Annotation::text(place, "Which year?"))?;
/// # let document = Document::open(editor.save(&WriteOptions::default()))?;
/// // Three comments on two pages, listed after the last one.
/// let mut editor = document.editor();
/// let mut summary = Summary::new(&TextStyle::new(&font, 10.0));
/// summary.heading = Some(("Comments".into(), TextStyle::new(&font, 18.0)));
/// summary.order = vec![SortBy::ascending(SortKey::Author)];
/// let inserted = summary.insert(&mut editor, document.page_count())?;
/// assert_eq!((inserted.comments, inserted.pages), (3, 2..3));
/// let reviewed = Document::open(editor.save(&WriteOptions::default()))?;
/// let text = reviewed.page(2).expect("the summary").text().plain_text();
/// assert!(text.starts_with("Comments") && text.contains("Check this figure."));
/// # Ok(())
/// # }
/// ```
#[derive(Clone, Debug)]
pub struct Summary {
    /// What a comment's text is set in.
    pub style: TextStyle,
    /// What is set in it of a comment beside its text: the page, who made it, when and what
    /// it is about above the text, and its states below.
    pub about: TextStyle,
    /// What stands above the first comment, and what it is set in.
    pub heading: Option<(String, TextStyle)>,
    /// Which threads are listed: those that this admits a comment of, each whole. All of
    /// them, unless it is set.
    pub filter: Filter,
    /// The order the threads are in, by the comment that begins each: that of the document,
    /// unless it is set.
    pub order: Vec<SortBy>,
    /// How wide and how high the pages are, in points: `None`, unless it is set, for as
    /// large as the page they are put before is shown.
    pub size: Option<(f64, f64)>,
    /// How much of a page is left free, in points: at its left side, its bottom, its right
    /// side and its top.
    pub margins: [f64; 4],
    /// How much further in than the comment it answers a reply starts, in points. None
    /// starts further in than the middle.
    pub indent: f64,
    /// How far apart two comments are, in points, beside what their lines ask.
    pub spacing: f64,
    /// What a page is called, `{}` in it being its label, or its number where it has none:
    /// `Page {}`, unless it is set.
    pub page: String,
    /// What a kind of comment is called, where that is not the name of its `/Subtype`.
    pub kinds: Vec<(AnnotationKind, String)>,
    /// What a state is called, where that is not its name ([`State::name`]).
    pub states: Vec<(State, String)>,
}

/// What [`Summary::insert`] put into a document.
///
/// ```
/// # use tinker_pdf::review::{InsertedSummary, Summary};
/// # use tinker_pdf::typeset::{TextFont, TextStyle};
/// # use tinker_pdf::{annotate, Annotation, Date, Document, DocumentBuilder};
/// # let japanese = tinker_pdf::CharacterCollection {
/// #     registry: "Adobe".to_owned(),
/// #     ordering: "Japan1".to_owned(),
/// #     supplement: Some(6),
/// # };
/// # let font = TextFont::cjk(tinker_pdf::CjkFont::new("Ryumin-Light", &japanese)?);
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(300.0, 400.0, |_| {});
/// # builder.add_page(300.0, 400.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # let day = |day: u8| Date { year: 2026, month: 3, day, ..Date::default() };
/// # let mut add = |page: u32, who: &str, on: u8, mut note: Annotation| {
/// #     note.title = Some(who.to_string());
/// #     note.set_modified(day(on));
/// #     annotate::add(&mut editor, page, &note)
/// # };
/// # let place = (72.0, 300.0, 92.0, 320.0);
/// # let figure = add(0, "Ada", 2, Annotation::text(place, "Check this figure."))?;
/// # add(0, "Ben", 3, Annotation::reply(figure, "It is 42."))?;
/// # let year = add(1, "Ben", 4, Annotation::text(place, "Which year?"))?;
/// // On a page before the first one.
/// let summary = Summary::new(&TextStyle::new(&font, 10.0));
/// let done: InsertedSummary = summary.insert(&mut editor, 0)?;
/// assert_eq!((done.pages, done.comments), (0..1, 3));
/// assert!(done.missing.is_empty() && done.unread.is_none());
/// assert_eq!(editor.page_count(), 3);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct InsertedSummary {
    /// The pages of the summary, by their places in the document they are now in.
    pub pages: Range<u32>,
    /// How many comments they have.
    pub comments: usize,
    /// The characters no font of their style has a glyph for, each once: each is drawn as
    /// its font's `.notdef` glyph.
    pub missing: Vec<char>,
    /// The first page whose comments are not listed, nor those of any after it, where the
    /// document has more than one review takes ([`Review::unread`]): its place now.
    pub unread: Option<u32>,
}

/// Why a document was given no summary of its comments. Nothing of it was changed.
///
/// ```
/// # use tinker_pdf::review::{Filter, Summary, SummaryError};
/// # use tinker_pdf::typeset::{TextFont, TextStyle};
/// # use tinker_pdf::{annotate, Annotation, Date, Document, DocumentBuilder};
/// # let japanese = tinker_pdf::CharacterCollection {
/// #     registry: "Adobe".to_owned(),
/// #     ordering: "Japan1".to_owned(),
/// #     supplement: Some(6),
/// # };
/// # let font = TextFont::cjk(tinker_pdf::CjkFont::new("Ryumin-Light", &japanese)?);
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(300.0, 400.0, |_| {});
/// # builder.add_page(300.0, 400.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # let day = |day: u8| Date { year: 2026, month: 3, day, ..Date::default() };
/// # let mut add = |page: u32, who: &str, on: u8, mut note: Annotation| {
/// #     note.title = Some(who.to_string());
/// #     note.set_modified(day(on));
/// #     annotate::add(&mut editor, page, &note)
/// # };
/// # let place = (72.0, 300.0, 92.0, 320.0);
/// # let figure = add(0, "Ada", 2, Annotation::text(place, "Check this figure."))?;
/// # add(0, "Ben", 3, Annotation::reply(figure, "It is 42."))?;
/// # let year = add(1, "Ben", 4, Annotation::text(place, "Which year?"))?;
/// let mut summary = Summary::new(&TextStyle::new(&font, 10.0));
/// let past = summary.insert(&mut editor, 9);
/// assert!(matches!(past, Err(SummaryError::NoSuchPlace { index: 9, pages: 2 })));
/// // Somebody who has said nothing.
/// summary.filter = Filter { authors: vec!["Eve".to_string()], ..Filter::default() };
/// assert!(matches!(summary.insert(&mut editor, 0), Err(SummaryError::NoComments)));
/// assert_eq!(editor.page_count(), 2);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug)]
#[non_exhaustive]
pub enum SummaryError {
    /// The document has no comment, or none that is asked for.
    ///
    /// Remedy: none is needed: there is nothing to list.
    NoComments,
    /// The document has no such place: it is past its last page.
    ///
    /// Remedy: name a place from 0 to the number of pages, which is the end.
    NoSuchPlace {
        /// The place asked for.
        index: u32,
        /// How many pages the document has.
        pages: u32,
    },
    /// The margins, or the size of the pages or of the text, leave no room for a line of a
    /// comment.
    ///
    /// Remedy: make the margins or the text smaller, or the page larger.
    NoRoom,
    /// The document claims to be PDF/A, and what was to be drawn is not allowed in one:
    /// what the builder refused.
    Refused(Vec<ArchivalRefusal>),
    /// The document as the editor has it could not be read.
    Unreadable(OpenError),
    /// The document's page labels could not be written.
    Labels(PageLabelError),
}

impl core::fmt::Display for SummaryError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            SummaryError::NoComments => f.write_str("there is no comment to list"),
            SummaryError::NoSuchPlace { index, pages } => {
                write!(f, "no place {index} in a document of {pages} pages")
            }
            SummaryError::NoRoom => f.write_str("the pages have no room for a line of a comment"),
            SummaryError::Refused(refusals) => {
                f.write_str("the document's archival profile refuses the summary")?;
                for refusal in refusals {
                    write!(f, "; {refusal}")?;
                }
                Ok(())
            }
            SummaryError::Unreadable(error) => write!(f, "the document cannot be read: {error}"),
            SummaryError::Labels(error) => write!(f, "the page labels cannot be kept: {error}"),
        }
    }
}

impl std::error::Error for SummaryError {}

impl From<NotMade> for SummaryError {
    fn from(why: NotMade) -> SummaryError {
        match why {
            NotMade::NoRoom => SummaryError::NoRoom,
            NotMade::Refused(refusals) => SummaryError::Refused(refusals),
            NotMade::Unreadable(error) => SummaryError::Unreadable(error),
        }
    }
}

/// A comment that is listed.
struct Entry<'a> {
    comment: &'a Comment,
    /// How many levels in it is set.
    depth: u32,
    /// The one that begins its thread, which is what a page shows of it.
    begins: &'a Comment,
}

/// Where the comments are laid.
struct Setting {
    area: Area,
    /// Whether they start at the right.
    mirrored: bool,
}

impl Setting {
    /// `text` in `style`, `across` being where from the left of the page it starts and how
    /// wide it is.
    fn piece<'t>(&self, (style, text): (&'t TextStyle, &'t str), across: (f64, f64)) -> Piece<'t> {
        let (left, width) = across;
        Piece {
            text,
            style,
            left,
            width,
            alignment: if self.mirrored {
                Alignment::Right
            } else {
                Alignment::Left
            },
        }
    }
}

/// What a text on a page is of: the entry with this place, or the heading.
type Of = Option<usize>;

impl Summary {
    /// Every comment in `style`, thread after thread as the document has them, a reply 18
    /// points further in than what it answers, on pages as large as the document's with an
    /// inch free at each side.
    #[must_use]
    pub fn new(style: &TextStyle) -> Summary {
        Summary {
            style: style.clone(),
            about: style.clone(),
            heading: None,
            filter: Filter::default(),
            order: Vec::new(),
            size: None,
            margins: [72.0; 4],
            indent: 18.0,
            spacing: style.size,
            page: "Page {}".into(),
            kinds: Vec::new(),
            states: Vec::new(),
        }
    }

    /// Sets the comments `editor`'s document has now on new pages, and puts them before page
    /// `index`, or after the last page where `index` is how many there are.
    ///
    /// Above what a comment says stand the page it is on, who made it, when that was and
    /// what it is about (`/Subj`), or for one that begins a thread and does not say, what it
    /// is; and below it the states users have set it to, but for the one every comment
    /// begins in. All of that is a link to the upper left corner of the comment that begins
    /// the thread, since a page shows no reply by itself. A comment that a page has no more
    /// room for starts the next, and one longer than a page is broken between its lines,
    /// each part a link.
    ///
    /// Where the style's direction is right to left, or is left to the text in a document
    /// whose viewer preferences say it reads so (12.2), the comments start at the right.
    ///
    /// In a tagged document the summary is read where it stands: a list (`L`, 14.8.4.3.3)
    /// with an item a thread, and in it the comment and a list of the replies to it. Every
    /// page keeps the label it had, and those of the summary have none.
    ///
    /// # Errors
    ///
    /// [`SummaryError`], and then nothing was changed.
    pub fn insert(
        &self,
        editor: &mut DocumentEditor,
        index: u32,
    ) -> Result<InsertedSummary, SummaryError> {
        let _entry = editor.enter("review::Summary::insert");
        let view = editor.view().map_err(SummaryError::Unreadable)?;
        let had = pages::count(&view);
        if index > had {
            return Err(SummaryError::NoSuchPlace { index, pages: had });
        }
        let review = over(editor);
        let entries = self.entries(&review);
        if entries.is_empty() {
            return Err(SummaryError::NoComments);
        }
        let beside = pages::at(&view, index.min(had.saturating_sub(1)));
        let letter = (Rect::US_LETTER.width(), Rect::US_LETTER.height());
        let size = self.size.or_else(|| beside.map(|page| page.size()));
        let size = size.unwrap_or(letter);
        let area = Area::within(size, self.margins)
            .filter(|_| self.indent.is_finite() && self.spacing.is_finite());
        let setting = Setting {
            area: area.ok_or(SummaryError::NoRoom)?,
            mirrored: sheets::is_mirrored(self.style.direction, &view),
        };

        // The number of a page counts the pages of the summary before it, and how long it is
        // how many those are. So the comments are laid for a number of pages, and again for
        // as many as that comes to, which only grows and the numbers with it, until they do.
        let labels = outline::page_labels(&view, had);
        let numbers_move = |entry: &Entry<'_>| labels.is_empty() && entry.comment.page >= index;
        let numbers_move = entries.iter().any(numbers_move);
        let mut count = 1;
        let (about, mut laid) = loop {
            let about = |entry: &Entry<'_>| {
                let page = entry.comment.page;
                let label = labels.get(page as usize).filter(|label| !label.is_empty());
                let before = if page >= index { count } else { 0 };
                let number = u64::from(page) + u64::from(before) + 1;
                let label = label.cloned().unwrap_or_else(|| number.to_string());
                self.about(entry.comment, self.page.replace("{}", &label))
            };
            let about: Vec<String> = entries.iter().map(about).collect();
            let laid = self.lay(&entries, &about, &setting);
            let laid = laid.ok_or(SummaryError::NoRoom)?;
            let came_to = u32::try_from(laid.len()).unwrap_or(u32::MAX);
            let does = came_to <= count || !numbers_move;
            count = count.max(came_to);
            if does {
                break (about, laid);
            }
        };
        // Longer numbers can break lines so that they take a page less.
        laid.resize_with(count as usize, Vec::new);

        let tagged = elements::has_tree(editor);
        let made = sheets::made(&view, size, &laid, |builder, page, sheet| {
            (0u32..).zip(sheet).all(|(mcid, laid)| {
                let role = if laid.of.is_some() { "Link" } else { "Caption" };
                if tagged {
                    page.raw(format!("/{role} <</MCID {mcid}>> BDC\n").as_bytes());
                }
                let corner = setting.area.corner(laid);
                let drawn = laid.text.draw(builder, page, corner);
                if tagged {
                    page.raw(b"EMC\n");
                }
                drawn
            })
        })?;
        let mut seen = BTreeSet::new();
        let missing = laid.iter().flatten().flat_map(|laid| laid.text.missing());
        let missing = missing.filter(|c| seen.insert(*c)).collect();

        editor.transaction(|editor| {
            editor
                .shift_page_labels(index, count)
                .map_err(SummaryError::Labels)?;
            let wanted: Vec<u32> = (0..count).collect();
            let pages = editor
                .import_pages(&made, &wanted, index)
                .ok_or(SummaryError::NoSuchPlace { index, pages: had })?;
            let placed = Placed {
                summary: self,
                entries: &entries,
                about: &about,
                setting: &setting,
                sheets: &laid,
                pages: &pages,
                index,
            };
            let held = placed.link(editor, &view);
            if tagged {
                placed.tag(editor, held);
            }
            Ok::<(), SummaryError>(())
        })?;
        let now = |page: u32| page.saturating_add(if page >= index { count } else { 0 });
        Ok(InsertedSummary {
            pages: index..index + count,
            comments: entries.len(),
            missing,
            unread: review.unread.map(now),
        })
    }

    /// The comments that are listed, in their order.
    fn entries<'a>(&self, review: &'a Review) -> Vec<Entry<'a>> {
        // Of each comment the one that begins its thread, and of each thread where it ends.
        let comments = &review.comments;
        let mut begins: Vec<usize> = Vec::with_capacity(comments.len());
        for (place, comment) in comments.iter().enumerate() {
            let above = comment.answers.and_then(|above| begins.get(above).copied());
            begins.push(above.unwrap_or(place));
        }
        let admitted = review.select(&self.filter, &[]).into_iter();
        let admitted = admitted.filter_map(|place| begins.get(place).copied());
        let admitted: HashSet<usize> = admitted.collect();
        let threads = Filter {
            replies: Some(false),
            ..Filter::default()
        };
        let threads = review.select(&threads, &self.order).into_iter();
        let mut entries = Vec::new();
        for first in threads.filter(|first| admitted.contains(first)) {
            let end = begins.partition_point(|begins| *begins <= first);
            let thread = comments.get(first..end).unwrap_or_default();
            let Some(begins) = thread.first() else {
                continue;
            };
            entries.extend(thread.iter().map(|comment| Entry {
                comment,
                depth: u32::try_from(comment.depth).map_or(DEEPEST, |depth| depth.min(DEEPEST)),
                begins,
            }));
        }
        entries
    }

    /// Where from the left of the page a comment `depth` levels in is, and how wide.
    fn across(&self, depth: u32, setting: &Setting) -> (f64, f64) {
        let area = &setting.area;
        let start = area.start(depth, self.indent);
        let left = area.left + if setting.mirrored { 0.0 } else { start };
        (left, area.width - start)
    }

    /// Lays the comments on as many pages as they take, `about` being what stands above what
    /// each says. `None` where a line of one has no room on a page to itself.
    fn lay(
        &self,
        entries: &[Entry<'_>],
        about: &[String],
        setting: &Setting,
    ) -> Option<Vec<Vec<Laid<Of>>>> {
        let mut sheets = Sheets::new(setting.area.height);
        let mut apart = 0.0;
        if let Some((heading, style)) = &self.heading {
            let whole = (setting.area.left, setting.area.width);
            sheets.add(None, 0.0, &[setting.piece((style, heading), whole)])?;
            apart = style.size;
        }
        for ((place, entry), about) in entries.iter().enumerate().zip(about) {
            let across = self.across(entry.depth, setting);
            let (said, states) = (said(entry.comment), self.states_of(entry.comment));
            let texts = [
                (&self.about, about),
                (&self.style, &said),
                (&self.about, &states),
            ];
            let pieces = texts.map(|(style, text)| setting.piece((style, text), across));
            sheets.add(Some(place), apart, &pieces)?;
            apart = self.spacing;
        }
        Some(sheets.pages())
    }

    /// What stands above what `comment` says: what the page it is on is called, `page`, who
    /// made it, when, and what it is about or what it is.
    fn about(&self, comment: &Comment, page: String) -> String {
        let annotation = &comment.annotation;
        let subject = annotation.subject.as_deref().map(sheets::on_one_line);
        let subject = subject.filter(|subject| !subject.is_empty());
        let begins = comment.answers.is_none();
        let kind = begins.then(|| {
            let own = annotation.kind.as_name();
            called(&self.kinds, &annotation.kind, own).to_owned()
        });
        let parts = [
            Some(page),
            comment.author().map(sheets::on_one_line),
            comment.date().map(|date| told(&date)),
            subject.or(kind),
        ];
        let parts = parts.into_iter().flatten().filter(|part| !part.is_empty());
        parts.collect::<Vec<_>>().join(", ")
    }

    /// The states that users have set `comment` to, each after who did.
    fn states_of(&self, comment: &Comment) -> String {
        let states = comment
            .states()
            .map(|change| (change.user.as_deref(), change.state));
        let states = states.filter(|(_, state)| *state != state.model().default_state());
        let states = states.map(|(user, state)| {
            let state = called(&self.states, &state, state.name());
            match user.map(sheets::on_one_line) {
                Some(user) if !user.is_empty() => format!("{user}: {state}"),
                _ => state.to_owned(),
            }
        });
        states.collect::<Vec<_>>().join("; ")
    }
}

/// What `names` has for `one`, or its `own` name.
fn called<'a, T: PartialEq>(names: &'a [(T, String)], one: &T, own: &'a str) -> &'a str {
    let named = names.iter().find(|(of, _)| of == one);
    named.map_or(own, |(_, name)| name)
}

/// What `comment` says, without what is blank at its ends, and with a space for what in it
/// is no character to set.
fn said(comment: &Comment) -> String {
    let text = comment.annotation.contents.as_deref().unwrap_or_default();
    let blank =
        |c: char| c.is_control() && !matches!(c, '\t'..='\r' | '\u{1C}'..='\u{1F}' | '\u{85}');
    text.trim().replace(blank, " ")
}

/// `date` as ISO 8601 writes one, with a space before the time.
fn told(date: &Date) -> String {
    let zone = match date.utc_offset_minutes {
        None => String::new(),
        Some(0) => "Z".to_owned(),
        Some(minutes) => {
            let sign = if minutes < 0 { '-' } else { '+' };
            let minutes = minutes.unsigned_abs();
            format!("{sign}{:02}:{:02}", minutes / 60, minutes % 60)
        }
    };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}{zone}",
        date.year, date.month, date.day, date.hour, date.minute
    )
}

/// The summary, on the pages of the document it was put in.
struct Placed<'a> {
    summary: &'a Summary,
    entries: &'a [Entry<'a>],
    /// What stands above what each says.
    about: &'a [String],
    setting: &'a Setting,
    sheets: &'a [Vec<Laid<Of>>],
    pages: &'a [ObjRef],
    /// The place of the first of the pages.
    index: u32,
}

/// What the structure of a tagged document has to hold of the summary.
struct Held {
    heading: Vec<Kid>,
    /// The marked content of each entry, and its links.
    entries: Vec<Vec<Kid>>,
}

impl Placed<'_> {
    /// Links each comment to its place, and says which marked content and which annotations
    /// each is.
    fn link(&self, editor: &mut DocumentEditor, view: &CosDocument) -> Held {
        let mut held = Held {
            heading: Vec::new(),
            entries: self.entries.iter().map(|_| Vec::new()).collect(),
        };
        for ((place, sheet), page) in (self.index..).zip(self.sheets).zip(self.pages) {
            let page = *page;
            let mut marks = 0u32..;
            for pieces in sheet.chunk_by(|one, next| one.of == next.of) {
                let marks = marks.by_ref().zip(pieces);
                let contents = marks.map(|(mcid, _)| Kid::Content { page, mcid });
                let of = pieces.first().and_then(|piece| piece.of);
                let entry = of.and_then(|of| self.entries.get(of));
                let kids = of.and_then(|of| held.entries.get_mut(of));
                let (Some(entry), Some(kids)) = (entry, kids) else {
                    held.heading.extend(contents);
                    continue;
                };
                kids.extend(contents);
                let mut link = self.over(entry, pieces);
                // For who cannot see where it is (12.5.2).
                link.contents = of.and_then(|of| self.about.get(of)).cloned();
                let target = self.target(entry, view);
                let link = annotate::add_link(editor, place, &link, &target).ok();
                kids.extend(link.map(|annotation| Kid::Annotation { page, annotation }));
            }
        }
        held
    }

    /// A link over `pieces`, which are what a page has of `entry`.
    fn over(&self, entry: &Entry<'_>, pieces: &[Laid<Of>]) -> Annotation {
        let area = &self.setting.area;
        let (left, width) = self.summary.across(entry.depth, self.setting);
        let top = pieces.first().map_or(0.0, |piece| piece.top);
        let last = pieces.last();
        let bottom = last.map_or(top, |piece| piece.top + piece.text.height());
        Annotation::link((left, area.top - bottom, left + width, area.top - top))
    }

    /// Where `entry` goes: to what begins its thread, on the place its page has now.
    fn target(&self, entry: &Entry<'_>, view: &CosDocument) -> Target {
        let Comment {
            page, annotation, ..
        } = entry.begins;
        let turned = pages::at(view, *page).map_or(0, |page| page.rotation);
        let added = u32::try_from(self.pages.len()).unwrap_or(u32::MAX);
        let index = page.saturating_add(if *page >= self.index { added } else { 0 });
        view_from(index, turned, annotation.rect)
    }

    /// Puts what the summary is into the structure of the document, read before the pages it
    /// stands before.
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
        let summary = Element { role: b"L", kids };
        let after = (self.index..).nth(self.pages.len()).unwrap_or(u32::MAX);
        elements::insert(editor, &summary, after);
        elements::tab_as_read(editor, self.pages);
    }
}

/// The comments next that are `depth` levels in, each an `LI` with an `L` of the replies to
/// it in its body.
fn items<'a, I>(entries: &mut Peekable<I>, depth: u32) -> Vec<Kid>
where
    I: Iterator<Item = (&'a Entry<'a>, Vec<Kid>)>,
{
    let holding = |role: &'static [u8], kids: Vec<Kid>| Kid::Element(Element { role, kids });
    let mut items = Vec::new();
    while let Some((entry, kids)) = entries.next_if(|(entry, _)| entry.depth >= depth) {
        let mut body = vec![holding(b"P", vec![holding(b"Link", kids)])];
        let replies = self::items(entries, entry.depth + 1);
        if !replies.is_empty() {
            body.push(holding(b"L", replies));
        }
        items.push(holding(b"LI", vec![holding(b"LBody", body)]));
    }
    items
}
