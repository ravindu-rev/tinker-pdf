//! Flattening annotations into the content of their page, and what painting
//! appearances in content takes (12.5.5).

use std::collections::BTreeMap;

use super::{without, DocumentEditor, StampPlacement};
use crate::appearance::{painted_by, unsaid, Matrix, PaintedBy};
use crate::build::BlendMode;
use crate::name::Name;
use crate::object::{ObjRef, Object};
use crate::on_page::{self, Appearance};
use crate::pages::{self, Rect};
use crate::resolve::Resolve;
use crate::write::StreamData;

/// What the names begin with that content paints appearances by, selects the graphics
/// states of their blend modes by, and draws in their layers by.
pub(super) const FORMS: &[u8] = b"TpdfFlat";
pub(super) const STATES: &[u8] = b"TpdfBlend";
const LAYERS: &[u8] = b"TpdfLayer";

/// Appearances for content to paint, one over another.
#[derive(Default)]
pub(super) struct Painting {
    /// Each, its form the one it is painted by.
    shown: Vec<Appearance>,
    /// The blend modes they are painted in that are not `Normal`.
    modes: Vec<BlendMode>,
    /// What each form is painted by.
    painted: BTreeMap<PaintedBy, ObjRef>,
}

impl Painting {
    pub(super) fn is_empty(&self) -> bool {
        self.shown.is_empty()
    }

    /// Adds `shown`, painted by what `paint` makes of its form, as a transparency group or
    /// not (ISO 32000-2 12.5.5): asked once for all the appearances that are painted `by`
    /// the same ([`paints`]). Where that is nothing, nothing is seen of the appearance and
    /// nothing is added.
    pub(super) fn add(
        &mut self,
        by: PaintedBy,
        mut shown: Appearance,
        paint: impl FnOnce(&Appearance, bool) -> Option<ObjRef>,
    ) {
        let (_, group, _) = by;
        let painted = match self.painted.get(&by) {
            Some(form) => Some(*form),
            None => paint(&shown, group),
        };
        let Some(form) = painted else {
            return;
        };
        self.painted.insert(by, form);
        shown.form = form;
        if group && !self.modes.contains(&shown.mode) {
            self.modes.push(shown.mode);
        }
        self.shown.push(shown);
    }

    /// The form each is painted by.
    pub(super) fn forms(&self) -> Vec<Object> {
        let forms = self.shown.iter().map(|shown| Object::Ref(shown.form));
        forms.collect()
    }

    /// A graphics state for each blend mode, which selects it (8.4.5).
    pub(super) fn states(&self, intern: impl Fn(&[u8]) -> Name) -> Vec<Object> {
        let state = |mode: &BlendMode| on_page::blend_state(*mode, &intern);
        self.modes.iter().map(state).collect()
    }

    /// The layer of each that is in one (8.11.3.3).
    fn layers(&self) -> Vec<Object> {
        let layers = self.shown.iter().filter_map(|shown| shown.layer.clone());
        layers.collect()
    }

    /// The content that paints them, each by its own of `forms`' names, in its own of
    /// `states`' and of `layers`': the resources that [`Painting::forms`],
    /// [`Painting::states`] and [`Painting::layers`] are.
    pub(super) fn content(
        &self,
        forms: &[Vec<u8>],
        states: &[Vec<u8>],
        layers: &[Vec<u8>],
    ) -> Vec<u8> {
        let mut layers = layers.iter().map(Vec::as_slice);
        let mut content = Vec::new();
        for (shown, name) in self.shown.iter().zip(forms) {
            let state = self.modes.iter().position(|mode| *mode == shown.mode);
            let state = state.and_then(|state| states.get(state));
            let state = state.map(Vec::as_slice);
            let layer = shown.layer.as_ref().and_then(|_| layers.next());
            on_page::draw(&mut content, &shown.matrix, name, state, layer);
        }
        content
    }
}

/// What `shown` is to be painted by, its form one of `doc`: a group where it is painted in
/// another blend mode than `Normal`.
pub(super) fn paints(doc: &dyn Resolve, shown: &Appearance) -> PaintedBy {
    let blends = shown.mode != BlendMode::Normal;
    painted_by(doc, shown.form, shown.matrix, blends)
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
        let (reference, dict) = self.page_dict(page)?;
        let annots_key = self.intern(b"Annots");
        let list = self.annotations_of(&dict);
        let media = self.page_box(page)?;
        let rotate = self.intern(b"Rotate");
        let turn = self.inherited(&dict, rotate, Object::as_int).unwrap_or(0);
        let turn = pages::normalize_rotation(turn);

        let mut painting = Painting::default();
        for entry in &list {
            let annotation = Resolve::resolve(self, entry);
            let shown = annotation
                .as_dict()
                .and_then(|annotation| on_page::appearance(self, annotation, turn));
            let Some(shown) = shown else {
                continue;
            };
            painting.add(paints(self, &shown), shown, |shown, group| {
                self.painted(shown.form, shown.matrix, media, group)
            });
        }
        if painting.is_empty() {
            return Some(0);
        }

        // The appearances become ordinary XObject resources of the page, beside
        // whatever the page draws with already, what each is painted in beside
        // `Normal` a graphics state of it, and the layers they are in properties of
        // it.
        let names = self.add_resources(page, b"XObject", FORMS, painting.forms())?;
        let states = painting.states(|name| self.intern(name));
        let states = self.add_resources(page, b"ExtGState", STATES, states)?;
        let layers = self.add_resources(page, b"Properties", LAYERS, painting.layers())?;
        let content = painting.content(&names, &states, &layers);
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
}
