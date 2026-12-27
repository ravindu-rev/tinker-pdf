//! An outline made of a document's headings.
//!
//! Those of a tagged document are what its structure tree says is one
//! (14.8.4.3), as [`Document::export`] reads them. A page the tree says nothing of,
//! as every page of a document with none is, has those it shows as such: a short
//! block of its body that is set larger than the text of the document, or a line in
//! bold.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use tinker_pdf_content::{hyphen_join, TextLine};

use crate::compare::read::{no_space_between, Line, Spaced};
use crate::export::{ExportBlock, ExportOptions, ExportWarning, Inline};
use crate::math::MathElement;
use crate::placing::view_from;
use crate::reading_order::{runs_across, InferenceOptions, Role};
use crate::{CharFlags, Document, OutlineEntry, Target};

/// The levels a heading can have, from 1.
const LEVELS: u8 = 6;

/// The most lines a heading that is found by how it is set has.
const MAX_LINES: usize = 3;

/// The least size of such a heading, in hundredths of that of the document's text.
const LARGER: u64 = 115;

/// How much larger than another a size is that is of the same level, in hundredths.
const ALIKE: u64 = 105;

/// How [`generate`] finds the headings of a document.
///
/// ```
/// # use tinker_pdf::bookmarks::{self, GenerateOptions, HeadingSource};
/// # use tinker_pdf::{Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_base_font(b"F", b"Helvetica");
/// # builder.add_page(400.0, 600.0, |page| {
/// #     page.tagged(b"H1", |page| page.text(b"F", 11.0, 40.0, 500.0, "Rivers"));
/// #     page.tagged(b"H2", |page| page.text(b"F", 11.0, 40.0, 480.0, "Long ones"));
/// #     page.tagged(b"P", |page| page.text(b"F", 11.0, 40.0, 460.0, "They are long."));
/// # });
/// # let document = Document::open(builder.finish())?;
/// // The outermost headings alone, of a document that says which they are.
/// let options = GenerateOptions { levels: 1, ..GenerateOptions::default() };
/// let outline = bookmarks::generate(&document, &options);
/// assert_eq!(outline.headings.iter().map(|h| h.title.as_str()).collect::<Vec<_>>(), ["Rivers"]);
/// // By how they are set it has none, since all its text is as large.
/// let options = GenerateOptions { hide_structure: true, ..GenerateOptions::default() };
/// assert!(bookmarks::generate(&document, &options).headings.is_empty());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GenerateOptions {
    /// The deepest level that is in the outline, from 1 to 6. The headings below it
    /// are left out.
    pub levels: u8,
    /// Whether every page is read as one of a document with no structure tree is,
    /// so that every heading is one by how it is set.
    pub hide_structure: bool,
}

/// Every level, and the structure tree where there is one.
impl Default for GenerateOptions {
    fn default() -> GenerateOptions {
        GenerateOptions {
            levels: LEVELS,
            hide_structure: false,
        }
    }
}

/// An outline generated from the headings of a document ([`generate`]). It is none
/// the document has.
///
/// ```
/// # use tinker_pdf::bookmarks::{self, Generated, Heading, HeadingSource};
/// # use tinker_pdf::{Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_base_font(b"F", b"Helvetica");
/// # builder.add_page(400.0, 600.0, |page| {
/// #     page.tagged(b"H1", |page| page.text(b"F", 11.0, 40.0, 500.0, "Rivers"));
/// #     page.tagged(b"H2", |page| page.text(b"F", 11.0, 40.0, 480.0, "Long ones"));
/// #     page.tagged(b"P", |page| page.text(b"F", 11.0, 40.0, 460.0, "They are long."));
/// # });
/// # let document = Document::open(builder.finish())?;
/// let made: Generated = bookmarks::generate(&document, &Default::default());
/// // One entry with the other under it, and both of them as they were found.
/// assert_eq!((made.entries.len(), made.entries[0].children.len()), (1, 1));
/// let stated = |heading: &Heading| heading.source == HeadingSource::Stated;
/// assert_eq!(made.headings.iter().filter(|heading| stated(heading)).count(), 2);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Generated {
    /// An entry for each heading, each under the last heading before it that is of a
    /// level above its own, and open.
    pub entries: Vec<OutlineEntry>,
    /// The headings, in the order they are read: that of the entries, each before
    /// those under it.
    pub headings: Vec<Heading>,
}

