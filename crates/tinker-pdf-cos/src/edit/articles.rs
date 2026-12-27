//! Writing article threads (12.4.3).

use std::collections::HashMap;

use super::{without, DocumentEditor};
use crate::articles::ArticleThread;
use crate::object::{Dict, ObjRef, Object};
use crate::outline::Metadata;
use crate::resolve::Resolve;
use crate::text_string::encode_text_string;

/// Why no article threads were written. Nothing was changed.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     ArticleError, ArticleThread, Bead, CosDocument, DocumentBuilder, DocumentEditor, Rect,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// let rect = Rect { x0: 10.0, y0: 10.0, x1: 90.0, y1: 90.0 };
/// let beads = vec![Bead { page: 0, rect }, Bead { page: 4, rect }];
/// let refused = editor.set_article_threads(&[ArticleThread { beads, ..Default::default() }]);
/// // The second of its beads is on a page that is not there.
/// assert_eq!(refused, Err(ArticleError::NoSuchPage { thread: 0, bead: 1, page: 4 }));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ArticleError {
    /// The document has no catalog to list them.
    ///
    /// Remedy: repair the document first (`Document::repaired`), or open a
    /// whole copy of it.
    NoCatalog,
    /// A thread with no bead, and Table 160 has each name its first.
    ///
    /// Remedy: give each thread one bead at least, or leave the thread out.
    NoBeads {
        /// Which thread, counted from zero.
        thread: usize,
    },
    /// A bead on a page that the document does not have.
    ///
    /// Remedy: put the bead on a page that the document has. Pages count from
    /// 0.
    NoSuchPage {
        /// Which thread, counted from zero.
        thread: usize,
        /// Which of its beads, counted from zero.
        bead: usize,
        /// The page, counted from zero.
        page: u32,
    },
    /// A bead whose rectangle has no area, or a side that is no number.
    ///
    /// Remedy: give the bead a rectangle whose sides are finite numbers and not
    /// alike.
    NoArea {
        /// Which thread, counted from zero.
        thread: usize,
        /// Which of its beads, counted from zero.
        bead: usize,
    },
}

impl core::fmt::Display for ArticleError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            ArticleError::NoCatalog => f.write_str("the document has no catalog"),
            ArticleError::NoBeads { thread } => write!(f, "article {thread} has no bead"),
            ArticleError::NoSuchPage { thread, bead, page } => write!(
                f,
                "bead {bead} of article {thread} is on page {page}, counted from zero, \
                 which the document does not have"
            ),
            ArticleError::NoArea { thread, bead } => {
                write!(f, "bead {bead} of article {thread} covers nothing")
            }
        }
    }
}

impl std::error::Error for ArticleError {}

impl DocumentEditor {
    /// Has the document's article threads (12.4.3) be `threads`, in their order, in
    /// the place of those it has: `/Threads` in the catalog, and the `/B` of each
    /// page, which lists the beads on it thread by thread and in a thread's order
    /// ("natural reading order", Table 30). An empty slice takes both out.
    ///
    /// The beads of a thread go round: each leads to the next and to the one
    /// before, the last to the first, and names its thread. The ones there were go
    /// out of the document where nothing else leads to them, a thread action
    /// (12.6.4.6) say.
    ///
    /// What is read by [`crate::articles::article_threads`] reads back as it was
    /// given.
    ///
    /// A text in two columns of the first page that goes on on the second:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     article_threads, ArticleThread, Bead, CosDocument, DocumentBuilder, DocumentEditor,
    /// #     Metadata, Rect, WriteOptions,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// let column = |page, x0| Bead { page, rect: Rect { x0, y0: 10.0, x1: x0 + 80.0, y1: 90.0 } };
    /// let harbour = ArticleThread {
    ///     info: Metadata { title: Some("The harbour".to_string()), ..Metadata::default() },
    ///     beads: vec![column(0, 10.0), column(0, 110.0), column(1, 10.0)],
    /// };
    /// editor.set_article_threads(&[harbour.clone()])?;
    /// let saved = CosDocument::open(editor.save(&WriteOptions::default()))?;
    /// assert_eq!(article_threads(&saved), [harbour]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// [`ArticleError`], and then nothing was changed.
    pub fn set_article_threads(&mut self, threads: &[ArticleThread]) -> Result<(), ArticleError> {
        let _entry = self.enter("set_article_threads");
        let catalog = self.catalog().ok_or(ArticleError::NoCatalog)?;
        let pages = self.page_refs();
        for (thread, article) in threads.iter().enumerate() {
            if article.beads.is_empty() {
                return Err(ArticleError::NoBeads { thread });
            }
            for (bead, at) in article.beads.iter().enumerate() {
                let page = at.page;
                if page as usize >= pages.len() {
                    return Err(ArticleError::NoSuchPage { thread, bead, page });
                }
                let (width, height) = (at.rect.width(), at.rect.height());
                let is_area = |side: f64| side.is_finite() && side > 0.0;
                if !is_area(width) || !is_area(height) {
                    return Err(ArticleError::NoArea { thread, bead });
                }
            }
        }

        let [listed, on_page, first] = [&b"Threads"[..], b"B", b"F"].map(|key| self.intern(key));
        let mut loose: Vec<ObjRef> = catalog.get_ref(listed).into_iter().collect();
        for thread in self
            .resolve_key(&catalog, listed)
            .as_array()
            .into_iter()
            .flatten()
        {
            loose.extend(thread.as_objref());
            let thread = self.resolve(thread);
            loose.extend(thread.as_dict().and_then(|thread| thread.get_ref(first)));
        }

        let mut beads: HashMap<u32, Vec<Object>> = HashMap::new();
        let mut written = Vec::with_capacity(threads.len());
        for thread in threads {
            let (reference, places) = self.write_thread(thread, &pages);
            written.push(Object::Ref(reference));
            for (page, bead) in places {
                beads.entry(page.num).or_default().push(Object::Ref(bead));
            }
        }
        for page in pages {
            let Some(Object::Dict(mut dict)) = self.get(page) else {
                continue;
            };
            let has = beads.remove(&page.num);
            let had = self.resolve_key(&dict, on_page);
            if has.is_none() && !dict.contains_key(on_page) {
                continue;
            }
            loose.extend(dict.get_ref(on_page));
            let had = had.as_array().into_iter().flatten();
            loose.extend(had.filter_map(Object::as_objref));
            match has {
                Some(has) => {
                    dict.insert(on_page, Object::Array(has));
                }
                None => dict = without(&dict, on_page),
            }
            self.put_dict_stated(page, dict);
        }
        // Table 28: an indirect reference.
        let list = (!written.is_empty()).then(|| {
            let list = self.allocate();
            self.put_stated(list, Object::Array(written));
            Object::Ref(list)
        });
        self.update_catalog(|catalog| match list {
            Some(list) => {
                catalog.insert(listed, list);
            }
            None => *catalog = without(catalog, listed),
        });
        self.delete_unreached(&loose);
        Ok(())
    }

