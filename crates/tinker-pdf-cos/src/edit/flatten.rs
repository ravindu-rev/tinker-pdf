//! Flattening annotations into the content of their pages (12.5.5).
//!
//! What an annotation looks like becomes content that is seen where and when the annotation
//! was, so a page draws the same for whoever looks at it, and what is on the page of the
//! annotation beside that goes: its place in the page's `/Annots`, its window, what answers
//! it that nobody sees, its field in the document's form.

use std::collections::HashSet;

use super::fields::Fields;
use super::layers::OwnLayer;
use super::painting::{paints, Mark, Painting, FORMS};
use super::stamp::Bracket;
use super::structure::{Elements, Gone, Now};
use super::threads::{threads, Id, Kind, Ties};
use super::{DocumentEditor, StampPlacement};
use crate::appearance::{box_and_matrix, covering, is_blank, normal_form, subtype_of, then};
use crate::object::{Dict, ObjRef, Object};
use crate::on_page::{self, Appearance, Seen};
use crate::pages::{normalize_rotation, Rect};
use crate::replies::{Listed, Replies};
use crate::resolve::Resolve;
use crate::text_string::decode_text_string;
use crate::write::write_name;

/// The uses of a page whose annotations a flattening is for, by what their `/F` says of
/// them (12.5.3 Table 165).
///
/// What a print of the pages has becomes part of them, and what a screen alone shows stays:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     annot, CosDocument, DocumentBuilder, DocumentEditor, FlattenPolicy, FlattenUsage, Object,
/// #     Rect,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # let red = annot::Color { r: 0.8, g: 0.0, b: 0.0 };
/// # for x0 in [20.0, 100.0] {
/// #     let rect = Rect { x0, y0: 30.0, x1: x0 + 40.0, y1: 70.0 };
/// #     let square = annot::square(editor.document(), rect, red, 2.0);
/// #     editor.add_annotation(0, square).ok_or("no page")?;
/// # }
/// // Two squares, the second of which is not printed: its flags are none.
/// editor.set_entry("/Root/Pages/Kids/0/Annots/1/F", Object::Int(0))?;
/// let printed = FlattenPolicy { usage: FlattenUsage::Print, ..FlattenPolicy::default() };
/// let done = editor.flatten(&[0], printed).ok_or("no page")?;
/// assert_eq!(done.painted, 1);
/// assert!(editor.annotation_object(0, 0).is_some(), "the other is there");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FlattenUsage {
    /// Whatever is seen on a screen or in a print.
    #[default]
    All,
    /// What a print of the page has.
    Print,
    /// What a screen shows.
    Screen,
}

/// Which annotations [`DocumentEditor::flatten`] is for. The default is all of them.
///
/// The widgets of signature fields stay whatever it says, and so do links, which are there
/// to be followed.
///
/// A form that has been filled in is made one that cannot be, and the comments on it stay
/// comments:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     annot, CosDocument, DocumentBuilder, DocumentEditor, FlattenPolicy, NewField,
/// #     NewFieldKind, Rect,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # let rect = Rect { x0: 10.0, y0: 70.0, x1: 30.0, y1: 90.0 };
/// # let note = annot::text_note(editor.document(), rect, "Is this right?", false);
/// # editor.add_annotation(0, note).ok_or("no page")?;
/// # let rect = Rect { x0: 20.0, y0: 20.0, x1: 180.0, y1: 40.0 };
/// # let name = NewFieldKind::Text { page: 0, rect, value: None, max_len: None };
/// # editor.add_field(&NewField::new("name", name))?;
/// editor.fill_field("name", "A. Clerk")?;
/// let fields_alone = FlattenPolicy { others: false, ..FlattenPolicy::default() };
/// let done = editor.flatten(&[0], fields_alone).ok_or("no page")?;
/// assert_eq!(done.painted, 1);
/// assert!(editor.fields().is_empty());
/// assert!(editor.annotation_object(0, 0).is_some());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FlattenPolicy {
    /// Those that are seen in these uses of a page.
    pub usage: FlattenUsage,
    /// The widgets of form fields, which leave the form with them.
    pub widgets: bool,
    /// Those that are no widgets.
    pub others: bool,
    /// One that is drawn over another that stays too, which is then drawn over it. It stays
    /// otherwise, for the page not to change.
    pub covering: bool,
}

