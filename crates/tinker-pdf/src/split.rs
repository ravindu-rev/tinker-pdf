//! A document split into pieces: where it is parted, and what a piece carries.
//!
//! Feature documentation: `docs/features/editing.md`, *Splitting a document*.
//!
//! Each way of splitting ([`by_count`], [`by_outline`], [`by_size`],
//! [`by_blank_pages`]) says where the pieces of a document are and changes
//! nothing: a [`Piece`] is a list of its pages and a name for its file.
//! [`Piece::editor`] is the document it makes, and [`Piece::save`] writes it.
//!
//! # What a piece carries
//!
//! Its pages, and what the document says of them: the items of the outline
//! that go to them, the names of places on them, their fields, articles and
//! structure, and the labels they had. Nothing in it names another page of the
//! document, so none goes along in its file, and a link to one is not there.
//! What belongs to the document as a whole is in every piece: its title and
//! metadata, its files, its layers.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use tinker_pdf_content::SearchOptions;
use tinker_pdf_cos::dest::{Destination, Resolver};
use tinker_pdf_cos::outline::OutlineItem;
use tinker_pdf_cos::{DocumentEditor, WriteMode};
use tinker_pdf_shape::unicode::{default_ignorable, hangul_decomposition};
use tinker_pdf_unicode::{grapheme, unicode};

use crate::analysis::drawn_box;
use crate::write::{self, SaveOptions, Saved};
use crate::{page_objects, sort, Document, RenderOptions};

/// How long a title is as the name of a file, in bytes. File systems take
/// names of 255 bytes, or of as many characters: this leaves room beside it
/// for the name of the document, a number and an extension.
const LONGEST: usize = 120;

/// One piece of a document: some of its pages.
///
/// The ways of splitting a document make these, and so may a caller that
/// parts one at places of its own, for instance those of a
/// [`crate::page_ranges::PageRanges`].
///
/// A piece that a caller parts at a place of its own, by a list of pages that somebody typed:
///
/// ```
/// # use tinker_pdf::page_ranges::PageRanges;
/// # use tinker_pdf::split::Piece;
/// # use tinker_pdf::write::SaveOptions;
/// # use tinker_pdf::{Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # for _ in 0..9 {
/// #     builder.add_page(200.0, 100.0, |_| {});
/// # }
/// # let document = Document::open(builder.finish())?;
/// let pages = PageRanges::parse("1,4-6")?.pages(document.page_count());
/// let piece = Piece { name: "extract".to_string(), pages };
/// let saved = piece.save(&document, &SaveOptions::default())?;
/// assert_eq!(Document::open(saved.bytes)?.page_count(), 4);
///
/// // Or changed first, as a document of its own.
/// let mut editor = piece.editor(&document)?;
/// editor.rotate_page(0, 90);
/// assert_eq!((editor.page_count(), editor.page_rotation(0)), (4, Some(90)));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Piece {
    /// What a file of the piece is named, without its extension: the title of
    /// the item of the outline that the piece begins with, made safe, or the
    /// numbers of its first and its last page. No two pieces of one [`Split`]
    /// have the same, and none two that a file system takes for the same, which
    /// may pass over capitals and accents.
    pub name: String,
    /// The places of its pages in the document, counted from zero.
    pub pages: Vec<u32>,
}

/// The pieces a document is split into.
///
/// ```
/// # use tinker_pdf::bookmarks::{self, OutlineFormat};
/// # use tinker_pdf::split::{by_outline, Split};
/// # use tinker_pdf::{Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # for _ in 0..4 {
/// #     builder.add_page(200.0, 100.0, |_| {});
/// # }
/// # let outline = "Terms\tpage 1\nAppendix\nPrices\tpage 3\n";
/// # builder.set_outline(bookmarks::import(outline, OutlineFormat::Text)?);
/// # let document = Document::open(builder.finish())?;
/// // Of three items of an outline one goes nowhere, so that there are two pieces.
/// let Split { pieces, warnings, .. } = by_outline(&document)?;
/// let files = pieces.iter().map(|piece| format!("{}.pdf", piece.name));
/// assert_eq!(files.collect::<Vec<_>>(), ["Terms.pdf", "Prices.pdf"]);
/// assert!(warnings[0].to_string().contains("Appendix"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Split {
    /// The pieces, in the order of their first pages.
    pub pieces: Vec<Piece>,
    /// What came out otherwise than was asked.
    pub warnings: Vec<SplitWarning>,
}

