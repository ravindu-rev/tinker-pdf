//! Adding annotations to a page, where its links go, and the regions they already make
//! live.

use super::looks::Look;
use super::{without, DocumentEditor};
use crate::appearance::{subtype_of, Appearance, Turned};
use crate::build::Target;
use crate::dest::{areas_stated, link_areas, no_border, uri_action};
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::pages::Rect;
use crate::resolve::Resolve;

impl DocumentEditor {
    /// Adds an annotation to a page (12.5).
    ///
    /// An appearance stream is synthesized and attached unless the dictionary
    /// already carries an `/AP`, because an annotation without one looks like
    /// whatever the viewer decides and prints like nothing at all. Passing an
    /// `/AP` in keeps it untouched; [`crate::appearance::synthesize`] is what
    /// gets called otherwise, reading what the dictionary refers to as this
    /// editor has it, and the subtypes it declines are left bare.
    ///
    /// A redaction is given two: its mark, and as its rollover appearance the
    /// overlay it leaves once it is applied. A pop-up is given none, which
    /// 12.5.6.14 forbids it; [`DocumentEditor::add_popup_window`] draws its
    /// window for whoever shows it open.
    ///
    /// Its numbers are written as this engine writes those it works out
    /// ([`DocumentEditor::put`]); [`DocumentEditor::add_annotation_stated`] writes
    /// them as they are given.
    ///
    /// A highlight over some words, drawn as it is added:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{annot, CosDocument, DocumentBuilder, DocumentEditor};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// let yellow = annot::Color { r: 1.0, g: 0.9, b: 0.2 };
    /// // The corners of the words: the upper two, and then the lower two.
    /// let words = [20.0, 72.0, 120.0, 72.0, 20.0, 60.0, 120.0, 60.0];
    /// let mark = annot::highlight(editor.document(), &[words], yellow);
    /// let mark = editor.add_annotation(0, mark).ok_or("no page")?;
    /// assert_eq!(editor.entry_at("/Root/Pages/Kids/0/Annots/0")?.as_objref(), Some(mark));
    /// assert!(editor.object_at("/Root/Pages/Kids/0/Annots/0/AP/N").is_ok());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn add_annotation(&mut self, page: u32, annotation: Dict) -> Option<ObjRef> {
        let _entry = self.enter("add_annotation");
        self.added(page, annotation, None, Self::put)
    }

    /// [`DocumentEditor::add_annotation`] for several, one after the other:
    /// the page's list of annotations is read and written once for all of
    /// them, so that what a page of many costs is each of them.
    ///
    /// Plumbing, hidden as [`DocumentEditor::record_copy`] is and for its
    /// reason: the facade's comparison marks a page's changes with it.
    #[doc(hidden)]
    pub fn add_annotations(&mut self, page: u32, annotations: Vec<Dict>) -> Option<Vec<ObjRef>> {
        let _entry = self.enter("add_annotations");
        self.added_together(page, annotations, Self::put)
    }

    /// [`DocumentEditor::add_annotations`] for dictionaries whose numbers are their
    /// caller's own, each of which is written as it is given
    /// ([`DocumentEditor::put_stated`]).
    ///
    /// Plumbing too: the facade brings the comments of one document into another with it.
    #[doc(hidden)]
    pub fn add_annotations_stated(
        &mut self,
        page: u32,
        annotations: Vec<Dict>,
    ) -> Option<Vec<ObjRef>> {
        let _entry = self.enter("add_annotations_stated");
        self.added_together(page, annotations, Self::put_stated)
    }

    /// Adds `annotations` to a page, each with the appearance it is given, written by
    /// `put`.
    fn added_together(
        &mut self,
        page: u32,
        annotations: Vec<Dict>,
        put: fn(&mut Self, ObjRef, Object),
    ) -> Option<Vec<ObjRef>> {
        self.page_dict(page)?;
        let mut looks = Vec::with_capacity(annotations.len());
        for mut annotation in annotations {
            let look = self.look_given(&mut annotation, None)?;
            looks.push((annotation, look));
        }
        if looks.is_empty() {
            return Some(Vec::new());
        }
        self.append_annotations(page, looks, put)
    }

    /// [`DocumentEditor::add_annotation`] for a dictionary whose numbers are its
    /// caller's own, each of which is written as it is given
    /// ([`DocumentEditor::put_stated`]), and for one that stands `turned`, as
    /// [`DocumentEditor::update_annotation`] has it.
    ///
    /// `None`, with nothing added, for a page there is not, and for a `turned` that one
    /// refuses.
    ///
    /// A square that stands on one of its corners:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::appearance::Turned;
    /// # use tinker_pdf_cos::{annot, CosDocument, DocumentBuilder, DocumentEditor, Rect};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// let rect = Rect { x0: 80.0, y0: 30.0, x1: 120.0, y1: 70.0 };
    /// let red = annot::Color { r: 0.8, g: 0.0, b: 0.0 };
    /// let square = annot::square(editor.document(), rect, red, 2.0);
    /// let half_way = 0.5_f64.sqrt();
    /// let turned = Turned { rect, cos: half_way, sin: half_way };
    /// editor.add_annotation_stated(0, square, Some(turned)).ok_or("no page")?;
    /// // Its rectangle is the upright one that it fits in as it stands.
    /// let width = editor.object_at("/Root/Pages/Kids/0/Annots/0/Rect/2")?.as_number();
    /// assert_eq!(width, Some(turned.around().x1));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn add_annotation_stated(
        &mut self,
        page: u32,
        annotation: Dict,
        turned: Option<Turned>,
    ) -> Option<ObjRef> {
        let _entry = self.enter("add_annotation_stated");
        self.added(page, annotation, turned, Self::put_stated)
    }

    /// Adds `annotation` to a page with the appearance it is given, written by
    /// `put`.
    fn added(
        &mut self,
        page: u32,
        mut annotation: Dict,
        turned: Option<Turned>,
        put: fn(&mut Self, ObjRef, Object),
    ) -> Option<ObjRef> {
        self.page_dict(page)?;
        let look = self.look_given(&mut annotation, turned)?;
        self.append_annotation(page, annotation, look, put)
    }

    /// Writes the window of the pop-up annotation `popup` (12.5.6.14) as a form
    /// XObject and returns it, for [`DocumentEditor::stamp`] or anything else
    /// that draws one: the form's `/BBox` is the pop-up's `/Rect` and its
    /// `/Matrix` the identity, so drawn on the page as it is it stands where the
    /// annotation does.
    ///
    /// The window shows the note of the pop-up's parent — `/T`, `/M`, `/RC` or
    /// `/Contents`, in `/C` — by the design `docs/design/annotation-looks.md`
    /// states. 12.5.6.14 has a pop-up have no appearance stream, so
    /// nothing is added to the annotation, which is not changed: this is for a
    /// page that shows its notes open, on paper or in a copy.
    ///
    /// Returns `None`, changing nothing, for a `popup` that is not a pop-up
    /// annotation, a `/Rect` that is not one, an entry of the note that is
    /// malformed, and text the window's font has no character for.
    ///
    /// A page is printed with its note beside it, as it is read when it is open:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     annot, CosDocument, Dict, DocumentBuilder, DocumentEditor, Name, Object, Rect,
    /// #     StampPlacement,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(300.0, 200.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// # let pin = Rect { x0: 20.0, y0: 150.0, x1: 40.0, y1: 170.0 };
    /// # let note = annot::text_note(editor.document(), pin, "Is this the right figure?", false);
    /// # let note = editor.add_annotation(0, note).ok_or("no page")?;
    /// # let popup = Dict::from_entries([
    /// #     (Name::SUBTYPE, Object::Name(editor.intern(b"Popup"))),
    /// #     (editor.intern(b"Rect"), Object::Array([60, 80, 260, 180].map(Object::Int).to_vec())),
    /// #     (Name::PARENT, Object::Ref(note)),
    /// # ]);
    /// let popup = editor.add_annotation(0, popup).ok_or("no page")?;
    /// let window = editor.add_popup_window(popup).ok_or("nothing to show")?;
    /// editor.stamp(0, window, StampPlacement::Over).ok_or("no page")?;
    /// assert_eq!(editor.page_forms(0).len(), 1);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn add_popup_window(&mut self, popup: ObjRef) -> Option<ObjRef> {
        let _entry = self.enter("add_popup_window");
        let object = self.get(popup)?;
        let dict = object.as_dict()?;
        if subtype_of(self, dict).as_deref() != Some(b"Popup") {
            return None;
        }
        let window = crate::appearance::synthesize_in(self, dict)?;
        Some(self.add_drawn(window))
    }

    /// Adds a rubber stamp that is an image (12.5.6.12): `image` is an image
    /// XObject of this editor's, one [`DocumentEditor::add_image`] wrote or one
    /// the document has.
    ///
    /// The stamp is ISO 32000-2's `/IT /StampImage`, which has no `/Name`, and
    /// is drawn from its image, since the annotation has no entry that names
    /// one: as large as fits `/Rect` in the image's own proportions, centred,
    /// over `/C` where `annotation` has one, at its `/CA`. `annotation` is
    /// everything else the stamp says — its `/Rect`, `/Contents`, `/T` — and an
    /// `/AP` it already carries is replaced.
    ///
    /// Returns `None`, changing nothing, for a page that does not exist, an
    /// `image` that is not an image XObject, a `/Rect` that is not one, or an
    /// entry the look reads that is malformed.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     CosDocument, Dict, DocumentBuilder, DocumentEditor, ImageData, Object,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// // A seal of two pixels, as large as fits the place it is given.
    /// let seal = ImageData::Rgb8 { width: 2, height: 1, data: &[180, 0, 0, 240, 200, 200] };
    /// let seal = editor.add_image(&seal).ok_or("not an image")?;
    /// let place = Object::Array([120, 10, 190, 60].map(Object::Int).to_vec());
    /// let stamp = Dict::from_entries([(editor.intern(b"Rect"), place)]);
    /// let stamp = editor.add_image_stamp(0, stamp, seal).ok_or("no page")?;
    /// let kind = editor.object_at("/Root/Pages/Kids/0/Annots/0/Subtype")?;
    /// assert_eq!(kind, Object::Name(editor.intern(b"Stamp")));
    /// # assert_eq!(editor.entry_at("/Root/Pages/Kids/0/Annots/0")?, Object::Ref(stamp));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn add_image_stamp(
        &mut self,
        page: u32,
        annotation: Dict,
        image: ObjRef,
    ) -> Option<ObjRef> {
        let _entry = self.enter("add_image_stamp");
        self.page_dict(page)?;
        let mut annotation = without(&annotation, self.intern(b"Name"));
        for (key, value) in [
            (b"Type".as_slice(), b"Annot".as_slice()),
            (b"Subtype", b"Stamp"),
            (b"IT", b"StampImage"),
        ] {
            annotation.insert(self.intern(key), Object::Name(self.intern(value)));
        }
        let normal = crate::appearance::image_stamp(self, &annotation, image)?;
        let look = Appearance {
            normal,
            rollover: None,
        };
        let look = Look::Drawn(Some(look), None, Vec::new());
        self.append_annotation(page, annotation, look, Self::put)
    }

    /// Page `page`'s reference and dictionary, as this editor has them.
    pub(super) fn page_dict(&self, page: u32) -> Option<(ObjRef, Dict)> {
        let reference = self.page_ref(page)?;
        match self.get(reference) {
            Some(Object::Dict(dict)) => Some((reference, dict)),
            _ => None,
        }
    }

    /// The entries of a page's `/Annots`, which is an array or refers to one.
    pub(super) fn annotations_of(&self, page: &Dict) -> Vec<Object> {
        let list = Resolve::resolve_key(self, page, self.intern(b"Annots"));
        list.as_array().map(<[Object]>::to_vec).unwrap_or_default()
    }

    /// Writes `annotation` as an object of its own at the end of the page's
    /// `/Annots`, by `put`, with `look` as its `/AP`.
    fn append_annotation(
        &mut self,
        page: u32,
        annotation: Dict,
        look: Look,
        put: fn(&mut Self, ObjRef, Object),
    ) -> Option<ObjRef> {
        self.append_annotations(page, vec![(annotation, look)], put)?
            .pop()
    }

    /// Writes `annotations` at the end of the page's `/Annots`, in their order,
    /// each as [`DocumentEditor::append_annotation`] writes one.
    fn append_annotations(
        &mut self,
        page: u32,
        annotations: Vec<(Dict, Look)>,
        put: fn(&mut Self, ObjRef, Object),
    ) -> Option<Vec<ObjRef>> {
        self.page_dict(page)?;
        let mut added = Vec::with_capacity(annotations.len());
        for (annotation, look) in annotations {
            added.push(self.add_with_look(annotation, look, put));
        }
        self.list_together(page, &added)?;
        Some(added)
    }

    /// Has page `page` list `annotations`, which are objects of this document already, after
    /// those that it lists: they are left as they stand, and no look is drawn for one that
    /// has none. False, with nothing changed, for a page there is not.
    ///
    /// Plumbing, hidden as [`DocumentEditor::record_copy`] is and for its reason: the facade
    /// writes the annotations of a file as that has them, each of which may name any other.
    #[doc(hidden)]
    pub fn list_annotations(&mut self, page: u32, annotations: &[ObjRef]) -> bool {
        let _entry = self.enter("list_annotations");
        self.list_together(page, annotations).is_some()
    }

    /// Has page `page` list `annotations` after those that it lists, but before its trap
    /// network, which "shall always be the last element" (12.5.6.21).
    fn list_together(&mut self, page: u32, annotations: &[ObjRef]) -> Option<()> {
        let (reference, mut dict) = self.page_dict(page)?;
        // Written back directly, which is always legal.
        let mut list = self.annotations_of(&dict);
        let is_trap_network = |entry: &Object| {
            let annotation = self.resolve(entry);
            let subtype = annotation.as_dict().and_then(|dict| subtype_of(self, dict));
            subtype.as_deref() == Some(b"TrapNet")
        };
        let traps = usize::from(list.last().is_some_and(is_trap_network));
        let end = list.len() - traps;
        let added = annotations.iter().map(|added| Object::Ref(*added));
        list.splice(end..end, added);
        dict.insert(self.intern(b"Annots"), Object::Array(list));
        self.put(reference, Object::Dict(dict));
        for annotation in annotations {
            self.whereabouts.note(*annotation, reference);
        }
        Some(())
    }

    /// Adds a link annotation to a page that opens `uri` (12.6.4.7), live
    /// over `quads`, through [`DocumentEditor::add_annotation`].
    ///
    /// Each quad is a quadrilateral in default user space, its corners in
    /// the order 12.5.6.5 Table 173 gives a link's `/QuadPoints`:
    /// counter-clockwise from the lower left, so that its first two corners
    /// are its bottom edge. The annotation's `/Rect` is the smallest
    /// rectangle holding them all, since a reader ignores `/QuadPoints` with
    /// a corner outside it; it draws no border (`/Border [0 0 0]`, where
    /// Table 164's default is a box), prints (`/F` 4), and its action is a
    /// `/URI` one, an IRI's the URI it stands for ([`crate::dest::uri_of`]).
    ///
    /// `None`, and nothing added, where the page does not exist, no quad is
    /// given, a corner is not a finite number, or `uri` is empty or has a
    /// character no IRI has.
    ///
    /// A web address on two lines is one link over both:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// let line = |x0, x1, y| [x0, y, x1, y, x1, y + 12.0, x0, y + 12.0];
    /// let lines = [line(120.0, 190.0, 60.0), line(10.0, 80.0, 46.0)];
    /// let link = editor.add_uri_link(0, &lines, "https://example.com/a-long-name");
    /// assert!(link.is_some());
    /// let regions = editor.link_regions(0).ok_or("no page")?;
    /// assert_eq!(regions.len(), 2);
    /// assert_eq!(regions[1][0], (10.0, 46.0));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn add_uri_link(&mut self, page: u32, quads: &[[f64; 8]], uri: &str) -> Option<ObjRef> {
        let _entry = self.enter("add_uri_link");
        self.page_ref(page)?;
        if quads.is_empty() || !quads.iter().flatten().all(|value| value.is_finite()) {
            return None;
        }
        let action = uri_action(self.doc.names_table(), uri)?;
        let mut rect = Rect {
            x0: f64::INFINITY,
            y0: f64::INFINITY,
            x1: f64::NEG_INFINITY,
            y1: f64::NEG_INFINITY,
        };
        let mut points = Vec::with_capacity(quads.len() * 8);
        for quad in quads {
            for corner in quad.chunks_exact(2) {
                if let &[x, y] = corner {
                    rect.x0 = rect.x0.min(x);
                    rect.y0 = rect.y0.min(y);
                    rect.x1 = rect.x1.max(x);
                    rect.y1 = rect.y1.max(y);
                }
            }
            points.extend(quad.iter().map(|&value| Object::Real(value)));
        }
        let mut dict = Dict::new();
        dict.insert(Name::TYPE, Object::Name(self.intern(b"Annot")));
        dict.insert(self.intern(b"Subtype"), Object::Name(self.intern(b"Link")));
        dict.insert(
            self.intern(b"Rect"),
            Object::Array(vec![
                Object::Real(rect.x0),
                Object::Real(rect.y0),
                Object::Real(rect.x1),
                Object::Real(rect.y1),
            ]),
        );
        dict.insert(self.intern(b"QuadPoints"), Object::Array(points));
        dict.insert(self.intern(b"Border"), no_border());
        // 12.5.2: /F bit 3 is Print, as every annotation `annot` builds sets.
        dict.insert(self.intern(b"F"), Object::Int(4));
        dict.insert(self.intern(b"A"), Object::Dict(action));
        self.add_annotation(page, dict)
    }

    /// Has the link annotation `r` go to `target` (12.5.6.5), and nowhere else: its
    /// `/Dest` or its `/A` says so, one of them, and what it had of either is gone, with
    /// whatever its action went on to do. A page is counted as this editor has them.
    ///
    /// Returns false, changing nothing, for an `r` that is no link, and for a `target`
    /// that cannot be written or is nowhere: a page past the last, a name that none of
    /// the document's destinations has.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     annot, links, Action, CosDocument, DestKind, Destination, DocumentBuilder,
    /// #     DocumentEditor, Rect, Target,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// # let rect = Rect { x0: 10.0, y0: 10.0, x1: 90.0, y1: 20.0 };
    /// # let first = editor.page_ref(0).ok_or("no page")?;
    /// # let link = annot::link(editor.document(), rect, first);
    /// let link = editor.add_annotation(0, link).ok_or("no page")?;
    /// let second = Target::Page { index: 1, view: DestKind::FitH { top: Some(90.0) } };
    /// assert!(editor.set_link_target(link, &second));
    /// assert!(!editor.set_link_target(link, &Target::Named(b"nowhere".to_vec())));
    /// let target = links(&*editor.view()?, first).remove(0).target;
    /// assert!(matches!(
    ///     target,
    ///     Some(Action::GoTo(Destination::Explicit { page_index: Some(1), .. }))
    /// ));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn set_link_target(&mut self, r: ObjRef, target: &Target) -> bool {
        let _entry = self.enter("set_link_target");
        let Some((r, link)) = self.dictionary_at(r) else {
            return false;
        };
        let subtype = Resolve::resolve_key(self, &link, self.intern(b"Subtype"));
        if subtype.as_name() != Some(self.intern(b"Link")) || !target.is_writable() {
            return false;
        }
        let page = |index| self.page_ref(index);
        let is_live = |name: &[u8]| self.has_named_destination(name);
        let keys = [self.intern(b"A"), self.intern(b"Dest")];
        let mut link = keys.iter().fold(link, |link, key| without(&link, *key));
        target.write(self.doc.names_table(), &page, &is_live, &mut link);
        let goes = keys.iter().any(|key| link.contains_key(*key));
        if goes {
            self.put_stated(r, Object::Dict(link));
        }
        goes
    }

    /// The regions a page's link annotations make live, as this editor has
    /// the page — a link it added among them — each a quadrilateral's four
    /// corners in default user space ([`crate::dest::link_areas`]). A link with
    /// no rectangle a reader can use makes nothing live, and one whose
    /// quadrilaterals are past what the document is held to of a page
    /// ([`crate::limits::MAX_LINK_AREAS`]) is taken to be live over its rectangle, in which they lie.
    ///
    /// `None` where the page does not exist.
    #[must_use]
    pub fn link_regions(&self, page: u32) -> Option<Vec<[(f64, f64); 4]>> {
        let reference = self.page_ref(page)?;
        let Some(Object::Dict(dict)) = self.get(reference) else {
            return None;
        };
        let rect_key = self.intern(b"Rect");
        let mut regions = Vec::new();
        let mut left = self.document().limits().model.max_link_areas;
        for entry in &self.annotations_of(&dict) {
            let annot = Resolve::resolve(self, entry);
            let Some(annot) = annot.as_dict() else {
                continue;
            };
            if subtype_of(self, annot).as_deref() != Some(b"Link") {
                continue;
            }
            let Some(rect) = Rect::read(self, annot, rect_key) else {
                continue;
            };
            let rest = left.checked_sub(areas_stated(self, annot));
            let most = rest.map_or(0, |rest| left - rest);
            left = rest.unwrap_or(left);
            regions.extend(link_areas(self, annot, rect, most));
        }
        Some(regions)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::build::DocumentBuilder;
    use crate::dest::DestKind;
    use crate::doc::CosDocument;
    use crate::limits;
    use crate::written_support::authored;

    fn editor() -> DocumentEditor {
        let mut builder = DocumentBuilder::new();
        builder.add_page(200.0, 100.0, |_| {});
        DocumentEditor::new(Arc::new(authored("a blank page", builder.finish())))
    }

    /// Annotations added with their numbers as they state them have every one of them, and
    /// those added with the editor's own have them to six decimals.
    #[test]
    fn stated_annotations_keep_their_numbers() {
        let mut editor = editor();
        let [rect, subtype, square] = [&b"Rect"[..], b"Subtype", b"Square"];
        let [rect, subtype, square] = [rect, subtype, square].map(|name| editor.intern(name));
        let sides = [1.123_456_789, 2.0, 30.5, 40.000_000_1];
        let mut annotation = Dict::new();
        annotation.insert(subtype, Object::Name(square));
        annotation.insert(rect, Object::Array(sides.map(Object::Real).to_vec()));
        let stated = editor.add_annotations_stated(0, vec![annotation.clone()]);
        let rounded = editor.add_annotations(0, vec![annotation.clone()]);
        let sides_of = |added: Option<Vec<ObjRef>>| {
            let added = added.expect("it is added").pop().expect("one annotation");
            let written = editor.get(added).expect("it is there");
            let sides = written.as_dict().and_then(|dict| dict.get_array(rect));
            let sides = sides.expect("it has a rectangle").iter();
            sides.filter_map(Object::as_number).collect::<Vec<_>>()
        };
        assert_eq!(sides_of(stated), sides);
        assert_eq!(sides_of(rounded), [1.123_457, 2.0, 30.5, 40.0]);
        assert_eq!(editor.add_annotations_stated(1, vec![annotation]), None);
    }

    /// Links that name one list of quadrilaterals are read as far as
    /// [`limits::MAX_LINK_AREAS`] of them go, and those after that are live over their
    /// rectangles: a list is stated once, however many links there are.
    #[test]
    fn links_that_share_their_quadrilaterals_are_read_within_a_budget() {
        const LINKS: usize = 17;
        const QUADS: usize = limits::MAX_LINK_AREAS / (LINKS - 1);
        let link = "<< /Subtype /Link /Rect [0 0 9 9] /QuadPoints 4 0 R >> ";
        let bytes = format!(
            "%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
             2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
             3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] /Annots [{}] >>\nendobj\n\
             4 0 obj\n[{}]\nendobj\ntrailer\n<< /Size 5 /Root 1 0 R >>\n%%EOF\n",
            link.repeat(LINKS),
            "1 1 1 1 1 1 1 1 ".repeat(QUADS),
        );
        let doc = CosDocument::open(bytes.as_bytes()).expect("it opens");
        let regions = DocumentEditor::new(Arc::new(doc)).link_regions(0);
        let regions = regions.expect("a page");
        assert_eq!(regions.len(), limits::MAX_LINK_AREAS + 1);
        let whole = [(0.0, 0.0), (9.0, 0.0), (9.0, 9.0), (0.0, 9.0)];
        assert_eq!(regions.last(), Some(&whole));
        assert_eq!(regions.iter().filter(|region| **region == whole).count(), 1);
    }

    /// A URI link is a `/Link` live over its quads, inside a `/Rect` that holds
    /// them all, with no border, printing, and a `/URI` action; and the
    /// editor's own page reads it back among the regions links make live.
    #[test]
    fn a_uri_link_is_live_over_its_quads() {
        let mut editor = editor();
        let quads = [
            [10.0, 20.0, 60.0, 20.0, 60.0, 32.0, 10.0, 32.0],
            [10.0, 6.0, 40.0, 6.0, 40.0, 18.0, 10.0, 18.0],
        ];
        let link = editor
            .add_uri_link(0, &quads, "https://example.com/a?b=c")
            .expect("it is added");
        let Some(Object::Dict(dict)) = editor.get(link) else {
            panic!("a dictionary");
        };
        let numbers = |key: &[u8]| -> Vec<f64> {
            dict.get_array(editor.intern(key))
                .expect("an array")
                .iter()
                .filter_map(Object::as_number)
                .collect()
        };
        assert_eq!(numbers(b"Rect"), [10.0, 6.0, 60.0, 32.0]);
        assert_eq!(numbers(b"QuadPoints"), quads.concat());
        assert_eq!(numbers(b"Border"), [0.0, 0.0, 0.0]);
        assert_eq!(dict.get_int(editor.intern(b"F")), Some(4));
        assert_eq!(
            dict.get_name(editor.intern(b"Subtype")),
            Some(editor.intern(b"Link"))
        );
        let action = dict.get_dict(editor.intern(b"A")).expect("an action");
        assert_eq!(
            action.get_name(editor.intern(b"S")),
            Some(editor.intern(b"URI"))
        );
        let corners = |q: [f64; 8]| [(q[0], q[1]), (q[2], q[3]), (q[4], q[5]), (q[6], q[7])];
        assert_eq!(
            editor.link_regions(0),
            Some(vec![corners(quads[0]), corners(quads[1])])
        );
        assert_eq!(editor.link_regions(1), None, "no second page");
    }

    /// A link goes to one place, and what it had of another is gone from it alone: an
    /// action that two links share is still the other's.
    #[test]
    fn a_link_is_sent_elsewhere() {
        let text = concat!(
            "%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R /Names << /Dests << ",
            "/Kids [9 0 R] >> >> >>\nendobj\n",
            "2 0 obj\n<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>\nendobj\n",
            "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] ",
            "/Annots [5 0 R 6 0 R 7 0 R] >>\nendobj\n",
            "4 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] >>\nendobj\n",
            "5 0 obj\n<< /Subtype /Link /Rect [0 0 9 9] /A 8 0 R /PA 8 0 R /H /N >>\nendobj\n",
            "6 0 obj\n<< /Subtype /Link /Rect [0 9 9 18] /A 8 0 R >>\nendobj\n",
            "7 0 obj\n<< /Subtype /Square /Rect [0 9 9 18] >>\nendobj\n",
            "8 0 obj\n<< /S /URI /URI (https://example.org/) /Next << /S /Named /N /Print >> ",
            ">>\nendobj\n",
            "9 0 obj\n<< /Limits [(a) (c)] /Names [(a) [4 0 R /Fit] (c) [3 0 R /Fit]] >>\nendobj\n",
            "trailer\n<< /Size 10 /Root 1 0 R >>\n%%EOF\n",
        );
        let doc = CosDocument::open(text.as_bytes()).expect("the fixture opens");
        let mut editor = DocumentEditor::new(Arc::new(doc));
        let r = |num: u32| ObjRef::new(num, 0);
        let (_, was) = editor.dictionary_at(r(5)).expect("the link");
        let entry = |editor: &DocumentEditor, key: &[u8]| {
            let (_, now) = editor.dictionary_at(r(5)).expect("the link");
            now.get(editor.intern(key)).cloned()
        };
        let page = |index: u32| Target::Page {
            index,
            view: DestKind::FitH { top: Some(40.0) },
        };

        assert!(editor.set_link_target(r(5), &page(1)));
        let fit_h = Object::Name(editor.intern(b"FitH"));
        let there = Object::Array(vec![Object::Ref(r(4)), fit_h, Object::Real(40.0)]);
        assert_eq!(entry(&editor, b"Dest"), Some(there));
        assert_eq!(entry(&editor, b"A"), None);
        assert_eq!(
            entry(&editor, b"PA"),
            was.get(editor.intern(b"PA")).cloned()
        );
        assert_eq!(entry(&editor, b"H"), was.get(editor.intern(b"H")).cloned());

        assert!(editor.set_link_target(r(5), &Target::Named(b"c".to_vec())));
        let named = Object::String(crate::object::PdfString::literal(b"c".to_vec()));
        assert_eq!(entry(&editor, b"Dest"), Some(named));

        assert!(editor.set_link_target(r(5), &Target::Uri("mailto:a@example.org".into())));
        assert_eq!(entry(&editor, b"Dest"), None);
        let Some(Object::Dict(action)) = entry(&editor, b"A") else {
            panic!("an action of its own");
        };
        assert!(!action.contains_key(editor.intern(b"Next")));
        assert_eq!(editor.changed_numbers(), [5]);

        // Nowhere, what cannot be written, and what is no link.
        let kept = editor.dictionary_at(r(5));
        for target in [
            page(2),
            Target::Named(b"b".to_vec()),
            Target::Named(Vec::new()),
            Target::Uri(String::new()),
        ] {
            assert!(!editor.set_link_target(r(5), &target), "{target:?}");
        }
        for other in [7, 4, 99] {
            assert!(!editor.set_link_target(r(other), &page(0)), "{other}");
        }
        assert_eq!(editor.dictionary_at(r(5)), kept);
        assert_eq!(editor.changed_numbers(), [5]);
        // Counted as the editor has them.
        assert!(editor.delete_page(0));
        assert!(!editor.set_link_target(r(5), &page(1)));
        assert!(editor.set_link_target(r(5), &page(0)));
        let Some(Object::Array(there)) = entry(&editor, b"Dest") else {
            panic!("a destination");
        };
        assert_eq!(there.first(), Some(&Object::Ref(r(4))));
    }

    /// No link is added where its target is no IRI, its quads are none or not
    /// numbers, or its page is missing.
    #[test]
    fn an_unwritable_link_is_refused() {
        let mut editor = editor();
        let quad = [[0.0, 0.0, 10.0, 0.0, 10.0, 10.0, 0.0, 10.0]];
        assert!(editor
            .add_uri_link(0, &quad, "https://b\u{fffd}cher.example/")
            .is_none());
        assert!(editor
            .add_uri_link(0, &quad, "https://example.com/\u{7}")
            .is_none());
        assert!(editor.add_uri_link(0, &quad, "").is_none());
        assert!(editor
            .add_uri_link(0, &[], "https://example.com/")
            .is_none());
        let lost = [[f64::NAN, 0.0, 10.0, 0.0, 10.0, 10.0, 0.0, 10.0]];
        assert!(editor
            .add_uri_link(0, &lost, "https://example.com/")
            .is_none());
        assert!(editor
            .add_uri_link(3, &quad, "https://example.com/")
            .is_none());
        assert_eq!(editor.link_regions(0), Some(Vec::new()), "nothing added");
    }

    /// A link whose `/QuadPoints` are absent, not a whole number of
    /// quadrilaterals or reach outside its `/Rect` is live over its `/Rect`;
    /// one with no usable rectangle is live nowhere, and other subtypes are no
    /// links. Each entry may be an object of its own (7.3.10).
    #[test]
    fn a_link_without_usable_quads_is_live_over_its_rect() {
        let text = concat!(
            "%PDF-1.7\n",
            "1 0 obj <</Type /Catalog /Pages 2 0 R>>\nendobj\n",
            "2 0 obj <</Type /Pages /Kids [3 0 R] /Count 1>>\nendobj\n",
            "3 0 obj <</Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Annots [",
            "<</Subtype /Link /Rect [10 10 0 0]>> ",
            "<</Subtype /Link /Rect [20 20 30 30] /QuadPoints [20 20 30 20 30 30]>> ",
            "<</Subtype /Link /Rect [40 40 50 50] /QuadPoints [40 40 60 40 60 50 40 50]>> ",
            "<</Subtype /Link /Rect [0 0 x 5]>> ",
            "<</Subtype /Square /Rect [0 0 5 5]>> 4 0 R ",
            "<</Subtype 6 0 R /Rect [80 80 7 0 R 90]>>]>>\nendobj\n",
            "4 0 obj <</Subtype /Link /Rect [60 60 70 70] /QuadPoints 5 0 R>>\nendobj\n",
            "5 0 obj [61 61 69 61 69 69 8 0 R 69]\nendobj\n",
            "6 0 obj /Link\nendobj\n",
            "7 0 obj 95\nendobj\n",
            "8 0 obj 61\nendobj\n",
            "trailer <</Root 1 0 R>>\n",
        );
        let doc = CosDocument::open(text.as_bytes().to_vec()).expect("it opens");
        let editor = DocumentEditor::new(Arc::new(doc));
        let rect = |x0: f64, y0: f64, x1: f64, y1: f64| [(x0, y0), (x1, y0), (x1, y1), (x0, y1)];
        assert_eq!(
            editor.link_regions(0),
            Some(vec![
                rect(0.0, 0.0, 10.0, 10.0),
                rect(20.0, 20.0, 30.0, 30.0),
                rect(40.0, 40.0, 50.0, 50.0),
                [(61.0, 61.0), (69.0, 61.0), (69.0, 69.0), (61.0, 69.0)],
                rect(80.0, 80.0, 95.0, 90.0),
            ])
        );
    }
}
