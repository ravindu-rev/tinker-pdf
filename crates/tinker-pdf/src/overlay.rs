//! Pages of one document laid over the pages of another, or under them.
//!
//! Feature documentation: `docs/features/editing.md`, *Pages on pages*.
//!
//! The letter paper a letter is printed on, a stamp that came as a page, the
//! grid a drawing is read against: a page that is there already, drawn on pages
//! that are there already. A [`PageMap`] says which goes on which, an
//! [`Overlay`] where and how, and lays them.

use std::collections::hash_map::Entry;
use std::collections::HashMap;

use tinker_pdf_cos::pages::{self, Page};
use tinker_pdf_cos::{
    ArchivalPart, ArchivalRefusal, Dict, DocumentEditor, LayerUsage, ObjRef, OpenError,
    PageElement, StampPlacement,
};

use crate::page_ranges::{PageNumber, PageRangeError, PageRanges};
use crate::placing::{are_parts, Placing};
use crate::stamps::{alike, is_marked, part_pages, profile_of, turned, InPlace};
use crate::Document;

pub use crate::placing::Scale;

/// Which page of one document is laid on which page of another.
///
/// The pages of [`PageMap::from`] are laid on the pages of [`PageMap::to`], one
/// on each, in the order the two lists have them, until either list comes to
/// its end. What `to` has beyond that is left as it is, or has the pages of
/// [`PageMap::repeat`].
///
/// ```
/// use tinker_pdf::overlay::PageMap;
/// use tinker_pdf::page_ranges::PageRanges;
///
/// # fn main() -> Result<(), tinker_pdf::page_ranges::PageRangeError> {
/// // A first sheet with the address on it, and plain ones for all the others.
/// let paper = PageMap {
///     from: PageRanges::parse("1")?,
///     to: PageRanges::default(),
///     repeat: Some(PageRanges::parse("2")?),
/// };
/// assert_eq!(paper.pairs(2, 4), [(0, 0), (1, 1), (1, 2), (1, 3)]);
/// # Ok(())
/// # }
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PageMap {
    /// The pages that are laid.
    pub from: PageRanges,
    /// The pages they are laid on. One that is named twice has two laid on it.
    pub to: PageRanges,
    /// The pages that are laid when `from` has come to its end: one after
    /// another, and from the first of them again, for as long as `to` goes on.
    pub repeat: Option<PageRanges>,
}

impl PageMap {
    /// One page on every page of the other document: letter paper.
    #[must_use]
    pub fn every(page: PageNumber) -> PageMap {
        PageMap::cycling(PageRanges::from(page))
    }

    /// The pages of a list one after another on the pages of the other
    /// document, and from the first of them again when the list has come to its
    /// end: with two pages, a front and a back.
    ///
    /// ```
    /// # use tinker_pdf::overlay::PageMap;
    /// # use tinker_pdf::page_ranges::{PageNumber, PageRanges};
    /// // Paper of two pages, a front and a back, under a document that is printed on both sides.
    /// let paper = PageMap::cycling(PageRanges::parse("1,2")?);
    /// assert_eq!(paper.pairs(2, 5), [(0, 0), (1, 1), (0, 2), (1, 3), (0, 4)]);
    /// // And paper that has nothing on its back.
    /// let paper = PageMap::every(PageNumber::FromStart(1));
    /// assert_eq!(paper.pairs(1, 3), [(0, 0), (0, 1), (0, 2)]);
    /// # Ok::<(), tinker_pdf::page_ranges::PageRangeError>(())
    /// ```
    #[must_use]
    pub fn cycling(pages: PageRanges) -> PageMap {
        PageMap {
            from: pages.clone(),
            to: PageRanges::default(),
            repeat: Some(pages),
        }
    }

    /// Which page is laid on which, by their places, counted from zero: of a
    /// document of `from` pages on one of `to` pages, in the order they are
    /// laid in. What a list names that its document does not have is passed
    /// over.
    #[must_use]
    pub fn pairs(&self, from: u32, to: u32) -> Vec<(u32, u32)> {
        let again = self.repeat.as_ref().map(|list| list.pages(from));
        let again = again.unwrap_or_default().into_iter().cycle();
        let laid = self.from.pages(from).into_iter().chain(again);
        laid.zip(self.to.pages(to)).collect()
    }

    /// What is wrong with one of the lists, where the documents have so many
    /// pages.
    fn check(&self, from: u32, to: u32) -> Result<(), OverlayError> {
        let lists = [
            ("from", Some(&self.from), from),
            ("to", Some(&self.to), to),
            ("repeat", self.repeat.as_ref(), from),
        ];
        for (list, pages, count) in lists {
            if let Some(Err(error)) = pages.map(|pages| pages.check(count)) {
                return Err(OverlayError::Pages { list, error });
            }
        }
        Ok(())
    }
}