/// Something that came out otherwise than was asked, and where.
///
/// ```
/// # use tinker_pdf::split::{by_size, SplitWarning};
/// # use tinker_pdf::write::SaveOptions;
/// # use tinker_pdf::{Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let many: Vec<String> = (0..4000).map(|at| format!("{} {at} m ", at * 7 % 199)).collect();
/// # builder.add_page(200.0, 100.0, |page| page.raw(many.concat().as_bytes()));
/// # let document = Document::open(builder.finish())?;
/// // No piece is to be over four kilobytes, and the second page is by itself.
/// let split = by_size(&document, 4096, &SaveOptions::default())?;
/// let over = split.warnings.iter().filter_map(|warning| match warning {
///     SplitWarning::PageOverLimit { page, bytes } if *bytes > 4096 => Some(*page),
///     _ => None,
/// });
/// assert_eq!(over.collect::<Vec<_>>(), [1]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SplitWarning {
    /// Neither an item at the top of the outline nor one under it goes to a
    /// page of the document, so no piece begins there.
    ///
    /// Remedy: point the entry at a page with `DocumentEditor::set_outline`,
    /// where a piece is to begin there.
    ItemWithoutPage {
        /// Its place among the items at the top, counted from zero.
        item: usize,
        /// Its title, as the document has it.
        title: String,
    },
    /// A page is over the limit by itself, and so is the piece it is.
    ///
    /// Remedy: raise the limit, or make the document smaller first, as
    /// `tpdf optimise` does.
    PageOverLimit {
        /// Its place in the document, counted from zero.
        page: u32,
        /// How many bytes the piece is.
        bytes: usize,
    },
}

impl fmt::Display for SplitWarning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SplitWarning::ItemWithoutPage { item, title } => write!(
                f,
                "no piece begins with item {} of the outline, {title:?}, which goes to no page",
                item + 1
            ),
            SplitWarning::PageOverLimit { page, bytes } => write!(
                f,
                "page {} is over the limit by itself, at {bytes} bytes",
                u64::from(*page) + 1
            ),
        }
    }
}

/// Why a document is not split, or a piece of it not made.
///
/// ```
/// # use tinker_pdf::split::{by_count, by_outline, Piece, SplitError};
/// # use tinker_pdf::{Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let document = Document::open(builder.finish())?;
/// assert_eq!(by_outline(&document), Err(SplitError::NoItems));
/// assert_eq!(by_count(&document, 0), Err(SplitError::Setting("count")));
/// // The second page of a document that has one.
/// let piece = Piece { name: "2".to_string(), pages: vec![1] };
/// let refused = piece.editor(&document).err();
/// assert_eq!(refused, Some(SplitError::NoPage { page: 1, count: 1 }));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SplitError {
    /// No document can be split by the setting named.
    ///
    /// Remedy: give a number of pages, a size or a level of 1 or more.
    Setting(&'static str),
    /// The document has no outline, or none of its items goes to a page.
    ///
    /// Remedy: split the document by its pages, or write it an outline first.
    NoItems,
    /// The piece has no pages.
    ///
    /// Remedy: give each piece one page at least.
    Empty,
    /// The document has no such page.
    ///
    /// Remedy: name a page that the document has. Pages count from 0.
    NoPage {
        /// The place asked for, counted from zero.
        page: u32,
        /// How many pages the document has.
        count: u32,
    },
}

impl fmt::Display for SplitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SplitError::Setting(which) => write!(f, "no document can be split by this {which}"),
            SplitError::NoItems => f.write_str("no item of an outline goes to one of the pages"),
            SplitError::Empty => f.write_str("the piece has no pages"),
            SplitError::NoPage { page, count } => write!(
                f,
                "there is no page {}, the document has {count}",
                u64::from(*page) + 1
            ),
        }
    }
}

