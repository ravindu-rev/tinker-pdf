//! The fields of a template that keep their names on the pages made of it (`/Rename` false,
//! 12.7.7.3.3 of ISO 32000-1).
//!
//! Two fields of one name are one (12.7.3.2), so a page has further widgets of the field that
//! has the name. That is the template's own where the form has it, another of the same kind that
//! has its name, or else one that is made of the template's.

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

use super::named::{At, Named};
use super::read::{Key, OfTheWidgets, Titled};
use super::{LaidTemplate, Making};
use crate::edit::forms::{shown_by, SkippedWidget};
use crate::edit::{without, DocumentEditor};
use crate::form::{inherited_in, kind_in, on_state_in, states_in, Field, FieldKind, FieldValue};
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::resolve::Resolve;
use crate::text_string::encode_text_string;

/// The fields of a template that is to keep their names.
#[derive(Default)]
pub(super) struct Kept {
    /// Each widget that is one more of a field there is or is to be, by its number.
    pub(super) widgets: HashMap<u32, Joined>,
    /// What stands on a page for a field of the template that is not in its form, by its number.
    pub(super) fields: HashMap<u32, At>,
    /// The widget of each field that was both, by the number that both had.
    pub(super) parted: HashMap<u32, u32>,
    /// What those are called that cannot keep their names.
    pub(super) moved: Vec<String>,
}

/// A widget of a template that is one more of a field, on each page.
pub(super) struct Joined {
    pub(super) field: At,
    /// What it is on the template, as a widget alone, its field aside.
    pub(super) dict: Dict,
    /// What the button that it is stands for (Table 227 `/Opt`), where its field on the
    /// template says.
    stands_for: Option<Object>,
    /// Whether what it shows is the value of another field than that.
    is_stale: bool,
    /// How many bytes are read for it to show the right one then.
    pub(super) size: usize,
}

/// A field that is made of a template's, once a page has a widget of it.
pub(super) struct NewField {
    /// What it is called itself, and those above it, from the first on.
    titles: Vec<String>,
    dict: Dict,
    /// What it is made of, after the place of the document that this is in.
    of: (usize, ObjRef),
    /// Whether that says what each of its widgets stands for.
    has_options: bool,
    /// Where it is, once it is there.
    at: Option<ObjRef>,
}

/// What a field gets of the pages that are made.
#[derive(Default)]
pub(super) struct More {
    /// Its new widgets, each with what it stands for.
    widgets: Vec<(ObjRef, Option<Object>)>,
    /// Those of them that do not show its value yet.
    stale: Vec<ObjRef>,
}

impl More {
    pub(super) fn add(&mut self, widget: ObjRef, joined: &Joined) {
        self.widgets.push((widget, joined.stands_for.clone()));
        self.stale.extend(joined.is_stale.then_some(widget));
    }
}

impl Making<'_> {
    /// Where the field `at` is, unless it is one that is still to be made.
    pub(super) fn stands_at(&self, at: At) -> Option<ObjRef> {
        match at {
            At::Here(at) => Some(at),
            At::New(new) => self.new.get(new)?.at,
        }
    }
}

/// What the widgets of a field of a template are on a page, all of them.
struct Shares {
    field: At,
    is_stale: bool,
    size: usize,
    /// What each of the widgets stands for, by their numbers.
    stands_for: HashMap<u32, Object>,
}

