//! Painting annotations in content as they are drawn on their page (12.5.5).

use std::collections::{BTreeMap, HashMap};

use super::stamp::form_dict;
use super::DocumentEditor;
use crate::appearance::{covering, painted_by, unsaid, Matrix, PaintedBy, IDENTITY};
use crate::build::BlendMode;
use crate::object::{Dict, ObjRef, Object};
use crate::on_page::{self, Appearance};
use crate::pages::Rect;
use crate::resolve::Resolve;
use crate::write::{write_name, StreamData};

/// What the names begin with that content paints appearances by, selects the graphics
/// states of their blend modes by, and puts them in layers by.
pub(super) const FORMS: &[u8] = b"TpdfFlat";
const STATES: &[u8] = b"TpdfBlend";
const LAYERS: &[u8] = b"TpdfLayer";

/// Appearances for content to paint, one over another.
#[derive(Default)]
pub(super) struct Painting {
    looks: Vec<Painted>,
    /// The forms they are painted by, each once, and where each is among them.
    forms: Vec<ObjRef>,
    at: HashMap<ObjRef, usize>,
    /// The blend modes some are painted in.
    modes: Vec<BlendMode>,
    /// The layers some are in, and where each that is an object is among them.
    layers: Vec<Object>,
    layer_at: HashMap<ObjRef, usize>,
    /// The layers that what is painted next is in, the outermost first.
    pub(super) within: Vec<usize>,
    /// What each form is painted by.
    painted: BTreeMap<PaintedBy, ObjRef>,
}

/// One of them.
struct Painted {
    /// Which of the painting's forms it is painted by.
    form: usize,
    /// What puts that where it is, after its own `/Matrix`.
    matrix: Matrix,
    /// Which of the modes it is painted in, where that is not `Normal`.
    mode: Option<usize>,
    /// Which of the layers it is in, the outermost first.
    within: Vec<usize>,
}

impl Painting {
    pub(super) fn is_empty(&self) -> bool {
        self.looks.is_empty()
    }

    /// Adds `shown`, painted by what `paint` makes of its form, as a transparency group or
    /// not (ISO 32000-2 12.5.5): asked once for all the appearances that are painted `by`
    /// the same ([`paints`]). Where that is nothing, nothing is seen of the appearance and
    /// nothing is added.
    ///
    /// It is in the layers that the painting has things `within`, and not in its own.
    pub(super) fn add(
        &mut self,
        by: PaintedBy,
        shown: &Appearance,
        paint: impl FnOnce(&Appearance, bool) -> Option<ObjRef>,
    ) {
        let (_, group, _) = by;
        let painted = match self.painted.get(&by) {
            Some(form) => Some(*form),
            None => paint(shown, group),
        };
        let Some(painted) = painted else {
            return;
        };
        self.painted.insert(by, painted);
        let next = self.forms.len();
        let form = *self.at.entry(painted).or_insert(next);
        if form == next {
            self.forms.push(painted);
        }
        let mode = group.then(|| {
            let known = self.modes.iter().position(|mode| *mode == shown.mode);
            known.unwrap_or_else(|| {
                self.modes.push(shown.mode);
                self.modes.len() - 1
            })
        });
        self.looks.push(Painted {
            form,
            matrix: shown.matrix,
            mode,
            within: self.within.clone(),
        });
    }

    /// Which of the painting's layers `layer` is: a group or a membership dictionary, or
    /// a reference to one.
    pub(super) fn layer(&mut self, layer: Object) -> usize {
        let next = self.layers.len();
        let at = match layer.as_objref() {
            Some(r) => *self.layer_at.entry(r).or_insert(next),
            None => next,
        };
        if at == next {
            self.layers.push(layer);
        }
        at
    }

    /// The content that paints them, by the names [`Painting::resources`] gives.
    pub(super) fn content(&self) -> Vec<u8> {
        let mut content = Vec::new();
        let mut open: &[usize] = &[];
        for look in &self.looks {
            if look.within != open {
                content.extend(b"EMC\n".repeat(open.len()));
                for layer in &look.within {
                    content.extend_from_slice(b"/OC ");
                    write_name(&mut content, &name(LAYERS, *layer));
                    content.extend_from_slice(b" BDC\n");
                }
                open = &look.within;
            }
            let state = look.mode.map(|mode| name(STATES, mode));
            let form = name(FORMS, look.form);
            on_page::draw(&mut content, &look.matrix, &form, state.as_deref(), None);
        }
        content.extend(b"EMC\n".repeat(open.len()));
        content
    }

    /// The resources that content has: the forms, with `other` beside them, a graphics
    /// state for each blend mode, which selects it (8.4.5), and the layers.
    pub(super) fn resources(&self, editor: &DocumentEditor, other: Option<(&str, ObjRef)>) -> Dict {
        let intern = |name: &[u8]| editor.intern(name);
        let states = self.modes.iter();
        let states = states.map(|mode| on_page::blend_state(*mode, intern));
        let forms = self.forms.iter().map(|form| Object::Ref(*form));
        let other = other.map(|(name, form)| (intern(name.as_bytes()), Object::Ref(form)));
        let named = |stem: &'static [u8], values: Vec<Object>| {
            let values = values.into_iter().enumerate();
            values.map(move |(at, value)| (intern(&name(stem, at)), value))
        };
        let forms = named(FORMS, forms.collect());
        let tables: [(&[u8], Dict); 3] = [
            (b"XObject", other.into_iter().chain(forms).collect()),
            (b"ExtGState", named(STATES, states.collect()).collect()),
            (b"Properties", named(LAYERS, self.layers.clone()).collect()),
        ];
        let tables = tables.into_iter().filter(|(_, table)| !table.is_empty());
        tables
            .map(|(category, table)| (intern(category), Object::Dict(table)))
            .collect()
    }
}