impl std::error::Error for SplitError {}

impl Piece {
    /// The piece as a document of its own, not yet written: `document` with
    /// these pages, in this order, and what belongs to them alone. A page named
    /// twice is there twice.
    ///
    /// A save that writes every object there is would write the other pages all
    /// the same, so what is made of this is saved with
    /// [`crate::WriteOptions::garbage_collect`], as [`Piece::save`] does it.
    ///
    /// # Errors
    ///
    /// [`SplitError::Empty`] for a piece without pages, and
    /// [`SplitError::NoPage`] for one with a page the document does not have.
    pub fn editor(&self, document: &Document) -> Result<DocumentEditor, SplitError> {
        let count = document.page_count();
        if self.pages.is_empty() {
            return Err(SplitError::Empty);
        }
        if let Some(page) = self.pages.iter().copied().find(|page| *page >= count) {
            return Err(SplitError::NoPage { page, count });
        }
        let mut editor = document.editor();
        editor.keep_pages(&self.pages);
        editor.forget_removed_pages();
        editor.label_as_at(&self.pages);
        Ok(editor)
    }

    /// Writes the piece, as [`crate::write::save`] writes a document with
    /// `options`, but always whole and without the pages it does not have:
    /// neither [`crate::WriteOptions::mode`] nor
    /// [`crate::WriteOptions::garbage_collect`] is read.
    ///
    /// A piece of an encrypted document is written without encryption where
    /// `options` name none, which [`DocumentEditor::check_save`] of
    /// [`Piece::editor`] refuses for who asks it first.
    ///
    /// # Errors
    ///
    /// Those of [`Piece::editor`].
    pub fn save(&self, document: &Document, options: &SaveOptions) -> Result<Saved, SplitError> {
        let mut editor = self.editor(document)?;
        Ok(write::save(&mut editor, &alone(options)))
    }
}

/// `options` for a file that is to have nothing of a document but a piece of it.
pub(crate) fn alone(options: &SaveOptions) -> SaveOptions {
    let mut options = options.clone();
    options.write.mode = WriteMode::Rewrite;
    options.write.garbage_collect = true;
    options
}

/// Splits `document` into pieces of `count` pages each, the last of them of
/// what is left, named by their pages: `0001-0010`, `0011-0020`.
///
/// ```
/// use tinker_pdf::split::by_count;
/// use tinker_pdf::write::SaveOptions;
/// use tinker_pdf::{Document, DocumentBuilder};
///
/// let mut builder = DocumentBuilder::new();
/// for _ in 0..5 {
///     builder.add_page(200.0, 100.0, |_| {});
/// }
/// let document = Document::open(builder.finish())?;
/// let pieces = by_count(&document, 2)?.pieces;
/// let names: Vec<&str> = pieces.iter().map(|piece| piece.name.as_str()).collect();
/// assert_eq!(names, ["0001-0002", "0003-0004", "0005"]);
///
/// let last = pieces[2].save(&document, &SaveOptions::default())?;
/// assert_eq!(Document::open(last.bytes)?.page_count(), 1);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Errors
///
/// [`SplitError::Setting`] for a `count` of none.
pub fn by_count(document: &Document, count: u32) -> Result<Split, SplitError> {
    if count == 0 {
        return Err(SplitError::Setting("count"));
    }
    let mut split = Split::default();
    let mut from = 0;
    while from < document.page_count() {
        let to = from.saturating_add(count).min(document.page_count());
        split.pieces.push(Piece::between(from, to));
        from = to;
    }
    Ok(split)
}

