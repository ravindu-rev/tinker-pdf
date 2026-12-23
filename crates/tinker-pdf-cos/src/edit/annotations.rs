//! Adding annotations to a page and flattening them into its content, where its
//! links go, and the regions they already make live.

use std::collections::BTreeMap;

use super::looks::Look;
use super::{without, DocumentEditor, StampPlacement};
use crate::appearance::{painted_by, unsaid, Appearance, Matrix, Turned};
use crate::build::{BlendMode, Target};
use crate::dest::{no_border, uri_action, DestKind};
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::on_page;
use crate::pages::{self, Rect};
use crate::resolve::Resolve;
use crate::write::StreamData;

impl DocumentEditor {
    /// Draws a page's annotations into its content and removes them (12.5.5).
    ///
    /// Flattening is what makes an annotation permanent: a filled form or a
    /// highlight stops being a separate object a viewer may choose not to
    /// draw, or a user may delete. What is drawn is what the page shows of
    /// each when it is viewed — its normal appearance, where 12.5.5 puts it
    /// and, with `NoRotate` set, upright on a page that is turned, in the
    /// layer the annotation is in (8.11.3.3). One that is hidden, a pop-up or
    /// without an appearance draws nothing: inventing something for it is the
    /// appearance synthesizer's job, not this.
    ///
    /// They are drawn over the page as a stamp is ([`DocumentEditor::stamp`]): the
    /// page's own content streams stay the objects they were, what they leave open or
    /// changed reaches no appearance, and the page's resources, its own or those it
    /// inherits, are kept beside the appearances under names none of them has. One
    /// whose annotation has a `/BM` is painted in that blend mode, as the transparency
    /// group it is (ISO 32000-2 12.5.5): a graphics state of the page's selects the
    /// mode, and a form that does not say it is a group is copied into one that does.
    ///
    /// Returns how many were flattened.
    pub fn flatten_annotations(&mut self, page: u32) -> Option<usize> {
        let reference = self.page_ref(page)?;
        let Some(Object::Dict(dict)) = self.get(reference) else {
            return None;
        };

        let annots_key = self.intern(b"Annots");
        let list = self.annotations_of(&dict);
        let media = self.page_box(page)?;
        let rotate = self.intern(b"Rotate");
        let turn = self.inherited(&dict, rotate, Object::as_int).unwrap_or(0);
        let turn = pages::normalize_rotation(turn);

        let mut shown: Vec<on_page::Appearance> = Vec::new();
        let mut modes: Vec<BlendMode> = Vec::new();
        let mut painted = BTreeMap::new();
        for entry in &list {
            let annotation = Resolve::resolve(self, entry);
            let look = annotation
                .as_dict()
                .and_then(|annotation| on_page::appearance(self, annotation, turn));
            let Some(mut look) = look else {
                continue;
            };
            let blends = look.mode != BlendMode::Normal;
            let by = painted_by(self, look.form, look.matrix, blends);
            look.form = match painted.get(&by) {
                Some(form) => *form,
                None => {
                    let Some(form) = self.painted(look.form, look.matrix, media, blends) else {
                        continue;
                    };
                    painted.insert(by, form);
                    form
                }
            };
            if blends && !modes.contains(&look.mode) {
                modes.push(look.mode);
            }
            shown.push(look);
        }
        if shown.is_empty() {
            return Some(0);
        }

        // The appearances become ordinary XObject resources of the page, beside
        // whatever the page draws with already, what each is painted in beside
        // `Normal` a graphics state of it, and the layers they are in properties of
        // it.
        let forms = shown.iter().map(|shown| Object::Ref(shown.form)).collect();
        let names = self.add_resources(page, b"XObject", b"TpdfFlat", forms)?;
        let state = |mode: &BlendMode| on_page::blend_state(*mode, |name| self.intern(name));
        let states: Vec<Object> = modes.iter().map(state).collect();
        let states = self.add_resources(page, b"ExtGState", b"TpdfBlend", states)?;
        let layers: Vec<Object> = shown.iter().filter_map(|s| s.layer.clone()).collect();
        let layers = self.add_resources(page, b"Properties", b"TpdfLayer", layers)?;
        let mut layers = layers.iter().map(Vec::as_slice);
        let mut content = Vec::new();
        for (shown, name) in shown.iter().zip(&names) {
            let state = modes.iter().position(|mode| *mode == shown.mode);
            let state = state.and_then(|state| states.get(state));
            let layer = shown.layer.as_ref().and_then(|_| layers.next());
            let state = state.map(Vec::as_slice);
            on_page::draw(&mut content, &shown.matrix, name, state, layer);
        }
        self.run_beside(reference, &content, StampPlacement::Over)?;

        // The annotations go: a flattened one that stayed would be drawn
        // twice, once as content and once as itself.
        if let Some(Object::Dict(dict)) = self.get(reference) {
            self.put(reference, Object::Dict(without(&dict, annots_key)));
        }
        Some(names.len())
    }

