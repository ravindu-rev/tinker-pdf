//! What a page draws, as a form XObject (8.10): a template that is laid over another, and the
//! look of a push button that is a page (`/APRef`, 12.7.7.3.2 of ISO 32000-1).

use std::mem::size_of;
use std::rc::Rc;

use super::{Making, TemplateSource, Unlaid};
use crate::edit::shared::Weigh;
use crate::edit::stamp::{drawn, form_dict, Bracket};
use crate::edit::{DocumentEditor, StampPlacement};
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::operators::contained;
use crate::page_content::turned;
use crate::pages::{normalize_rotation, user_unit};
use crate::write::StreamData;

/// The resource category of what is drawn over a page.
const DRAWN: &[u8] = b"XObject";

/// What a page has that draws a template and something over it.
pub(super) struct First {
    /// What there has to be around what the template draws.
    bracket: Bracket,
    /// What the template draws with, its XObjects among it.
    resources: Dict,
    /// How many bytes that comes to.
    weight: usize,
}

/// What a template that is laid over another draws.
pub(super) enum Over {
    Nothing,
    /// What another page draws too.
    Form(ObjRef),
    New(StreamData),
}

impl DocumentEditor {
    /// The page at `page`, of this document as this editor has it or of `other`, as a form XObject
    /// that a push button can have for a look: what it draws, within its crop box and turned as it
    /// is. Its annotations are no part of that. It need not be one that a reader is shown.
    ///
    /// What is read and written for that comes to no more than `room` bytes, which has what is
    /// left of it after, and to what the other holds. `None`, and nothing changed, where that is
    /// too little, and for what is no page.
    #[doc(hidden)]
    pub fn page_as_a_look(
        &mut self,
        page: ObjRef,
        other: Option<&mut TemplateSource>,
        room: &mut usize,
    ) -> Option<ObjRef> {
        let _entry = self.enter("page_as_a_look");
        let form = match other {
            None => self.form_of(page, true, room)?,
            Some(other) => {
                let (there, map) = other.parts();
                let form = there.form_of(page, true, room)?;
                let Object::Dict(dict) = self.graft(map, &Object::Dict(form.dict)) else {
                    return None;
                };
                StreamData { dict, ..form }
            }
        };
        let made = self.allocate();
        self.put_stream_stated(made, form);
        Some(made)
    }

    /// What the page at `page` draws as a form XObject, in the space of that page or turned as it
    /// is shown. `None` for what is no page, and where there is not `room` for it, which there is
    /// none after then.
    fn form_of(&self, page: ObjRef, is_turned: bool, room: &mut usize) -> Option<StreamData> {
        let (page, dict) = self.dictionary_at(page).filter(|_| *room > 0)?;
        let content = self.joined_contents(page);
        let resources = self.effective_resources(&dict);
        let (media, crop) = self.outer_boxes(&dict);
        let shown = crop.and_then(|crop| crop.intersect(&media));
        let shown = shown.unwrap_or(media);
        let turn = self.inherited(&dict, self.intern(b"Rotate"), Object::as_int);
        let turn = turn.map_or(0, normalize_rotation);
        // A unit of its space is `/UserUnit` points.
        let unit = user_unit(self.document(), &dict).unwrap_or(1.0);
        let upright = || turned(shown, turn).map(|number| number * unit);
        let matrix = is_turned.then(upright);
        let bbox = [shown.x0, shown.y0, shown.x1, shown.y1];
        let mut form = form_dict(self, &bbox, matrix, resources);
        let group = self.intern(b"Group");
        if let Some(own) = dict.get(group) {
            form.insert(group, own.clone());
        }
        let weight = form.weight().saturating_add(content.bytes.len());
        let left = room.checked_sub(weight).filter(|_| !content.is_cut);
        *room = left.unwrap_or(0);
        left?;
        Some(StreamData {
            dict: form,
            data: contained(&content.bytes).unwrap_or(content.bytes),
        })
    }