/// Splits `document` where the items at the top of its outline go, so that
/// each piece is one of them, from its page to the page before the next one's,
/// and is named by its title. What comes before the first is a piece too.
///
/// An item goes to the page its destination is on, whatever the place on it:
/// a page belongs to the item that begins on it, and to each of them where
/// several do. A heading that goes nowhere itself begins with the first item
/// under it that does.
///
/// A title is made safe as the name of a file on every system: characters that
/// one of them gives a meaning are `_`, what is not seen is left out, and it is
/// cut after 120 bytes. One that comes again has a number behind it, `Notes (2)`,
/// and an item without a title is named by its number among the items.
///
/// ```
/// # use tinker_pdf::bookmarks::{self, OutlineFormat};
/// # use tinker_pdf::split::by_outline;
/// # use tinker_pdf::{Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # for _ in 0..6 {
/// #     builder.add_page(200.0, 100.0, |_| {});
/// # }
/// # let outline = "Beginnings\tpage 2\nWhat/then?\tpage 4\nBeginnings\tpage 6\n";
/// # builder.set_outline(bookmarks::import(outline, OutlineFormat::Text)?);
/// # let document = Document::open(builder.finish())?;
/// // A book whose chapters begin on its second, its fourth and its sixth page.
/// let chapters = by_outline(&document)?.pieces;
/// let names = chapters.iter().map(|chapter| chapter.name.as_str());
/// assert_eq!(names.collect::<Vec<_>>(), ["0001", "Beginnings", "What_then_", "Beginnings (2)"]);
/// assert_eq!(chapters[1].pages, [1, 2]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Errors
///
/// [`SplitError::NoItems`] where no item goes to a page.
pub fn by_outline(document: &Document) -> Result<Split, SplitError> {
    let count = document.page_count();
    let resolver = Resolver::new(&document.inner);
    let place = |item: &OutlineItem| {
        let to = match item.destination.as_ref()? {
            Destination::Named(name) => resolver.resolve_named(name)?,
            to => to.clone(),
        };
        match to {
            Destination::Explicit { page_index, .. } => page_index.filter(|page| *page < count),
            _ => None,
        }
    };
    let mut split = Split::default();
    let mut starts = Vec::new();
    for (item, at_top) in document.outline().into_iter().enumerate() {
        let items = OutlineItem::flatten(std::slice::from_ref(&at_top));
        match items.into_iter().find_map(|(_, item)| place(item)) {
            Some(page) => {
                let name = file_name(&at_top.title);
                starts.push((page, name.unwrap_or_else(|| (item + 1).to_string())));
            }
            None => split.warnings.push(SplitWarning::ItemWithoutPage {
                item,
                title: at_top.title,
            }),
        }
    }
    sort::by_key(&mut starts, |(page, _)| *page);
    let Some((first, _)) = starts.first() else {
        return Err(SplitError::NoItems);
    };
    let mut names = Names::default();
    if *first > 0 {
        let mut before = Piece::between(0, *first);
        before.name = names.give(&before.name);
        split.pieces.push(before);
    }
    let after: Vec<u32> = starts.iter().skip(1).map(|(page, _)| *page).collect();
    let after = after.into_iter().chain([count]);
    for ((from, name), after) in starts.into_iter().zip(after) {
        let mut piece = Piece::between(from, after.max(from.saturating_add(1)));
        piece.name = names.give(&name);
        split.pieces.push(piece);
    }
    Ok(split)
}