/// The name of the resource that is `at` among those whose names begin with `stem`.
fn name(stem: &[u8], at: usize) -> Vec<u8> {
    [stem, at.to_string().as_bytes()].concat()
}

/// What `shown` is to be painted by, its form one of `doc`: a group where it is painted in
/// another blend mode than `Normal`.
pub(super) fn paints(doc: &dyn Resolve, shown: &Appearance) -> PaintedBy {
    let blends = shown.mode != BlendMode::Normal;
    painted_by(doc, shown.form, shown.matrix, blends)
}

impl DocumentEditor {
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

    /// Writes the form that draws `painting` in `region`, all of it, which content then
    /// names by one name and that has the names of its own resources to itself.
    pub(super) fn painting_form(&mut self, painting: &Painting, region: Rect) -> ObjRef {
        // Its box is on no pixel of the region's, where it would cut off part of one.
        let Rect { x0, y0, x1, y1 } = covering(IDENTITY, region).unwrap_or(region);
        let resources = painting.resources(self, None);
        let dict = form_dict(self, &[x0, y0, x1, y1], None, resources);
        let form = self.allocate();
        let data = painting.content();
        self.put_stream_stated(form, StreamData { dict, data });
        form
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::looks::tests::editor;
    use crate::name::Name;

    /// What is painted one after another in the same layers is in one sequence a layer, a
    /// form has one name however often it is painted, and a layer that is an object has too.
    #[test]
    fn what_is_painted_is_in_its_layers_and_by_one_name_a_form() {
        let form = "<< /Type /XObject /Subtype /Form /BBox [0 0 9 9] /Resources << >> \
                    /Length 3 >>\nstream\n0 g\nendstream";
        let (_, mut editor) = editor(&[form, "<< /Type /OCG /Name (A) >>"]);
        let [form, group] = [4, 5].map(|num| ObjRef::new(num, 0));
        let mut painting = Painting::default();
        assert!(painting.is_empty());
        let own = painting.layer(Object::Ref(group));
        let held = painting.layer(Object::Dict(Dict::new()));
        assert_eq!(painting.layer(Object::Ref(group)), own);
        for (within, mode) in [
            (vec![], BlendMode::Normal),
            (vec![own], BlendMode::Multiply),
            (vec![own], BlendMode::Normal),
            (vec![own, held], BlendMode::Multiply),
            (vec![], BlendMode::Normal),
        ] {
            painting.within = within;
            let shown = Appearance {
                form,
                matrix: [1.0, 0.0, 0.0, 2.5, 0.0, -7.0],
                mode,
                layer: None,
                within: None,
            };
            painting.add(paints(&editor, &shown), &shown, |shown, group| {
                editor.painted(shown.form, shown.matrix, Rect::US_LETTER, group)
            });
        }
        let (plain, blended) = (
            "q 1 0 0 2.5 0 -7 cm /TpdfFlat0 Do Q\n",
            "q 1 0 0 2.5 0 -7 cm /TpdfBlend0 gs /TpdfFlat1 Do Q\n",
        );
        let (first, second) = ("/OC /TpdfLayer0 BDC\n", "/OC /TpdfLayer1 BDC\n");
        let content = String::from_utf8(painting.content()).expect("text");
        let expected = [
            plain,
            first,
            blended,
            plain,
            "EMC\n",
            first,
            second,
            blended,
            "EMC\nEMC\n",
            plain,
        ];
        assert_eq!(content, expected.concat());

        let resources = painting.resources(&editor, Some(("Page", ObjRef::new(3, 0))));
        let table = |category: &[u8]| {
            let table = resources.get_dict(editor.intern(category));
            let table = table.expect("its table").iter();
            let name = |key: &Name| editor.doc.name_bytes(*key).expect("a name").to_vec();
            table
                .map(|(key, value)| (String::from_utf8(name(key)).expect("text"), value.clone()))
                .collect::<Vec<_>>()
        };
        // The group that is blended is a copy of the form, and the only one.
        let [_, _, (_, Object::Ref(copy))] = table(b"XObject")[..] else {
            panic!("the page and two forms: {:?}", table(b"XObject"));
        };
        assert_ne!(copy, form);
        let forms = [
            ("Page", ObjRef::new(3, 0)),
            ("TpdfFlat0", form),
            ("TpdfFlat1", copy),
        ];
        let forms = forms.map(|(name, form)| (name.to_owned(), Object::Ref(form)));
        assert_eq!(table(b"XObject"), forms);
        assert_eq!(table(b"ExtGState").len(), 1);
        let layers = [Object::Ref(group), Object::Dict(Dict::new())];
        assert!(table(b"Properties")
            .iter()
            .map(|(_, layer)| layer)
            .eq(&layers));
        assert_eq!(resources.len(), 3);
    }

    /// The box of the form that paints annotations cuts nothing of the page's off.
    #[test]
    fn the_form_that_paints_holds_all_of_its_region() {
        let (_, mut editor) = editor(&[]);
        let region = Rect {
            x0: -0.5,
            y0: 3.25,
            x1: 99.9,
            y1: 7.0,
        };
        let form = editor.painting_form(&Painting::default(), region);
        let form = editor.get(form).expect("it is written");
        let form = form.as_dict().expect("a form");
        let held = Rect::read(&editor, form, editor.intern(b"BBox"));
        assert_eq!(
            held.map(|held| [held.x0, held.y0, held.x1, held.y1]),
            Some([-2.0, 2.0, 101.0, 8.0])
        );
        let resources = form.get_dict(Name::RESOURCES);
        assert_eq!(resources.map(Dict::len), Some(0));
    }
}
