//! HTML in a box on pages that are there already.
//!
//! Feature documentation: `docs/features/creation.md`, *HTML in a box*.
//!
//! [`crate::FromHtml`] makes a document of markup. An address on a letter, a
//! note in a margin and a table in the space that a form leaves for one are
//! markup too, and the page they go on is there: [`HtmlBox`] says where on it
//! they are, [`HtmlBox::lay_out`] lays them out there by the same reader, the
//! same cascade, the same layout and the same painter, and [`LaidHtml::place`]
//! puts them on it.

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use tinker_pdf_cos::build::Target;
use tinker_pdf_cos::dest::{self, Action, DestKind};
use tinker_pdf_cos::pages::{self, Page};
use tinker_pdf_cos::{
    ArchivalPart, ArchivalProfile, ArchivalRefusal, CosDocument, Dict, DocumentBuilder,
    DocumentEditor, ObjRef, Object, OpenError, PageForm, StampPlacement, StreamData,
};

use crate::annotate;
use crate::annotations::{Annotation, Linked};
use crate::epub::places::Places;
use crate::epub::read::{NoResources, Resources, Unavailable};
use crate::epub::xhtml::{Dom, Node};
use crate::epub::{self, BookLayout, Composed, Loose, Sheet, DEFAULT_FONT_SIZE, MAX_PAGE_SIDE};
use crate::html::{refused, HtmlError, HtmlReport};
use crate::html_tree::HtmlTree;
use crate::pdfua::{self, UaPart};
use crate::placing::{about, turn};
use crate::stamps::{alike, as_shown, is_marked, part_pages, profile_of, turned, InPlace};
use crate::standalone::DataUrls;
use crate::typography::Typography;

/// The shortest side of a box, in points: what is laid out is at least as wide
/// and as high.
const LEAST_SIDE: f64 = 1.0;

/// How many scales there are from the least to a whole one: a number of them that
/// ten questions choose from.
const SCALES: u32 = 1024;

/// How much further than another something reaches that reaches as far, in points.
const NEAR: f64 = 1e-6;

/// A box on a page that HTML is laid out in, and how it is drawn there.
///
/// Everything is said of the page as it is shown, whatever its `/Rotate`, its crop
/// box and its `/UserUnit`: in points, from the corner at its lower left.
///
/// ```
/// use tinker_pdf::{Document, DocumentBuilder, HtmlBox, WriteOptions};
///
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// # let mut made = DocumentBuilder::new();
/// # made.add_page(400.0, 300.0, |_| {});
/// let document = Document::open(made.finish())?;
/// let mut editor = document.editor();
/// let mut note = HtmlBox::new([36.0, 36.0, 236.0, 96.0]);
/// // Smaller, down to half as large, where it would not fit.
/// note.least_scale = 0.5;
/// let laid = note.lay_out("<p>Paid on <b>9 March</b>.</p>", "body { margin: 0 }")?;
/// assert_eq!(laid.scale(), 1.0);
/// laid.place(&mut editor, &[0])?;
/// let saved = Document::open(editor.save(&WriteOptions::default()))?;
/// # assert!(saved.page(0).is_some_and(|page| page.text().plain_text().contains("9 March")));
/// # Ok(())
/// # }
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct HtmlBox {
    /// Its left, its bottom, its right and its top, as it is before it is turned.
    /// It is from one point to [`MAX_PAGE_SIDE`] of them wide, and as high.
    pub rect: [f64; 4],
    /// The size `1rem` and an unstyled paragraph resolve to, in points, where
    /// what is in it is as large as it is by itself.
    pub font_size: f64,
    /// How small what does not fit may be made for it to fit: half as large at
    /// 0.5, and at 1 no smaller, so that what does not fit is cut at its edges.
    ///
    /// Something that is made smaller is laid out in a box that is as much
    /// larger, so its lines are broken for that one: it is as large as it can be
    /// ([`LaidHtml::scale`]), and all of it is in the box where it has room for
    /// all of it at the least scale. What nothing brings into it, a word above its
    /// top edge, is left out of that.
    pub least_scale: f64,
    /// How far it is turned about its middle, with what is in it, in degrees
    /// against the clock ([`HtmlBox::turned`]).
    pub rotation: f64,
    /// Whether it is over what the pages draw, or under it, which hides it where a
    /// page paints a ground of its own, as a scanned one does.
    pub placement: StampPlacement,
    /// How much it hides of what is under it: all of it at 1, and nothing at 0. It
    /// is one thing to that, so what is drawn twice in it is no darker.
    pub opacity: f64,
    /// The layer (8.11) that it is in, its links with it: one that
    /// [`DocumentEditor::add_layer`] adds, or one the document has
    /// ([`crate::Document::layers`]). `None` for no layer.
    pub layer: Option<ObjRef>,
}

impl HtmlBox {
    /// A box over what the pages draw, upright and in no layer, that hides what it
    /// draws on, with a twelve-point base size, and with what does not fit cut at
    /// its edges.
    #[must_use]
    pub fn new(rect: [f64; 4]) -> HtmlBox {
        HtmlBox {
            rect,
            font_size: DEFAULT_FONT_SIZE,
            least_scale: 1.0,
            rotation: 0.0,
            placement: StampPlacement::Over,
            opacity: 1.0,
            layer: None,
        }
    }