    /// The form that paints in `region`, `placed` there, what the appearance `form` does
    /// where the content of a page or of a form draws it, as a `group` or not: `form`
    /// where it says all of itself that takes ([`unsaid`]), and else a copy that does. The
    /// form itself stays as it is, for whatever else draws it.
    ///
    /// `None` for one that nothing is seen of, or that cannot be read.
    pub(super) fn painted(
        &mut self,
        form: ObjRef,
        placed: Matrix,
        region: Rect,
        group: bool,
    ) -> Option<ObjRef> {
        let unsaid = unsaid(self, form, placed, region, group)?;
        if unsaid.is_empty() {
            return Some(form);
        }
        let mut dict = self.get(form)?.as_dict()?.clone();
        for (key, value) in unsaid {
            dict.insert(key, value);
        }
        let data = self.stored_data(form).ok()??;
        let copy = self.allocate();
        self.put_stream_stated(copy, StreamData { dict, data });
        self.record_copy(copy, form);
        Some(copy)
    }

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
    pub fn add_annotation(&mut self, page: u32, annotation: Dict) -> Option<ObjRef> {
        self.added(page, annotation, None, Self::put)
    }

    /// [`DocumentEditor::add_annotation`] for a dictionary whose numbers are its
    /// caller's own, each of which is written as it is given
    /// ([`DocumentEditor::put_stated`]), and for one that stands `turned`, as
    /// [`DocumentEditor::update_annotation`] has it.
    ///
    /// `None`, with nothing added, for a page there is not, and for a `turned` that one
    /// refuses.
    pub fn add_annotation_stated(
        &mut self,
        page: u32,
        annotation: Dict,
        turned: Option<Turned>,
    ) -> Option<ObjRef> {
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
    /// The window shows the note of the pop-up's parent — `/T`, `/M`,
    /// `/Contents`, in `/C` — by the design `docs/design/annotation-looks.md`
    /// states. 12.5.6.14 has a pop-up have no appearance stream, so
    /// nothing is added to the annotation, which is not changed: this is for a
    /// page that shows its notes open, on paper or in a copy.
    ///
    /// Returns `None`, changing nothing, for a `popup` that is not a pop-up
    /// annotation, a `/Rect` that is not one, an entry of the note that is
    /// malformed, and text the window's font has no character for.
    pub fn add_popup_window(&mut self, popup: ObjRef) -> Option<ObjRef> {
        let object = self.get(popup)?;
        let dict = object.as_dict()?;
        if dict.get_name(self.intern(b"Subtype")) != Some(self.intern(b"Popup")) {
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
    pub fn add_image_stamp(
        &mut self,
        page: u32,
        annotation: Dict,
        image: ObjRef,
    ) -> Option<ObjRef> {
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
        let look = Look::Drawn(Some(look), None);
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
        let (reference, mut dict) = self.page_dict(page)?;
        let added = self.add_with_look(annotation, look, put);
        // Written back directly, which is always legal.
        let mut list = self.annotations_of(&dict);
        list.push(Object::Ref(added));
        dict.insert(self.intern(b"Annots"), Object::Array(list));
        self.put(reference, Object::Dict(dict));
        self.whereabouts.insert(added.num, reference);
        Some(added)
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
    pub fn add_uri_link(&mut self, page: u32, quads: &[[f64; 8]], uri: &str) -> Option<ObjRef> {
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
    pub fn set_link_target(&mut self, r: ObjRef, target: &Target) -> bool {
        let Some((r, link)) = self.dictionary_at(r) else {
            return false;
        };
        let subtype = Resolve::resolve_key(self, &link, self.intern(b"Subtype"));
        if subtype.as_name() != Some(self.intern(b"Link")) || !target.is_writable() {
            return false;
        }
        let own = match target {
            // The page alone, for one page not to cost a list of them all.
            Target::Page { index, view } => self.page_ref(*index).map(|page| {
                let view = *view;
                (Target::Page { index: 0, view }, vec![page])
            }),
            other => Some((other.clone(), Vec::new())),
        };
        let Some((target, pages)) = own else {
            return false;
        };
        let live = match &target {
            Target::Named(name) if self.has_named_destination(name) => {
                BTreeMap::from([(name.clone(), (0, DestKind::Fit))])
            }
            _ => BTreeMap::new(),
        };
        let keys = [self.intern(b"A"), self.intern(b"Dest")];
        let mut link = keys.iter().fold(link, |link, key| without(&link, *key));
        target.write(self.doc.names_table(), &pages, &live, &mut link);
        let goes = keys.iter().any(|key| link.contains_key(*key));
        if goes {
            self.put_stated(r, Object::Dict(link));
        }
        goes
    }

    /// The regions a page's link annotations make live, as this editor has
    /// the page — a link it added among them — each a quadrilateral's four
    /// corners in default user space: a link's `/QuadPoints`, where it has a
    /// whole number of quadrilaterals of finite numbers inside its `/Rect`,
    /// and its `/Rect` otherwise, which is what 12.5.6.5 has a reader use when
    /// `/QuadPoints` is absent or has a corner outside it. A link with no
    /// rectangle a reader can use makes nothing live.
    ///
    /// `None` where the page does not exist.
    #[must_use]
    pub fn link_regions(&self, page: u32) -> Option<Vec<[(f64, f64); 4]>> {
        let reference = self.page_ref(page)?;
        let Some(Object::Dict(dict)) = self.get(reference) else {
            return None;
        };
        let resolved = |object: Option<&Object>| -> Option<Object> {
            match object? {
                Object::Ref(r) => self.get(*r),
                other => Some(other.clone()),
            }
        };
        let Some(Object::Array(entries)) = resolved(dict.get(self.intern(b"Annots"))) else {
            return Some(Vec::new());
        };
        let (subtype, link) = (self.intern(b"Subtype"), self.intern(b"Link"));
        let (rect_key, quads_key) = (self.intern(b"Rect"), self.intern(b"QuadPoints"));
        let mut regions = Vec::new();
        for entry in &entries {
            let Some(Object::Dict(annot)) = resolved(Some(entry)) else {
                continue;
            };
            if annot.get_name(subtype) != Some(link) {
                continue;
            }
            let Some(rect) = resolved(annot.get(rect_key))
                .as_ref()
                .and_then(Object::as_array)
                .and_then(Rect::from_array)
            else {
                continue;
            };
            let inside =
                |x: f64, y: f64| rect.x0 <= x && x <= rect.x1 && rect.y0 <= y && y <= rect.y1;
            let points: Option<Vec<f64>> = resolved(annot.get(quads_key))
                .as_ref()
                .and_then(Object::as_array)
                .and_then(|values| values.iter().map(Object::as_number).collect());
            let usable = points.filter(|points| {
                !points.is_empty()
                    && points.len() % 8 == 0
                    && points.chunks_exact(2).all(|corner| match *corner {
                        [x, y] => x.is_finite() && y.is_finite() && inside(x, y),
                        _ => false,
                    })
            });
            match usable {
                Some(points) => {
                    regions.extend(points.chunks_exact(8).filter_map(|quad| match *quad {
                        [x1, y1, x2, y2, x3, y3, x4, y4] => {
                            Some([(x1, y1), (x2, y2), (x3, y3), (x4, y4)])
                        }
                        _ => None,
                    }))
                }
                None => regions.push([
                    (rect.x0, rect.y0),
                    (rect.x1, rect.y0),
                    (rect.x1, rect.y1),
                    (rect.x0, rect.y1),
                ]),
            }
        }
        Some(regions)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::build::DocumentBuilder;
    use crate::doc::CosDocument;
    use crate::written_support::authored;

    fn editor() -> DocumentEditor {
        let mut builder = DocumentBuilder::new();
        builder.add_page(200.0, 100.0, |_| {});
        DocumentEditor::new(Arc::new(authored("a blank page", builder.finish())))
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
    /// links.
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
            "<</Subtype /Square /Rect [0 0 5 5]>> 4 0 R]>>\nendobj\n",
            "4 0 obj <</Subtype /Link /Rect [60 60 70 70] /QuadPoints 5 0 R>>\nendobj\n",
            "5 0 obj [61 61 69 61 69 69 61 69]\nendobj\n",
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
            ])
        );
    }
}