/// A heading that is an entry of a [`Generated`] outline.
///
/// ```
/// # use tinker_pdf::bookmarks::{self, Heading, HeadingSource};
/// # use tinker_pdf::{Document, DocumentBuilder, Target};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_base_font(b"F", b"Helvetica");
/// # builder.add_page(400.0, 600.0, |page| {
/// #     page.tagged(b"H1", |page| page.text(b"F", 11.0, 40.0, 500.0, "Rivers"));
/// # });
/// # let document = Document::open(builder.finish())?;
/// let mut headings = bookmarks::generate(&document, &Default::default()).headings;
/// let Heading { title, level, target, source } = headings.remove(0);
/// assert_eq!((title.as_str(), level, source), ("Rivers", 1, HeadingSource::Stated));
/// assert!(matches!(target, Some(Target::Page { index: 0, .. })));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Heading {
    /// What it says, on one line.
    pub title: String,
    /// Its level, from 1, the outermost, to 6.
    pub level: u8,
    /// Its page, with the corner it begins at in that of the window. `None` for one
    /// that is drawn nowhere.
    pub target: Option<Target>,
    /// Who says that it is a heading.
    pub source: HeadingSource,
}

/// Who says that a text is a heading.
///
/// ```
/// # use tinker_pdf::bookmarks::{self, HeadingSource};
/// # use tinker_pdf::{Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_base_font(b"F", b"Helvetica");
/// # builder.add_page(400.0, 600.0, |page| {
/// #     page.text(b"F", 24.0, 40.0, 500.0, "Rivers");
/// #     for line in 1..4 {
/// #         let y = 500.0 - 14.0 * f64::from(line);
/// #         page.text(b"F", 11.0, 40.0, y, "They are long, and there are many of them.");
/// #     }
/// # });
/// # let document = Document::open(builder.finish())?;
/// // Whether somebody should look an outline over, since it was made of large letters.
/// let headings = bookmarks::generate(&document, &Default::default()).headings;
/// let is_guessed = headings.iter().any(|heading| heading.source == HeadingSource::Inferred);
/// assert!(is_guessed);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HeadingSource {
    /// The document: an `H` of its structure tree, or an `H1` to an `H6`.
    Stated,
    /// This engine, by the size and the weight it is set in.
    Inferred,
}

/// An outline made of the headings of `document`.
///
/// Where the structure tree says what a page holds, its headings are the elements
/// of the types `H` and `H1` to `H6`, or that the document maps to one of them, each
/// with the text that the page draws for it. On any other page a heading is a block
/// of the body, of one to three lines, that is set at 1.15 times the size of the text
/// or more; or one line in bold at the size of the text, by itself or with a line
/// after it that is not bold. It has a letter in it, and does not end in a full stop,
/// a comma, a colon or a semicolon. The size of the text is the one most of the
/// characters of all these pages are set in. The sizes of the headings are their
/// levels, largest first, where two within a twentieth of one another are one level,
/// and bold at the size of the text is the last. [`Heading::source`] says which of the
/// two a heading is.
///
/// A heading that says nothing is none.
///
/// A report that has headings and no outline gets one:
///
/// ```
/// # use tinker_pdf::bookmarks::{self, GenerateOptions};
/// # use tinker_pdf::{Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_base_font(b"F", b"Helvetica");
/// # for (chapter, y) in [("Rivers", 500.0), ("Lakes", 400.0)] {
/// #     builder.add_page(400.0, 600.0, |page| {
/// #         page.text(b"F", 24.0, 40.0, y, chapter);
/// #         for line in 1..4 {
/// #             let y = y - 14.0 * f64::from(line);
/// #             page.text(b"F", 11.0, 40.0, y, "They are long, and there are many of them.");
/// #         }
/// #     });
/// # }
/// # let document = Document::open(builder.finish())?;
/// let outline = bookmarks::generate(&document, &GenerateOptions::default());
/// let mut editor = document.editor();
/// assert!(editor.set_outline(&outline.entries));
/// let document = Document::open(editor.save(&Default::default()))?;
/// let titles: Vec<String> = document.outline().into_iter().map(|item| item.title).collect();
/// assert_eq!(titles, ["Rivers", "Lakes"]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[must_use]
pub fn generate(document: &Document, options: &GenerateOptions) -> Generated {
    let mut headings = Vec::new();
    let mut unstated: Vec<Range<u32>> = Vec::new();
    if options.hide_structure || document.structure().is_none() {
        unstated.push(0..document.page_count());
    } else {
        let export = document.export(&ExportOptions::default());
        stated(document, &export.blocks, &mut headings);
        for warning in &export.warnings {
            let ExportWarning::Untagged { page } = *warning else {
                continue;
            };
            match unstated.last_mut().filter(|run| run.end == page) {
                Some(run) => run.end += 1,
                None => unstated.push(page..page.saturating_add(1)),
            }
        }
    }
    let inferred = inferred(document, &unstated);
    let mut headings = among(headings, inferred);
    headings.retain(|heading| heading.level <= options.levels);
    Generated {
        entries: nested(&headings),
        headings,
    }
}

