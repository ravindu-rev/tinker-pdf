//! A document's outline (12.3.3) as the entries that write it, and those as text
//! to keep, to edit and to read back.
//!
//! [`of`] reads a document's outline as [`DocumentEditor::set_outline`] and
//! [`DocumentBuilder::set_outline`] take one, and tells what the document says of
//! its entries that they do not. [`export`] writes entries as text and [`import`]
//! reads them from it, in one of the two forms of an [`OutlineFormat`]: what is
//! imported is what was exported.
//!
//! ```
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! use tinker_pdf::bookmarks::{self, OutlineFormat};
//! use tinker_pdf::{Document, WriteOptions};
//! # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/outline-3level.pdf");
//! let document = Document::open(std::fs::read(file)?)?;
//! let outline = bookmarks::of(&document);
//! let text = bookmarks::export(&outline.entries, OutlineFormat::Text);
//! // An entry a line, which somebody writes another behind.
//! let text = format!("{text}Index\tpage 1\n");
//! let entries = bookmarks::import(&text, OutlineFormat::Text)?;
//! let mut editor = document.editor();
//! assert!(editor.set_outline(&entries));
//! let edited = Document::open(editor.save(&WriteOptions::default()))?;
//! assert_eq!(edited.outline().len(), document.outline().len() + 1);
//! # Ok(())
//! # }
//! ```
//!
//! [`DocumentEditor::set_outline`]: crate::DocumentEditor::set_outline
//! [`DocumentBuilder::set_outline`]: crate::DocumentBuilder::set_outline

mod forms;
mod headings;

use std::collections::HashSet;

use tinker_pdf_cos::{outline, Dict, Name, Object};

use crate::{Destination, Document, OutlineEntry, OutlineItem, Target};

pub(crate) use forms::percent_decoded;
pub use forms::{export, import, ImportDefect, ImportError, OutlineFormat, OUTLINE_FORMAT_VERSION};
pub use headings::{generate, GenerateOptions, Generated, Heading, HeadingSource};

/// A document's outline as what writes one takes it ([`of`]).
///
/// Whether an outline can be written again without losing anything of it:
///
/// ```
/// # use tinker_pdf::bookmarks::{self, Bookmarks, OutlineFormat, Unwritten};
/// # use tinker_pdf::{Dict, Document, DocumentBuilder, Name, Object};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # builder.set_outline(bookmarks::import("One\tpage 1\nTwo\n", OutlineFormat::Text)?);
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # let kind = (editor.intern(b"S"), Object::Name(editor.intern(b"JavaScript")));
/// # let action = Object::Dict(Dict::from_entries([kind]));
/// # editor.set_entry("/Root/Outlines/Last/A", action)?;
/// # let document = Document::open(editor.save(&Default::default()))?;
/// let Bookmarks { entries, left_out } = bookmarks::of(&document);
/// assert_eq!(entries.len(), 2);
/// assert_eq!((left_out[0].place.as_slice(), left_out[0].title.as_str()), (&[1][..], "Two"));
/// assert_eq!(left_out[0].what, Unwritten::Action(b"JavaScript".to_vec()));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bookmarks {
    /// The entries at the top of it, each with those under it.
    pub entries: Vec<OutlineEntry>,
    /// What the document's entries say that these do not, in the order of the
    /// entries.
    pub left_out: Vec<LeftOut>,
}

/// Something an entry of a document's outline says and an [`OutlineEntry`] does
/// not: an outline written from the entries is without it.
///
/// ```
/// # use tinker_pdf::bookmarks::{self, LeftOut, OutlineFormat};
/// # use tinker_pdf::{Document, DocumentBuilder, Object};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # builder.set_outline(bookmarks::import("One\n  Deeper\tpage 1\n", OutlineFormat::Text)?);
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # editor.set_entry("/Root/Outlines/First/First/Dest", Object::Array(vec![Object::Int(7)]))?;
/// # let document = Document::open(editor.save(&Default::default()))?;
/// // The first entry under the first one is to go to an eighth page, of one.
/// let LeftOut { place, title, .. } = bookmarks::of(&document).left_out.remove(0);
/// let numbered: Vec<String> = place.iter().map(|at| (at + 1).to_string()).collect();
/// assert_eq!(format!("{} {title}", numbered.join(".")), "1.1 Deeper");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeftOut {
    /// Which entry: its place among those at the top, then its place under that
    /// one, and so on, each from 0.
    pub place: Vec<usize>,
    /// The entry's title.
    pub title: String,
    /// What it says.
    pub what: Unwritten,
}