impl DocumentEditor {
    /// Settles what the fields are of each template of `pages` that keep their names, before any
    /// of the pages is made; and has those of the form that get further widgets be apart from
    /// the one that they are themselves (12.7.3.1).
    pub(super) fn keep_names(&mut self, pages: &[Vec<LaidTemplate>], making: &mut Making) {
        let mut met = HashSet::new();
        let laid = pages.iter().flatten().filter(|laid| !laid.is_renamed);
        let laid = laid.filter_map(|laid| self.laid_at(laid, making));
        let templates = laid.filter(|(from, laid)| met.insert((*from, laid.num)));
        let templates: Vec<(usize, ObjRef)> = templates.collect();
        let mut merged = BTreeMap::new();
        for template in &templates {
            let view = making.view(template.0);
            let there = view.as_deref().unwrap_or(self);
            let Some((widgets, fields)) = there.widgets_of(*template, making) else {
                return;
            };
            let mut met = HashSet::new();
            for widget in widgets {
                let field = fields.titled(widget);
                let Some(field) = field.filter(|field| met.insert(field.at.num)) else {
                    continue;
                };
                if let Some(Named::Field {
                    at: At::Here(at),
                    kind,
                    is_merged: true,
                    ..
                }) = making.names.get(&field.name)
                {
                    if there.kind_to_share(widget, field, &fields) == Some(*kind) {
                        merged.insert(*at, field.name.clone());
                    }
                }
            }
        }

        let mut parted = BTreeMap::new();
        if !merged.is_empty() {
            // Whatever can have the widget of one: the pages there are, and every template.
            let mut on = self.page_refs();
            let named = self.page_templates().into_iter();
            let named = named.map(|named| Object::Ref(named.reference));
            on.extend(named.filter_map(|named| self.object_named(&named)));
            let laid = pages.iter().flatten();
            let laid = laid.filter_map(|laid| self.laid_at(laid, making));
            on.extend(laid.filter(|(from, _)| *from == 0).map(|(_, laid)| laid));
            let mut met = HashSet::new();
            on.retain(|page| met.insert(page.num));
            parted = self.part_merged(merged.keys().copied(), &on);
            for name in merged.values() {
                making.names.part(name);
            }
        }
        for (from, template) in templates {
            let view = making.view(from);
            let there = view.as_deref().unwrap_or(self);
            let Some((widgets, fields)) = there.widgets_of((from, template), making) else {
                return;
            };
            let mut kept = there.kept_of(&widgets, &fields, (self, from), making);
            if from == 0 {
                let was_both = widgets.iter().filter_map(|widget| {
                    let field = fields.all.get(&widget.num)?.above?;
                    let is_it = parted.get(&field) == Some(widget);
                    is_it.then_some((field, widget.num))
                });
                kept.parted = was_both.collect();
            }
            making.kept.insert((from, template.num), Rc::new(kept));
        }
    }

    /// The widgets on the page at `template`, of the document at `from`, and the fields that they
    /// are of: none, for what is no page. `None` where there is no room to read them.
    fn widgets_of(
        &self,
        (from, template): (usize, ObjRef),
        making: &mut Making,
    ) -> Option<(Vec<ObjRef>, OfTheWidgets)> {
        let Some((template, dict)) = self.dictionary_at(template) else {
            return Some((Vec::new(), OfTheWidgets::default()));
        };
        let annotations = self.annotations_on(template, &dict);
        making.pay(annotations.weight()).ok()?;
        let widgets = annotations.widgets(self);
        let fields = self.fields_of(&widgets, from, making);
        making.pay(fields.weight(self)).ok()?;
        Some((widgets, fields))
    }

    /// What `field`, the field on a template that `widget` is of, is to fill in, where a field
    /// can have a widget on any page as it has. `None` for any other: one that is signed has one
    /// widget, and says who signed what that is on; one that has others beneath it is none to
    /// fill in.
    fn kind_to_share(
        &self,
        widget: ObjRef,
        field: &Titled,
        fields: &OfTheWidgets,
    ) -> Option<FieldKind> {
        let kind = fields.all.get(&widget.num)?.kind(self)?;
        if matches!(kind, FieldKind::Signature | FieldKind::Unknown) {
            return None;
        }
        let title = self.intern(b"T");
        let kids = Resolve::resolve_key(self, &field.dict, Name::KIDS);
        let mut kids = kids.as_array().unwrap_or_default().iter();
        let is_above = kids.any(|kid| {
            let kid = self.object_named(kid);
            let is_one = kid.and_then(|kid| self.reading(kid, |kid| kid.contains_key(title)));
            is_one.unwrap_or(false)
        });
        (!is_above).then_some(kind)
    }