    /// The same place on the page with what is in it turned by so many quarters
    /// against the clock: a box as wide as this one is high where that is an odd
    /// number of them, so that a line runs up the page, or down it.
    ///
    /// The word on the edge of a copy, whose line runs up the page:
    ///
    /// ```
    /// use tinker_pdf::HtmlBox;
    ///
    /// let edge = HtmlBox::new([12.0, 100.0, 36.0, 300.0]).turned(1);
    /// let laid = edge.lay_out("<p>Copy</p>", "* { margin: 0 }")?;
    /// // Where a line begins that is at the bottom of what was laid out, and where it ends.
    /// assert_eq!(laid.on_page((0.0, 0.0)), (36.0, 100.0));
    /// assert_eq!(laid.on_page((200.0, 0.0)), (36.0, 300.0));
    /// # Ok::<(), tinker_pdf::HtmlBoxError>(())
    /// ```
    #[must_use]
    pub fn turned(mut self, quarters: i32) -> HtmlBox {
        let quarters = quarters.rem_euclid(4);
        if quarters % 2 == 1 {
            let [middle, high] = self.middle();
            let (width, height) = self.size();
            self.rect = [
                middle - height / 2.0,
                high - width / 2.0,
                middle + height / 2.0,
                high + width / 2.0,
            ];
        }
        self.rotation += 90.0 * f64::from(quarters);
        self
    }

    /// Lays `markup` out in the box, with `stylesheet` as an author sheet ahead of
    /// every sheet the markup links: read and laid out as
    /// [`crate::FromHtml::from_html`] does it for a page of the box's size with no
    /// margin, but that what is longer than the box goes on past its edge.
    ///
    /// HTML's own `body { margin: 8px }` applies in it, so a sheet that has the
    /// text begin at the box's edge says `body { margin: 0 }`. A reference to
    /// anything but a `data:` URL is missing, and [`HtmlReport::warnings`] says so;
    /// [`HtmlBox::lay_out_with`] is where a caller says what one means.
    ///
    /// # Errors
    ///
    /// [`HtmlBoxError::Setting`] and [`HtmlBoxError::Html`].
    pub fn lay_out(
        &self,
        markup: impl AsRef<[u8]>,
        stylesheet: &str,
    ) -> Result<LaidHtml, HtmlBoxError> {
        self.lay_out_with(markup, stylesheet, &mut NoResources)
    }

    /// [`HtmlBox::lay_out`], with `resources` answering every reference the markup
    /// and its sheets make that is not a `data:` URL, as
    /// [`crate::FromHtml::from_html_with`] says. It is asked for each once.
    ///
    /// A seal that the host has, on each page of a letter:
    ///
    /// ```
    /// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/picture.png");
    /// # let seal = std::fs::read(file)?;
    /// use std::sync::Arc;
    /// use tinker_pdf::{
    ///     Document, DocumentBuilder, HostResources, HtmlBox, ResourceName, WriteOptions,
    /// };
    ///
    /// # let mut letter = DocumentBuilder::new();
    /// # letter.add_page(420.0, 595.0, |_| {});
    /// # letter.add_page(420.0, 595.0, |_| {});
    /// let letter = Document::open(letter.finish())?;
    /// let shelf = move |name: &ResourceName| (name.as_str() == "seal.png").then(|| seal.clone());
    /// let mut shelf = HostResources::new(Arc::new(shelf));
    /// let place = HtmlBox::new([340.0, 20.0, 400.0, 60.0]);
    /// let laid = place.lay_out_with(
    ///     r#"<img src="seal.png" width="80">"#,
    ///     "* { margin: 0 }",
    ///     &mut shelf,
    /// )?;
    /// let mut editor = letter.editor();
    /// laid.place(&mut editor, &[0, 1])?;
    /// let saved = Document::open(editor.save(&WriteOptions::default()))?;
    /// let pictures: Vec<usize> = saved.pages().iter().map(|page| page.images().len()).collect();
    /// assert_eq!(pictures, [1, 1]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// Those of [`HtmlBox::lay_out`].
    pub fn lay_out_with<R: Resources>(
        &self,
        markup: impl AsRef<[u8]>,
        stylesheet: &str,
        resources: &mut R,
    ) -> Result<LaidHtml, HtmlBoxError> {
        let limits = epub::Limits::DEFAULT;
        let dom = epub::xhtml::read_markup_or_html(markup.as_ref(), &limits.xml);
        self.laid(dom, stylesheet, resources)
    }

    /// [`HtmlBox::lay_out`] of a tree that markup was read into, or that was made with
    /// none, as it is now.
    ///
    /// A label whose text is put into the markup before it is laid out:
    ///
    /// ```
    /// use tinker_pdf::{HtmlBox, HtmlTree};
    ///
    /// let mut label = HtmlTree::read("<p>To <b id=name></b></p>");
    /// let name = label.by_id("name").ok_or("a place for the name")?;
    /// label.set_text(name, "Marsh & Co")?;
    /// let laid = HtmlBox::new([0.0, 0.0, 200.0, 30.0]).lay_out_tree(&label, "* { margin: 0 }")?;
    /// let placed = laid.placed();
    /// let name = placed.iter().find(|one| one.name == "b").ok_or("the name")?;
    /// assert!(name.rects[0][2] < 200.0 && laid.overflow() == [0.0; 4]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// Those of [`HtmlBox::lay_out`].
    pub fn lay_out_tree(
        &self,
        tree: &HtmlTree,
        stylesheet: &str,
    ) -> Result<LaidHtml, HtmlBoxError> {
        self.lay_out_tree_with(tree, stylesheet, &mut NoResources)
    }