/// How pages of one document are laid on pages of another.
///
/// Everything is said of the pages as they are shown, whatever their `/Rotate`,
/// their crop boxes and their `/UserUnit`.
///
/// ```
/// use tinker_pdf::overlay::{Overlay, PageMap};
/// use tinker_pdf::page_ranges::PageNumber;
/// use tinker_pdf::{Document, WriteOptions};
///
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// # let made = |pages: u32, grey: f64| {
/// #     let mut builder = tinker_pdf::DocumentBuilder::new();
/// #     for _ in 0..pages {
/// #         let high = 80.0 * grey;
/// #         builder.add_page(60.0, 80.0, |page| page.fill_rect(0.0, 0.0, 60.0, high, grey));
/// #     }
/// #     Document::open(builder.finish())
/// # };
/// # let (letter, paper) = (made(2, 0.0)?, made(1, 0.5)?);
/// // A letter of two pages, and the paper that it is to stand on.
/// let mut editor = letter.editor();
/// let under = Overlay::under(PageMap::every(PageNumber::FromStart(1)));
/// assert_eq!(under.lay(&mut editor, &paper)?, [0, 1]);
/// let ready = Document::open(editor.save(&WriteOptions::default()))?;
/// let page = ready.page(1).expect("its second page").render(&Default::default());
/// assert!(page.data.iter().any(|sample| *sample != 255), "the paper is seen under it");
/// # Ok(())
/// # }
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Overlay {
    /// Which page goes on which.
    pub map: PageMap,
    /// Whether they are laid over what the pages draw, or under it, which hides
    /// them where a page paints a ground of its own, as a scanned one does.
    /// Of two that are laid on one page the first is nearer to what it draws.
    pub placement: StampPlacement,
    /// How large a page is laid.
    pub scale: Scale,
    /// Where on the page it stands, as parts of the page's width and height
    /// from zero to one: at `[0.0, 0.0]` its lower left corner is the page's,
    /// at `[1.0, 1.0]` its upper right one, and at `[0.5, 0.5]` its middle.
    pub at: [f64; 2],
    /// How far it is moved from there, in points: to the right, and up.
    pub offset: [f64; 2],
    /// The name of the layer (8.11) they are laid in, which a reader can hide
    /// and show: one for all of them. `None` for no layer.
    pub layer: Option<String>,
}