/// `headings` with those of the pages in `pages`, each page's before the first that
/// is on a later one.
fn among(headings: Vec<Heading>, mut pages: BTreeMap<u32, Vec<Heading>>) -> Vec<Heading> {
    let mut all = Vec::with_capacity(headings.len());
    for heading in headings {
        if let Some(Target::Page { index, .. }) = heading.target {
            let later = pages.split_off(&index);
            let before = std::mem::replace(&mut pages, later);
            all.extend(before.into_values().flatten());
        }
        all.push(heading);
    }
    all.extend(pages.into_values().flatten());
    all
}

/// An entry for each of `headings`, each under the last before it that is of a level
/// above its own.
fn nested(headings: &[Heading]) -> Vec<OutlineEntry> {
    // The last entry and those it is under, each with its level.
    let mut open: Vec<(u8, OutlineEntry)> = Vec::new();
    let mut entries = Vec::new();
    let shut = |open: &mut Vec<(u8, OutlineEntry)>, entries: &mut Vec<OutlineEntry>| {
        let Some((_, mut entry)) = open.pop() else {
            return;
        };
        entry.open = !entry.children.is_empty();
        match open.last_mut() {
            Some((_, above)) => above.children.push(entry),
            None => entries.push(entry),
        }
    };
    for heading in headings {
        while open
            .last()
            .is_some_and(|(level, _)| *level >= heading.level)
        {
            shut(&mut open, &mut entries);
        }
        let entry = OutlineEntry {
            title: heading.title.clone(),
            target: heading.target.clone(),
            ..OutlineEntry::default()
        };
        open.push((heading.level, entry));
    }
    while !open.is_empty() {
        shut(&mut open, &mut entries);
    }
    entries
}

/// Adds the headings among `blocks` that the structure tree states.
fn stated(document: &Document, blocks: &[ExportBlock], headings: &mut Vec<Heading>) {
    for block in blocks {
        match block {
            ExportBlock::Heading {
                level,
                content,
                provenance,
            } if !provenance.inferred() => {
                let title = said(content);
                if title.is_empty() {
                    continue;
                }
                let first = provenance.boxes().into_iter().next();
                headings.push(Heading {
                    title,
                    level: *level,
                    target: first.map(|at| from(document, at.page, at.quad.bounds())),
                    source: HeadingSource::Stated,
                });
            }
            ExportBlock::List { items, .. } => {
                for item in items {
                    stated(document, &item.blocks, headings);
                }
            }
            ExportBlock::Table { cells, .. } => {
                for cell in cells {
                    stated(document, &cell.blocks, headings);
                }
            }
            _ => {}
        }
    }
}