    /// What the template at `template`, of the document at `from`, draws where it is laid over
    /// another.
    pub(super) fn over(
        &self,
        (from, template): (usize, ObjRef),
        making: &mut Making,
    ) -> Result<Over, Unlaid> {
        if let Some(known) = making.forms.get(&(from, template.num)) {
            return Ok(known.map_or(Over::Nothing, Over::Form));
        }
        let form = self.form_of(template, false, &mut making.left);
        let form = form.ok_or(Unlaid::TooMuch)?;
        Ok(match form.data.iter().all(u8::is_ascii_whitespace) {
            true => Over::Nothing,
            false => Over::New(form),
        })
    }

    /// Writes what is `over`, the template at `template` of the document at `from`, if it is not
    /// there yet.
    pub(super) fn put_over(
        &mut self,
        (from, template): (usize, ObjRef),
        over: Over,
        making: &mut Making,
    ) -> Option<ObjRef> {
        let form = match over {
            Over::Nothing => None,
            Over::Form(form) => Some(form),
            Over::New(form) => {
                let dict = self.brought(Object::Dict(form.dict), from, making);
                let dict = dict.as_dict().cloned().unwrap_or_default();
                let made = self.allocate();
                self.put_stream_stated(made, StreamData { dict, ..form });
                Some(made)
            }
        };
        making.forms.insert((from, template.num), form);
        form
    }

    /// What a page has that draws the template at `template`, of the document at `from`, and
    /// something over it.
    pub(super) fn first(
        &self,
        (from, template): (usize, ObjRef),
        making: &mut Making,
    ) -> Result<Rc<First>, Unlaid> {
        if let Some(known) = making.firsts.get(&(from, template.num)) {
            return Ok(Rc::clone(known));
        }
        let (_, dict) = self.dictionary_at(template).ok_or(Unlaid::NoPage)?;
        making.pay(1)?;
        let content = self.joined_contents(template);
        making.pay(content.bytes.len())?;
        let bracket = Bracket::beside(&content, StampPlacement::Over).ok_or(Unlaid::TooMuch)?;
        let mut resources = self.effective_resources(&dict);
        let key = self.intern(DRAWN);
        let table = self.resource_table(&resources, key);
        resources.insert(key, Object::Dict(table));
        let streams = self.page_contents(template).len() * size_of::<Object>();
        let first = Rc::new(First {
            weight: resources.weight().saturating_add(streams),
            bracket,
            resources,
        });
        making
            .firsts
            .insert((from, template.num), Rc::clone(&first));
        Ok(first)
    }

    /// Has the page at `page`, whose dictionary is `dict` and which draws a template by what
    /// `first` has of it, with these `resources`, draw `forms` over that, each after the one
    /// before, and writes it.
    pub(super) fn put_page_over(
        &mut self,
        page: ObjRef,
        mut dict: Dict,
        (first, mut resources): (&First, Dict),
        forms: &[ObjRef],
    ) {
        let mut each = forms.to_vec();
        each.sort_unstable();
        each.dedup();
        let objects = each.iter().map(|form| Object::Ref(*form)).collect();
        let names = self.name_resources(&mut resources, DRAWN, b"Template", objects);
        let names = names.unwrap_or_default();
        dict.insert(Name::RESOURCES, Object::Dict(resources));
        self.put_stated(page, Object::Dict(dict));

        let mut operators = Vec::new();
        for form in forms {
            let name = each.binary_search(form).ok().and_then(|at| names.get(at));
            operators.extend(name.into_iter().flat_map(|name| drawn(b"", name)));
            operators.push(b'\n');
        }
        let bracket = first.bracket.clone();
        self.run_beside(page, &operators, (StampPlacement::Over, bracket));
    }
}

impl First {
    /// What the template draws with, as its document has that.
    pub(super) fn resources(&self) -> &Dict {
        &self.resources
    }

    /// How many bytes more a page comes to that something is drawn over.
    pub(super) fn weight(&self) -> usize {
        self.weight
    }
}