impl Overlay {
    /// Pages over all that the pages draw, each as large as fits on the one it
    /// is laid on, in the middle of it, and in no layer.
    ///
    /// A seal on the last page of a contract, a third as large as the page and in its corner:
    ///
    /// ```
    /// # use tinker_pdf::overlay::{Overlay, PageMap, Scale};
    /// # use tinker_pdf::page_ranges::PageRanges;
    /// # use tinker_pdf::{Document, DocumentBuilder};
    /// # let made = |pages: u32, grey: f64| {
    /// #     let mut builder = DocumentBuilder::new();
    /// #     for _ in 0..pages {
    /// #         builder.add_page(90.0, 90.0, |page| page.fill_rect(0.0, 0.0, 90.0, 90.0, grey));
    /// #     }
    /// #     Document::open(builder.finish())
    /// # };
    /// # let (contract, seal) = (made(3, 1.0)?, made(1, 0.0)?);
    /// let mut editor = contract.editor();
    /// let to = PageRanges::parse("last")?;
    /// let seal_on = Overlay {
    ///     scale: Scale::Within(0.33),
    ///     at: [1.0, 0.0],
    ///     ..Overlay::over(PageMap { to, ..PageMap::default() })
    /// };
    /// assert_eq!(seal_on.lay(&mut editor, &seal)?, [2]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn over(map: PageMap) -> Overlay {
        Overlay {
            map,
            placement: StampPlacement::Over,
            scale: Scale::Within(1.0),
            at: [0.5; 2],
            offset: [0.0; 2],
            layer: None,
        }
    }

    /// The same under all that the pages draw.
    #[must_use]
    pub fn under(map: PageMap) -> Overlay {
        Overlay {
            placement: StampPlacement::Under,
            ..Overlay::over(map)
        }
    }

    /// Lays pages of `source` on the pages of `editor`'s document.
    ///
    /// A page is laid as it is shown: within its crop box, turned as it is, and
    /// with what is seen of its annotations over it. That is a picture: its
    /// links and its fields do nothing there, and what of it is in a layer is in
    /// one of this document's. What it draws is written once, on however many
    /// pages it is laid. In a document that marks its content (14.7.1) it is an
    /// artifact, since nothing in the document's structure says what it is.
    ///
    /// Returns the places of the pages that have something laid on them.
    ///
    /// # Errors
    ///
    /// [`OverlayError`], and then nothing was changed.
    pub fn lay(
        &self,
        editor: &mut DocumentEditor,
        source: &Document,
    ) -> Result<Vec<u32>, OverlayError> {
        let _entry = editor.enter("overlay::Overlay::lay");
        let laid = editor.if_whole(source.cos(), |editor| self.laid(editor, source));
        laid.map_err(|miss| OverlayError::Unreadable(OpenError::SourceUnavailable(miss)))?
    }

    /// [`Overlay::lay`] of what is there of `source`.
    fn laid(
        &self,
        editor: &mut DocumentEditor,
        source: &Document,
    ) -> Result<Vec<u32>, OverlayError> {
        self.check()?;
        let view = editor.view().map_err(OverlayError::Unreadable)?;
        let (from, to) = (source.page_count(), pages::count(&view));
        self.map.check(from, to)?;
        let pairs = self.map.pairs(from, to);

        // Each page that is laid once, in the order they are first laid in.
        let mut laid: Vec<u32> = Vec::new();
        let mut known: HashMap<u32, usize> = HashMap::new();
        // Where each goes: which of those, the place, and the page there.
        let mut placed: Vec<(usize, u32, Page)> = Vec::with_capacity(pairs.len());
        for (from, to) in pairs {
            let which = *known.entry(from).or_insert_with(|| {
                laid.push(from);
                laid.len() - 1
            });
            let page = pages::at(&view, to).ok_or(OverlayError::Page)?;
            placed.push((which, to, page));
        }
        let sizes = laid.iter().map(|index| {
            let page = source.page(*index).ok_or(OverlayError::Page)?;
            Ok(page.size())
        });
        let sizes = sizes.collect::<Result<Vec<(f64, f64)>, _>>()?;
        self.allowed(&view, source, &laid)?;

        let marked = is_marked(&*view).then(Dict::new);
        editor.transaction(|editor| {
            let mut places: Vec<u32> = placed.iter().map(|(_, place, _)| *place).collect();
            crate::sort::ascending(&mut places);
            places.dedup();
            part_pages(editor, &places);
            let group = self.layer.as_ref().filter(|_| !placed.is_empty());
            let group = group.map(|name| {
                let usage = LayerUsage {
                    element: Some(match self.placement {
                        StampPlacement::Over => PageElement::Foreground,
                        StampPlacement::Under => PageElement::Background,
                    }),
                    ..LayerUsage::default()
                };
                editor.add_layer(name, true, &usage)
            });
            let shown = editor.import_shown_pages(source.cos(), &laid);
            let shown = shown.ok_or(OverlayError::Page)?;
            // The form that puts a page in its place, for all the pages it is
            // laid on that are shown alike.
            let mut forms: HashMap<(usize, [u64; 6]), ObjRef> = HashMap::new();
            for (which, place, page) in &placed {
                let (Some(size), Some(shown)) = (sizes.get(*which), shown.get(*which)) else {
                    return Err(OverlayError::Page);
                };
                let form = match forms.entry((*which, alike(page))) {
                    Entry::Occupied(form) => *form.get(),
                    Entry::Vacant(free) => {
                        let form = self.place(editor, page, (*shown, *size), group);
                        *free.insert(form.ok_or(OverlayError::Setting("scale"))?)
                    }
                };
                let marked = marked.as_ref().map(|list| (&b"Artifact"[..], list));
                let drawn = editor.stamp_marked(*place, form, self.placement, marked);
                drawn.ok_or(OverlayError::Page)?;
            }
            Ok(places)
        })
    }

    /// Whether every setting is a number a page can be laid with.
    fn check(&self) -> Result<(), OverlayError> {
        let settings = [
            ("scale", self.scale.is_a_size()),
            ("place", are_parts(self.at)),
            ("offset", self.offset.iter().all(|by| by.is_finite())),
        ];
        match settings.into_iter().find(|(_, usable)| !usable) {
            Some((which, _)) => Err(OverlayError::Setting(which)),
            None => Ok(()),
        }
    }

    /// Whether what `document` claims of itself allows the pages `laid` of
    /// `source` to be laid like this.
    fn allowed(
        &self,
        document: &std::sync::Arc<tinker_pdf_cos::CosDocument>,
        source: &Document,
        laid: &[u32],
    ) -> Result<(), OverlayError> {
        let Some(profile) = profile_of(document) else {
            return Ok(());
        };
        let mut refusals = Vec::new();
        if self.layer.is_some() && profile.part == ArchivalPart::One {
            refusals.push(ArchivalRefusal::OptionalContent);
        }
        for page in laid {
            for refusal in profile.refusals_of_page(source.cos(), *page) {
                if !refusals.contains(&refusal) {
                    refusals.push(refusal);
                }
            }
        }
        match refusals.is_empty() {
            true => Ok(()),
            false => Err(OverlayError::Refused(refusals)),
        }
    }

    /// The form that draws `shown`, a page of this size, in its place on
    /// `page`, in the layer `group` where there is one. `None` where no number
    /// says the place.
    fn place(
        &self,
        editor: &mut DocumentEditor,
        page: &Page,
        (shown, (width, height)): (ObjRef, (f64, f64)),
        group: Option<ObjRef>,
    ) -> Option<ObjRef> {
        let placing = Placing {
            scale: self.scale,
            turn: (1.0, 0.0),
            at: self.at,
            offset: self.offset,
        };
        // In points, of which a unit of the page's space is `/UserUnit`.
        let (wide, high) = page.size();
        let matrix = placing.matrix([width, height], [wide, high]);
        let matrix = matrix.map(|number| number / page.user_unit);
        // What is laid is cut at its own edges, and this leaves it alone.
        let [left, bottom, right, top] = turned([0.0, 0.0, width, height], matrix);
        let bounds = [left.floor(), bottom.floor(), right.ceil(), top.ceil()];
        if !matrix
            .iter()
            .chain(&bounds)
            .all(|number| number.is_finite())
        {
            return None;
        }
        let place = InPlace {
            shown,
            matrix,
            bounds,
            opacity: 1.0,
            group,
            entries: Dict::new(),
        };
        Some(place.form(editor, page))
    }
}