/// Splits `document` into pieces of at most `limit` bytes each, every one of as
/// many pages as keep it so, named by their pages as [`by_count`] names them.
/// How large one is, is how large [`Piece::save`] writes it with `options`, so
/// it is to be written with the same.
///
/// A page that is larger by itself is a piece by itself, and
/// [`SplitWarning::PageOverLimit`] says so.
///
/// Each piece is written more than once to find where it ends: about twice
/// where the pages are much alike, and more often where one piece has many more
/// of them than the one before.
///
/// ```
/// # use tinker_pdf::split::by_size;
/// # use tinker_pdf::write::SaveOptions;
/// # use tinker_pdf::{Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # for _ in 0..6 {
/// #     builder.add_page(200.0, 100.0, |page| page.raw(&b"0 0 m 100 50 l S\n".repeat(60)));
/// # }
/// # let document = Document::open(builder.finish())?;
/// // Six pages of a kilobyte each, for a mailbox that takes three at a time.
/// let options = SaveOptions::default();
/// let split = by_size(&document, 3500, &options)?;
/// assert!(split.pieces.len() > 1 && split.warnings.is_empty());
/// let pages: Vec<u32> = split.pieces.iter().flat_map(|piece| piece.pages.clone()).collect();
/// assert_eq!(pages, [0, 1, 2, 3, 4, 5]);
/// for piece in &split.pieces {
///     assert!(piece.save(&document, &options)?.bytes.len() <= 3500);
/// }
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Errors
///
/// [`SplitError::Setting`] for a `limit` of nothing.
pub fn by_size(
    document: &Document,
    limit: usize,
    options: &SaveOptions,
) -> Result<Split, SplitError> {
    if limit == 0 {
        return Err(SplitError::Setting("limit"));
    }
    let count = document.page_count();
    let mut split = Split::default();
    let mut from = 0;
    let mut had = 1;
    while from < count {
        let left = count.saturating_sub(from);
        // The most pages found to fit, and the fewest found not to, with how
        // large they are.
        let mut fit = 0;
        let mut over: Option<(u32, usize)> = None;
        let mut pages = had.clamp(1, left);
        let mut step = 1u32;
        loop {
            let piece = Piece::between(from, from.saturating_add(pages));
            let bytes = piece.save(document, options)?.bytes.len();
            match bytes <= limit {
                true => fit = pages,
                false => over = Some((pages, bytes)),
            }
            pages = match over {
                None if fit >= left => break,
                None => fit.saturating_add(step).min(left),
                Some((over, _)) if over.saturating_sub(fit) <= 1 => break,
                Some((over, _)) if fit == 0 => over.saturating_sub(step).max(1),
                Some((over, _)) => fit + (over - fit) / 2,
            };
            step = step.saturating_mul(2);
        }
        if let (0, Some((_, bytes))) = (fit, over) {
            split
                .warnings
                .push(SplitWarning::PageOverLimit { page: from, bytes });
        }
        had = fit.max(1);
        let to = from.saturating_add(had);
        split.pieces.push(Piece::between(from, to));
        from = to;
    }
    Ok(split)
}

/// Splits `document` at its blank pages, as the sheets are laid between the
/// papers of a stack that is scanned: each piece is the pages between two of
/// them, named as [`by_count`] names them, and the blank pages are in none.
///
/// Blank is a page on which nothing is drawn ([`crate::Page::analysis`]), on a
/// layer that is not shown either, nothing can be read and no annotation is. A
/// picture of blank paper is not, nor is a page painted white, nor one of
/// letters that no face is found for.
///
/// ```
/// # use tinker_pdf::split::by_blank_pages;
/// # use tinker_pdf::{Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # for drawn in [true, true, false, true, false, true, true] {
/// #     builder.add_page(200.0, 100.0, |page| {
/// #         if drawn {
/// #             page.fill_rect(20.0, 20.0, 60.0, 60.0, 0.5);
/// #         }
/// #     });
/// # }
/// # let scanned = Document::open(builder.finish())?;
/// // Three letters, with a blank sheet between each two of them.
/// let letters = by_blank_pages(&scanned).pieces;
/// let pages = letters.into_iter().map(|letter| letter.pages);
/// assert_eq!(pages.collect::<Vec<_>>(), [vec![0, 1], vec![3], vec![5, 6]]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[must_use]
pub fn by_blank_pages(document: &Document) -> Split {
    let mut split = Split::default();
    let mut from = 0;
    for at in 0..document.page_count() {
        if is_blank(document, at) {
            if from < at {
                split.pieces.push(Piece::between(from, at));
            }
            from = at.saturating_add(1);
        }
    }
    if from < document.page_count() {
        split
            .pieces
            .push(Piece::between(from, document.page_count()));
    }
    split
}

/// Whether there is nothing on the page at `at`, seen or not.
fn is_blank(document: &Document, at: u32) -> bool {
    let Some(page) = document.page(at) else {
        return false;
    };
    let drawn = drawn_box(&page, &RenderOptions::default()).is_some();
    if drawn || !page.annotations().is_empty() || !page.text().plain_text().trim().is_empty() {
        return false;
    }
    // What stands on a layer that is not shown is no mark of the page.
    page_objects::read(&document.editor(), at).is_ok_and(|page| {
        let objects = page.walk();
        objects.iter().all(|(_, object)| object.hidden_by.is_none())
    })
}