    /// [`HtmlBox::lay_out_tree`], with `resources` answering every reference the tree
    /// and its sheets make, as [`HtmlBox::lay_out_with`] says.
    ///
    /// A label that is given a picture of the host's before it is laid out:
    ///
    /// ```
    /// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/picture.png");
    /// # let seal = std::fs::read(file)?;
    /// use std::sync::Arc;
    /// use tinker_pdf::{HostResources, HtmlBox, HtmlTree, ResourceName};
    ///
    /// let mut label = HtmlTree::read("<p>Marsh & Co</p>");
    /// let picture = label.create_element("img")?;
    /// label.set_attribute(picture, "src", "seal.png")?;
    /// label.append(label.body().ok_or("a body")?, picture)?;
    ///
    /// let shelf = move |name: &ResourceName| (name.as_str() == "seal.png").then(|| seal.clone());
    /// let mut shelf = HostResources::new(Arc::new(shelf));
    /// let place = HtmlBox::new([0.0, 0.0, 200.0, 60.0]);
    /// let laid = place.lay_out_tree_with(&label, "* { margin: 0 }", &mut shelf)?;
    /// assert!(laid.placed().iter().any(|one| one.name == "img"));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// Those of [`HtmlBox::lay_out`].
    pub fn lay_out_tree_with<R: Resources>(
        &self,
        tree: &HtmlTree,
        stylesheet: &str,
        resources: &mut R,
    ) -> Result<LaidHtml, HtmlBoxError> {
        self.laid(tree.dom(), stylesheet, resources)
    }

    /// A content document laid out in the box.
    pub(crate) fn laid<R: Resources>(
        &self,
        dom: Dom,
        stylesheet: &str,
        resources: &mut R,
    ) -> Result<LaidHtml, HtmlBoxError> {
        self.check()?;
        let limits = epub::Limits::DEFAULT;
        let mut reading = Reading {
            dom,
            stylesheet,
            how: self,
            resources: DataUrls(Once::new(resources)),
            limits,
        };
        let (scale, mut composed) = reading.fitted().map_err(HtmlBoxError::Html)?;
        let (overflow, places) = (composed.overflow(), composed.places());
        let opened = |builder: DocumentBuilder| {
            let made = CosDocument::open(builder.finish()).map_err(HtmlBoxError::Unreadable)?;
            Ok(Arc::new(made))
        };
        let mut builder = epub::builder_for([&reading.dom]);
        let laid = composed.write(&mut reading.resources, &mut builder, &limits);
        let made = opened(builder)?;
        let on_paper = if composed.is_tinted() {
            let mut builder = epub::builder_for([&reading.dom]);
            composed.write_on_paper(&mut reading.resources, &mut builder, &limits);
            Some(opened(builder)?)
        } else {
            None
        };
        let sheet = reading.sheet(scale);
        let report = HtmlReport::of(laid.pages.len(), laid.warnings, laid.cost, &sheet);
        Ok(LaidHtml {
            how: self.clone(),
            scale,
            overflow: overflow.map(|side| side * scale),
            report,
            made,
            on_paper,
            elements: Arc::new((reading.dom, places)),
        })
    }

    /// Whether every setting is a number a box can be laid out and drawn with.
    fn check(&self) -> Result<(), HtmlBoxError> {
        let (width, height) = self.size();
        let long = LEAST_SIDE..=MAX_PAGE_SIDE;
        let settings = [
            (
                "rect",
                self.rect.iter().all(|side| side.is_finite())
                    && long.contains(&width)
                    && long.contains(&height),
            ),
            (
                "font size",
                self.font_size > 0.0 && self.font_size <= MAX_PAGE_SIDE,
            ),
            (
                "least scale",
                self.least_scale > 0.0 && self.least_scale <= 1.0,
            ),
            ("rotation", self.rotation.is_finite()),
            ("opacity", (0.0..=1.0).contains(&self.opacity)),
        ];
        match settings.into_iter().find(|(_, usable)| !usable) {
            Some((which, _)) => Err(HtmlBoxError::Setting(which)),
            None => Ok(()),
        }
    }

    /// How wide and how high it is.
    fn size(&self) -> (f64, f64) {
        let [left, bottom, right, top] = self.rect;
        (right - left, top - bottom)
    }

    /// The middle of it, about which it is turned.
    fn middle(&self) -> [f64; 2] {
        let [left, bottom, right, top] = self.rect;
        [(left + right) / 2.0, (bottom + top) / 2.0]
    }
}

/// Markup being laid out in a box.
struct Reading<'a, R> {
    dom: Dom,
    stylesheet: &'a str,
    how: &'a HtmlBox,
    resources: DataUrls<Once<R>>,
    limits: epub::Limits,
}