impl Default for FlattenPolicy {
    fn default() -> FlattenPolicy {
        FlattenPolicy {
            usage: FlattenUsage::All,
            widgets: true,
            others: true,
            covering: false,
        }
    }
}

/// What [`DocumentEditor::flatten`] did with the annotations it was for.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     annot, CosDocument, DocumentBuilder, DocumentEditor, FlattenPolicy, Rect,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # let rect = Rect { x0: 20.0, y0: 30.0, x1: 60.0, y1: 70.0 };
/// # let red = annot::Color { r: 0.8, g: 0.0, b: 0.0 };
/// # let square = annot::square(editor.document(), rect, red, 2.0);
/// # editor.add_annotation(0, square).ok_or("no page")?;
/// # let words = [80.0, 30.0, 180.0, 30.0, 180.0, 42.0, 80.0, 42.0];
/// # editor.add_uri_link(0, &[words], "https://example.com").ok_or("no page")?;
/// // A page with a square and a link.
/// let done = editor.flatten(&[0], FlattenPolicy::default()).ok_or("no page")?;
/// let said = format!("{} painted, {} left", done.painted, done.kept.len());
/// assert_eq!(said, "1 painted, 1 left");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Flattened {
    /// How many are content now.
    pub painted: usize,
    /// How many went with those: their windows, what was made for a view of them, and what
    /// answered them and is not seen.
    pub taken: usize,
    /// Those that stay.
    pub kept: Vec<KeptAnnotation>,
}

/// An annotation that a flattening was for and that stays.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     annot, CosDocument, DocumentBuilder, DocumentEditor, FlattenPolicy, Rect,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # let rect = Rect { x0: 20.0, y0: 30.0, x1: 60.0, y1: 70.0 };
/// # let red = annot::Color { r: 0.8, g: 0.0, b: 0.0 };
/// # let square = annot::square(editor.document(), rect, red, 2.0);
/// # editor.add_annotation(0, square).ok_or("no page")?;
/// # let words = [80.0, 30.0, 180.0, 30.0, 180.0, 42.0, 80.0, 42.0];
/// # editor.add_uri_link(0, &[words], "https://example.com").ok_or("no page")?;
/// // A square, and a link that stays: it was the second of its page and is the first now.
/// let done = editor.flatten(&[0], FlattenPolicy::default()).ok_or("no page")?;
/// let [kept] = done.kept[..] else { return Err("not one".into()) };
/// assert_eq!((kept.page, kept.index), (0, 0));
/// assert!(editor.annotation_object(kept.page, kept.index).is_some());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeptAnnotation {
    /// The page it is on, counted from zero.
    pub page: u32,
    /// Where it is in the page's `/Annots` now.
    pub index: usize,
    /// Why it stays.
    pub why: WhyKept,
}