impl Piece {
    /// The pages from `from` to the one before `to`, named by their numbers.
    fn between(from: u32, to: u32) -> Piece {
        let first = u64::from(from) + 1;
        let name = match u64::from(to) {
            last if last <= first => format!("{first:04}"),
            last => format!("{first:04}-{last:04}"),
        };
        Piece {
            name,
            pages: (from..to).collect(),
        }
    }
}

/// The names given to files that lie beside each other, such as the pieces of
/// one document.
#[derive(Default)]
pub(crate) struct Names {
    /// Each as [`compared`] has it.
    given: BTreeSet<String>,
    /// How often each that was asked for again was, by the same.
    again: BTreeMap<String, u32>,
}

impl Names {
    /// `name`, with a number behind it where it is given already.
    pub(crate) fn give(&mut self, name: &str) -> String {
        self.give_before(name, "")
    }

    /// `name` with `extension` behind it, and with a number between the two
    /// where that is given already.
    pub(crate) fn give_before(&mut self, name: &str, extension: &str) -> String {
        let whole = format!("{name}{extension}");
        let key = compared(&whole);
        if self.given.insert(key.clone()) {
            return whole;
        }
        let number = self.again.entry(key).or_insert(1);
        loop {
            *number += 1;
            let numbered = format!("{name} ({number}){extension}");
            if self.given.insert(compared(&numbered)) {
                return numbered;
            }
        }
    }
}

/// What two names that some file system takes for one have in common: their
/// letters without capitals, accents and what is not seen, a syllable of
/// Hangul by its letters.
fn compared(name: &str) -> String {
    let fold = SearchOptions {
        diacritic_insensitive: true,
        ..SearchOptions::default()
    };
    let mut out = String::with_capacity(name.len());
    for c in fold.fold(name).to_uppercase().chars() {
        match hangul_decomposition(c) {
            Some((lead, vowel, trail)) => {
                out.push(lead);
                out.push(vowel);
                out.extend(trail);
            }
            None if default_ignorable(c) => {}
            None => out.push(c),
        }
    }
    out
}

/// The names Windows keeps for its devices, whatever stands after a dot in
/// them.
const DEVICES: [&str; 6] = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"];