impl<'a, R: Resources> Reading<'a, R> {
    /// What it is laid out on so many times as large as by itself: a page that is as
    /// many times smaller than the box.
    fn sheet(&self, scale: f64) -> Sheet<'a> {
        let (width, height) = self.how.size();
        Sheet {
            author: self.stylesheet,
            layout: BookLayout {
                page: (width / scale, height / scale),
                font_size: self.how.font_size,
            },
            typography: Typography::default(),
            margin: 0.0,
            paginated: false,
        }
    }

    /// It laid out so many times as large as by itself.
    fn at(&mut self, scale: f64) -> Result<Composed, HtmlError> {
        let sheet = self.sheet(scale);
        let markup = Loose::Markup(self.dom.clone());
        let composed = epub::compose(&mut self.resources, "", markup, &sheet, &self.limits);
        refused(composed.defect())?;
        Ok(composed)
    }

    /// It laid out as large as it fits, and no smaller than it may be made: what
    /// the least scale leaves outside is outside at any.
    fn fitted(&mut self) -> Result<(f64, Composed), HtmlError> {
        let least = self.how.least_scale;
        let whole = self.at(1.0)?;
        let past = whole.overflow();
        if least >= 1.0 || past == [0.0; 4] {
            return Ok((1.0, whole));
        }
        let mut found = (least, self.at(least)?);
        let left = found.1.overflow();
        let fits = |past: [f64; 4]| {
            let sides = past.iter().zip(left);
            sides.into_iter().all(|(past, left)| *past <= left + NEAR)
        };
        if fits(past) {
            return Ok((1.0, whole));
        }
        // The first of these fits, and the second does not.
        let (mut low, mut high) = (0, SCALES);
        while high - low > 1 {
            let part = low + (high - low) / 2;
            let scale = least + (1.0 - least) * f64::from(part) / f64::from(SCALES);
            let laid = self.at(scale)?;
            if fits(laid.overflow()) {
                found = (scale, laid);
                low = part;
            } else {
                high = part;
            }
        }
        Ok(found)
    }
}

/// The corners of a rectangle that may be turned, from the lower left one against the
/// clock.
type Corners = [(f64, f64); 4];

/// What came of a reference: the media type and the bytes, or why there are none.
type Answer = Result<(String, Vec<u8>), Unavailable>;

/// A provider that is asked for each thing once, however many times the markup is
/// laid out to find the scale it fits at.
struct Once<R> {
    resources: R,
    /// What came of each reference, by the document that made it.
    answers: BTreeMap<(String, String), Answer>,
    /// Whether it was told what the markup's references resolve against.
    based: bool,
}

impl<R> Once<R> {
    fn new(resources: R) -> Once<R> {
        Once {
            resources,
            answers: BTreeMap::new(),
            based: false,
        }
    }
}

impl<R: Resources> Resources for Once<R> {
    fn fetch(
        &mut self,
        referring: &str,
        reference: &str,
        limits: &epub::Limits,
    ) -> Result<(String, Vec<u8>), Unavailable> {
        let asked = (referring.to_owned(), reference.to_owned());
        let answer = self.answers.entry(asked);
        let answer = answer.or_insert_with(|| self.resources.fetch(referring, reference, limits));
        answer.clone()
    }

    fn rebase(&mut self, href: Option<&str>, limits: &epub::Limits) {
        if !std::mem::replace(&mut self.based, true) {
            self.resources.rebase(href, limits);
        }
    }
}

/// HTML laid out in a box ([`HtmlBox::lay_out`]), to be put on pages.
///
/// A note with more in it than its box has room for, and the same made as much
/// smaller as it takes:
///
/// ```
/// use tinker_pdf::{Document, DocumentBuilder, HtmlBox, WriteOptions};
///
/// # let mut letter = DocumentBuilder::new();
/// # letter.add_page(420.0, 595.0, |_| {});
/// let note = "<p>Paid on 9 March, by hand, in the presence of J. Marsh.</p>";
/// let mut place = HtmlBox::new([36.0, 36.0, 156.0, 60.0]);
/// let laid = place.lay_out(note, "* { margin: 0 }")?;
/// let [_, below, _, _] = laid.overflow();
/// assert!(laid.scale() == 1.0 && below > 0.0);
///
/// place.least_scale = 0.5;
/// let laid = place.lay_out(note, "* { margin: 0 }")?;
/// assert!(laid.scale() < 1.0 && laid.overflow() == [0.0; 4]);
/// assert!(laid.placed().iter().all(|one| one.rects[0][1] >= 0.0));
/// assert!(laid.report().warnings().is_empty());
/// let mut editor = Document::open(letter.finish())?.editor();
/// laid.place(&mut editor, &[0])?;
/// let saved = Document::open(editor.save(&WriteOptions::default()))?;
/// assert!(saved.page(0).ok_or("a page")?.text().plain_text().contains("9 March"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone)]
pub struct LaidHtml {
    how: HtmlBox,
    scale: f64,
    overflow: [f64; 4],
    report: HtmlReport,
    /// A document of one page: the box as it is before it is scaled and turned.
    made: Arc<CosDocument>,
    /// Another, where it is seen through by the colours alone that it is drawn
    /// in: as it is on a page that nothing may be seen through on.
    on_paper: Option<Arc<CosDocument>>,
    /// The markup, and where on that page each element of it is.
    elements: Arc<(Dom, Places)>,
}

