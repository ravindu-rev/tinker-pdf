//! Article threads (12.4.3): a text that runs on over parts of pages, and the
//! order a viewer takes its reader through them in.
//!
//! Feature documentation: `docs/features/document-model.md`; writing them,
//! [`crate::DocumentEditor::set_article_threads`], is in `docs/features/editing.md`.

use std::collections::{HashMap, HashSet};

use crate::doc::CosDocument;
use crate::name::Name;
use crate::object::{Dict, ObjRef};
use crate::outline::{information, Metadata};
use crate::pages::{self, Rect};
use crate::resolve::Resolve;
use crate::warn::WarningKind;

/// What the threads of a document say of themselves is read until it comes to so many bytes:
/// one title of any length may be that of every thread, each of which is given a copy.
const MOST_SAID: usize = 64 << 20;

/// An article thread (12.4.3): one text that a document has in more than one
/// place, and the places in the order it is read in.
///
/// A story that begins on the first page and goes on beside an advertisement on the second:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, Metadata, Rect};
/// use tinker_pdf_cos::{article_threads, ArticleThread, Bead};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 300.0, |_| {});
/// # builder.add_page(200.0, 300.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # let column = Rect { x0: 20.0, y0: 20.0, x1: 90.0, y1: 280.0 };
/// let harbours = ArticleThread {
///     info: Metadata { title: Some("Harbours".to_string()), ..Metadata::default() },
///     beads: vec![Bead { page: 0, rect: column }, Bead { page: 1, rect: column }],
/// };
/// editor.set_article_threads(&[harbours.clone()])?;
/// let doc = editor.view()?;
/// assert_eq!(article_threads(&doc), [harbours]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ArticleThread {
    /// What its information dictionary says of it (`/I`), its title and its author
    /// among it: that has what a document's own has (14.3.3).
    pub info: Metadata,
    /// Its beads, the first of them first.
    pub beads: Vec<Bead>,
}

/// A bead of an [`ArticleThread`]: a part of a page that its text is on.
///
/// Where a reader goes from the end of a column:
///
/// ```
/// # use tinker_pdf_cos::Rect;
/// use tinker_pdf_cos::Bead;
///
/// # let (left, right) = (
/// #     Rect { x0: 20.0, y0: 20.0, x1: 90.0, y1: 280.0 },
/// #     Rect { x0: 110.0, y0: 20.0, x1: 180.0, y1: 280.0 },
/// # );
/// let beads = [Bead { page: 0, rect: right }, Bead { page: 3, rect: left }];
/// let is_in = |bead: &Bead, page: u32, x: f64, y: f64| {
///     let rect = bead.rect;
///     bead.page == page && (rect.x0..=rect.x1).contains(&x) && (rect.y0..=rect.y1).contains(&y)
/// };
/// let here = beads.iter().position(|bead| is_in(bead, 0, 120.0, 30.0));
/// let next = here.and_then(|here| beads.get(here + 1));
/// assert_eq!(next.map(|bead| bead.page), Some(3));
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bead {
    /// The page, counted from zero.
    pub page: u32,
    /// The part of it, in its default user space.
    pub rect: Rect,
}

/// The document's article threads, as `/Threads` lists them (Table 28), and the
/// beads of each as its `/N` entries lead from one to the next.
///
/// A thread's beads go round (Table 161: the last leads to the first). Where they
/// do not, for one leads nowhere or back to another than the first, they are read
/// as far as they go, and [`WarningKind::ArticleBroken`] says so, as it does of a
/// thread that is listed again, which is read once, and of threads whose titles and the
/// rest come to more than is read of them. A bead that is on no page of the document or
/// gives no rectangle is left out, with a [`WarningKind::BeadUnplaced`].
#[must_use]
pub fn article_threads(doc: &CosDocument) -> Vec<ArticleThread> {
    let read = doc.misses().from_now();
    let Some(catalog) = doc.catalog() else {
        return Vec::new();
    };
    let listed = doc.resolve_key(&catalog, doc.intern(b"Threads"));
    let Some(listed) = listed.as_array().filter(|listed| !listed.is_empty()) else {
        return Vec::new();
    };
    let pages = pages::references(doc);
    let pages = pages.iter().zip(0..).map(|(page, index)| (page.num, index));
    let mut walk = Walk {
        doc,
        pages: pages.collect(),
        met: HashSet::new(),
        left: MOST_SAID,
        faults: Vec::new(),
    };
    let mut once = HashSet::new();
    let threads = listed.iter().filter_map(|thread| {
        let itself = doc.object_named(thread);
        let is_another = itself.is_none_or(|thread| once.insert(thread.num));
        let thread = doc.resolve(thread);
        let Some(thread) = thread.as_dict().filter(|_| is_another) else {
            walk.faults.push(None);
            return None;
        };
        Some(ArticleThread {
            info: walk.said(thread),
            beads: walk.beads(thread),
        })
    });
    let threads = threads.collect();
    // Of threads that have not all arrived, there is nothing to say.
    for fault in walk.faults.into_iter().filter(|_| read.is_whole()) {
        match fault {
            Some(bead) => doc.warn_object(bead, WarningKind::BeadUnplaced),
            None => doc.warn(WarningKind::ArticleBroken),
        }
    }
    threads
}

