//! Document-level structures the catalog carries: page labels (12.4.2), the
//! outline (12.3.3), viewer preferences (12.2), and what a document says of the
//! whole of it — its language, how it opens and its tags (7.7.2). The embedded
//! files (7.11.4) are in [`super::files`].
//!
//! Each is written by a typed setter and read back by the reader this crate
//! already had — `outline::page_labels`, `outline::outline`,
//! `viewer::viewer_preferences` and those of `settings` — so a write followed by a
//! read is an equality rather than a translation. A setter that refuses writes
//! nothing: every check runs before the first object is put.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use super::{without, DocumentEditor};
use crate::build::{is_language_tag, outline_is_writable, OutlineEntry};
use crate::limits;
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::outline::LabelStyle;
use crate::resolve::Resolve;
use crate::settings::{MarkInfo, PageArrangement, PageMode, MARK_INFO_KEYS};
use crate::text_string::{encode_text_string, Date};
use crate::trees::{self, TreeWriteError};
use crate::viewer::{self, ViewerPreferences};

/// What every level of an outline is written with.
struct OutlineWriter {
    /// The pages, for a target by its place.
    pages: Vec<ObjRef>,
    /// The names a target can have.
    live: BTreeSet<Vec<u8>>,
    /// The version the titles are encoded for.
    version: (u8, u8),
}

/// One run of page labels (12.4.2, Table 159): the pages from `first_page` up
/// to the next range's first page are labelled `prefix` followed by a number
/// in `style`, counting from `start`.
///
/// A preface numbered in Roman numerals, and then the text from 1:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::outline::LabelStyle;
/// # use tinker_pdf_cos::{
/// #     page_labels, CosDocument, DocumentBuilder, DocumentEditor, PageLabelRange,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # for _ in 0..5 {
/// #     builder.add_page(200.0, 100.0, |_| {});
/// # }
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// let run = |first_page, style| PageLabelRange { first_page, style, prefix: None, start: 1 };
/// editor.set_page_labels(&[run(0, LabelStyle::RomanLower), run(2, LabelStyle::Decimal)])?;
/// assert_eq!(page_labels(&*editor.view()?, 5), ["i", "ii", "1", "2", "3"]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageLabelRange {
    /// The zero-based index of the range's first page — the key it is filed
    /// under in the number tree.
    pub first_page: u32,
    /// How the number is written; [`LabelStyle::None`] writes no number, so
    /// every page of the range is labelled with the prefix alone.
    pub style: LabelStyle,
    /// `/P`: text before the number. `None` writes no `/P`, which reads the
    /// same as an empty one and is not the same file.
    pub prefix: Option<String>,
    /// `/St`: the number of the range's first page. At least 1 (Table 159).
    pub start: u32,
}

/// Why [`DocumentEditor::set_page_labels`] wrote nothing.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::outline::LabelStyle;
/// # use tinker_pdf_cos::{
/// #     CosDocument, DocumentBuilder, DocumentEditor, PageLabelError, PageLabelRange,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # for _ in 0..3 {
/// #     builder.add_page(200.0, 100.0, |_| {});
/// # }
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// let mut run = PageLabelRange {
///     first_page: 1,
///     style: LabelStyle::Decimal,
///     prefix: None,
///     start: 1,
/// };
/// // The page before the first run would have no label.
/// assert_eq!(editor.set_page_labels(&[run.clone()]), Err(PageLabelError::NoFirstPage));
/// run.first_page = 0;
/// assert_eq!(editor.set_page_labels(&[run]), Ok(()));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PageLabelError {
    /// The trailer has no `/Root` naming a catalog to hang the tree on.
    ///
    /// Remedy: repair the document first (`Document::repaired`), or open a
    /// whole copy of it.
    NoCatalog,
    /// No range starts at page 0. 12.4.2: "the tree shall include a value for
    /// page index 0", because a page before the first range has no label and
    /// a reader shows it as nothing at all.
    ///
    /// Remedy: begin the first range at page 0.
    NoFirstPage,
    /// A range starts at a page the document does not have.
    ///
    /// Remedy: leave the range out, or begin it at a page that the document
    /// has. Pages count from 0.
    PastLastPage {
        /// The range's first page.
        first_page: u32,
        /// How many pages the document has.
        pages: u32,
    },
    /// A range numbers from 0 (Table 159: `/St` shall be at least 1).
    ///
    /// Remedy: number the range from 1 or more.
    StartBelowOne {
        /// The range's first page.
        first_page: u32,
    },
    /// The tree writer refused the ranges: two starting at one page, or more
    /// than a reader walks.
    Tree(TreeWriteError),
}