impl core::fmt::Debug for LaidHtml {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("LaidHtml")
            .field("how", &self.how)
            .field("scale", &self.scale)
            .field("overflow", &self.overflow)
            .field("report", &self.report)
            .finish_non_exhaustive()
    }
}

impl LaidHtml {
    /// How large it is of what it is by itself: 1, or as much less as had it fit
    /// ([`HtmlBox::least_scale`]).
    #[must_use]
    pub fn scale(&self) -> f64 {
        self.scale
    }

    /// How far what is in the box reaches past its left, its bottom, its right and its
    /// top edge, in points on the page: `[0.0; 4]` where all of it is in the box, and
    /// otherwise how much is cut at each.
    ///
    /// Every box, line and picture counts, as far as nothing in the box itself cuts it
    /// (`css-overflow-3` §2.2). A margin does not, or a shadow or an outline; nor does
    /// the root element, which is as long as all that is in it, unless it has a border.
    #[must_use]
    pub fn overflow(&self) -> [f64; 4] {
        self.overflow
    }

    /// Calls `each` with each element of the markup that is somewhere in the box, or
    /// past an edge of it, in the order of the markup.
    ///
    /// ```
    /// use tinker_pdf::HtmlBox;
    ///
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let note = HtmlBox::new([36.0, 36.0, 236.0, 96.0]);
    /// let laid = note.lay_out(
    ///     r#"<p>To be paid</p><div id="total" style="height: 20px">120</div>"#,
    ///     "* { margin: 0 }",
    /// )?;
    /// let mut total = None;
    /// laid.elements(|element| {
    ///     if element.id() == Some("total") {
    ///         total = element.rects().first().copied();
    ///     }
    /// });
    /// let [left, bottom, right, top] = total.ok_or("it is in the box")?;
    /// // The whole width of the box, and the twenty CSS pixels its style says.
    /// assert_eq!((left, right), (0.0, 200.0));
    /// assert!((top - bottom - 15.0).abs() < 1e-9);
    /// // Its rectangles are in the box, which is on the page where it was put.
    /// assert_eq!(laid.on_page((0.0, 0.0)), (36.0, 36.0));
    /// # Ok(())
    /// # }
    /// ```
    pub fn elements(&self, mut each: impl FnMut(LaidElement<'_>)) {
        let (dom, places) = &*self.elements;
        places.each(|node, rects| {
            let rects: Vec<[f64; 4]> = rects
                .iter()
                .map(|rect| rect.map(|side| side * self.scale))
                .collect();
            if let Some(node) = dom.nodes.get(node) {
                each(LaidElement {
                    node,
                    rects: &rects,
                });
            }
        });
    }

    /// What [`LaidHtml::elements`] calls its function with, one after the other, for a caller
    /// that keeps them.
    #[must_use]
    pub fn placed(&self) -> Vec<PlacedElement> {
        let mut all = Vec::new();
        self.elements(|element| {
            let attributes = element.node.attributes.iter();
            all.push(PlacedElement {
                name: element.name().to_owned(),
                id: element.id().map(str::to_owned),
                attributes: attributes.cloned().collect(),
                rects: element.rects().to_vec(),
            });
        });
        all
    }

    /// Where a point of the box is on a page that it is put on, as that page is shown:
    /// one in points from the lower left corner that the box has before it is turned,
    /// which is what [`LaidElement::rects`] has.
    #[must_use]
    pub fn on_page(&self, point: (f64, f64)) -> (f64, f64) {
        let (width, height) = self.how.size();
        let turn = turn(self.how.rotation);
        through(about(self.how.middle(), 1.0, turn, [width, height]), point)
    }

    /// What laying it out tolerated, and what it cost. Its page is the box as it was
    /// laid out: larger than on the page by as much as it is made smaller there.
    #[must_use]
    pub fn report(&self) -> &HtmlReport {
        &self.report
    }

    /// Puts it on the pages of `editor`'s document at the places `on`, counted from
    /// zero: on one that is named twice, twice.
    ///
    /// It is a form XObject (8.10) that is written once, with its fonts and its
    /// pictures, on however many pages it is put, and cut at the box's edges. A link
    /// in it is live on each: one to an address goes there, and one to a place in
    /// the markup to the page it is on. In a document that marks its content
    /// (14.7.1) the box is an artifact, since nothing in the document's structure
    /// says what it is.
    ///
    /// Nothing on a page of a document that claims PDF/A-1 may be seen through (ISO
    /// 19005-1 6.4). A colour in the box that is seen through is one that white paper
    /// shows there; a shadow that is, or an element or a box of less than whole
    /// opacity, is refused.
    ///
    /// # Errors
    ///
    /// [`HtmlBoxError`], and then nothing was changed.
    pub fn place(&self, editor: &mut DocumentEditor, on: &[u32]) -> Result<(), HtmlBoxError> {
        let _entry = editor.enter("html_box::LaidHtml::place");
        let view = editor.view().map_err(HtmlBoxError::Unreadable)?;
        let placed = on.iter().map(|index| {
            let page = pages::at(&view, *index).ok_or(HtmlBoxError::Page)?;
            Ok((*index, page))
        });
        let placed = placed.collect::<Result<Vec<(u32, Page)>, HtmlBoxError>>()?;
        let profile = profile_of(&view);
        let is_opaque = profile.as_ref().is_some_and(admits_no_transparency);
        let on_paper = self.on_paper.as_ref().filter(|_| is_opaque);
        let made = on_paper.unwrap_or(&self.made);
        let box_page = pages::at(made, 0).ok_or(HtmlBoxError::Page)?;
        let links = links(made, &box_page);
        self.allowed(&view, profile.as_ref(), made, links.is_empty())?;
        if self.how.layer.is_some_and(|layer| !editor.is_layer(layer)) {
            return Err(HtmlBoxError::Setting("layer"));
        }
        if placed.is_empty() {
            return Ok(());
        }

        let (width, height) = box_page.size();
        let turn = turn(self.how.rotation);
        let matrix = about(self.how.middle(), self.scale, turn, [width, height]);
        let marked = is_marked(&*view).then(Dict::new);
        editor.transaction(|editor| {
            let mut places: Vec<u32> = placed.iter().map(|(place, _)| *place).collect();
            crate::sort::ascending(&mut places);
            places.dedup();
            part_pages(editor, &places);
            let shown = self.shown(editor, made, &box_page);
            let shown = shown.ok_or(HtmlBoxError::Page)?;
            let mut forms: HashMap<[u64; 6], ObjRef> = HashMap::new();
            for (place, page) in &placed {
                let form = match forms.entry(alike(page)) {
                    Entry::Occupied(form) => *form.get(),
                    Entry::Vacant(free) => {
                        let place = self.in_place(shown, page, matrix, [width, height]);
                        *free.insert(place.ok_or(HtmlBoxError::Page)?.form(editor, page))
                    }
                };
                let marked = marked.as_ref().map(|list| (&b"Artifact"[..], list));
                let drawn = editor.stamp_marked(*place, form, self.how.placement, marked);
                drawn.ok_or(HtmlBoxError::Page)?;
                for (corners, address) in &links {
                    let link = self.link(page, corners.map(|corner| through(matrix, corner)));
                    let target = match address {
                        Some(address) => Target::Uri(address.clone()),
                        None => Target::Page {
                            index: *place,
                            view: DestKind::Fit,
                        },
                    };
                    annotate::add_link(editor, *place, &link, &target)
                        .map_err(|_| HtmlBoxError::Page)?;
                }
            }
            Ok(())
        })
    }

    /// The form in `editor` of `page`, the one of `made` that it was laid out on.
    ///
    /// It has the content of that page with its artifacts marked. What is drawn of
    /// another document's page leaves those marks behind, since it may be drawn as an
    /// element's content ([`DocumentEditor::import_pages_as_forms`]); a box is drawn as an
    /// artifact, or on a page that marks nothing, and nothing in it is marked as an
    /// element's. Without them the markers of its lists would be read, and each text that
    /// has a shadow once more.
    fn shown(
        &self,
        editor: &mut DocumentEditor,
        made: &Arc<CosDocument>,
        page: &Page,
    ) -> Option<ObjRef> {
        let form = self.form(editor);
        let forms = editor.import_pages_as_forms(made, &[form])?;
        let form = *forms.first()?;
        let Some(Object::Dict(dict)) = editor.get(form) else {
            return None;
        };
        let data = pages::content_bytes(made, page);
        editor.put_stream_stated(form, StreamData { dict, data });
        Some(form)
    }

    /// `shown`, the form of it that is `size` wide and high, where `matrix` takes it
    /// on `page` as it is shown. `None` where no number says that in the page's
    /// units.
    fn in_place(
        &self,
        shown: ObjRef,
        page: &Page,
        matrix: [f64; 6],
        [width, height]: [f64; 2],
    ) -> Option<InPlace> {
        // In points, of which a unit of the page's own space is `/UserUnit`.
        let matrix = matrix.map(|number| number / page.user_unit);
        // What is laid is cut at its own edges, and this leaves it alone.
        let [left, bottom, right, top] = turned([0.0, 0.0, width, height], matrix);
        let bounds = [left.floor(), bottom.floor(), right.ceil(), top.ceil()];
        let mut numbers = matrix.iter().chain(&bounds);
        numbers.all(|number| number.is_finite()).then(|| InPlace {
            shown,
            matrix,
            bounds,
            opacity: self.how.opacity,
            group: self.how.layer,
            entries: Dict::new(),
        })
    }

    /// What it is made of the page it was laid out on: a group of its own (11.4)
    /// where it is seen through, which is what makes one thing of it.
    fn form(&self, editor: &DocumentEditor) -> PageForm {
        let mut entries = Dict::new();
        if self.how.opacity < 1.0 {
            let mut group = Dict::new();
            let transparency = Object::Name(editor.intern(b"Transparency"));
            group.insert(editor.intern(b"S"), transparency);
            group.insert(editor.intern(b"I"), Object::Bool(true));
            entries.insert(editor.intern(b"Group"), Object::Dict(group));
        }
        PageForm {
            page: 0,
            matrix: None,
            entries,
        }
    }

    /// Whether what `document` claims of itself, `profile` among it, allows it to be
    /// put on its pages as it is in `made`.
    fn allowed(
        &self,
        document: &Arc<CosDocument>,
        profile: Option<&ArchivalProfile>,
        made: &CosDocument,
        unlinked: bool,
    ) -> Result<(), HtmlBoxError> {
        if let Some(profile) = profile {
            let mut refusals = Vec::new();
            if self.how.opacity < 1.0 && admits_no_transparency(profile) {
                refusals.push(ArchivalRefusal::Transparency { feature: "ca" });
            }
            if self.how.layer.is_some() && profile.part == ArchivalPart::One {
                refusals.push(ArchivalRefusal::OptionalContent);
            }
            for refusal in profile.refusals_of_page(made, 0) {
                if !refusals.contains(&refusal) {
                    refusals.push(refusal);
                }
            }
            if !refusals.is_empty() {
                return Err(HtmlBoxError::Refused(refusals));
            }
        }
        // ISO 14289-1 wants a link in the document's structure, where what is no
        // part of its content has no place.
        if !unlinked && pdfua::claimed_part(document) == Some(UaPart::One) {
            return Err(HtmlBoxError::Claim {
                standard: "ISO 14289-1",
                clause: "7.18.5",
            });
        }
        Ok(())
    }

    /// A link over `corners`, which are on `page` as it is shown.
    fn link(&self, page: &Page, corners: Corners) -> Annotation {
        let own = as_shown(page);
        let millionth = |number: f64| (number * 1e6).round() / 1e6 + 0.0;
        let corners = corners.map(|corner| {
            let (x, y) = through(own, corner);
            (millionth(x), millionth(y))
        });
        let [first, others @ ..] = corners;
        let mut rect = (first.0, first.1, first.0, first.1);
        for (x, y) in others {
            rect = (rect.0.min(x), rect.1.min(y), rect.2.max(x), rect.3.max(y));
        }
        let mut link = Annotation::link(rect);
        // Its rectangle says where one that is square with the page is.
        let (cos, sin) = turn(self.how.rotation);
        if cos != 0.0 && sin != 0.0 {
            if let Some(quads) = link.quads_mut() {
                let [(a, b), (c, d), (e, f), (g, h)] = corners;
                quads.push([a, b, c, d, e, f, g, h]);
            }
        }
        link.optional_content = self.how.layer.map(Linked::Object);
        link
    }
}

/// An element of markup laid out in a box, and where it is ([`LaidHtml::elements`]).
///
/// Where the links of a note are, and what they lead to:
///
/// ```
/// use tinker_pdf::HtmlBox;
///
/// let note = r#"<p>By <a id="terms" href="https://example.org/terms">our terms</a>.</p>"#;
/// let laid = HtmlBox::new([0.0, 0.0, 200.0, 30.0]).lay_out(note, "* { margin: 0 }")?;
/// let mut links = Vec::new();
/// laid.elements(|element| {
///     if let ("a", Some(address)) = (element.name(), element.attribute("href")) {
///         links.push((
///             element.id().map(str::to_owned),
///             address.to_owned(),
///             element.rects().len(),
///         ));
///     }
/// });
/// // It is on one line.
/// let terms = (Some("terms".to_owned()), "https://example.org/terms".to_owned(), 1);
/// assert_eq!(links, [terms]);
/// # Ok::<(), tinker_pdf::HtmlBoxError>(())
/// ```
#[derive(Clone, Copy, Debug)]
pub struct LaidElement<'a> {
    node: &'a Node,
    rects: &'a [[f64; 4]],
}