/// Why a flattening leaves an annotation as it is.
///
/// An annotation that has no look is given one, and then becomes part of its page:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     annot, CosDocument, DocumentBuilder, DocumentEditor, FlattenPolicy, Rect, WhyKept,
/// #     WriteOptions,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # let rect = Rect { x0: 20.0, y0: 30.0, x1: 60.0, y1: 70.0 };
/// # let red = annot::Color { r: 0.8, g: 0.0, b: 0.0 };
/// # let square = annot::square(editor.document(), rect, red, 2.0);
/// # editor.add_annotation(0, square).ok_or("no page")?;
/// # editor.remove_entry("/Root/Pages/Kids/0/Annots/0/AP")?;
/// # let file = editor.save(&WriteOptions::default());
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(file)?));
/// let done = editor.flatten(&[0], FlattenPolicy::default()).ok_or("no page")?;
/// for kept in done.kept {
///     if kept.why == WhyKept::NoAppearance {
///         let bare = editor.annotation_object(kept.page, kept.index).ok_or("gone")?;
///         editor.redraw_annotation(bare);
///     }
/// }
/// assert_eq!(editor.flatten_annotations(0), Some(1));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum WhyKept {
    /// It is the widget of a signature field, signed or not.
    ///
    /// Remedy: flatten the document before it is signed, or clear the signature
    /// first with `signature::clear`.
    Signature,
    /// It is a link.
    ///
    /// Remedy: remove the link by itself with
    /// `DocumentEditor::remove_annotation`, if it is to go.
    Link,
    /// Nobody sees it on its page: its `/F` hides it on a screen and in a print, its `/Rect`
    /// or its form's box encloses nothing, or it is a reply to an annotation or made for a
    /// view of a 3D one, which stays too.
    ///
    /// Remedy: remove the annotation with `DocumentEditor::remove_annotation`,
    /// if it is to go.
    Unseen,
    /// It has no normal appearance, or a number of them and no `/AS` that chooses one
    /// (Table 164), so nothing says what it looks like.
    ///
    /// Remedy: draw it first with `DocumentEditor::redraw_annotation`, or
    /// remove it.
    NoAppearance,
    /// It is drawn over an annotation that stays, which would be drawn over it.
    ///
    /// Remedy: flatten or remove the annotation under it first.
    Covers,
    /// Its page has more content than is read ([`crate::limits::MAX_PAGE_CONTENT`]), after
    /// which nothing would be seen of it.
    ///
    /// Remedy: open the document with a higher `model.max_page_content`, of
    /// `OpenOptions::limits`, and flatten it then.
    Unread,
}

/// How many pairs of annotations one flattening compares, for one that is drawn over one
/// that stays: past them any that comes after another is taken to be.
const MOST_COMPARED: usize = 1 << 24;

impl Seen {
    fn anywhere(self) -> bool {
        self.printed || self.shown
    }

    fn is_in(self, usage: FlattenUsage) -> bool {
        match usage {
            FlattenUsage::All => self.anywhere(),
            FlattenUsage::Print => self.printed,
            FlattenUsage::Screen => self.shown,
        }
    }

    /// The layer that has it seen there and nowhere else, where that is not everywhere.
    fn layer(self) -> Option<OwnLayer> {
        match (self.printed, self.shown) {
            (true, false) => Some(OwnLayer::Print),
            (false, true) => Some(OwnLayer::Screen),
            _ => None,
        }
    }
}

/// An annotation that stays on its page and is drawn there.
struct Standing {
    seen: Seen,
    /// The rectangle nothing of it is outside of, where there is one.
    within: Option<Rect>,
}

impl Standing {
    /// Whether some use of the page has something of both in one place.
    fn meets(&self, seen: Seen, within: Option<Rect>) -> bool {
        let together = self.seen.printed && seen.printed || self.seen.shown && seen.shown;
        together
            && match (self.within, within) {
                (Some(one), Some(other)) => {
                    let width = one.x1.min(other.x1) - one.x0.max(other.x0);
                    let height = one.y1.min(other.y1) - one.y0.max(other.y0);
                    // Two that share an edge do not, for all that a turn rounds.
                    width.min(height) > 1e-6
                }
                _ => true,
            }
    }
}

/// What an annotation that is flattened is painted as.
struct Look {
    /// The object the annotation is.
    of: Option<ObjRef>,
    /// Whether it is an aid of the production of the page rather than a part of the
    /// document (14.11.3).
    is_aid: bool,
    appearance: Appearance,
    seen: Seen,
}

/// What becomes of an entry of a page's list.
enum Fate {
    /// It stays, for a reason where the flattening was for it.
    Stays(Option<WhyKept>),
    /// It is painted as this, or as nothing where it is in a state that has no picture.
    Painted(Option<Look>),
}

/// What becomes of the annotations of a page.
struct Plan {
    page: ObjRef,
    /// Which of the document's it is.
    index: u32,
    /// Its media box.
    region: Rect,
    members: Vec<(Id, Ties)>,
    fates: Vec<Fate>,
    /// Those that are on the page no more.
    gone: HashSet<Id>,
    /// What the content of the page needs around it, where something is painted over it.
    bracket: Bracket,
}