/// What a block says as a title: an image is the text that stands for it, and a
/// formula its characters.
fn said(content: &[Inline]) -> String {
    let mut title = String::new();
    let mut left: Vec<&Inline> = content.iter().rev().collect();
    while let Some(part) = left.pop() {
        match part {
            Inline::Text(text) => title.push_str(text),
            Inline::Image(image) => title.push_str(image.alt.as_deref().unwrap_or_default()),
            Inline::Formula(formula) => {
                let mut waiting: Vec<&MathElement> = formula.zone.tree.iter().collect();
                while let Some(element) = waiting.pop() {
                    title.push_str(&element.text);
                    waiting.extend(element.children.iter().rev());
                }
            }
            Inline::Emphasis { content, .. } | Inline::Link { content, .. } => {
                left.extend(content.iter().rev());
            }
        }
    }
    let words: Vec<&str> = title.split_whitespace().collect();
    words.join(" ")
}

/// The place of what is in `bounds` on the page `page`, in its default user space.
fn from(document: &Document, page: u32, bounds: (f64, f64, f64, f64)) -> Target {
    let turned = document.page(page).map_or(0, |page| page.rotation());
    view_from(page, turned, bounds)
}

/// A block of a page that may be a heading by how it is set.
struct Block {
    page: u32,
    title: String,
    /// The sizes of its smallest and its largest character, and the one most are
    /// set in, each in tenths of a unit.
    least: u64,
    greatest: u64,
    size: u64,
    /// Whether it is one line, all of it bold.
    bold: bool,
    bounds: (f64, f64, f64, f64),
}

/// The headings of the pages `runs`, by how they are set.
fn inferred(document: &Document, runs: &[Range<u32>]) -> BTreeMap<u32, Vec<Heading>> {
    let options = InferenceOptions {
        hide_structure: true,
    };
    // How many characters of the body each size has.
    let mut sizes: BTreeMap<u64, u64> = BTreeMap::new();
    let mut blocks = Vec::new();
    for run in runs {
        for (page, order) in document.inferred_pages(run.clone(), &options) {
            for block in &order.blocks {
                if block.role == Role::Body {
                    for (size, count) in sizes_of(&block.lines) {
                        *sizes.entry(size).or_default() += count;
                    }
                }
                let (first, rest) = block.lines.split_at(before_text(&block.lines));
                blocks.extend(Block::of(page, block.role, first));
                blocks.extend(Block::of(page, block.role, rest));
            }
        }
    }
    let Some(text) = most(&sizes) else {
        return BTreeMap::new();
    };
    let is_larger = |block: &Block| block.least * 100 >= text * LARGER;
    let is_bold = |block: &Block| {
        let alike = |size: u64| size.abs_diff(text) <= 1;
        block.bold && alike(block.least) && alike(block.greatest)
    };
    blocks.retain(|block| is_larger(block) || is_bold(block));

    // The sizes of each level, smallest last.
    let larger = blocks.iter().filter(|block| is_larger(block));
    let larger: BTreeSet<u64> = larger.map(|block| block.size).collect();
    let mut levels: BTreeMap<u64, u8> = BTreeMap::new();
    let mut last: Option<(u64, u8)> = None;
    for size in larger.into_iter().rev() {
        let level = match last {
            Some((above, level)) if above * 100 <= size * ALIKE => level,
            Some((_, level)) => level.saturating_add(1),
            None => 1,
        };
        levels.insert(size, level);
        last = Some((size, level));
    }
    let lowest = last.map_or(1, |(_, level)| level.saturating_add(1));
    let mut pages: BTreeMap<u32, Vec<Heading>> = BTreeMap::new();
    for block in blocks {
        let level = match is_larger(&block) {
            true => levels.get(&block.size).copied(),
            false => None,
        };
        pages.entry(block.page).or_default().push(Heading {
            title: block.title,
            level: level.unwrap_or(lowest).min(LEVELS),
            target: Some(from(document, block.page, block.bounds)),
            source: HeadingSource::Inferred,
        });
    }
    pages
}

/// How many of `lines`, those of one block, are a line in bold that the text it is over
/// comes right after: the first or none.
fn before_text(lines: &[TextLine]) -> usize {
    match lines {
        [first, second, ..] if is_bold(first) && !is_bold(second) => 1,
        _ => 0,
    }
}

