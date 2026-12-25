//! Templates that are in another document than the one that the pages are made in.
//!
//! A template is read where it is, by the numbers and the names that things have there. What a
//! page has its own of is copied from that as the template is laid: where that names something
//! that the page has its own of too, the copy names the page's, and what else it names is copied
//! with it, once for all the pages ([`GraftMap`]).
//!
//! A page is not copied for being named, whether it is one that a reader is shown or a hidden one
//! that has a name. A link to it goes to one of the pages that are made at once: the last that has
//! it by then or, where none does yet, the first that is to. It leads nowhere if there is none.
//!
//! What a form says for all of its fields (12.7.2 Table 218) is not said by the form that they
//! come to. So they say themselves how their text is shown where that is left to the form of the
//! template, and the default resources which that names are added to those of the form here:
//! under the name that they have there or, where the form has something else by that name, under
//! another, which the fields then say.
//!
//! What the pages of a document do, whoever asks for them decides whether to have
//! ([`TemplateSource::idle`]): where that is left out, it is so before anything is read, so that
//! no part of what makes a page meets an action of it.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;
use std::sync::Arc;

use super::named::size_to_show;
use super::read::{Key, Said};
use super::Making;
use crate::doc::CosDocument;
use crate::edit::fields::Fields;
use crate::edit::graft::GraftMap;
use crate::edit::DocumentEditor;
use crate::fill::appearance_naming;
use crate::form::{self, acro_form_in, default_resources_in, FieldKind};
use crate::limits;
use crate::object::{Dict, ObjRef, Object, PdfString};
use crate::resolve::{integer_at, Resolve};
use crate::templates::PageTemplate;

#[cfg(test)]
mod tests;

/// The categories of default resources that a `/DA` names one of (12.7.3.3).
const SAID: [&[u8]; 4] = [b"ColorSpace", b"ExtGState", b"Font", b"Pattern"];

/// A default resource, by its category and its name.
type Named = (Vec<u8>, Vec<u8>);

/// Another document, whose named pages are for the pages of one
/// ([`DocumentEditor::make_pages`], [`DocumentEditor::page_as_a_look`]): what is copied of it is
/// so once, whatever names it.
#[doc(hidden)]
pub struct TemplateSource {
    view: Rc<DocumentEditor>,
    map: GraftMap,
    templates: Vec<PageTemplate>,
}

impl TemplateSource {
    /// `document`, of which nothing is copied yet.
    #[must_use]
    pub fn new(document: &Arc<CosDocument>) -> TemplateSource {
        TemplateSource::reading(document, BTreeMap::new())
    }

    /// `document`, whose pages do nothing here: what is copied of it is without every action,
    /// whatever that does, and without every script. A link that has nowhere to go but by its
    /// action is not on its page.
    ///
    /// What there is to leave out is found at once, so that `document` has to be there whole.
    #[must_use]
    pub fn idle(document: &Arc<CosDocument>) -> TemplateSource {
        let idle = DocumentEditor::new(Arc::clone(document)).idle_objects();
        TemplateSource::reading(document, idle)
    }

    /// `document`, each of `instead` for what is there at its number.
    fn reading(document: &Arc<CosDocument>, instead: BTreeMap<u32, Object>) -> TemplateSource {
        let mut view = DocumentEditor::new(Arc::clone(document));
        for (number, object) in &instead {
            let at = ObjRef::new(*number, 0);
            // A page has none of its own of a stream, which is only copied.
            if !Resolve::is_stream(&view, at) {
                view.put_stated(at, object.clone());
            }
        }
        let mut map = GraftMap::new(Arc::clone(document));
        map.reads(instead);
        let templates = view.page_templates();
        for template in &templates {
            let at = view.object_named(&Object::Ref(template.reference));
            map.has_page(at.unwrap_or(template.reference));
        }
        TemplateSource {
            view: Rc::new(view),
            map,
            templates,
        }
    }

    /// The pages of it that have a name.
    #[must_use]
    pub fn page_templates(&self) -> &[PageTemplate] {
        &self.templates
    }

    /// What reads it, and what copies of it.
    pub(super) fn parts(&mut self) -> (&DocumentEditor, &mut GraftMap) {
        (&self.view, &mut self.map)
    }

    /// Forgets what each page that was made has its own of.
    pub(super) fn part_from_pages(&mut self) {
        self.map.unset();
    }
}

/// A document that templates are in, as pages are made of them.
pub(super) struct Source<'m> {
    /// How its form lists its fields.
    pub(super) form: Fields,
    /// The place of each field among those that the form has calculated, by its number.
    pub(super) order: HashMap<u32, usize>,
    /// What the form says for a field that does not, where the form here does not say it.
    pub(super) said: Said,
    /// `None` for the document that the pages are made in.
    other: Option<Other<'m>>,
}