    /// Writes `thread` and its beads, and returns it with each bead and its page.
    fn write_thread(
        &mut self,
        thread: &ArticleThread,
        pages: &[ObjRef],
    ) -> (ObjRef, Vec<(ObjRef, ObjRef)>) {
        let reference = self.allocate();
        let beads: Vec<ObjRef> = thread.beads.iter().map(|_| self.allocate()).collect();
        let [kind, bead_kind] = [&b"Thread"[..], b"Bead"].map(|name| self.intern(name));
        let [first, info, of, next, before, on, rect] =
            [&b"F"[..], b"I", b"T", b"N", b"V", b"P", b"R"].map(|key| self.intern(key));
        let placed = thread.beads.iter().filter_map(|bead| {
            let page = *pages.get(bead.page as usize)?;
            Some((page, bead.rect))
        });
        let placed: Vec<_> = beads.iter().copied().zip(placed).collect();
        let round = |index: usize| beads.get(index % beads.len()).copied();
        for (index, (bead, (page, area))) in placed.iter().enumerate() {
            let around = [
                (next, round(index + 1)),
                (before, round(index + beads.len() - 1)),
            ];
            let mut dict = Dict::new();
            dict.insert(crate::name::Name::TYPE, Object::Name(bead_kind));
            dict.insert(of, Object::Ref(reference));
            for (key, bead) in around {
                dict.insert(key, bead.map_or(Object::Null, Object::Ref));
            }
            dict.insert(on, Object::Ref(*page));
            dict.insert(rect, super::page_ops::rect_array(*area));
            self.put_stated(*bead, Object::Dict(dict));
        }
        let mut dict = Dict::new();
        dict.insert(crate::name::Name::TYPE, Object::Name(kind));
        dict.insert(
            first,
            beads
                .first()
                .map_or(Object::Null, |bead| Object::Ref(*bead)),
        );
        let said = self.information_dictionary(&thread.info);
        if !said.is_empty() {
            dict.insert(info, Object::Dict(said));
        }
        self.put_stated(reference, Object::Dict(dict));
        let places = placed.into_iter().map(|(bead, (page, _))| (page, bead));
        (reference, places.collect())
    }

    /// `info` as an information dictionary has it (14.3.3): the entries that say
    /// something.
    fn information_dictionary(&self, info: &Metadata) -> Dict {
        let version = self.text_version();
        let texts = [
            (&b"Title"[..], &info.title),
            (b"Author", &info.author),
            (b"Subject", &info.subject),
            (b"Keywords", &info.keywords),
            (b"Creator", &info.creator),
            (b"Producer", &info.producer),
            (b"CreationDate", &info.creation_date),
            (b"ModDate", &info.modification_date),
        ];
        let mut dict = Dict::new();
        for (key, text) in texts {
            if let Some(text) = text {
                let text = Object::String(encode_text_string(text, version));
                dict.insert(self.intern(key), text);
            }
        }
        if let Some(trapped) = info.trapped {
            let name = Object::Name(self.intern(trapped.name()));
            dict.insert(self.intern(b"Trapped"), name);
        }
        dict
    }
}