impl Plan {
    /// Whether the entry at `at` leaves the list.
    fn leaves(&self, at: usize) -> bool {
        matches!(self.fates.get(at), Some(Fate::Painted(_)))
            || matches!(self.members.get(at), Some((id, _)) if self.gone.contains(id))
    }

    fn looks(&self) -> impl Iterator<Item = &Look> {
        self.fates.iter().filter_map(|fate| match fate {
            Fate::Painted(look) => look.as_ref(),
            Fate::Stays(_) => None,
        })
    }
}

/// What leaves the document with its place on a page.
#[derive(Default)]
struct Leaving {
    /// What the structure tree may have.
    tagged: Vec<Gone>,
    /// The widgets that are objects, by their numbers, and whether there are others.
    widgets: HashSet<u32>,
    any_widget: bool,
}

impl DocumentEditor {
    /// Flattens all the annotations of a page that can be, and returns how many that were:
    /// [`DocumentEditor::flatten`] of that page by the default [`FlattenPolicy`]. For a
    /// number of pages that is the call, which reads the document's form once.
    ///
    /// `None`, changing nothing, for a page there is not.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{annot, CosDocument, DocumentBuilder, DocumentEditor, Rect};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// let rect = Rect { x0: 20.0, y0: 30.0, x1: 60.0, y1: 70.0 };
    /// let red = annot::Color { r: 0.8, g: 0.0, b: 0.0 };
    /// let square = annot::square(editor.document(), rect, red, 2.0);
    /// editor.add_annotation(0, square).ok_or("no page")?;
    /// assert_eq!(editor.flatten_annotations(0), Some(1));
    /// assert!(editor.annotation_object(0, 0).is_none(), "it is content now");
    /// assert_eq!(editor.flatten_annotations(7), None);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn flatten_annotations(&mut self, page: u32) -> Option<usize> {
        let _entry = self.enter("flatten_annotations");
        let done = self.flatten(&[page], FlattenPolicy::default())?;
        Some(done.painted)
    }

    /// Draws the annotations of `pages` that `policy` is for into the content of their page
    /// and removes them (12.5.5).
    ///
    /// Flattening is what makes an annotation permanent: a filled form or a highlight stops
    /// being an object of its own that a reader may choose not to draw, or a user may move
    /// or delete. A page draws the same before and after, on a screen and in a print,
    /// whatever its layers are:
    ///
    /// - An annotation is painted by its normal appearance, in its blend mode (ISO 32000-2
    ///   12.5.5), upright on a page that is shown turned where its `/F` has `NoRotate`, and
    ///   as large as `NoZoom` has it at its own size.
    /// - One that a screen shows and a print does not have, or the other way round, is put
    ///   in a layer of the document's that is seen where it was, which no configuration
    ///   lets a reader's user turn (8.11.4.3); one that is in a layer of its own, by its
    ///   `/OC` or its form's, stays in that.
    /// - One that is drawn over an annotation that stays, stays too, since an annotation is
    ///   drawn over all of its page's content, unless [`FlattenPolicy::covering`] says
    ///   otherwise.
    ///
    /// One with no normal appearance has nothing to draw and stays, until
    /// [`DocumentEditor::redraw_annotation`] gives it one, and so does one that is hidden.
    /// A widget of a signature field stays, signed or not, and a link does.
    /// [`Flattened::kept`] says which stayed and why.
    ///
    /// With a flattened annotation goes what is there only for it: its window, what is made
    /// for a view of it, where it is a 3D annotation and its page has no view of it any
    /// more (13.6.6), and what answers it and is not seen itself, as no reply is (Table
    /// 170); a subordinate of its group that is seen stays, and answers nothing any more.
    /// A widget leaves the form: its field goes where no page has another of it, with the
    /// fields above that have none, out of the `/CO` too, and an `/XFA` goes, which
    /// describes the form anew (12.7.2). A form that is left without a field goes, but for
    /// the fonts that a free text annotation is set in. What it had beside what it looks
    /// like — the file it attached, the sound it played, what was said in it — is no longer
    /// reached by anything, and a save that collects garbage leaves it out
    /// ([`crate::WriteOptions::garbage_collect`]).
    ///
    /// In a tagged document (14.8) the element that had an annotation has the content in
    /// its place, where that was. A `Form` says by its attributes what the field was that
    /// is content now, and whether it was ticked (14.8.5.6), and one that only had
    /// annotations in it, an `Annot`, is a `Figure`, or a `Span` where that is text or has
    /// some; what the annotations said is its alternate description, where it has none.
    /// What a printer's mark paints is an artifact (14.8.2.2).
    ///
    /// What a page paints them by is one form of its resources, drawn over the page as a
    /// stamp is ([`DocumentEditor::stamp`]): the page's own content streams stay the objects
    /// they were, and what they leave open or changed reaches no appearance.
    ///
    /// `None`, changing nothing, for a page there is not, and in a document that has no
    /// catalog.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     annot, CosDocument, DocumentBuilder, DocumentEditor, FlattenPolicy, Rect,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// # let words = [20.0, 72.0, 120.0, 72.0, 20.0, 60.0, 120.0, 60.0];
    /// # let color = annot::Color { r: 1.0, g: 0.9, b: 0.2 };
    /// # for page in 0..2 {
    /// #     let mark = annot::highlight(editor.document(), &[words], color);
    /// #     editor.add_annotation(page, mark).ok_or("no page")?;
    /// # }
    /// // Every page has a highlight, which is ink on it from now on.
    /// let pages: Vec<u32> = (0..editor.page_count()).collect();
    /// let done = editor.flatten(&pages, FlattenPolicy::default()).ok_or("no such page")?;
    /// assert_eq!((done.painted, done.kept.len()), (2, 0));
    /// assert_eq!(editor.page_forms(1).len(), 1, "what the page is painted by");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn flatten(&mut self, pages: &[u32], policy: FlattenPolicy) -> Option<Flattened> {
        let _entry = self.enter("flatten");
        self.catalog()?;
        let mut asked: Vec<(ObjRef, u32)> = Vec::with_capacity(pages.len());
        let mut known = HashSet::new();
        for index in pages {
            let (page, _) = self.page_dict(*index)?;
            // A page that the document has twice is one.
            if known.insert(page) {
                asked.push((page, *index));
            }
        }
        let (plans, mut fields) = self.plan(&asked, policy)?;
        let mut done = Flattened::default();
        for plan in &plans {
            let mut left = 0;
            for (at, fate) in plan.fates.iter().enumerate() {
                match fate {
                    Fate::Painted(_) => done.painted += 1,
                    Fate::Stays(_) if plan.leaves(at) => done.taken += 1,
                    Fate::Stays(why) => {
                        done.kept.extend(why.map(|why| KeptAnnotation {
                            page: plan.index,
                            index: left,
                            why,
                        }));
                        left += 1;
                    }
                }
            }
        }
        if done.painted == 0 {
            return Some(done);
        }

        let looks = || plans.iter().flat_map(Plan::looks);
        let mut layers = Vec::new();
        for layer in [OwnLayer::Print, OwnLayer::Screen] {
            if looks().any(|look| look.seen.layer() == Some(layer)) {
                let group = self.own_layer(layer);
                self.make_own_layer(layer, group);
                layers.push((layer, group));
            }
        }
        let leaving = self.leaving(&plans, &mut fields);
        let mut elements = self.elements_of(&leaving.tagged);
        for plan in &plans {
            self.draw(plan, &layers, &mut elements)?;
        }
        for plan in &plans {
            self.take_off(plan.page, &plan.members, &plan.gone, |at| plan.leaves(at));
        }
        self.leave_structure(elements);
        if leaving.any_widget {
            self.leave_form(&fields, &leaving.widgets);
        }
        Some(done)
    }

    /// What becomes of the annotations of each of `pages`, by `policy`, and the fields of
    /// the form where that has widgets leave it.
    fn plan(&self, pages: &[(ObjRef, u32)], policy: FlattenPolicy) -> Option<(Vec<Plan>, Fields)> {
        let mut plans = Vec::with_capacity(pages.len());
        let mut lists = Vec::with_capacity(pages.len());
        for (page, index) in pages {
            let (_, dict) = self.dictionary_at(*page)?;
            let list = self.annotations_of(&dict);
            plans.push(Plan {
                page: *page,
                index: *index,
                region: self.page_box(*index)?,
                members: self.members(&list),
                fates: Vec::with_capacity(list.len()),
                gone: HashSet::new(),
                bracket: Bracket::default(),
            });
            let rotation = self.inherited(&dict, self.intern(b"Rotate"), Object::as_int);
            lists.push((list, rotation.map_or(0, normalize_rotation)));
        }
        let is_widget = |(_, ties): &(Id, Ties)| ties.kind == Kind::Widget;
        let widgets = policy.widgets && plans.iter().any(|plan| plan.members.iter().any(is_widget));
        let mut fields = match widgets {
            true => self.fields_of_the_form(),
            false => Fields::default(),
        };

        let mut compared = MOST_COMPARED;
        for (plan, (list, rotation)) in plans.iter_mut().zip(lists) {
            let mut standing: Vec<Standing> = Vec::new();
            // Of the page's content, which is read once something is painted over it.
            let mut bracket = None;
            // Those that show something of their own, and the subordinates of a group.
            let mut alone = HashSet::new();
            let replies = Replies::among(&list);
            for (place, (entry, (id, ties))) in list.iter().zip(&plan.members).enumerate() {
                let annotation = Resolve::resolve(self, entry);
                let Some(annotation) = annotation.as_dict() else {
                    plan.fates.push(Fate::Stays(None));
                    continue;
                };
                if ties.kind == Kind::Window {
                    plan.fates.push(Fate::Stays(None));
                    continue;
                }
                let listed = Listed {
                    dict: annotation,
                    place,
                    replies: &replies,
                };
                let seen = on_page::seen(self, &listed);
                let appearance = self.appearance_on(annotation, (plan.region, rotation));
                if seen.anywhere() && (appearance.is_some() || ties.in_group) {
                    alone.insert(*id);
                }
                let within = appearance.as_ref().map(|appearance| appearance.within);
                let mut covers = |within: Option<Rect>| {
                    let left = compared.checked_sub(standing.len());
                    compared = left.unwrap_or(0);
                    left.is_none() || standing.iter().any(|under| under.meets(seen, within))
                };
                let subtype = subtype_of(self, annotation);
                let is_asked = match ties.kind {
                    Kind::Widget => policy.widgets,
                    _ => policy.others,
                };
                let fate = if !is_asked {
                    Fate::Stays(None)
                } else if !seen.is_in(policy.usage) {
                    let unseen = policy.usage == FlattenUsage::All;
                    Fate::Stays(unseen.then_some(WhyKept::Unseen))
                } else if ties.kind == Kind::Widget
                    && self.is_of_a_signature(&mut fields, ties.own, annotation)
                {
                    Fate::Stays(Some(WhyKept::Signature))
                } else if subtype.as_deref() == Some(b"Link") {
                    Fate::Stays(Some(WhyKept::Link))
                } else if is_blank(self, annotation) {
                    Fate::Painted(None)
                } else if let Some(appearance) = appearance {
                    let over = StampPlacement::Over;
                    let bracket =
                        bracket.get_or_insert_with(|| self.bracket_beside(plan.page, over));
                    if bracket.is_none() {
                        Fate::Stays(Some(WhyKept::Unread))
                    } else if !policy.covering && covers(appearance.within) {
                        Fate::Stays(Some(WhyKept::Covers))
                    } else {
                        Fate::Painted(Some(Look {
                            of: ties.own,
                            is_aid: subtype.as_deref() == Some(b"PrinterMark"),
                            appearance,
                            seen,
                        }))
                    }
                } else if normal_form(self, annotation).is_some() {
                    Fate::Stays(Some(WhyKept::Unseen))
                } else {
                    Fate::Stays(Some(WhyKept::NoAppearance))
                };
                if let (Fate::Stays(_), Some(within), true) = (&fate, within, seen.anywhere()) {
                    standing.push(Standing { seen, within });
                }
                plan.fates.push(fate);
            }
            // One that the page lists twice is on it for as long as one of the two is.
            let (mut stay, mut go) = (HashSet::new(), Vec::new());
            for ((id, _), fate) in plan.members.iter().zip(&plan.fates) {
                match fate {
                    Fate::Stays(_) => {
                        stay.insert(*id);
                    }
                    Fate::Painted(_) => go.push(*id),
                }
            }
            go.retain(|id| !stay.contains(id));
            plan.gone = threads(&plan.members, &go, |id| !alone.contains(&id));
            plan.bracket = bracket.flatten().unwrap_or_default();
        }
        Some((plans, fields))
    }

    /// The normal appearance of `annotation` as its page has it, which is `region` and is
    /// shown turned by `rotation`. `None` where nothing is seen of it, whatever its `/F`
    /// says.
    fn appearance_on(
        &self,
        annotation: &Dict,
        (region, rotation): (Rect, u16),
    ) -> Option<Appearance> {
        let shown = on_page::shown(self, annotation, rotation)?;
        if shown.within.is_none() {
            // It can be anywhere on the page, but for one that its matrix puts on a line.
            let (_, matrix) = box_and_matrix(self, shown.form);
            covering(then(matrix, shown.matrix), region)?;
        }
        Some(shown)
    }

    /// Draws the looks of `plan` over what its page draws, those that are not seen
    /// everywhere in one of `layers`, and those that one of `elements` had the annotation
    /// of in the place of that.
    fn draw(
        &mut self,
        plan: &Plan,
        layers: &[(OwnLayer, ObjRef)],
        elements: &mut Elements,
    ) -> Option<()> {
        let mut painting = Painting::default();
        // One key has all of them, which was that of the first.
        let tagged = plan.looks().filter_map(|look| look.of);
        let mut tagged = tagged.filter(|of| elements.type_of(self, *of).is_some());
        let key = tagged.find_map(|of| elements.key_of(of));
        let mut marked = Vec::new();
        for look in plan.looks() {
            let seen = look.seen.layer();
            let usage = layers.iter().find(|(layer, _)| Some(*layer) == seen);
            let usage = usage.map(|(_, group)| Object::Ref(*group));
            let shown = &look.appearance;
            let within = usage.into_iter().chain(shown.layer.clone());
            painting.within = within.map(|layer| painting.layer(layer)).collect();
            let of = look.of.filter(|_| key.is_some());
            let kind = of.and_then(|of| elements.type_of(self, of));
            let is_tagged = kind.is_some();
            painting.mark = match kind {
                Some(kind) => Some(Mark::Element(kind, marked.len())),
                None => (look.is_aid && elements.are_there()).then_some(Mark::Artifact),
            };
            let painted = painting.add(paints(self, shown), shown, |shown, group| {
                self.painted(shown.form, shown.matrix, plan.region, group)
            });
            if let (Some(of), Some(painted)) = (look.of, painted) {
                marked.extend(is_tagged.then_some(of));
                elements.paint(of, painted);
            }
        }
        if painting.is_empty() {
            return Some(());
        }
        let key = key.filter(|_| !marked.is_empty());
        let form = self.painting_form(&painting, plan.region, key);
        if let Some(key) = key {
            elements.draw(self, &marked, (plan.page, form), key);
        }
        let name = self.add_resource(plan.index, b"XObject", FORMS, Object::Ref(form))?;
        let mut content = Vec::new();
        write_name(&mut content, &name);
        content.extend_from_slice(b" Do\n");
        let over = (StampPlacement::Over, plan.bracket.clone());
        self.run_beside(plan.page, &content, over)
    }

    /// What the document says of the annotations that `plans` take off their pages beside
    /// that, `fields` being those of its form.
    fn leaving(&mut self, plans: &[Plan], fields: &mut Fields) -> Leaving {
        // One that two places list is there for as long as one of the two does.
        let mut stay = HashSet::new();
        for plan in plans {
            let places = plan.members.iter().take(plan.fates.len()).enumerate();
            let stays = places.filter(|(at, _)| !plan.leaves(*at));
            stay.extend(stays.filter_map(|(_, (_, ties))| ties.own));
        }
        let is_tagged = |catalog: Dict| catalog.contains_key(self.intern(b"StructTreeRoot"));
        let is_tagged = self.catalog().is_some_and(is_tagged);
        let version = self.text_version();
        let mut leaving = Leaving::default();
        let mut gone = HashSet::new();
        for plan in plans {
            for (at, (_, ties)) in plan.members.iter().enumerate() {
                if !plan.leaves(at) {
                    continue;
                }
                let is_widget = ties.kind == Kind::Widget;
                leaving.any_widget |= is_widget;
                let is_gone = |r: &ObjRef| !stay.contains(r) && gone.insert(*r);
                let Some(r) = ties.own.filter(is_gone) else {
                    continue;
                };
                if is_widget {
                    leaving.widgets.insert(r.num);
                }
                let held = self.get(r).filter(|_| is_tagged && ties.is_tagged);
                let Some(annotation) = held.as_ref().and_then(Object::as_dict) else {
                    continue;
                };
                let now = match plan.fates.get(at) {
                    Some(Fate::Painted(_)) if is_widget => {
                        Now::Field(self.print_field(fields, (r, annotation), version))
                    }
                    Some(Fate::Painted(Some(look))) => self.now(annotation, look),
                    _ => Now::Nothing,
                };
                leaving.tagged.extend(self.as_gone(r, annotation, now));
            }
        }
        leaving
    }

    /// What `look` is in the place of `annotation`, which is no widget.
    fn now(&self, annotation: &Dict, look: &Look) -> Now {
        if subtype_of(self, annotation).as_deref() == Some(b"FreeText") {
            return Now::Text;
        }
        let words = Resolve::resolve_key(self, annotation, self.intern(b"Contents"));
        let words = words
            .as_string()
            .map(|words| decode_text_string(&words.bytes));
        Now::Drawing(words.unwrap_or_default(), look.appearance.within)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An annotation covers another where some use of the page has something of both in one
    /// place, and one that nothing cuts off is anywhere.
    #[test]
    fn two_annotations_meet_where_they_are_seen_together() {
        let rect = |[x0, y0, x1, y1]: [f64; 4]| Some(Rect { x0, y0, x1, y1 });
        let [both, print, screen] = [(true, true), (true, false), (false, true)]
            .map(|(printed, shown)| Seen { printed, shown });
        let under = rect([10.0, 10.0, 20.0, 20.0]);
        for (seen, within, over, meets) in [
            (both, rect([15.0, 15.0, 30.0, 30.0]), both, true),
            (both, rect([12.0, 12.0, 13.0, 13.0]), print, true),
            (print, rect([15.0, 15.0, 30.0, 30.0]), both, true),
            (print, rect([15.0, 15.0, 30.0, 30.0]), screen, false),
            (both, rect([20.0, 10.0, 30.0, 20.0]), both, false),
            (both, rect([10.0, 20.0, 20.0, 30.0]), both, false),
            (both, rect([19.999, 10.0, 30.0, 20.0]), both, true),
            (both, rect([40.0, 40.0, 50.0, 50.0]), both, false),
            (both, None, screen, true),
            (print, None, screen, false),
        ] {
            let one = Standing {
                seen,
                within: under,
            };
            assert_eq!(one.meets(over, within), meets, "{within:?}");
            let other = Standing { seen: over, within };
            assert_eq!(other.meets(seen, under), meets, "{within:?}");
        }
    }

    /// What is seen in one use alone needs a layer for that, and nothing else does.
    #[test]
    fn a_layer_is_for_what_one_use_has() {
        let layer = |printed, shown| Seen { printed, shown }.layer();
        assert_eq!(layer(true, true), None);
        assert_eq!(layer(true, false), Some(OwnLayer::Print));
        assert_eq!(layer(false, true), Some(OwnLayer::Screen));
        assert_eq!(layer(false, false), None);
    }
}