/// What an [`OutlineEntry`] does not say of an entry of a document's outline
/// ([`LeftOut`]).
///
/// ```
/// # use tinker_pdf::bookmarks::{self, OutlineFormat, Unwritten};
/// # use tinker_pdf::{Document, DocumentBuilder, Object};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # builder.set_outline(bookmarks::import("One\tpage 1\n", OutlineFormat::Text)?);
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # editor.set_entry("/Root/Outlines/First/Dest/0", Object::Int(7))?;
/// # let document = Document::open(editor.save(&Default::default()))?;
/// // Which entries lead to a page that is gone.
/// let left_out = bookmarks::of(&document).left_out;
/// let gone = left_out.iter().filter(|left| left.what == Unwritten::NoPage);
/// assert_eq!(gone.map(|left| left.title.as_str()).collect::<Vec<_>>(), ["One"]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Unwritten {
    /// It goes to a page the document does not have.
    ///
    /// Remedy: point the entry at a page that the document has, or leave it
    /// without a target.
    NoPage,
    /// It has a destination that is none: a name of no bytes, a URI of none, or
    /// what is neither a name, a URI nor a place.
    ///
    /// Remedy: point the entry at a page or a URI, or leave it without a
    /// target.
    Nowhere,
    /// It is an action of another kind than going to a place in the document or
    /// to a URI, or has one beside where it goes, or after: its kind (`/S`), such
    /// as `GoToR` or `JavaScript`.
    ///
    /// Remedy: keep the document's own outline where such an action counts: a
    /// written one goes to places and URIs alone.
    Action(Vec<u8>),
    /// Another entry of its dictionary (Table 153), such as `SE`, the element of
    /// the structure it is for.
    ///
    /// Remedy: keep the document's own outline where that entry counts: a
    /// written one does not have it.
    Entry(Vec<u8>),
}

/// The outline of `document` as the entries that write it.
///
/// A destination on a page is a page and a view, a name of one the name, and a URI
/// the URI, with each octet that is none of a URI's characters written as `%` and
/// two digits. An entry that is an action of another kind, or goes to a page there
/// is not, goes nowhere, as one that is a heading does, and is told of. So is every
/// action of a chain (12.6.2), as far as [`MAX_TREE_ENTRIES`] actions of a document
/// go.
///
/// [`MAX_TREE_ENTRIES`]: tinker_pdf_cos::limits::MAX_TREE_ENTRIES
///
/// ```
/// # use tinker_pdf::bookmarks;
/// # use tinker_pdf::Document;
/// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/outline-3level.pdf");
/// let document = Document::open(std::fs::read(file)?)?;
/// let outline = bookmarks::of(&document);
/// assert!(outline.left_out.is_empty());
/// let titles = outline.entries.iter().map(|entry| entry.title.clone());
/// assert!(titles.eq(document.outline().into_iter().map(|item| item.title)));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[must_use]
pub fn of(document: &Document) -> Bookmarks {
    let cos = document.cos();
    let (items, at) = outline::outline_with_references(cos);
    let mut reader = Reader {
        document,
        at: at.into_iter(),
        said: [
            &b"Title"[..],
            b"Parent",
            b"Prev",
            b"Next",
            b"First",
            b"Last",
            b"Count",
            b"Dest",
            b"A",
            b"C",
            b"F",
        ]
        .map(|key| cos.intern(key)),
        action: cos.intern(b"A"),
        destination: cos.intern(b"Dest"),
        kind: cos.intern(b"S"),
        next: cos.intern(b"Next"),
        actions: cos.limits().model.max_tree_entries,
        place: Vec::new(),
        left_out: Vec::new(),
    };
    let entries = reader.entries(items);
    Bookmarks {
        entries,
        left_out: reader.left_out,
    }
}

struct Reader<'d> {
    document: &'d Document,
    /// The dictionary of each entry, as they come.
    at: std::vec::IntoIter<tinker_pdf_cos::ObjRef>,
    /// The entries of a dictionary that an [`OutlineItem`] says.
    said: [Name; 11],
    action: Name,
    destination: Name,
    kind: Name,
    next: Name,
    /// How many more actions are looked at.
    actions: usize,
    /// The place of the entry in hand.
    place: Vec<usize>,
    left_out: Vec<LeftOut>,
}