/// Why no page was laid on another, and nothing was changed.
///
/// ```
/// # use tinker_pdf::overlay::{Overlay, OverlayError, PageMap};
/// # use tinker_pdf::page_ranges::PageNumber;
/// # use tinker_pdf::{Document, DocumentBuilder};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(300.0, 300.0, |_| {});
/// # let document = Document::open(builder.finish())?;
/// # let mut editor = document.editor();
/// // The second page of a document that has one.
/// let map = PageMap::every(PageNumber::FromStart(2));
/// let refused = Overlay::over(map).lay(&mut editor, &document);
/// let Err(OverlayError::Pages { list, error }) = refused else {
///     return Err("there is a second page".into());
/// };
/// assert_eq!((list, error.item.as_str()), ("from", "2"));
/// assert!(!editor.is_dirty());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug)]
#[non_exhaustive]
pub enum OverlayError {
    /// A list of the [`PageMap`] says no pages its document has.
    Pages {
        /// Which list: `from`, `to` or `repeat`.
        list: &'static str,
        /// What is wrong with it.
        error: PageRangeError,
    },
    /// A setting is no number a page can be laid with, or outside what it may
    /// be: which one.
    ///
    /// Remedy: give the setting that is named a value that a page can be laid
    /// with.
    Setting(&'static str),
    /// The document claims to be PDF/A, and what was to be laid on it is not
    /// allowed in one: each reason.
    Refused(Vec<ArchivalRefusal>),
    /// The document as the editor has it could not be read, or something of either that a
    /// page is laid with has not arrived ([`OpenError::SourceUnavailable`]).
    Unreadable(OpenError),
    /// A page could not be drawn on, or one that was to be laid not be read.
    ///
    /// Remedy: look whether both documents read whole with `tpdf check`, and
    /// repair the one that does not.
    Page,
}

impl core::fmt::Display for OverlayError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            OverlayError::Pages { list, error } => {
                write!(f, "the list of pages `{list}` cannot be used: {error}")
            }
            OverlayError::Setting(which) => {
                write!(f, "a page cannot be laid with this {which}")
            }
            OverlayError::Refused(refusals) => {
                f.write_str("the document's archival profile refuses what was to be laid on it")?;
                for refusal in refusals {
                    write!(f, "; {refusal}")?;
                }
                Ok(())
            }
            OverlayError::Unreadable(error) => {
                write!(f, "the document cannot be read: {error}")
            }
            OverlayError::Page => f.write_str("a page cannot be laid on another"),
        }
    }
}

impl std::error::Error for OverlayError {}
