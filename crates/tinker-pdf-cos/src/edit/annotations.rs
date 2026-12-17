//! Adding annotations to a page and flattening them into its content, and
//! the regions a page's links already make live.

use super::{without, DocumentEditor};
use crate::dest::{is_writable_uri, no_border, uri_action};
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::pages::Rect;

/// 12.5.5's algorithm, reduced to the scale and offset a `cm` needs.
///
/// The transformed bounding box is fitted to the rectangle. A form with no box
/// is drawn where its own matrix puts it, which is what a viewer does with one.
fn fit(bbox: Option<Rect>, matrix: [f64; 6], rect: Rect) -> (f64, f64, f64, f64) {
    let Some(bbox) = bbox.filter(|b| !b.is_empty()) else {
        return (1.0, 1.0, 0.0, 0.0);
    };

    let corners = [
        (bbox.x0, bbox.y0),
        (bbox.x1, bbox.y0),
        (bbox.x1, bbox.y1),
        (bbox.x0, bbox.y1),
    ];
    let mapped: Vec<(f64, f64)> = corners
        .iter()
        .map(|(x, y)| {
            (
                matrix[0] * x + matrix[2] * y + matrix[4],
                matrix[1] * x + matrix[3] * y + matrix[5],
            )
        })
        .collect();

    let (mut x0, mut y0) = mapped[0];
    let (mut x1, mut y1) = mapped[0];
    for (x, y) in &mapped {
        x0 = x0.min(*x);
        y0 = y0.min(*y);
        x1 = x1.max(*x);
        y1 = y1.max(*y);
    }

    let (dx, dy) = (x1 - x0, y1 - y0);
    if dx <= f64::EPSILON || dy <= f64::EPSILON {
        return (1.0, 1.0, 0.0, 0.0);
    }

    let sx = (rect.x1 - rect.x0) / dx;
    let sy = (rect.y1 - rect.y0) / dy;
    (sx, sy, rect.x0 - x0 * sx, rect.y0 - y0 * sy)
}

impl DocumentEditor {
    /// Draws a page's annotations into its content and removes them (12.5.5).
    ///
    /// Flattening is what makes an annotation permanent: a filled form or a
    /// highlight stops being a separate object a viewer may choose not to
    /// draw, or a user may delete. Only annotations with a normal appearance
    /// are flattened — one without has nothing to draw, and inventing
    /// something for it is the appearance synthesizer's job, not this.
    ///
    /// Returns how many were flattened.
    pub fn flatten_annotations(&mut self, page: u32) -> Option<usize> {
        let reference = self.page_ref(page)?;
        let Some(Object::Dict(dict)) = self.get(reference) else {
            return None;
        };

        let annots_key = self.intern(b"Annots");
        let list: Vec<Object> = match dict.get(annots_key) {
            Some(Object::Array(items)) => items.clone(),
            Some(Object::Ref(r)) => self
                .get(*r)
                .and_then(|o| o.as_array().map(<[Object]>::to_vec))
                .unwrap_or_default(),
            _ => return Some(0),
        };

        let mut painted = Vec::new();
        let mut names = Vec::new();
        let mut count = 0usize;

        for entry in &list {
            let Some(annot) = entry
                .as_objref()
                .and_then(|r| self.get(r))
                .and_then(|o| o.as_dict().cloned())
            else {
                continue;
            };

            // 12.5.3: hidden and no-view annotations are not on the page, so
            // flattening must not put them there.
            let flags = annot.get_int(self.intern(b"F")).unwrap_or(0);
            if flags & 2 != 0 || flags & 32 != 0 {
                continue;
            }

            let Some(rect) = self
                .doc
                .resolve_key(&annot, self.intern(b"Rect"))
                .as_array()
                .and_then(Rect::from_array)
            else {
                continue;
            };
            let Some(form) = self.normal_appearance(&annot) else {
                continue;
            };

            // 12.5.5 maps the form's bounding box onto the rectangle. The
            // synthesizer writes them equal, and a form from elsewhere may
            // not, so the scale is computed rather than assumed.
            let (bbox, matrix) = self.appearance_box(form);
            let (sx, sy, tx, ty) = fit(bbox, matrix, rect);

            let name = format!("TpdfFlat{count}");
            names.push((name.clone(), form));
            painted.push(format!("q {sx} 0 0 {sy} {tx} {ty} cm /{name} Do Q\n"));
            count += 1;
        }

        if count == 0 {
            return Some(0);
        }

        // The appearances become ordinary XObject resources of the page.
        let Some(Object::Dict(mut dict)) = self.get(reference) else {
            return None;
        };
        let resources_key = Name::RESOURCES;
        let mut resources = self
            .doc
            .resolve_key(&dict, resources_key)
            .as_dict()
            .cloned()
            .unwrap_or_default();
        let xobject_key = self.intern(b"XObject");
        let mut xobjects = resources
            .get_dict(xobject_key)
            .cloned()
            .unwrap_or_else(Dict::new);
        for (name, form) in names {
            xobjects.insert(self.intern(name.as_bytes()), Object::Ref(form));
        }
        resources.insert(xobject_key, Object::Dict(xobjects));
        dict.insert(resources_key, Object::Dict(resources));

        // The annotations go: a flattened one that stayed would be drawn
        // twice, once as content and once as itself.
        dict = without(&dict, annots_key);
        self.put(reference, Object::Dict(dict));

        self.append_content(page, painted.concat().as_bytes());
        Some(count)
    }