/// Whether all that `line` shows is bold.
fn is_bold(line: &TextLine) -> bool {
    let bold = [CharFlags::BOLD, CharFlags::SYNTHETIC_BOLD];
    let mut shown = line
        .chars
        .iter()
        .filter(|c| c.text.chars().any(|c| !c.is_whitespace()));
    shown.all(|c| bold.iter().any(|bold| c.flags.contains(*bold)))
}

/// How many characters of `lines` each size has, white space aside.
fn sizes_of(lines: &[TextLine]) -> BTreeMap<u64, u64> {
    let mut sizes = BTreeMap::new();
    let chars = lines.iter().flat_map(|line| &line.chars);
    for c in chars.filter(|c| c.text.chars().any(|c| !c.is_whitespace())) {
        *sizes.entry((c.size * 10.0).round() as u64).or_default() += 1;
    }
    sizes
}

/// The size of `sizes` that the most characters have, the smaller of two.
fn most(sizes: &BTreeMap<u64, u64>) -> Option<u64> {
    let most = sizes
        .iter()
        .max_by_key(|(size, count)| (**count, std::cmp::Reverse(**size)));
    most.map(|(size, _)| *size)
}

impl Block {
    /// `lines`, of a block of the page `page` that is there as `role`, where they can be
    /// a heading.
    fn of(page: u32, role: Role, lines: &[TextLine]) -> Option<Block> {
        let of_the_body = match role {
            Role::Body => true,
            // In a margin, of a page with too few beside it to say that it recurs.
            Role::Unplaced => lines.iter().all(runs_across),
            _ => false,
        };
        if !of_the_body || !(1..=MAX_LINES).contains(&lines.len()) {
            return None;
        }
        let title = title(page, lines);
        let ends = title.chars().next_back().is_some_and(parts);
        if ends || !title.chars().any(char::is_alphabetic) {
            return None;
        }
        let sizes = sizes_of(lines);
        let bounds = lines.iter().map(|line| line.quad.bounds());
        Some(Block {
            page,
            title,
            least: sizes.keys().next().copied()?,
            greatest: sizes.keys().next_back().copied()?,
            size: most(&sizes)?,
            bold: matches!(lines, [line] if is_bold(line)),
            bounds: bounds
                .reduce(|a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)))?,
        })
    }
}

/// Whether `c` is a mark that a heading does not end in, a full stop, a comma, a colon
/// or a semicolon, or a script's own form of one or the full-width one.
fn parts(c: char) -> bool {
    matches!(
        c,
        '.' | ','
            | ';'
            | ':'
            | '\u{3001}'
            | '\u{3002}'
            | '\u{FF0C}'
            | '\u{FF0E}'
            | '\u{FF1A}'
            | '\u{FF1B}'
    )
}

/// The text of `lines` on one: with a space where two are set apart, none where a
/// script sets none, and a word that a hyphen cuts whole.
fn title(page: u32, lines: &[TextLine]) -> String {
    let mut title = String::new();
    for line in lines {
        let read = Spaced::of(&line.chars, &Line::of(page, line)).text;
        let read = read.trim();
        if read.is_empty() {
            continue;
        }
        if hyphen_join(&title, Some(read)).is_some() {
            title.pop();
        } else if !title.is_empty() && !no_space_between(&title, read) {
            title.push(' ');
        }
        title.push_str(read);
    }
    title
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export::LinkTarget;

    /// A title is all that its block says, in order: what stands out from the rest and
    /// what a link is round as well.
    #[test]
    fn a_title_is_what_every_part_of_its_block_says() {
        let text = |text: &str| Inline::Text(text.to_owned());
        let content = [
            text("One "),
            Inline::Emphasis {
                strong: true,
                emphasis: false,
                content: vec![
                    text("two "),
                    Inline::Link {
                        target: LinkTarget::Uri("there".to_owned()),
                        content: vec![text("three"), text("  four")],
                    },
                    text(" five"),
                ],
            },
            text(" six"),
        ];
        assert_eq!(said(&content), "One two three four five six");
    }
}