struct Other<'m> {
    source: &'m mut TemplateSource,
    /// The default resources that a `/DA` can name there.
    defaults: HashMap<Named, Object>,
    /// What those are called here that have been asked for, where it is something else.
    called: HashMap<Named, Option<Vec<u8>>>,
    /// Where the form leaves the looks of its fields to whoever shows them, how many bytes are
    /// read to show each widget that has none of a state, by its number.
    undrawn: HashMap<u32, usize>,
}

impl<'m> Source<'m> {
    /// The document of `editor`.
    pub(super) fn of(editor: &DocumentEditor) -> Source<'m> {
        let form = acro_form_in(editor).unwrap_or_default();
        let listed = Resolve::resolve_key(editor, &form, editor.intern(b"CO"));
        let listed = listed.as_array().unwrap_or_default().iter();
        let mut order = HashMap::new();
        for (field, place) in listed.zip(0usize..) {
            if let Some(field) = editor.object_named(field) {
                order.entry(field.num).or_insert(place);
            }
        }
        Source {
            form: editor.fields_of_the_form(),
            order,
            said: Said::default(),
            other: None,
        }
    }

    /// `source`, whose templates are for pages of `ours`. What is read of the fields there comes to
    /// no more than there is `room` for, which has what is left of it after.
    pub(super) fn other(
        ours: &DocumentEditor,
        source: &'m mut TemplateSource,
        room: &mut usize,
    ) -> Source<'m> {
        let view = &*source.view;
        let mut new = Source::of(view);
        let form = acro_form_in(view).unwrap_or_default();
        let appearance = Resolve::resolve_key(view, &form, view.intern(b"DA"));
        if appearance.as_string().is_some() {
            new.said.say(Key::Appearance, Object::clone(&appearance), 0);
        }
        let quadding = |editor: &DocumentEditor, form: &Dict| {
            let quadding = integer_at(editor, form, editor.intern(b"Q"));
            quadding.unwrap_or(0)
        };
        let theirs = quadding(view, &form);
        if theirs != quadding(ours, &acro_form_in(ours).unwrap_or_default()) {
            new.said.say(Key::Quadding, Object::Int(theirs), 0);
        }

        let mut undrawn = HashMap::new();
        if form::needs_appearances(view.document()) {
            for field in form::fields_in_room(view, room) {
                let is_drawn = matches!(
                    field.kind,
                    FieldKind::Text
                        | FieldKind::ComboBox
                        | FieldKind::ListBox
                        | FieldKind::PushButton
                );
                let size = size_to_show(&field.value, &field.options, field.kind);
                let widgets = field.widgets.iter().filter(|_| is_drawn);
                undrawn.extend(widgets.map(|widget| (widget.num, size)));
            }
        }
        new.other = Some(Other {
            defaults: defaults_of(view),
            source,
            called: HashMap::new(),
            undrawn,
        });
        new
    }

    /// Whether it is another document than the one that the pages are made in.
    pub(super) fn is_other(&self) -> bool {
        self.other.is_some()
    }

    /// How many bytes are read to draw the widget of this number, where a page is to have it
    /// drawn.
    pub(super) fn undrawn(&self, widget: u32) -> Option<usize> {
        self.other.as_ref()?.undrawn.get(&widget).copied()
    }
}

/// The default resources of the form of `editor`'s document that a `/DA` can name.
fn defaults_of(editor: &DocumentEditor) -> HashMap<Named, Object> {
    let resources = default_resources_in(editor).unwrap_or_default();
    let mut all = HashMap::new();
    for category in SAID {
        let table = editor.resource_table(&resources, editor.intern(category));
        for (name, value) in table.iter() {
            let is_there = !Resolve::resolve(editor, value).is_null();
            let name = Resolve::name_bytes(editor, *name).filter(|_| is_there);
            all.extend(name.map(|name| ((category.to_vec(), name.to_vec()), value.clone())));
        }
    }
    all
}

/// The default resources of the form that pages are made for, and what these add to them.
#[derive(Default)]
pub(super) struct Defaults {
    there: HashMap<Named, Object>,
    new: Vec<(Named, Object)>,
    /// What comparing two of one name may cost yet.
    fuel: u64,
}

impl Defaults {
    pub(super) fn of(editor: &DocumentEditor) -> Defaults {
        Defaults {
            there: defaults_of(editor),
            new: Vec::new(),
            fuel: limits::MAX_MERGED_COMPARED,
        }
    }

    pub(super) fn is_as_it_was(&self) -> bool {
        self.new.is_empty()
    }
}