/// The way through a document's beads, each of which belongs to one thread.
struct Walk<'d> {
    doc: &'d CosDocument,
    pages: HashMap<u32, u32>,
    met: HashSet<u32>,
    /// What is left of [`MOST_SAID`].
    left: usize,
    /// What there is to say of what it met, in the order it met it in: that the
    /// bead is on no page, or that a thread is broken.
    faults: Vec<Option<ObjRef>>,
}

impl Walk<'_> {
    /// What `thread` says of itself.
    fn said(&mut self, thread: &Dict) -> Metadata {
        let info = self.doc.resolve_key(thread, self.doc.intern(b"I"));
        let Some(info) = info.as_dict() else {
            return Metadata::default();
        };
        if self.left == 0 {
            self.doc.warn_once(None, WarningKind::ArticleBroken);
            return Metadata::default();
        }
        let said = information(self.doc, info);
        let texts = [
            &said.title,
            &said.author,
            &said.subject,
            &said.keywords,
            &said.creator,
            &said.producer,
            &said.creation_date,
            &said.modification_date,
        ];
        let bytes: usize = texts.into_iter().flatten().map(String::len).sum();
        self.left = self.left.saturating_sub(bytes);
        said
    }

    fn beads(&mut self, thread: &Dict) -> Vec<Bead> {
        let [first, next] = [&b"F"[..], b"N"].map(|key| self.doc.intern(key));
        let head = self.named(thread, first);
        let (mut beads, mut at, mut started) = (Vec::new(), head, false);
        let most = self.doc.document().limits().model.max_tree_entries;
        let comes_round = loop {
            let Some(bead) = at.filter(|_| self.met.len() < most) else {
                break false;
            };
            if !self.met.insert(bead.num) {
                break started && head == Some(bead);
            }
            started = true;
            let object = self.doc.get(bead).ok();
            let Some(dict) = object.as_ref().and_then(|object| object.as_dict()) else {
                break false;
            };
            match self.placed(dict) {
                Some(bead) => beads.push(bead),
                None => self.faults.push(Some(bead)),
            }
            at = self.named(dict, next);
        };
        if !comes_round {
            self.faults.push(None);
        }
        beads
    }

    /// The object that `dict` names under `key`.
    fn named(&self, dict: &Dict, key: Name) -> Option<ObjRef> {
        self.doc.object_named(dict.get(key)?)
    }

    fn placed(&self, bead: &Dict) -> Option<Bead> {
        let [on, rect] = [&b"P"[..], b"R"].map(|key| self.doc.intern(key));
        let on = self.named(bead, on)?;
        Some(Bead {
            page: *self.pages.get(&on.num)?,
            rect: Rect::read(self.doc, bead, rect)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A title that every thread has is copied for each until what is read comes to
    /// [`MOST_SAID`], and the document says that some was not read.
    #[test]
    fn what_many_threads_say_is_read_no_further_than_a_bound() {
        const THREADS: usize = 200;
        const TITLE: usize = 1 << 19;
        let listed = |at: usize| format!("{} 0 R", at + 10);
        let listed: Vec<String> = (0..THREADS).map(listed).collect();
        let mut bytes = format!(
            "%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R /Threads [{}] >>\nendobj\n\
             2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n\
             3 0 obj\n<< /Title 4 0 R >>\nendobj\n4 0 obj\n(",
            listed.join(" ")
        )
        .into_bytes();
        bytes.extend(std::iter::repeat_n(b't', TITLE));
        bytes.extend(b")\nendobj\n");
        for at in 0..THREADS {
            bytes.extend(format!("{} 0 obj\n<< /I 3 0 R >>\nendobj\n", at + 10).bytes());
        }
        bytes.extend(b"trailer\n<< /Root 1 0 R /Size 300 >>\n%%EOF\n");
        let document = CosDocument::open(bytes).expect("it opens");
        let threads = article_threads(&document);
        assert_eq!(threads.len(), THREADS);
        let titles = threads
            .iter()
            .filter_map(|thread| thread.info.title.as_ref());
        let read: usize = titles.map(String::len).sum();
        assert_eq!(read, MOST_SAID, "as many as there is room for, each whole");
        let warnings = document.warnings();
        assert!(warnings
            .iter()
            .any(|warning| warning.kind == WarningKind::ArticleBroken));
    }
}