    /// What the `widgets` of a template are on each page of it, which are of these `fields`, on
    /// the pages of `ours`, for which this document is the one at `from`.
    fn kept_of(
        &self,
        widgets: &[ObjRef],
        fields: &OfTheWidgets,
        (ours, from): (&DocumentEditor, usize),
        making: &mut Making,
    ) -> Kept {
        let mut kept = Kept::default();
        let mut shares: HashMap<u32, Option<Shares>> = HashMap::new();
        for widget in widgets {
            let Some(field) = fields.titled(*widget) else {
                continue;
            };
            let shares = match shares.entry(field.at.num) {
                Entry::Occupied(known) => known.into_mut(),
                Entry::Vacant(new) => {
                    let shared = self.share((*widget, field), fields, (ours, from), making);
                    match &shared {
                        None => kept.moved.push(field.name.clone()),
                        Some(shared) if from == 0 && shared.field == At::Here(field.at) => {}
                        Some(shared) => {
                            kept.fields.insert(field.at.num, shared.field);
                        }
                    }
                    new.insert(shared)
                }
            };
            let dict = shares.as_ref().zip(fields.all.get(&widget.num));
            let Some((shares, node)) = dict else {
                continue;
            };
            let mut dict = match node.at.num == field.at.num {
                true => self.halves(&node.dict).1,
                false => without(&node.dict, Name::PARENT),
            };
            // What those between the two say for it, which are not above it here; and how
            // the field there would have it shown, where this is another.
            self.say_too(node, field.depth + 1, &mut dict, &mut making.titles);
            if shares.is_stale {
                self.say_how(field, &mut dict, &mut making.titles);
            }
            let joined = Joined {
                field: shares.field,
                dict,
                stands_for: shares.stands_for.get(&widget.num).cloned(),
                is_stale: shares.is_stale,
                size: shares.size,
            };
            kept.widgets.insert(widget.num, joined);
        }
        kept
    }

    /// Has the widgets of `field`, of which `widget` is one, be of the field of `ours` that has its
    /// name, as [`DocumentEditor::kept_of`] has it. `None` where they cannot be.
    fn share(
        &self,
        (widget, field): (ObjRef, &Titled),
        fields: &OfTheWidgets,
        (ours, from): (&DocumentEditor, usize),
        making: &mut Making,
    ) -> Option<Shares> {
        let kind = self.kind_to_share(widget, field, fields)?;
        let is_button = matches!(kind, FieldKind::Checkbox | FieldKind::Radio);
        let options_here = field.has(Key::Options).filter(|_| is_button);
        let (to, is_stale, size) = match making.names.get(&field.name).copied() {
            Some(Named::Field {
                at,
                kind: of,
                is_merged: false,
                size,
            }) if of == kind => {
                let of = (from, field.at.num);
                let is_it = match at {
                    At::Here(at) => (0, at.num) == of,
                    At::New(new) => {
                        let new = making.new.get(new);
                        new.is_some_and(|new| (new.of.0, new.of.1.num) == of)
                    }
                };
                let has_options = match at {
                    At::Here(at) => {
                        let options = ours.intern(b"Opt");
                        inherited_in(ours, at, options, |options| !options.is_null()).is_some()
                    }
                    At::New(new) => {
                        let new = making.new.get(new);
                        new.is_some_and(|new| new.has_options)
                    }
                };
                // What a state stands for is said by the places of the widgets, so that one
                // state can stand for two things in the two.
                if is_button && !is_it && (has_options || options_here.is_some()) {
                    return None;
                }
                (at, !is_it, size)
            }
            Some(_) => return None,
            None => {
                let new = self.new_field((field, kind), fields, from, making)?;
                (new, false, 0)
            }
        };
        let options = options_here.map(|options| Resolve::resolve(self, options));
        let options = options.as_ref().and_then(|options| options.as_array());
        let kids = Resolve::resolve_key(self, &field.dict, Name::KIDS);
        let kids = kids.as_array().unwrap_or_default().iter();
        let kids = kids.map(|kid| self.object_named(kid));
        // One that is its own widget is the first of it.
        let kids = kids.chain([Some(field.at)]).zip(0usize..);
        let mut stands_for = HashMap::new();
        for (kid, place) in kids {
            let option = options.and_then(|options| options.get(place)).cloned();
            // A text that is an object of its own is that of another document.
            let option = match from {
                0 => option,
                _ => option.map(|option| Object::clone(&Resolve::resolve(self, &option))),
            };
            let option = option.filter(|option| from == 0 || option.as_string().is_some());
            if let Some((kid, option)) = kid.zip(option) {
                stands_for.entry(kid.num).or_insert(option);
            }
        }
        Some(Shares {
            field: to,
            is_stale,
            size,
            stands_for,
        })
    }