/// A [`LaidElement`] by itself ([`LaidHtml::placed`]).
///
/// A form that is drawn as HTML, and a box of the page for each place that is
/// to be filled in:
///
/// ```
/// use tinker_pdf::{HtmlBox, PlacedElement};
///
/// let form = r#"<p>Name <span class="field" id="name">………………</span></p>
/// <p>Town <span class="field" id="town">………………</span></p>"#;
/// let laid = HtmlBox::new([36.0, 400.0, 236.0, 500.0]).lay_out(form, "* { margin: 0 }")?;
/// let is_field = |one: &PlacedElement| {
///     one.attributes.iter().any(|(name, value)| name == "class" && value == "field")
/// };
/// let fields: Vec<PlacedElement> = laid.placed().into_iter().filter(is_field).collect();
/// assert_eq!(
///     fields.iter().filter_map(|one| one.id.as_deref()).collect::<Vec<_>>(),
///     ["name", "town"]
/// );
/// // The first is above the second.
/// let [upper, lower] = [0, 1].map(|at| laid.on_page((0.0, fields[at].rects[0][1])).1);
/// assert!(upper > lower && lower > 400.0);
/// # Ok::<(), tinker_pdf::HtmlBoxError>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlacedElement {
    /// [`LaidElement::name`].
    pub name: String,
    /// [`LaidElement::id`].
    pub id: Option<String>,
    /// What [`LaidElement::attribute`] answers with by its name: each with what it says, in
    /// the order of the markup.
    pub attributes: Vec<(String, String)>,
    /// [`LaidElement::rects`].
    pub rects: Vec<[f64; 4]>,
}