    /// The `/AP` `/N` stream of an annotation, when it has one.
    fn normal_appearance(&self, annot: &Dict) -> Option<ObjRef> {
        let ap = self.doc.resolve_key(annot, self.intern(b"AP"));
        let normal = ap.as_dict()?.get(self.intern(b"N"))?.clone();
        match normal {
            Object::Ref(r) => {
                let object = self.get(r)?;
                let dict = object.as_dict()?;
                if dict.get(self.intern(b"BBox")).is_some() {
                    return Some(r);
                }
                // A dictionary of states: the one `/AS` names.
                let state = annot.get_name(self.intern(b"AS"))?;
                dict.get_ref(state)
            }
            Object::Dict(states) => {
                let state = annot.get_name(self.intern(b"AS"))?;
                states.get_ref(state)
            }
            _ => None,
        }
    }

    /// An appearance stream's `/BBox` and `/Matrix`.
    fn appearance_box(&self, form: ObjRef) -> (Option<Rect>, [f64; 6]) {
        let Some(object) = self.get(form) else {
            return (None, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
        };
        let Some(dict) = object.as_dict() else {
            return (None, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
        };

        let bbox = self
            .doc
            .resolve_key(dict, self.intern(b"BBox"))
            .as_array()
            .and_then(Rect::from_array);

        let matrix = self
            .doc
            .resolve_key(dict, self.intern(b"Matrix"))
            .as_array()
            .map(|a| a.iter().filter_map(Object::as_number).collect::<Vec<f64>>())
            .filter(|v| v.len() >= 6 && v.iter().all(|x| x.is_finite()))
            .map(|v| [v[0], v[1], v[2], v[3], v[4], v[5]])
            .unwrap_or([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

        (bbox, matrix)
    }

    /// Adds an annotation to a page (12.5).
    ///
    /// An appearance stream is synthesized and attached unless the dictionary
    /// already carries an `/AP`, because an annotation without one looks like
    /// whatever the viewer decides and prints like nothing at all. Passing an
    /// `/AP` in keeps it untouched; [`crate::appearance::synthesize`] is what
    /// gets called otherwise, and the subtypes it declines are left bare.
    pub fn add_annotation(&mut self, page: u32, annotation: Dict) -> Option<ObjRef> {
        let reference = self.page_ref(page)?;
        let Some(Object::Dict(mut dict)) = self.get(reference) else {
            return None;
        };

        let mut annotation = annotation;
        let ap = self.intern(b"AP");
        if !annotation.contains_key(ap) {
            if let Some(stream) = crate::appearance::synthesize(&self.doc, &annotation) {
                let form = self.allocate();
                self.put_stream(form, stream);
                let mut states = Dict::new();
                states.insert(self.intern(b"N"), Object::Ref(form));
                annotation.insert(ap, Object::Dict(states));
            }
        }

        let annot_ref = self.allocate();
        self.put(annot_ref, Object::Dict(annotation));

        let annots = self.intern(b"Annots");
        // /Annots may be direct or indirect; both are read, and the result is
        // written back directly, which is always legal.
        let mut list: Vec<Object> = match dict.get(annots) {
            Some(Object::Array(items)) => items.clone(),
            Some(Object::Ref(r)) => self
                .get(*r)
                .and_then(|o| o.as_array().map(<[Object]>::to_vec))
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        list.push(Object::Ref(annot_ref));
        dict.insert(annots, Object::Array(list));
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
    /// `/URI` one.
    ///
    /// `None`, and nothing added, where the page does not exist, no quad is
    /// given, a corner is not a finite number, or `uri` is no URI a `/URI`
    /// carries ([`crate::dest::is_writable_uri`]: 7-bit ASCII, no control
    /// character, not empty).
    pub fn add_uri_link(&mut self, page: u32, quads: &[[f64; 8]], uri: &str) -> Option<ObjRef> {
        self.page_ref(page)?;
        if quads.is_empty()
            || !quads.iter().flatten().all(|value| value.is_finite())
            || !is_writable_uri(uri)
        {
            return None;
        }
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
        let action = uri_action(self.doc.names_table(), uri);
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

    /// No link is added where its URI is none a `/URI` carries, its quads are
    /// none or not numbers, or its page is missing.
    #[test]
    fn an_unwritable_link_is_refused() {
        let mut editor = editor();
        let quad = [[0.0, 0.0, 10.0, 0.0, 10.0, 10.0, 0.0, 10.0]];
        assert!(editor
            .add_uri_link(0, &quad, "https://b\u{fc}cher.example/")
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
