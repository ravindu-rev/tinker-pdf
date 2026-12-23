//! Adding annotations to a page and flattening them into its content, and
//! the regions a page's links already make live.

use std::collections::BTreeMap;

use super::{without, DocumentEditor, StampPlacement};
use crate::appearance::{painted_by, unsaid, Appearance, Drawn, Matrix};
use crate::build::BlendMode;
use crate::dest::{no_border, uri_action};
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::on_page;
use crate::pages::{self, Rect};
use crate::resolve::Resolve;
use crate::write::{StreamData, Written};

/// Points the references of `object` to a key of `own` at what it is now.
fn redirect(object: &mut Object, own: &BTreeMap<ObjRef, ObjRef>) {
    match object {
        Object::Ref(r) => *r = own.get(r).copied().unwrap_or(*r),
        Object::Array(items) => items.iter_mut().for_each(|item| redirect(item, own)),
        Object::Dict(dict) => redirect_all(dict, own),
        _ => {}
    }
}

/// [`redirect`] for every value of `dict`.
fn redirect_all(dict: &mut Dict, own: &BTreeMap<ObjRef, ObjRef>) {
    dict.values_mut().for_each(|value| redirect(value, own));
}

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
    fn painted(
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
        self.added(page, annotation, Self::put)
    }

    /// [`DocumentEditor::add_annotation`] for a dictionary whose numbers are its
    /// caller's own: each is written as it is given
    /// ([`DocumentEditor::put_stated`]).
    pub fn add_annotation_stated(&mut self, page: u32, annotation: Dict) -> Option<ObjRef> {
        self.added(page, annotation, Self::put_stated)
    }

    /// Adds `annotation` to a page with the appearance it is given, written by
    /// `put`.
    fn added(
        &mut self,
        page: u32,
        annotation: Dict,
        put: fn(&mut Self, ObjRef, Object),
    ) -> Option<ObjRef> {
        self.page_dict(page)?;
        let look = if annotation.contains_key(self.intern(b"AP")) {
            None
        } else {
            crate::appearance::appearance_of(self, &annotation)
        };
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

    /// Writes a form XObject [`crate::appearance`] drew, with the objects it brings
    /// with it, and returns it.
    pub fn add_drawn(&mut self, drawn: Drawn) -> ObjRef {
        let Drawn { mut form, objects } = drawn;
        let own: BTreeMap<ObjRef, ObjRef> = objects
            .iter()
            .map(|(before, _)| (*before, self.allocate()))
            .collect();
        for (before, mut object) in objects {
            match &mut object {
                Written::Object(object) => redirect(object, &own),
                Written::Stream(stream) => redirect_all(&mut stream.dict, &own),
            }
            let after = own.get(&before).copied().unwrap_or(before);
            match object {
                Written::Object(object) => self.put(after, object),
                Written::Stream(stream) => self.put_stream(after, stream),
            }
        }
        redirect_all(&mut form.dict, &own);
        let written = self.allocate();
        self.put_stream(written, form);
        written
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
        self.append_annotation(page, annotation, Some(look), Self::put)
    }

    /// Page `page`'s reference and dictionary, as this editor has them.
    fn page_dict(&self, page: u32) -> Option<(ObjRef, Dict)> {
        let reference = self.page_ref(page)?;
        match self.get(reference) {
            Some(Object::Dict(dict)) => Some((reference, dict)),
            _ => None,
        }
    }

    /// The entries of a page's `/Annots`, which is an array or refers to one.
    fn annotations_of(&self, page: &Dict) -> Vec<Object> {
        let list = Resolve::resolve_key(self, page, self.intern(b"Annots"));
        list.as_array().map(<[Object]>::to_vec).unwrap_or_default()
    }

    /// Writes `annotation` as an object of its own at the end of the page's
    /// `/Annots`, by `put`, with `look`, where there is one, as its `/AP`.
    fn append_annotation(
        &mut self,
        page: u32,
        mut annotation: Dict,
        look: Option<Appearance>,
        put: fn(&mut Self, ObjRef, Object),
    ) -> Option<ObjRef> {
        let (reference, mut dict) = self.page_dict(page)?;
        if let Some(Appearance { normal, rollover }) = look {
            let mut states = Dict::new();
            for (key, drawn) in [(b"N", Some(normal)), (b"R", rollover)] {
                if let Some(drawn) = drawn {
                    let form = self.add_drawn(drawn);
                    states.insert(self.intern(key), Object::Ref(form));
                }
            }
            annotation.insert(self.intern(b"AP"), Object::Dict(states));
        }

        let annot_ref = self.allocate();
        put(self, annot_ref, Object::Dict(annotation));

        // Written back directly, which is always legal.
        let mut list = self.annotations_of(&dict);
        list.push(Object::Ref(annot_ref));
        dict.insert(self.intern(b"Annots"), Object::Array(list));
        self.put(reference, Object::Dict(dict));

        Some(annot_ref)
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