    /// Has a field be made of `field`, one of `fields` of the document at `from` that is of this
    /// `kind` and not in the form, with its name and its value, once a page has a widget of it.
    /// `None` where something that has a part of its name can have none beneath it, or has its
    /// name in front.
    fn new_field(
        &self,
        (field, kind): (&Titled, FieldKind),
        fields: &OfTheWidgets,
        from: usize,
        making: &mut Making,
    ) -> Option<At> {
        let mut titles = Vec::new();
        let mut next = Some(field);
        while let Some(node) = next {
            // Every one of them is looked up by the whole of its name.
            making.titles = making.titles.checked_sub(node.name.len())?;
            if let Some(title) = &node.title {
                if node.at.num != field.at.num && making.names.is_closed(&node.name) {
                    return None;
                }
                titles.push(title.clone());
            }
            next = node.above.and_then(|above| fields.all.get(&above));
        }
        if making.names.is_above(&field.name) {
            return None;
        }
        titles.reverse();

        let widget = self.is_widget(&field.dict);
        let mut dict = match widget {
            true => self.halves(&field.dict).0,
            false => field.dict.clone(),
        };
        for key in [Name::KIDS, Name::PARENT] {
            dict = without(&dict, key);
        }
        let options = self.intern(b"Opt");
        let is_button = matches!(kind, FieldKind::Checkbox | FieldKind::Radio);
        let has_options = is_button && field.has(Key::Options).is_some();
        if is_button {
            // One for each of its widgets, which are none yet.
            dict = without(&dict, options);
        }
        self.say_too(field, 0, &mut dict, &mut making.titles);
        making.names.insert(
            field.name.clone(),
            Named::Field {
                at: At::New(making.new.len()),
                kind,
                is_merged: false,
                size: 0,
            },
        );
        making.new.push(NewField {
            titles,
            dict,
            of: (from, field.at),
            has_options,
            at: None,
        });
        Some(At::New(making.new.len() - 1))
    }

    /// Where the field `at` is, which is made for this where it is not yet.
    pub(super) fn field_at(&mut self, at: At, making: &mut Making) -> Option<ObjRef> {
        let new = match at {
            At::Here(at) => return Some(at),
            At::New(new) => making.new.get_mut(new)?,
        };
        if new.at.is_some() {
            return new.at;
        }
        let at = self.allocate();
        new.at = Some(at);
        let (titles, dict) = (
            std::mem::take(&mut new.titles),
            std::mem::take(&mut new.dict),
        );
        let (from, of) = new.of;
        let above = match titles.split_last() {
            Some((_, above)) => self.groups(above, making),
            None => None,
        };
        let mut dict = self.brought(Object::Dict(dict), from, making);
        if let (Object::Dict(dict), Some(above)) = (&mut dict, above) {
            dict.insert(Name::PARENT, Object::Ref(above));
        }
        self.put_stated(at, dict);
        self.is_made_of(at, from, of);
        making.beneath(above, at);
        let order = making.sources.get(from);
        let order = order.and_then(|source| source.order.get(&of.num));
        making
            .kept_calculated
            .extend(order.map(|order| ((from, *order), at)));
        Some(at)
    }