impl<'a> LaidElement<'a> {
    /// Its name, without a prefix: `p`, and in lower case where the markup is HTML.
    #[must_use]
    pub fn name(&self) -> &'a str {
        &self.node.name
    }

    /// Its `id`.
    #[must_use]
    pub fn id(&self) -> Option<&'a str> {
        self.node.id.as_deref()
    }

    /// The attribute of this name, as the markup spells it.
    #[must_use]
    pub fn attribute(&self, name: &str) -> Option<&'a str> {
        self.node.attr(name)
    }

    /// Where it is: the left, the bottom, the right and the top of each rectangle, in
    /// points on the page from the lower left corner of the box, as the box is before
    /// it is turned ([`LaidHtml::on_page`]).
    ///
    /// One that is a box, a paragraph or a cell or a picture, is at its border box: one
    /// rectangle, or one for each column that it is cut into. One that is in a line and
    /// is no box itself, a `<b>` or an `<a>`, has one for each line that it is on, as
    /// high as a link over it there would be. Each is what the `overflow` of what the
    /// element is in leaves of it, where its transforms take it. The box's own edges cut
    /// none of them ([`LaidHtml::overflow`]).
    #[must_use]
    pub fn rects(&self) -> &'a [[f64; 4]] {
        self.rects
    }
}