/// `title` as the name of a file on every system, or nothing where none of it
/// can be one.
pub(crate) fn file_name(title: &str) -> Option<String> {
    // Windows leaves out what stands at the end of these, and a name that
    // begins with a dot is one that other systems hide.
    let edges = [' ', '.'];
    let mut name = String::with_capacity(title.len().min(LONGEST));
    for c in title.chars() {
        let c = match c.is_whitespace() || c.is_control() {
            true => ' ',
            false => c,
        };
        match c {
            _ if name.is_empty() && edges.contains(&c) => {}
            ' ' if name.ends_with(' ') => {}
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => name.push('_'),
            // These two join letters or keep them apart, and the selectors say
            // which look one has.
            '\u{200c}' | '\u{200d}' | '\u{fe00}'..='\u{fe0f}' => name.push(c),
            _ if default_ignorable(c) => {}
            _ if unicode::is_unassigned(c) => name.push('_'),
            _ => name.push(c),
        }
        if name.len() > LONGEST {
            break;
        }
    }
    let mut name = name.trim_end_matches(edges);
    if name.len() > LONGEST {
        let units = grapheme::units(name).into_iter();
        let end = units.take_while(|end| *end <= LONGEST).last();
        name = name.get(..end.unwrap_or(0))?.trim_end_matches(edges);
    }
    if name.chars().all(default_ignorable) {
        return None;
    }
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    let stem = stem.to_ascii_uppercase();
    let port = stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        .is_some_and(|port| {
            let mut port = port.chars();
            let digit = |c: char| c.is_ascii_digit() || matches!(c, '\u{b9}' | '\u{b2}' | '\u{b3}');
            port.next().is_some_and(digit) && port.next().is_none()
        });
    Some(match port || DEVICES.contains(&stem.as_str()) {
        true => format!("_{name}"),
        false => name.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(title: &str) -> String {
        file_name(title).unwrap_or_default()
    }

    #[test]
    fn a_title_is_safe_as_the_name_of_a_file() {
        for (title, name) in [
            ("Introduction", "Introduction"),
            ("Results: 2024/25", "Results_ 2024_25"),
            (r#"a<b>c:d"e/f\g|h?i*j"#, "a_b_c_d_e_f_g_h_i_j"),
            ("  two\r\n lines\tand  a tab ", "two lines and a tab"),
            ("a line\u{2028}and\u{85}another", "a line and another"),
            ("\u{202e}turned\u{202c} round\u{200b}", "turned round"),
            (".hidden", "hidden"),
            ("and so on...", "and so on"),
            ("1.2. Scope .", "1.2. Scope"),
            ("..", ""),
            ("\u{a0}\u{3000}", ""),
            ("\u{ad}\u{feff}", ""),
            ("\u{200d}", ""),
            // What joins letters or keeps them apart stays, and so does what
            // says how one looks.
            (
                "\u{646}\u{645}\u{6cc}\u{200c}\u{634}\u{648}\u{62f}",
                "\u{646}\u{645}\u{6cc}\u{200c}\u{634}\u{648}\u{62f}",
            ),
            ("\u{2764}\u{fe0f}", "\u{2764}\u{fe0f}"),
            ("\u{ffff}", "_"),
            ("con", "_con"),
            ("NUL.txt", "_NUL.txt"),
            ("Aux .notes", "_Aux .notes"),
            ("COM7", "_COM7"),
            ("lpt\u{b2}", "_lpt\u{b2}"),
            ("COM10", "COM10"),
            ("Con: what stands against it", "Con_ what stands against it"),
            ("Console", "Console"),
        ] {
            assert_eq!(named(title), name, "{title:?}");
        }
    }

    #[test]
    fn a_long_title_is_cut_between_letters() {
        let long = "n".repeat(LONGEST + 1);
        assert_eq!(named(&long), "n".repeat(LONGEST));
        // The last letter is two characters, the first of which would fit.
        let accented = format!("{}e\u{301}", "n".repeat(LONGEST - 1));
        assert_eq!(named(&accented), "n".repeat(LONGEST - 1));
        // One that just fits is whole.
        let accented = format!("{}e\u{301}", "n".repeat(LONGEST - 3));
        assert_eq!(named(&accented), accented);
        // What is cut ends with no space.
        let spaced = format!("{} and more", "n".repeat(LONGEST - 1));
        assert_eq!(named(&spaced), "n".repeat(LONGEST - 1));
        assert_eq!(named(&" ".repeat(LONGEST * 2)), "");
        // All of one letter: nothing of it can be had.
        let marks = format!("e{}", "\u{301}".repeat(LONGEST));
        assert_eq!(named(&marks), "");
    }

    #[test]
    fn a_name_is_given_once() {
        let mut names = Names::default();
        for (name, given) in [
            ("Notes", "Notes"),
            ("Notes", "Notes (2)"),
            ("notes", "notes (3)"),
            ("N\u{f3}tes", "N\u{f3}tes (4)"),
            ("Notes (5)", "Notes (5)"),
            ("Notes", "Notes (6)"),
            ("Notes (5)", "Notes (5) (2)"),
            ("Stra\u{df}e", "Stra\u{df}e"),
            ("STRASSE", "STRASSE (2)"),
            ("\u{ac00}", "\u{ac00}"),
            ("\u{1100}\u{1161}", "\u{1100}\u{1161} (2)"),
            (
                "\u{39f}\u{394}\u{39f}\u{3a3}",
                "\u{39f}\u{394}\u{39f}\u{3a3}",
            ),
            (
                "\u{3bf}\u{3b4}\u{3bf}\u{3c2}",
                "\u{3bf}\u{3b4}\u{3bf}\u{3c2} (2)",
            ),
        ] {
            assert_eq!(names.give(name), given);
        }
    }
}