    /// Gives each field the widgets that it has got, and has those show its value that showed
    /// another's, or that are `undrawn`. Those that could not be drawn.
    pub(super) fn give_widgets(
        &mut self,
        joined: BTreeMap<u32, (ObjRef, More)>,
        undrawn: &HashSet<u32>,
    ) -> Vec<SkippedWidget> {
        let options = self.intern(b"Opt");
        let is_a_list = |options: &Object| options.as_array().is_some();
        let mut stale = HashSet::new();
        for (field, more) in joined.into_values() {
            let Some((at, mut dict)) = self.dictionary_at(field) else {
                continue;
            };
            let there = Resolve::resolve_key(self, &dict, Name::KIDS);
            let there = there.as_array().unwrap_or_default();
            let new: Vec<ObjRef> = more.widgets.iter().map(|(widget, _)| *widget).collect();
            let first = new.first().map_or(at, |widget| *widget);
            let is_button = kind_in(self, first);
            let is_button = matches!(is_button, Some(FieldKind::Checkbox | FieldKind::Radio));
            let stated = inherited_in(self, at, options, is_a_list);
            let is_said = more.widgets.iter().any(|(_, option)| option.is_some());
            if is_button && (is_said || stated.is_some()) {
                // One for each of its widgets, or none (12.7.4.2.3). One that has none is for
                // its own state.
                let state = |widget: ObjRef| {
                    let state = on_state_in(self, widget);
                    let state = state.and_then(|state| Resolve::name_bytes(self, state));
                    let state = String::from_utf8_lossy(state.as_deref().unwrap_or_default());
                    Object::String(encode_text_string(&state, self.text_version()))
                };
                let stated = stated.map(|stated| Resolve::resolve(self, &stated));
                let stated = stated.as_ref().and_then(|stated| stated.as_array());
                let stated = stated.unwrap_or_default();
                let old = there.iter().zip(0usize..).map(|(kid, place)| {
                    let own = || self.object_named(kid).map_or(Object::Null, state);
                    stated.get(place).cloned().unwrap_or_else(own)
                });
                let new = more.widgets.iter().map(|(widget, option)| {
                    let option = option.clone();
                    option.unwrap_or_else(|| state(*widget))
                });
                let all = old.chain(new).collect();
                dict.insert(options, Object::Array(all));
            }
            let new = new.into_iter().map(Object::Ref).collect();
            self.extend_list(&mut dict, Name::KIDS, new);
            self.put_stated(at, Object::Dict(dict));
            stale.extend(more.stale.iter().map(|widget| widget.num));
        }
        let mut skipped = Vec::new();
        if stale.is_empty() && undrawn.is_empty() {
            return skipped;
        }
        for field in self.fields() {
            // The face of a push button is its own, whatever the others show.
            let is_a_face = field.kind == FieldKind::PushButton;
            let is_one = |widget: &ObjRef| {
                undrawn.contains(&widget.num) || !is_a_face && stale.contains(&widget.num)
            };
            let widgets = field.widgets.iter().copied().filter(is_one);
            let widgets: Vec<ObjRef> = widgets.collect();
            if !widgets.is_empty() {
                skipped.extend(self.show_value(&Field { widgets, ..field }));
            }
        }
        skipped
    }

    /// Has the widgets of `field` show its value, or a push button its face. Those that could not
    /// be drawn.
    fn show_value(&mut self, field: &Field) -> Vec<SkippedWidget> {
        match field.kind {
            FieldKind::Text | FieldKind::ComboBox | FieldKind::ListBox => {
                let shown = shown_by(field, &field.value).to_owned();
                return self.regenerate_value(field, &shown);
            }
            FieldKind::PushButton => return self.regenerate_face(field),
            FieldKind::Checkbox | FieldKind::Radio => {
                let off = self.intern(b"Off");
                let state = match &field.value {
                    FieldValue::State(state) => self.intern(state.as_bytes()),
                    _ => off,
                };
                for widget in &field.widgets {
                    let is_on = states_in(self, *widget).contains(&state);
                    self.set_appearance_state(*widget, if is_on { state } else { off });
                }
            }
            FieldKind::Signature | FieldKind::Unknown => {}
        }
        Vec::new()
    }
}