impl Making<'_> {
    /// What reads the document at `from` among those that templates are in, where that is not
    /// the one that the pages are made in.
    pub(super) fn view(&self, from: usize) -> Option<Rc<DocumentEditor>> {
        let other = self.sources.get(from)?.other.as_ref()?;
        Some(Rc::clone(&other.source.view))
    }

    /// What copies of that document.
    pub(super) fn map(&mut self, from: usize) -> Option<&mut GraftMap> {
        let other = self.sources.get_mut(from)?.other.as_mut()?;
        Some(&mut other.source.map)
    }
}

impl DocumentEditor {
    /// `object`, something of the document at `from`, as the page that is being laid has it.
    pub(super) fn brought(&mut self, object: Object, from: usize, making: &mut Making) -> Object {
        let Some(map) = making.map(from) else {
            return object;
        };
        let mut object = self.graft(map, &object);
        if let Object::Dict(dict) = &mut object {
            self.restyle(dict, from, making);
        }
        object
    }

    /// Has `dict`, a copy of something of the document at `from`, say the default resources that
    /// its text is shown with (12.7.3.3 `/DA`) by what they are called here.
    pub(super) fn restyle(&mut self, dict: &mut Dict, from: usize, making: &mut Making) {
        let key = self.intern(b"DA");
        let said = Resolve::resolve_key(self, dict, key);
        let Some(said) = said.as_string() else {
            return;
        };
        let names = RefCell::new(BTreeSet::new());
        let _ = appearance_naming(&said.bytes, |category, name| {
            let named = (category.to_vec(), name.to_vec());
            names.borrow_mut().insert(named);
            None
        });
        let mut called = HashMap::new();
        for named in names.into_inner() {
            let new = self.default_here(&named, from, making);
            called.extend(new.map(|new| (named, new)));
        }
        let new = appearance_naming(&said.bytes, |category, name| {
            let named = (category.to_vec(), name.to_vec());
            called.get(&named).cloned()
        });
        if let Some(bytes) = new {
            let hex = said.hex;
            dict.insert(key, Object::String(PdfString { bytes, hex }));
        }
    }

    /// What the default resource that is called `named` in the document at `from` is called
    /// here, where that is something else. The form here has it from then on.
    fn default_here(&mut self, named: &Named, from: usize, making: &mut Making) -> Option<Vec<u8>> {
        let other = making.sources.get(from)?.other.as_ref()?;
        if let Some(known) = other.called.get(named) {
            return known.clone();
        }
        let theirs = other.defaults.get(named).cloned();
        // What the form there has nothing of is shown as whoever shows it does so.
        let called = theirs.and_then(|theirs| self.add_default(named, &theirs, from, making));
        let called = called.filter(|called| *called != named.1);
        let other = making.sources.get_mut(from)?.other.as_mut()?;
        other.called.insert(named.clone(), called.clone());
        called
    }

    /// Adds `theirs`, the default resource `named` of the document at `from`, to those of the
    /// form here, unless that has it. What it is called here, or `None` where there is no room
    /// for it.
    fn add_default(
        &mut self,
        (category, name): &Named,
        theirs: &Object,
        from: usize,
        making: &mut Making,
    ) -> Option<Vec<u8>> {
        let view = making.view(from)?;
        for next in 0_u32.. {
            let called = match next {
                0 => name.clone(),
                next => [name, format!("_{next}").as_bytes()].concat(),
            };
            making.pay(called.len().saturating_add(1)).ok()?;
            let Defaults { there, fuel, .. } = &mut making.defaults;
            let named = (category.clone(), called.clone());
            let Some(ours) = there.get(&named) else {
                if there.len() >= limits::MAX_DICT_ENTRIES {
                    return None;
                }
                let value = self.graft(making.map(from)?, theirs);
                let Defaults { there, new, .. } = &mut making.defaults;
                there.insert(named.clone(), value.clone());
                new.push((named, value));
                return Some(called);
            };
            // Of one name and alike they are one, as where a file is imported again.
            if self.is_alike(ours, view.document(), theirs, &|_, _| false, fuel) {
                return Some(called);
            }
        }
        None
    }

    /// Gives `form` the default resources that pages have added.
    pub(super) fn extend_defaults(&mut self, form: &mut Dict, defaults: Defaults) {
        let key = self.intern(b"DR");
        let resources = Resolve::resolve_key(self, form, key);
        let mut resources = resources.as_dict().cloned().unwrap_or_default();
        let mut tables: BTreeMap<Vec<u8>, Dict> = BTreeMap::new();
        for ((category, name), value) in defaults.new {
            let there = || self.resource_table(&resources, self.intern(&category));
            let name = self.intern(&name);
            let table = tables.entry(category.clone()).or_insert_with(there);
            table.insert(name, value);
        }
        for (category, table) in tables {
            resources.insert(self.intern(&category), Object::Dict(table));
        }
        // In the form itself: what was an object of its own may be the resources of a page too.
        form.insert(key, Object::Dict(resources));
    }
}