impl Reader<'_> {
    /// `items` as entries. They are in one another no deeper than an outline is
    /// read.
    fn entries(&mut self, items: Vec<OutlineItem>) -> Vec<OutlineEntry> {
        let mut entries = Vec::with_capacity(items.len());
        for (place, item) in items.into_iter().enumerate() {
            self.place.push(place);
            let dict = self.at.next().map(|at| self.document.cos().get(at));
            let dict = dict.and_then(Result::ok);
            let dict = dict.as_deref().and_then(Object::as_dict);
            let leads = item.destination.is_some();
            let target = item.destination;
            let target = target.and_then(|target| self.target(target, &item.title));
            if let Some(dict) = dict {
                self.beside(dict, leads, &item.title);
            }
            entries.push(OutlineEntry {
                title: item.title,
                target,
                style: item.style,
                open: item.open,
                children: self.entries(item.children),
            });
            self.place.pop();
        }
        entries
    }

    fn leave_out(&mut self, title: &str, what: Unwritten) {
        self.left_out.push(LeftOut {
            place: self.place.clone(),
            title: title.to_owned(),
            what,
        });
    }

    fn target(&mut self, destination: Destination, title: &str) -> Option<Target> {
        let (target, otherwise) = match destination {
            Destination::Explicit {
                page_index, kind, ..
            } => {
                let pages = self.document.page_count();
                let index = page_index.filter(|index| *index < pages);
                (
                    index.map(|index| Target::Page { index, view: kind }),
                    Unwritten::NoPage,
                )
            }
            Destination::Named(name) => (Some(Target::Named(name)), Unwritten::Nowhere),
            Destination::Uri(uri) => (uri_text(&uri).map(Target::Uri), Unwritten::Nowhere),
        };
        let target = target.filter(is_writable);
        if target.is_none() {
            self.leave_out(title, otherwise);
        }
        target
    }

    /// Tells what `dict`, an entry's dictionary, says beside its title, where it
    /// `leads`, its style and what is under it.
    fn beside(&mut self, dict: &Dict, leads: bool, title: &str) {
        let cos = self.document.cos();
        let has_destination = dict.contains_key(self.destination);
        let mut is_nowhere = has_destination && !leads;
        let mut kinds = Vec::new();
        // Where there is a destination the action is not done.
        let action = dict.get(self.action).cloned();
        let mut waiting: Vec<(Object, bool)> = Vec::new();
        waiting.extend(action.map(|action| (action, !has_destination)));
        let mut met = HashSet::new();
        while let Some((action, is_first)) = waiting.pop() {
            let Some(left) = self.actions.checked_sub(1) else {
                break;
            };
            self.actions = left;
            if action.as_objref().is_some_and(|at| !met.insert(at.num)) {
                continue;
            }
            let action = cos.resolve(&action);
            let Some(action) = action.as_dict() else {
                continue;
            };
            let kind = cos.resolve_key(action, self.kind).as_name();
            let kind = kind.and_then(|kind| cos.name_bytes(kind));
            let kind = kind.map(|kind| kind.to_vec()).unwrap_or_default();
            match is_first && matches!(&*kind, b"GoTo" | b"URI") {
                true => is_nowhere |= !leads,
                false => kinds.push(kind),
            }
            if let Some(next) = action.get(self.next) {
                let listed = cos.resolve(next);
                match listed.as_array() {
                    Some(items) => {
                        waiting.extend(items.iter().rev().map(|item| (item.clone(), false)));
                    }
                    None => waiting.push((next.clone(), false)),
                }
            }
        }
        if is_nowhere {
            self.leave_out(title, Unwritten::Nowhere);
        }
        for kind in kinds {
            self.leave_out(title, Unwritten::Action(kind));
        }
        for (key, _) in dict.iter() {
            if !self.said.contains(key) {
                let key = cos.name_bytes(*key).map(|key| key.to_vec());
                self.leave_out(title, Unwritten::Entry(key.unwrap_or_default()));
            }
        }
    }
}

/// Whether an outline can be written with an entry that goes to `target`.
fn is_writable(target: &Target) -> bool {
    match target {
        Target::Page { view, .. } => view.is_writable(),
        Target::Named(name) => !name.is_empty(),
        _ => true,
    }
}

/// The octets of a URI action (12.6.4.7) as the URI an outline is written with:
/// one that no URI has there is `%` and its two digits. `None` where there are
/// none.
fn uri_text(uri: &[u8]) -> Option<String> {
    let mut text = String::with_capacity(uri.len());
    for octet in uri {
        match octet {
            b' '..=b'~' => text.push(char::from(*octet)),
            _ => text.push_str(&format!("%{octet:02X}")),
        }
    }
    tinker_pdf_cos::dest::uri_of(&text)
}