/// Whether nothing on the pages of a document that claims `profile` may be seen
/// through: part 1 has no transparency (ISO 19005-1 6.4), and in one of a later part
/// that has no output intent nothing says what colours a page is blended in (ISO
/// 19005-2 6.2.10).
fn admits_no_transparency(profile: &ArchivalProfile) -> bool {
    profile.part == ArchivalPart::One || profile.destination_profile.is_empty()
}

/// The links in the box, which is page `page` of `made`: what each is over, and the
/// address it goes to, or none for a place in the box.
fn links(made: &CosDocument, page: &Page) -> Vec<(Corners, Option<String>)> {
    let edges = page.crop_box;
    let links = dest::links(made, page.reference).into_iter();
    let links = links.filter_map(|link| {
        let address = match link.target? {
            Action::Uri(address) => Some(String::from_utf8(address).ok()?),
            Action::GoTo(_) => None,
            _ => return None,
        };
        let (left, right) = (link.rect.x0.max(edges.x0), link.rect.x1.min(edges.x1));
        let (bottom, top) = (link.rect.y0.max(edges.y0), link.rect.y1.min(edges.y1));
        let corners = [(left, bottom), (right, bottom), (right, top), (left, top)];
        (left < right && bottom < top).then_some((corners, address))
    });
    links.collect()
}

/// A point through a matrix.
fn through([a, b, c, d, e, f]: [f64; 6], (x, y): (f64, f64)) -> (f64, f64) {
    (a * x + c * y + e, b * x + d * y + f)
}

/// Why HTML was not laid out in a box, or not put on a document's pages, and
/// nothing of the document was changed.
///
/// A setting that is no share of a size, and a page that the letter does not
/// have:
///
/// ```
/// use tinker_pdf::{Document, DocumentBuilder, HtmlBox, HtmlBoxError};
///
/// let mut place = HtmlBox::new([36.0, 36.0, 156.0, 60.0]);
/// place.least_scale = 0.0;
/// let refused = place.lay_out("<p>Paid</p>", "").err();
/// assert!(matches!(refused, Some(HtmlBoxError::Setting("least scale"))));
///
/// # let mut letter = DocumentBuilder::new();
/// # letter.add_page(420.0, 595.0, |_| {});
/// place.least_scale = 1.0;
/// let mut editor = Document::open(letter.finish())?.editor();
/// let refused = place.lay_out("<p>Paid</p>", "")?.place(&mut editor, &[4]).err();
/// assert!(matches!(refused, Some(HtmlBoxError::Page)));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug)]
#[non_exhaustive]
pub enum HtmlBoxError {
    /// A setting is no number a box can be laid out or drawn with, is outside what it
    /// may be, or, for `layer`, is no layer of the document's: which one.
    ///
    /// Remedy: give the setting that is named a value that it can have.
    Setting(&'static str),
    /// The markup or its stylesheet was refused.
    Html(HtmlError),
    /// The document claims to be PDF/A, and what was to be put on its pages is not
    /// allowed in one: each reason.
    Refused(Vec<ArchivalRefusal>),
    /// The document claims to keep to a standard that does not allow this on its
    /// pages: a link that the document's structure says nothing of.
    ///
    /// Remedy: leave out what the standard does not allow on a page, or tag it.
    Claim {
        /// The standard, `ISO 14289-1`.
        standard: &'static str,
        /// The clause of it that says so, `7.18.5`.
        clause: &'static str,
    },
    /// The document as the editor has it could not be read.
    Unreadable(OpenError),
    /// A page is not there, or could not be drawn on.
    ///
    /// Remedy: name a page that the document has. Pages count from 0.
    Page,
}

impl core::fmt::Display for HtmlBoxError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            HtmlBoxError::Setting(which) => {
                write!(f, "HTML cannot be put in a box with this {which}")
            }
            HtmlBoxError::Html(error) => write!(f, "{error}"),
            HtmlBoxError::Refused(refusals) => {
                f.write_str("the document's archival profile refuses what is in the box")?;
                for refusal in refusals {
                    write!(f, "; {refusal}")?;
                }
                Ok(())
            }
            HtmlBoxError::Claim { standard, clause } => write!(
                f,
                "the document claims to keep to {standard}, whose {clause} does not allow what is \
                 in the box"
            ),
            HtmlBoxError::Unreadable(error) => {
                write!(f, "the document cannot be read: {error}")
            }
            HtmlBoxError::Page => f.write_str("a page cannot be drawn on"),
        }
    }
}

impl std::error::Error for HtmlBoxError {}