impl core::fmt::Display for PageLabelError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            PageLabelError::NoCatalog => f.write_str("the document has no catalog"),
            PageLabelError::NoFirstPage => {
                f.write_str("no range starts at page 0 (12.4.2 requires one)")
            }
            PageLabelError::PastLastPage { first_page, pages } => write!(
                f,
                "a range starts at page {first_page} of a document of {pages}"
            ),
            PageLabelError::StartBelowOne { first_page } => write!(
                f,
                "the range at page {first_page} numbers from 0 (/St is at least 1)"
            ),
            PageLabelError::Tree(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for PageLabelError {}

/// A date as 7.9.4 spells it, or `None` when a field is out of the range the
/// syntax has digits for.
///
/// The zone is `Z` for UT, `+HH'mm` or `-HH'mm` for an offset, and absent for
/// a date whose zone is unknown. A document declaring less than 2.0 gets the
/// closing apostrophe ISO 32000-1 wrote (`+HH'mm'`); 2.0 dropped it, and the
/// reader here accepts both.
#[must_use]
pub fn pdf_date(date: &Date, version: (u8, u8)) -> Option<String> {
    let in_range = (0..=9999).contains(&date.year)
        && (1..=12).contains(&date.month)
        && (1..=31).contains(&date.day)
        && date.hour <= 23
        && date.minute <= 59
        && date.second <= 59
        // `unsigned_abs`, because `i32::MIN` has no `i32` absolute value: an
        // offset is whatever the caller's `i32` holds, and none of it panics.
        && date.utc_offset_minutes.is_none_or(|m| m.unsigned_abs() < 24 * 60);
    if !in_range {
        return None;
    }
    let mut out = format!(
        "D:{:04}{:02}{:02}{:02}{:02}{:02}",
        date.year, date.month, date.day, date.hour, date.minute, date.second
    );
    match date.utc_offset_minutes {
        None => {}
        Some(0) => out.push('Z'),
        Some(minutes) => {
            let sign = if minutes < 0 { '-' } else { '+' };
            let minutes = minutes.unsigned_abs();
            out.push_str(&format!("{sign}{:02}'{:02}", minutes / 60, minutes % 60));
            if version < (2, 0) {
                out.push('\'');
            }
        }
    }
    Some(out)
}

/// `/F` beside `/UF` (7.11.3): the file name in bytes a pre-1.7 reader takes,
/// which is the name itself when it is printable ASCII and the name with every
/// other character replaced by `_` when it is not. `/UF` carries the real one.
#[must_use]
pub fn byte_file_name(name: &str) -> Vec<u8> {
    name.chars()
        .map(|c| match u8::try_from(c) {
            Ok(b) if (0x20..0x7f).contains(&b) => b,
            _ => b'_',
        })
        .collect()
}

impl DocumentEditor {
    /// The catalog's `/Names` dictionary (7.7.4) as this editor has it, and
    /// the object it lives in when it is indirect.
    pub(super) fn names_dictionary(&self) -> (Dict, Option<ObjRef>) {
        let key = self.intern(b"Names");
        let catalog = self.catalog();
        self.dictionary_in(catalog.as_ref().and_then(|catalog| catalog.get(key)))
    }

    /// Sets (`Some`) or removes (`None`) one entry of the catalog's `/Names`
    /// dictionary, wherever it lives; creates the dictionary, in the catalog,
    /// when there is none. False when there is no catalog.
    pub(super) fn set_names_entry(&mut self, key: Name, value: Option<Object>) -> bool {
        if self.catalog().is_none() {
            return false;
        }
        let (mut dict, holder) = self.names_dictionary();
        match value {
            Some(value) => {
                dict.insert(key, value);
            }
            None => dict = without(&dict, key),
        }
        match holder {
            Some(r) => {
                self.put(r, Object::Dict(dict));
                true
            }
            None => {
                let names = self.intern(b"Names");
                self.update_catalog(|catalog| {
                    catalog.insert(names, Object::Dict(dict));
                })
            }
        }
    }

    /// Deletes the nodes of a structure this editor has just replaced: `old`,
    /// the value the catalog held, when it is an object of its own, and every
    /// node reached from it through the `links` keys, cycle-guarded and capped
    /// at [`limits::MAX_TREE_ENTRIES`], the bound every reader of these
    /// structures stops at. A root written directly into the catalog has no
    /// object to delete; the nodes under it do.
    ///
    /// Nodes only — the dictionaries of a tree's `/Kids` chain or an outline's
    /// `/First` and `/Next` chain. What a node's entries *point at* (a file
    /// specification, a page label dictionary, an action) is left, because the
    /// replacement may point at it too. Deleted rather than orphaned because an
    /// orphan is still in a rewrite unless it is garbage-collected, and an old
    /// outline's titles are content.
    ///
    /// **The links are the producer's, so they are not trusted to stay inside
    /// the structure.** Below the root, a node is deleted only when it is one —
    /// a dictionary with no `/Type`, since neither 7.9.6 Table 36's tree nodes
    /// nor 12.3.3 Table 153's outline items have one — and when nothing
    /// reaches it once the replacement is in place, read as a save reads it
    /// (the pending page order included). A last outline item whose `/Next`
    /// names an object the file does not have names, once this edit or an
    /// earlier one allocates that number, something new: the new outline's own
    /// root, a page inserted before, an object a caller has put and not yet
    /// linked. A `/Kids` or `/Next` into the page tree names pages. None of
    /// them is deleted, and none is walked through, since whatever a live
    /// object links to is live too.
    pub(super) fn retire(&mut self, old: &Object, links: &[Name]) {
        self.retire_all(&[(old.clone(), links)]);
    }

    /// `retire` for several structures, each with its own links, once every
    /// one of them has been replaced: what is still reached is found once for
    /// them all.
    ///
    /// Plumbing, hidden as [`DocumentEditor::record_copy`] is and for its
    /// reason: the facade's merge replaces them.
    #[doc(hidden)]
    pub fn retire_all(&mut self, old: &[(Object, &[Name])]) {
        let _entry = self.enter("retire_all");
        let push = |dict: &Dict, links: &[Name], stack: &mut Vec<(ObjRef, bool)>| {
            for link in links {
                match dict.get(*link) {
                    Some(Object::Ref(r)) => stack.push((*r, false)),
                    Some(Object::Array(items)) => {
                        stack.extend(items.iter().filter_map(|i| Some((i.as_objref()?, false))));
                    }
                    _ => {}
                }
            }
        };
        let mut live = None;
        for (old, links) in old {
            let mut stack = Vec::new();
            match old {
                Object::Ref(r) => stack.push((*r, true)),
                Object::Dict(dict) => push(dict, links, &mut stack),
                _ => {}
            }
            if stack.is_empty() {
                continue;
            }
            let live =
                live.get_or_insert_with(|| self.reached(&self.merged_trailer(), &BTreeMap::new()));
            let mut visited = HashSet::new();
            while let Some((node, root)) = stack.pop() {
                if visited.len() >= limits::MAX_TREE_ENTRIES || !visited.insert(node.num) {
                    continue;
                }
                if live.contains(&node.num) {
                    continue;
                }
                let dict = match self.get(node) {
                    Some(Object::Dict(dict)) => dict,
                    // A list, whose entries are what it is a list of.
                    Some(Object::Array(_)) if root => {
                        self.delete(node);
                        continue;
                    }
                    _ => continue,
                };
                // The root is the structure's because the catalog said so; an
                // outline's may say `/Type /Outlines`.
                if !root && dict.contains_key(Name::TYPE) {
                    continue;
                }
                push(&dict, links, &mut stack);
                self.delete(node);
            }
        }
    }

    /// Replaces the document's page labels (12.4.2) with `ranges`.
    ///
    /// Written as the catalog's `/PageLabels` number tree, one
    /// `/Type /PageLabel` dictionary per range, keyed by its first page; the
    /// tree the document had is deleted, node by node, where nothing else
    /// reaches it (see `retire` for what counts as a node of a damaged
    /// one). An empty slice removes the labels
    /// altogether, which reads back as no labels rather than as empty ones.
    /// The prefix is a text string, encoded for the version the document
    /// declares.
    ///
    /// A cover that has a name and no number, and appendices whose pages are `A-1` and on:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::outline::LabelStyle;
    /// # use tinker_pdf_cos::{
    /// #     page_labels, CosDocument, DocumentBuilder, DocumentEditor, PageLabelRange,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # for _ in 0..4 {
    /// #     builder.add_page(200.0, 100.0, |_| {});
    /// # }
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// let run = |first_page, style, prefix: &str| PageLabelRange {
    ///     first_page,
    ///     style,
    ///     prefix: Some(prefix.to_string()),
    ///     start: 1,
    /// };
    /// let runs = [run(0, LabelStyle::None, "Cover"), run(1, LabelStyle::Decimal, "A-")];
    /// editor.set_page_labels(&runs)?;
    /// assert_eq!(page_labels(&*editor.view()?, 4), ["Cover", "A-1", "A-2", "A-3"]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// [`PageLabelError`], and then **nothing was written**: no range at page
    /// 0, a range past the last page, a range numbering from 0, two ranges at
    /// one page, or no catalog.
    pub fn set_page_labels(&mut self, ranges: &[PageLabelRange]) -> Result<(), PageLabelError> {
        let _entry = self.enter("set_page_labels");
        if self.catalog().is_none() {
            return Err(PageLabelError::NoCatalog);
        }
        let root = if ranges.is_empty() {
            None
        } else {
            let pages = self.page_count();
            if !ranges.iter().any(|range| range.first_page == 0) {
                return Err(PageLabelError::NoFirstPage);
            }
            for range in ranges {
                if range.first_page >= pages {
                    return Err(PageLabelError::PastLastPage {
                        first_page: range.first_page,
                        pages,
                    });
                }
                if range.start < 1 {
                    return Err(PageLabelError::StartBelowOne {
                        first_page: range.first_page,
                    });
                }
            }

            let version = self.text_version();
            let entries = ranges
                .iter()
                .map(|range| {
                    let mut dict = Dict::new();
                    dict.insert(crate::name::Name::TYPE, self.name_object(b"PageLabel"));
                    let style: Option<&[u8]> = match range.style {
                        LabelStyle::Decimal => Some(b"D"),
                        LabelStyle::RomanUpper => Some(b"R"),
                        LabelStyle::RomanLower => Some(b"r"),
                        LabelStyle::LettersUpper => Some(b"A"),
                        LabelStyle::LettersLower => Some(b"a"),
                        LabelStyle::None => None,
                    };
                    if let Some(style) = style {
                        dict.insert(self.intern(b"S"), self.name_object(style));
                    }
                    if let Some(prefix) = &range.prefix {
                        dict.insert(
                            self.intern(b"P"),
                            Object::String(encode_text_string(prefix, version)),
                        );
                    }
                    if range.start != 1 {
                        dict.insert(self.intern(b"St"), Object::Int(i64::from(range.start)));
                    }
                    (i64::from(range.first_page), Object::Dict(dict))
                })
                .collect();
            Some(
                self.add_number_tree(entries)
                    .map_err(PageLabelError::Tree)?,
            )
        };
        self.put_page_labels(root);
        Ok(())
    }

    /// Keeps each page's label the one it has when `count` pages are about to
    /// come in at `index`.
    ///
    /// 12.4.2 labels a page by its place, so pages put into a document would
    /// take the labels of the pages they push on, and those the labels of the
    /// ones after them. The labels of page `index` and the pages after it are
    /// moved on with them, a range that starts before it going on from where
    /// it was, and the pages that come in have no label until they are given
    /// one ([`DocumentEditor::set_page_labels`]). A document with no labels
    /// has none to keep, and is left alone.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::outline::LabelStyle;
    /// # use tinker_pdf_cos::{
    /// #     page_labels, CosDocument, DocumentBuilder, DocumentEditor, PageLabelRange,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # for _ in 0..3 {
    /// #     builder.add_page(200.0, 100.0, |_| {});
    /// # }
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// # let numbers = PageLabelRange {
    /// #     first_page: 0,
    /// #     style: LabelStyle::Decimal,
    /// #     prefix: None,
    /// #     start: 1,
    /// # };
    /// # editor.set_page_labels(&[numbers])?;
    /// // A blank page behind the first, and the others are the pages they were.
    /// editor.shift_page_labels(1, 1)?;
    /// editor.insert_page(1, 200.0, 100.0).ok_or("not inserted")?;
    /// assert_eq!(page_labels(&*editor.view()?, 4), ["1", "", "2", "3"]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// [`PageLabelError::Tree`] where the labels cannot be written, and then
    /// nothing was.
    pub fn shift_page_labels(&mut self, index: u32, count: u32) -> Result<(), PageLabelError> {
        let _entry = self.enter("shift_page_labels");
        let key = self.intern(b"PageLabels");
        let Some(old) = self.catalog().and_then(|catalog| catalog.get(key).cloned()) else {
            return Ok(());
        };
        // One label a page, the last of a tree that has two.
        let ranges: BTreeMap<i64, Object> = trees::number_tree_of(self, &old).into_iter().collect();
        if ranges.is_empty() || count == 0 {
            return Ok(());
        }
        let (at, count) = (i64::from(index), i64::from(count));
        let mut moved: Vec<(i64, Object)> = Vec::with_capacity(ranges.len() + 2);
        for (first, label) in &ranges {
            let first = if *first < at {
                *first
            } else {
                first.saturating_add(count)
            };
            moved.push((first, label.clone()));
        }
        // The range page `index` is in goes on after the pages that come in.
        let around = ranges.range(..at).next_back();
        if let (Some((first, label)), true) = (
            around,
            index < self.page_count() && !ranges.contains_key(&at),
        ) {
            if let Object::Dict(label) = Resolve::resolve(self, label).as_ref() {
                let mut label = label.clone();
                let start = self.intern(b"St");
                let numbered = Resolve::resolve_key(self, &label, start).as_int();
                let numbered = numbered.unwrap_or(1).max(1);
                let number = numbered.saturating_add(at.saturating_sub(*first));
                label.insert(start, Object::Int(number));
                moved.push((at + count, Object::Dict(label)));
            }
        }
        let mut none = Dict::new();
        none.insert(Name::TYPE, self.name_object(b"PageLabel"));
        moved.push((at, Object::Dict(none)));
        let root = self.add_number_tree(moved).map_err(PageLabelError::Tree)?;
        self.put_page_labels(Some(root));
        Ok(())
    }

    /// Hangs the number tree at `root` from the catalog as the document's page
    /// labels, or none, and deletes the nodes of the tree it had.
    pub(super) fn put_page_labels(&mut self, root: Option<ObjRef>) {
        let key = self.intern(b"PageLabels");
        let old = self.catalog().and_then(|catalog| catalog.get(key).cloned());
        self.update_catalog(|catalog| match root {
            Some(root) => {
                catalog.insert(key, Object::Ref(root));
            }
            None => *catalog = without(catalog, key),
        });
        if let Some(old) = old {
            self.retire(&old, &[Name::KIDS]);
        }
    }

    /// Replaces the document's outline (12.3.3) with `entries`, or gives a
    /// document without one an outline.
    ///
    /// The builder's own [`OutlineEntry`] and [`crate::build::Target`], so one
    /// vocabulary serves both writers: a [`crate::build::Target::Page`] is an
    /// **explicit** destination (12.3.2.2) naming the page by reference —
    /// never collapsed into a name, and following the page if it is moved
    /// later (ruling 6) — and a URI is a `/URI` action. `index` counts pages
    /// in this editor's current order; one past the end writes no
    /// destination, as the builder does. Titles are text strings encoded for
    /// the document's version, `/C` and `/F` what each entry's `style` states;
    /// `/Count` carries 12.3.3's sign for each entry's `open`.
    ///
    /// The outline the document had is deleted, item by item — its own items,
    /// which a damaged file's `/Next` into the page tree or to a number this
    /// editor has since handed out does not stretch to. An empty slice
    /// removes the outline: no `/Outlines` at all, which is not the same file
    /// as an empty outline dictionary.
    ///
    /// Returns false, writing nothing, for a tree this repository's reader
    /// could not read back — deeper than [`limits::MAX_NEST_DEPTH`], a level
    /// longer than [`limits::MAX_TREE_ENTRIES`], or a target or a style that
    /// cannot be written — or a document with no catalog.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     outline, CosDocument, DestKind, DocumentBuilder, DocumentEditor, OutlineEntry,
    /// #     OutlineItem, Target, WriteOptions,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # for _ in 0..3 {
    /// #     builder.add_page(200.0, 100.0, |_| {});
    /// # }
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// let entry = |title: &str, index, children| OutlineEntry {
    ///     title: title.to_string(),
    ///     target: Some(Target::Page { index, view: DestKind::Fit }),
    ///     open: true,
    ///     children,
    ///     ..OutlineEntry::default()
    /// };
    /// let figures = vec![entry("Sales", 1, vec![]), entry("Costs", 2, vec![])];
    /// assert!(editor.set_outline(&[entry("The year in figures", 0, figures)]));
    ///
    /// let saved = CosDocument::open(editor.save(&WriteOptions::default()))?;
    /// let read = outline(&saved);
    /// let items = OutlineItem::flatten(&read).into_iter();
    /// let titles = items.map(|(depth, item)| (depth, item.title.as_str()));
    /// assert!(titles.eq([(0, "The year in figures"), (1, "Sales"), (1, "Costs")]));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn set_outline(&mut self, entries: &[OutlineEntry]) -> bool {
        let _entry = self.enter("set_outline");
        if !outline_is_writable(entries) {
            return false;
        }
        let key = self.intern(b"Outlines");
        let Some(catalog) = self.catalog() else {
            return false;
        };
        let old = catalog.get(key).cloned();

        let root = if entries.is_empty() {
            None
        } else {
            let with = OutlineWriter {
                pages: self.page_refs(),
                live: self.live_destination_names(),
                version: self.text_version(),
            };
            let root = self.allocate();
            let children = self.write_outline_level(entries, &with, root);
            let mut dict = Dict::new();
            dict.insert(Name::TYPE, self.name_object(b"Outlines"));
            if let Some((first, last, visible)) = children {
                dict.insert(self.intern(b"First"), Object::Ref(first));
                dict.insert(self.intern(b"Last"), Object::Ref(last));
                // Table 152: the visible items at every level; the root is
                // the one node that cannot be closed, so never negative.
                dict.insert(Name::COUNT, Object::Int(visible));
            }
            self.put(root, Object::Dict(dict));
            Some(root)
        };

        self.update_catalog(|catalog| match root {
            Some(root) => {
                catalog.insert(key, Object::Ref(root));
            }
            None => *catalog = without(catalog, key),
        });
        if let Some(old) = old {
            let (first, next) = (self.intern(b"First"), self.intern(b"Next"));
            self.retire(&old, &[first, next]);
        }
        true
    }

    /// One level of outline items, returning `(first, last, visible)` — the
    /// builder's `write_outline`, with the editor's allocator.
    ///
    /// Recursion is bounded: [`outline_is_writable`] has already refused
    /// anything deeper than [`limits::MAX_NEST_DEPTH`].
    fn write_outline_level(
        &mut self,
        entries: &[OutlineEntry],
        with: &OutlineWriter,
        parent: ObjRef,
    ) -> Option<(ObjRef, ObjRef, i64)> {
        if entries.is_empty() {
            return None;
        }
        let refs: Vec<ObjRef> = entries.iter().map(|_| self.allocate()).collect();
        let mut visible: i64 = 0;
        let doc = std::sync::Arc::clone(&self.doc);
        let names = doc.names_table();

        for (index, entry) in entries.iter().enumerate() {
            let Some(&reference) = refs.get(index) else {
                continue;
            };
            let children = self.write_outline_level(&entry.children, with, reference);

            let mut dict = Dict::new();
            dict.insert(
                self.intern(b"Title"),
                Object::String(encode_text_string(&entry.title, with.version)),
            );
            dict.insert(Name::PARENT, Object::Ref(parent));
            if let Some(target) = &entry.target {
                let page = |index: u32| with.pages.get(index as usize).copied();
                let is_live = |name: &[u8]| with.live.contains(name);
                target.write(names, &page, &is_live, &mut dict);
            }
            entry.style.write(names, &mut dict);
            if let Some(&previous) = index.checked_sub(1).and_then(|i| refs.get(i)) {
                dict.insert(self.intern(b"Prev"), Object::Ref(previous));
            }
            if let Some(&next) = refs.get(index + 1) {
                dict.insert(self.intern(b"Next"), Object::Ref(next));
            }
            visible += 1;
            if let Some((first, last, below)) = children {
                dict.insert(self.intern(b"First"), Object::Ref(first));
                dict.insert(self.intern(b"Last"), Object::Ref(last));
                // Table 153: positive for an open item, negative for a closed
                // one, the magnitude the same either way.
                dict.insert(
                    Name::COUNT,
                    Object::Int(if entry.open { below } else { -below }),
                );
                if entry.open {
                    visible += below;
                }
            }
            self.put(reference, Object::Dict(dict));
        }

        match (refs.first(), refs.last()) {
            (Some(&first), Some(&last)) => Some((first, last, visible)),
            _ => None,
        }
    }

    /// Sets the document's viewer preferences (12.2, Table 147).
    ///
    /// Every entry [`ViewerPreferences`] models is written as `prefs` states
    /// it — a `Some` field written, a `None` field removed — so reading the
    /// preferences back with [`viewer::viewer_preferences`] returns `prefs`.
    /// A key the type does not model (a private one, or one a later edition
    /// adds) is kept as it was. The dictionary is updated where it lives: an
    /// indirect one in its own object, a direct one in the catalog.
    ///
    /// Returns false, writing nothing, when `prefs` is not
    /// [`ViewerPreferences::is_writable`] or there is no catalog.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     viewer_preferences, CosDocument, DocumentBuilder, DocumentEditor, PrintScaling,
    /// #     ViewerPreferences, WriteOptions,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// // Its title over its window, and its pages printed at the size they are.
    /// let wished = ViewerPreferences {
    ///     display_doc_title: Some(true),
    ///     print_scaling: Some(PrintScaling::None),
    ///     ..ViewerPreferences::default()
    /// };
    /// assert!(editor.set_viewer_preferences(&wished));
    /// let saved = CosDocument::open(editor.save(&WriteOptions::default()))?;
    /// assert_eq!(viewer_preferences(&saved), wished);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn set_viewer_preferences(&mut self, prefs: &ViewerPreferences) -> bool {
        let _entry = self.enter("set_viewer_preferences");
        if !prefs.is_writable() {
            return false;
        }
        let entries = prefs.entries(self);
        self.state_settings(b"ViewerPreferences", &viewer::KEYS, entries)
    }

    /// Sets the language the document states for its content, the catalog's
    /// `/Lang` (14.9.2): a language tag, or an empty text to state that it is not
    /// known. `None` has it state none.
    ///
    /// Returns false, writing nothing, for a text that has not the shape of a tag
    /// ([`is_language_tag`]) and where there is no catalog.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::settings::{language, mark_info};
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, MarkInfo};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// // What a program that reads a page out goes by.
    /// assert!(editor.set_language(Some("pt-BR")));
    /// assert!(!editor.set_language(Some("in Portuguese")), "that is no language tag");
    /// let tagged = MarkInfo { marked: Some(true), ..MarkInfo::default() };
    /// assert!(editor.set_mark_info(&tagged));
    /// assert_eq!(language(&editor).as_deref(), Some("pt-BR"));
    /// assert_eq!(mark_info(&editor), tagged);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn set_language(&mut self, language: Option<&str>) -> bool {
        let _entry = self.enter("set_language");
        if !language.is_none_or(is_language_tag) {
            return false;
        }
        let version = self.text_version();
        let language = language.map(|tag| Object::String(encode_text_string(tag, version)));
        self.state_setting(b"Lang", language)
    }

    /// Sets the panel the document opens with, the catalog's `/PageMode` (7.7.2).
    /// `None` has it state none, which is [`PageMode::UseNone`] to a viewer.
    ///
    /// Returns false, writing nothing, where there is no catalog.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::settings::{page_layout, page_mode};
    /// # use tinker_pdf_cos::{
    /// #     CosDocument, DocumentBuilder, DocumentEditor, PageArrangement, PageMode,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// // A book opens with its outline beside it and two pages next to each other.
    /// assert!(editor.set_page_mode(Some(PageMode::UseOutlines)));
    /// assert!(editor.set_page_layout(Some(PageArrangement::TwoPageRight)));
    /// assert_eq!(page_mode(&editor), Some(PageMode::UseOutlines));
    /// assert_eq!(page_layout(&editor), Some(PageArrangement::TwoPageRight));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn set_page_mode(&mut self, mode: Option<PageMode>) -> bool {
        let _entry = self.enter("set_page_mode");
        let mode = mode.map(|mode| self.name_object(mode.name().as_bytes()));
        self.state_setting(b"PageMode", mode)
    }

    /// Sets how the document's pages are arranged when it opens, the catalog's
    /// `/PageLayout` (7.7.2). `None` has it state nothing, which is
    /// [`PageArrangement::SinglePage`] to a viewer.
    ///
    /// Returns false, writing nothing, where there is no catalog.
    pub fn set_page_layout(&mut self, arrangement: Option<PageArrangement>) -> bool {
        let _entry = self.enter("set_page_layout");
        let name = arrangement.map(|of| self.name_object(of.name().as_bytes()));
        self.state_setting(b"PageLayout", name)
    }

    /// Sets what the document says of its tags, the catalog's `/MarkInfo`
    /// (14.7.1), as `info` states it: a `Some` is written and a `None` is not
    /// there. A key [`MarkInfo`] does not have is kept as it was.
    ///
    /// It says so of the tags the document has and gives it none: whether there are
    /// any, and whether they are right, is the caller's to know.
    ///
    /// Returns false, writing nothing, where there is no catalog.
    pub fn set_mark_info(&mut self, info: &MarkInfo) -> bool {
        let _entry = self.enter("set_mark_info");
        let entries = info.entries(self);
        self.state_settings(b"MarkInfo", &MARK_INFO_KEYS, entries)
    }

    /// Has the catalog state `value` for `key`, or nothing.
    fn state_setting(&mut self, key: &[u8], value: Option<Object>) -> bool {
        let key = self.intern(key);
        self.update_catalog(|catalog| match value {
            Some(value) => {
                catalog.insert(key, value);
            }
            None => *catalog = without(catalog, key),
        })
    }

    /// Has the dictionary under `key` in the catalog state `entries` and nothing
    /// more of the keys `modelled`; what else is in it stays. It is updated where
    /// it lives: an indirect one in its own object, a direct one in the catalog,
    /// which has none that would be empty.
    fn state_settings(
        &mut self,
        key: &[u8],
        modelled: &[&[u8]],
        entries: Vec<(Name, Object)>,
    ) -> bool {
        let key = self.intern(key);
        let Some(catalog) = self.catalog() else {
            return false;
        };
        let (existing, holder) = self.dictionary_in(catalog.get(key));
        let modelled: Vec<Name> = modelled.iter().map(|k| self.intern(k)).collect();
        let mut dict: Dict = existing
            .iter()
            .filter(|(k, _)| !modelled.contains(k))
            .cloned()
            .collect();
        for (k, v) in entries {
            dict.insert(k, v);
        }
        match holder {
            Some(r) => self.put(r, Object::Dict(dict)),
            None => {
                self.update_catalog(|catalog| {
                    if dict.is_empty() {
                        *catalog = without(catalog, key);
                    } else {
                        catalog.insert(key, Object::Dict(dict));
                    }
                });
            }
        }
        true
    }

    /// A name object, interned in the document's table.
    pub(super) fn name_object(&self, bytes: &[u8]) -> Object {
        Object::Name(self.intern(bytes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(year: i32, offset: Option<i32>) -> Date {
        Date {
            year,
            month: 9,
            day: 26,
            hour: 14,
            minute: 5,
            second: 9,
            utc_offset_minutes: offset,
        }
    }

    /// Every form 7.9.4 spells reads back through this crate's own parser as
    /// the date it was written from.
    #[test]
    fn a_written_date_parses_back_to_itself() {
        for offset in [None, Some(0), Some(90), Some(-330)] {
            for version in [(1, 7), (2, 0)] {
                let text = pdf_date(&date(2026, offset), version).expect("writable");
                assert_eq!(
                    crate::text_string::parse_date(&text),
                    Some(date(2026, offset)),
                    "{text}"
                );
            }
        }
        assert_eq!(
            pdf_date(&date(2026, Some(90)), (1, 7)).as_deref(),
            Some("D:20260926140509+01'30'")
        );
        assert_eq!(
            pdf_date(&date(2026, Some(-330)), (2, 0)).as_deref(),
            Some("D:20260926140509-05'30")
        );
    }

    #[test]
    fn a_date_the_syntax_has_no_digits_for_is_refused() {
        assert_eq!(pdf_date(&date(10_000, None), (1, 7)), None);
        assert_eq!(pdf_date(&date(-1, None), (1, 7)), None);
        assert_eq!(pdf_date(&date(2026, Some(24 * 60)), (1, 7)), None);
        let mut bad = date(2026, None);
        bad.month = 13;
        assert_eq!(pdf_date(&bad, (1, 7)), None);
    }

    #[test]
    fn a_byte_file_name_keeps_printable_ascii_only() {
        assert_eq!(byte_file_name("data.csv"), b"data.csv");
        assert_eq!(byte_file_name("Übersicht 1.csv"), b"_bersicht 1.csv");
    }
}
