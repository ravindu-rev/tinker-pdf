//! What a page has its own of that is made of a template, read once for all the pages that are.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::mem::size_of;
use std::rc::Rc;
use std::sync::Arc;

use super::kept::Kept;
use super::other::Source;
use super::Making;
use crate::edit::shared::Weigh;
use crate::edit::{without, DocumentEditor};
use crate::form::{classify, FieldKind};
use crate::limits;
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::resolve::Resolve;
use crate::script::literals;
use crate::text_string::{decode_text_string, encode_text_string};
use crate::warn::WarningKind;

/// What an object counts for beside what is in it.
const OWN: usize = 64;

/// What a field says, or takes from the nearest above it that says it (12.7.3.1).
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Key {
    Kind,
    Flags,
    Value,
    Default,
    MaxLen,
    Appearance,
    Quadding,
    /// What the widgets of a button stand for, each by its place (Table 227).
    Options,
}

impl Key {
    const ALL: [(Key, &'static [u8]); 8] = [
        (Key::Kind, b"FT"),
        (Key::Flags, b"Ff"),
        (Key::Value, b"V"),
        (Key::Default, b"DV"),
        (Key::MaxLen, b"MaxLen"),
        (Key::Appearance, b"DA"),
        (Key::Quadding, b"Q"),
        (Key::Options, b"Opt"),
    ];
}

/// What a field has of each of [`Key::ALL`], with how many are above the one that says it: 0 for
/// the form, which is above all.
#[derive(Clone, Default)]
pub(super) struct Said([Option<(Rc<Object>, u32)>; Key::ALL.len()]);

impl Said {
    fn of(&self, key: Key) -> Option<&(Rc<Object>, u32)> {
        self.0.get(key as usize)?.as_ref()
    }

    /// Has it be `value`, as the one says that `depth` are above.
    pub(super) fn say(&mut self, key: Key, value: Object, depth: u32) {
        if let Some(said) = self.0.get_mut(key as usize) {
            *said = Some((Rc::new(value), depth));
        }
    }
}

/// What a value of the template's is to what holds it.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Part {
    /// Nothing the page has its own of: what is an object of its own both name.
    Shared,
    /// An action, or a list of them (12.6.2).
    Action,
    /// Actions, each by what it is done on (12.6.3).
    Actions,
    /// Where something goes to, or what it opens: the page's own, where the entries that are
    /// objects of their own are not.
    List,
    /// The fields that something is done to, or the annotations: a list of them is the page's
    /// own, and one of them is not for being named here.
    Fields,
}

/// An object that each page has one of its own of.
pub(super) struct Own {
    /// Where it is on the template.
    pub(super) at: ObjRef,
    /// What it is, as it names others there.
    pub(super) object: Object,
    pub(super) part: Part,
}

/// Which pages a template is read for.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct Kind {
    /// The place of the document that it is in among those that templates are in.
    pub(super) from: usize,
    pub(super) template: ObjRef,
    /// Whether its fields are called otherwise on the page.
    pub(super) is_renamed: bool,
    /// Whether it is the first on the page, which is that page then.
    pub(super) is_first: bool,
}

/// A template as pages are made of it.
pub(super) struct Template {
    /// The place of the document that it is in, whose numbers and names are those of what is
    /// here.
    pub(super) from: usize,
    /// What each page has its own of. The first is the page: where the template is not the
    /// first there, what of that is added to the page.
    pub(super) own: Vec<Own>,
    /// The places among those of what is behind each number that the template names.
    pub(super) places: HashMap<u32, usize>,
    /// What the fields are called on the template that a page has its own of.
    pub(super) names: HashSet<String>,
    /// The places of those that are beneath none.
    pub(super) tops: Vec<usize>,
    /// The places of those that are calculated, in the order that they are in.
    pub(super) calculated: Vec<usize>,
    /// What its fields are that keep their names, and the places of the widgets that are of
    /// those, each by the number of what it is there.
    pub(super) kept: Rc<Kept>,
    pub(super) joined: Vec<(usize, u32)>,
    /// The places of the widgets that a page is to have drawn.
    pub(super) undrawn: Vec<usize>,
    /// Whether it brings a field to sign from another document.
    pub(super) signs: bool,
    /// How many of the scripts say one of `names`, or are too long to be read for it.
    pub(super) scripts: usize,
    /// How many bytes one more page comes to, but for what its fields are under.
    weight: usize,
}

impl Template {
    pub(super) fn weight(&self) -> usize {
        self.weight
    }

    /// How many bytes one more page comes to whose fields are under `parts`, `prefix` in all.
    pub(super) fn cost(&self, parts: &[String], prefix: &str) -> usize {
        // Each is known by the whole of its name, and those above it are.
        let names = self.names.len().saturating_add(parts.len());
        let names = names.saturating_mul(prefix.len());
        names.saturating_add(self.weight)
    }
}

/// The annotations of a page that are objects of their own.
#[derive(Default)]
pub(super) struct Annotations {
    /// Each once, in the order that the page has them in.
    all: Vec<(ObjRef, Dict)>,
    /// The place of each among those, by the numbers that it is named by.
    at: HashMap<u32, usize>,
    /// How many the page lists, whatever they are.
    listed: usize,
}

impl Annotations {
    pub(super) fn widgets(&self, editor: &DocumentEditor) -> Vec<ObjRef> {
        let widgets = self.all.iter().filter(|(_, it)| editor.is_widget(it));
        widgets.map(|(at, _)| *at).collect()
    }

    pub(super) fn weight(&self) -> usize {
        let all = self
            .all
            .iter()
            .map(|(_, annotation)| annotation.weight() + OWN);
        all.fold(self.listed * OWN, usize::saturating_add)
    }
}

/// A field of the template, or a widget of one.
pub(super) struct Titled {
    pub(super) at: ObjRef,
    pub(super) dict: Dict,
    /// What it is called, those above it in front (12.7.3.2); empty where none has a name.
    pub(super) name: String,
    /// What it says that it is called itself.
    pub(super) title: Option<String>,
    /// The one above it.
    pub(super) above: Option<u32>,
    /// How many are above it, the form too.
    pub(super) depth: u32,
    said: Said,
    /// The nearest of itself and those above it that says what it is called.
    titled: Option<u32>,
    /// Whether one above it has a name.
    is_under: bool,
    /// Those under it that have a widget on the template.
    under: Vec<u32>,
}

impl Titled {
    pub(super) fn has(&self, key: Key) -> Option<&Object> {
        self.said.of(key).map(|(value, _)| &**value)
    }

    /// What it is to fill in with, as far as it says a type.
    pub(super) fn kind(&self, editor: &DocumentEditor) -> Option<FieldKind> {
        let kind = Resolve::resolve(editor, self.has(Key::Kind)?).as_name()?;
        let flags = self.has(Key::Flags);
        let flags = flags.and_then(|flags| Resolve::resolve(editor, flags).as_int());
        Some(classify(editor, kind, flags.unwrap_or(0)))
    }
}

/// The fields of the widgets of a template, and those widgets.
#[derive(Default)]
pub(super) struct OfTheWidgets {
    pub(super) all: HashMap<u32, Titled>,
    /// Their numbers, in the order they were met.
    order: Vec<u32>,
}

impl OfTheWidgets {
    /// Those that something can ask for by a name.
    fn named(&self) -> impl Iterator<Item = &Titled> {
        let all = self.order.iter().filter_map(|num| self.all.get(num));
        all.filter(|field| !field.name.is_empty())
    }

    /// The field that `widget` is of (12.7.3.2): the nearest of itself and those above it that
    /// says what it is called.
    pub(super) fn titled(&self, widget: ObjRef) -> Option<&Titled> {
        self.all.get(&self.all.get(&widget.num)?.titled?)
    }

    /// How many bytes there are to read of them, what each lists beneath it with the rest.
    pub(super) fn weight(&self, editor: &DocumentEditor) -> usize {
        let weights = self.all.values().map(|field| {
            let kids = field.dict.get(Name::KIDS);
            let kids = kids.filter(|kids| kids.as_objref().is_some());
            let kids = kids.map(|kids| Resolve::resolve(editor, kids));
            let kids = kids.as_ref().and_then(|kids| kids.as_array());
            field.dict.weight() + kids.map_or(0, <[Object]>::len) * size_of::<Object>() + OWN
        });
        weights.fold(0, usize::saturating_add)
    }
}

/// What is done with the values of an object that a page has its own of.
pub(super) trait Walk {
    /// What stands for `value`, a reference, which is a `part` of what holds it.
    fn named(&mut self, value: &Object, part: Part) -> Object;

    /// What stands for `said`, what an action says of the fields it is done to, or of the
    /// annotations where it `is_of_widgets`.
    fn said(&mut self, said: &Object, is_of_widgets: bool) -> Object;

    /// Looks at `script`, the `/JS` of an action.
    fn script(&mut self, script: &Object);
}

/// Finds what a page has its own of.
struct Finds<'e> {
    /// What reads the template, and what is known of the document that it is in.
    editor: &'e DocumentEditor,
    source: &'e Source<'e>,
    kept: &'e Kept,
    /// The version of the document that the pages are made in.
    version: (u8, u8),
    own: Vec<Own>,
    places: HashMap<u32, usize>,
    /// The numbers that something else is behind which was none of those when it was named, and
    /// the number of that.
    behind: Vec<(u32, u32)>,
    /// The places of those that are still to be gone through.
    left: Vec<usize>,
    names: HashSet<String>,
    /// The fields that an action names in another document, and those above them.
    named: OfTheWidgets,
    /// How many bytes their names may come to yet, with those of the templates' fields.
    titles: &'e mut usize,
    scripts: usize,
    /// How many bytes of script have been read, of this template and those before it.
    read: &'e mut usize,
}

impl Finds<'_> {
    /// What an action says here that names `said` in another document: a field by what it is
    /// called, and an annotation, where it `is_of_widgets`, by that of its field unless the page
    /// has its own. The one that is there does not come here with it.
    fn called(&mut self, said: &Object, is_of_widgets: bool) -> Object {
        let editor = self.editor;
        let at = editor.object_named(said);
        // One of another kind says by `/T` who it is by.
        let is_of_a_field = |it: &Dict| !it.contains_key(Name::SUBTYPE) || editor.is_widget(it);
        let read = at.and_then(|at| Some((at, editor.reading(at, is_of_a_field)?)));
        let Some((at, is_of_a_field)) = read else {
            // A name may be an object of its own too.
            return said.clone();
        };
        let has_its_own = self.places.contains_key(&at.num);
        let has_its_own = has_its_own || self.kept.fields.contains_key(&at.num);
        if is_of_widgets && has_its_own {
            return said.clone();
        }
        if !is_of_a_field {
            return Object::Null;
        }
        editor.climb(at, self.source, &mut self.named, self.titles);
        let name = self.named.titled(at).map(|field| field.name.as_str());
        match name.filter(|name| editor.takes(name.len(), self.titles)) {
            Some(name) => Object::String(encode_text_string(name, self.version)),
            None if has_its_own => said.clone(),
            None => Object::Null,
        }
    }
}

impl Walk for Finds<'_> {
    fn named(&mut self, value: &Object, part: Part) -> Object {
        let found = value
            .as_objref()
            .filter(|r| !self.places.contains_key(&r.num));
        let behind = found.and_then(|r| Some((r, self.editor.object_named(value)?)));
        if let Some((r, at)) = behind {
            let mut place = self.places.get(&at.num).copied();
            if place.is_none() && part != Part::Shared && !self.editor.is_stream(at) {
                let object = Resolve::resolve(self.editor, value);
                let is_copied = match *object {
                    Object::Array(_) => true,
                    Object::Dict(_) => part != Part::Fields,
                    _ => false,
                };
                if is_copied {
                    place = Some(self.own.len());
                    self.left.push(self.own.len());
                    let object = Arc::unwrap_or_clone(object);
                    self.own.push(Own { at, object, part });
                }
            }
            match place {
                Some(place) => self.places.extend([(at.num, place), (r.num, place)]),
                None if at.num != r.num => self.behind.push((r.num, at.num)),
                None => {}
            }
        }
        value.clone()
    }

    fn said(&mut self, said: &Object, is_of_widgets: bool) -> Object {
        if !self.source.is_other() {
            return said.clone();
        }
        let list = Resolve::resolve(self.editor, said);
        match list.as_array() {
            Some(items) => {
                let items = items.iter();
                let items = items.map(|item| self.called(item, is_of_widgets));
                Object::Array(items.collect())
            }
            None => self.called(said, is_of_widgets),
        }
    }

    fn script(&mut self, script: &Object) {
        if self.names.is_empty() {
            return;
        }
        let most = self.editor.document().limits().scripts.max_script_total;
        let mut bytes = Vec::new();
        if *self.read <= most {
            bytes = match Resolve::resolve(self.editor, script).as_string() {
                Some(text) => text.bytes.clone(),
                None => {
                    let stream = Resolve::stream_named(self.editor, script);
                    let read = stream.map(|at| Resolve::stream_decoded(self.editor, at));
                    read.and_then(Result::ok).unwrap_or_default()
                }
            };
        }
        *self.read = self.read.saturating_add(bytes.len());
        let mut says = *self.read > most;
        if !says {
            literals(&decode_text_string(&bytes), &mut |text| {
                // Several are said in one text, with commas between them.
                says |= text.split(',').any(|name| self.names.contains(name.trim()));
            });
        }
        self.scripts = self.scripts.saturating_add(usize::from(says));
    }
}

/// Says what one page has its own of.
pub(super) struct Says<'t> {
    pub(super) editor: &'t DocumentEditor,
    pub(super) template: &'t Template,
    /// Where each of those is on the page.
    pub(super) to: &'t [ObjRef],
    /// The field that stands there for one of the template's, by its number.
    pub(super) fields: &'t HashMap<u32, ObjRef>,
    /// What stands in front of what the fields are called on the template.
    pub(super) prefix: &'t str,
    /// The version of the document that the page is made in.
    pub(super) version: (u8, u8),
}

impl Says<'_> {
    /// What the page has its own of that the template has at the number `num`.
    fn own(&self, num: u32) -> Option<ObjRef> {
        self.to.get(*self.template.places.get(&num)?).copied()
    }
}

impl Walk for Says<'_> {
    fn named(&mut self, value: &Object, _: Part) -> Object {
        let to = value.as_objref().and_then(|r| {
            let field = || self.fields.get(&r.num).copied();
            self.own(r.num).or_else(field)
        });
        to.map_or_else(|| value.clone(), Object::Ref)
    }

    /// The template's fields are said by what the page's are called.
    fn said(&mut self, said: &Object, is_of_widgets: bool) -> Object {
        let version = self.version;
        let names = &self.template.names;
        let parted = &self.template.kept.parted;
        let renamed = |object: &Object| {
            let field = object.as_objref().map(|field| field.num);
            let other = match is_of_widgets {
                true => field.and_then(|field| self.own(*parted.get(&field)?)),
                false => field.and_then(|field| self.fields.get(&field).copied()),
            };
            if other.is_some() {
                return other.map(Object::Ref);
            }
            let name = Resolve::resolve(self.editor, object);
            let name = decode_text_string(&name.as_string()?.bytes);
            let name = names
                .contains(&name)
                .then(|| [self.prefix, &name].concat())?;
            Some(Object::String(encode_text_string(&name, version)))
        };
        let list = Resolve::resolve(self.editor, said);
        let new = match list.as_array() {
            Some(items) => {
                let new: Vec<Option<Object>> = items.iter().map(renamed).collect();
                let is_other = new.iter().any(Option::is_some);
                let new = new.into_iter().zip(items);
                let new = new.map(|(new, item)| new.unwrap_or_else(|| item.clone()));
                is_other.then(|| Object::Array(new.collect()))
            }
            None => renamed(said),
        };
        new.unwrap_or_else(|| said.clone())
    }

    fn script(&mut self, _: &Object) {}
}

impl DocumentEditor {
    /// What pages have their own of that are made of the template of this `kind`, in a document of
    /// this `version`. `None` where that is no page.
    pub(super) fn read_template(
        &self,
        kind: Kind,
        version: (u8, u8),
        making: &mut Making,
    ) -> Option<Template> {
        let (template, dict) = self.dictionary_at(kind.template)?;
        let mut page = match kind.is_first {
            true => self.page_here(&dict),
            false => Dict::new(),
        };
        let key = self.intern(b"Annots");
        let listed = Resolve::resolve_key(self, &dict, key);
        if let Some(listed) = listed.as_array().filter(|listed| !listed.is_empty()) {
            page.insert(key, Object::Array(listed.to_vec()));
        }
        let shared = |at: ObjRef, object: Dict| Own {
            at,
            object: Object::Dict(object),
            part: Part::Shared,
        };
        let annotations = self.annotations_on(template, &dict);
        let mut widgets = annotations.widgets(self);
        let mut own = vec![shared(template, page)];
        let all = annotations.all.into_iter();
        own.extend(all.map(|(at, annotation)| shared(at, annotation)));
        let places = annotations.at.into_iter();
        let mut places: HashMap<u32, usize> = places.map(|(num, at)| (num, at + 1)).collect();
        places.insert(template.num, 0);

        let kept = making.kept.get(&(kind.from, template.num));
        let kept = kept.filter(|_| !kind.is_renamed).cloned();
        let kept = kept.unwrap_or_default();
        let source = making.sources.get(kind.from)?;
        let mut sizes = 0_usize;
        let mut undrawn = Vec::new();
        for widget in &widgets {
            let place = places.get(&widget.num);
            if let Some((place, size)) = place.zip(source.undrawn(widget.num)) {
                sizes = sizes.saturating_add(size);
                undrawn.push(*place);
            }
        }
        let mut joined = Vec::new();
        widgets.retain(|widget| {
            let Some(joins) = kept.widgets.get(&widget.num) else {
                return true;
            };
            let place = places.get(&widget.num).copied().unwrap_or(0);
            if let Some(own) = own.get_mut(place) {
                own.object = Object::Dict(joins.dict.clone());
            }
            joined.push((place, widget.num));
            sizes = sizes.saturating_add(joins.size);
            false
        });
        let fields = self.fields_of(&widgets, kind.from, making);
        let mut names = HashSet::new();
        for field in fields.named() {
            let next = own.len();
            let place = *places.entry(field.at.num).or_insert(next);
            if place == next {
                own.push(shared(field.at, Dict::new()));
            }
            names.insert(field.name.clone());
        }
        for own in own.iter_mut().skip(1) {
            if let Some(field) = fields.all.get(&own.at.num) {
                own.object = Object::Dict(self.field_here(field, &mut making.titles));
            }
        }

        let source = making.sources.get(kind.from)?;
        let mut finds = Finds {
            editor: self,
            source,
            kept: &kept,
            version,
            left: (1..own.len()).chain([0]).collect(),
            own,
            places,
            behind: Vec::new(),
            names,
            named: OfTheWidgets::default(),
            titles: &mut making.titles,
            scripts: 0,
            read: &mut making.scripts,
        };
        while let Some(place) = finds.left.pop() {
            let own = finds
                .own
                .get(place)
                .map(|own| (own.object.clone(), own.part));
            let Some((object, part)) = own else {
                continue;
            };
            let object = self.walked(&object, part, &mut finds, 0);
            if let Some(own) = finds.own.get_mut(place) {
                own.object = object;
            }
        }
        for (named, behind) in std::mem::take(&mut finds.behind) {
            let place = finds.places.get(&behind).copied();
            finds.places.extend(place.map(|place| (named, place)));
        }

        let (own, places, names) = (finds.own, finds.places, finds.names);
        let scripts = finds.scripts;
        let tops = fields.named().filter(|field| !field.is_under);
        let tops = tops.filter_map(|field| places.get(&field.at.num).copied());
        let of_the_form = own.iter().zip(0usize..);
        let of_the_form = of_the_form.filter(|(own, _)| !kept.widgets.contains_key(&own.at.num));
        let calculated = of_the_form.filter_map(|(own, place)| {
            let order = source.order.get(&own.at.num)?;
            Some((*order, place))
        });
        let calculated: BTreeMap<usize, usize> = calculated.collect();
        let weights = own
            .iter()
            .map(|own| own.object.weight() + size_of::<Object>() + OWN);
        let moved = kept.moved.iter().map(String::len);
        let weights = weights.chain(names.iter().map(String::len)).chain(moved);
        let signs = |field: &Titled| field.kind(self) == Some(FieldKind::Signature);
        Some(Template {
            from: kind.from,
            tops: tops.collect(),
            calculated: calculated.into_values().collect(),
            weight: weights.fold(sizes, usize::saturating_add),
            signs: source.is_other() && fields.named().any(signs),
            scripts,
            kept,
            joined,
            undrawn,
            names,
            places,
            own,
        })
    }

    /// The annotations of the page at `page`, whose dictionary is `dict`, that are objects of
    /// their own.
    pub(super) fn annotations_on(&self, page: ObjRef, dict: &Dict) -> Annotations {
        let mut found = Annotations::default();
        let listed = Resolve::resolve_key(self, dict, self.intern(b"Annots"));
        let listed = listed.as_array().unwrap_or_default();
        found.listed = listed.len();
        for r in listed.iter().filter_map(Object::as_objref) {
            if r.num == page.num || found.at.contains_key(&r.num) {
                continue;
            }
            // What names one that is known is not another to read.
            let at = self.object_named(&Object::Ref(r)).unwrap_or(page);
            if at != page && !found.at.contains_key(&at.num) {
                if let Some(annotation) = self.dictionary_at(at) {
                    found.at.insert(at.num, found.all.len());
                    found.all.push(annotation);
                }
            }
            let place = found.at.get(&at.num).copied();
            found.at.extend(place.map(|place| (r.num, place)));
        }
        found
    }

    /// The entries of a page made of the template whose dictionary is `dict`, as they stand
    /// there, its annotations and what it is called aside.
    fn page_here(&self, dict: &Dict) -> Dict {
        let mut out = dict.clone();
        let of_the_template: [&[u8]; 5] = [
            b"Annots",
            b"B",
            b"DPart",
            b"Parent",
            b"TemplateInstantiated",
        ];
        for key in of_the_template {
            out = without(&out, self.intern(key));
        }
        // A template that is shown says some of it in the nodes above it, which are not above
        // the page.
        self.state_above(dict, &mut out);
        out.insert(Name::TYPE, self.name_object(b"Page"));
        out
    }

    /// The fields of `widgets`, of the document at `from`, each read once.
    pub(super) fn fields_of(
        &self,
        widgets: &[ObjRef],
        from: usize,
        making: &mut Making,
    ) -> OfTheWidgets {
        let mut fields = OfTheWidgets::default();
        if let Some(source) = making.sources.get(from) {
            for widget in widgets {
                self.climb(*widget, source, &mut fields, &mut making.titles);
            }
        }
        fields
    }

    /// Reads the field or the widget `r`, and those above it, into `fields`, each once. One for
    /// whose name there is no `room` has none.
    fn climb(&self, r: ObjRef, source: &Source, fields: &mut OfTheWidgets, room: &mut usize) {
        let mut way: Vec<(ObjRef, Dict)> = Vec::new();
        let mut next = Some(r);
        let mut above = None;
        while let Some(r) = next.filter(|_| way.len() <= limits::MAX_NEST_DEPTH as usize) {
            let at = self.object_named(&Object::Ref(r)).unwrap_or(r);
            above = Some(at.num).filter(|num| fields.all.contains_key(num));
            // One that is above itself ends the way as one that is above none.
            if above.is_some() || way.iter().any(|(met, _)| met.num == at.num) {
                break;
            }
            let Some((at, dict)) = self.dictionary_at(at) else {
                break;
            };
            next = dict.get_ref(Name::PARENT);
            next = next.or_else(|| source.form.above(at));
            way.push((at, dict));
        }
        let title = self.intern(b"T");
        for (at, dict) in way.into_iter().rev() {
            let within = above.and_then(|num| fields.all.get_mut(&num));
            let (mut said, mut titled) = (source.said.clone(), None);
            let mut depth = 1;
            let mut name = within.map(|within| {
                within.under.push(at.num);
                (said, titled) = (within.said.clone(), within.titled);
                depth = within.depth + 1;
                within.name.as_str()
            });
            let name = name.get_or_insert_default();
            let is_under = !name.is_empty();
            let own = Resolve::resolve_key(self, &dict, title);
            let own = own.as_string().map(|own| decode_text_string(&own.bytes));
            let own = own.filter(|own| !own.is_empty());
            let size = name.len() + own.as_ref().map_or(0, |own| own.len() + 1);
            let name = match (self.takes(size, room), &own) {
                (false, _) => String::new(),
                (true, None) => (*name).to_owned(),
                (true, Some(own)) if !is_under => own.clone(),
                (true, Some(own)) => [name, ".", own].concat(),
            };
            if own.is_some() && !name.is_empty() {
                titled = Some(at.num);
            }
            for (key, name) in Key::ALL {
                let value = dict.get(self.intern(name));
                let value = value.filter(|value| !Resolve::resolve(self, value).is_null());
                if let Some(value) = value {
                    said.say(key, value.clone(), depth);
                }
            }
            fields.order.push(at.num);
            let field = Titled {
                at,
                dict,
                name,
                title: own,
                above,
                depth,
                said,
                titled,
                is_under,
                under: Vec::new(),
            };
            above = Some(at.num);
            fields.all.insert(at.num, field);
        }
    }

    /// Takes `size` bytes from the `room` that there is for what the fields of templates are
    /// called and take from others. Whether there are as many: the form is not read whole
    /// otherwise.
    fn takes(&self, size: usize, room: &mut usize) -> bool {
        let left = room.checked_sub(size);
        if left.is_none() {
            let document = self.document();
            document.warn_once(None, WarningKind::FieldTreeTruncated);
        }
        *room = left.unwrap_or(0);
        left.is_some()
    }

    /// `field` as a page has one of its own, with what it names by the numbers of the template:
    /// one that is beneath none is beneath none here either.
    fn field_here(&self, field: &Titled, room: &mut usize) -> Dict {
        let mut dict = without(&field.dict, Name::KIDS);
        if field.name.is_empty() {
            return without(&dict, Name::PARENT);
        }
        if !field.under.is_empty() {
            let listed = Resolve::resolve_key(self, &field.dict, Name::KIDS);
            let listed = listed.as_array().unwrap_or_default().iter();
            let listed = listed
                .filter_map(|kid| self.object_named(kid))
                .zip(0usize..);
            let mut place = HashMap::new();
            for (kid, at) in listed {
                place.entry(kid.num).or_insert(at);
            }
            let mut under = field.under.clone();
            under.sort_by_key(|kid| place.get(kid).copied().unwrap_or(usize::MAX));
            let kids = under.iter().map(|kid| Object::Ref(ObjRef::new(*kid, 0)));
            dict.insert(Name::KIDS, Object::Array(kids.collect()));
        }
        if !field.is_under {
            // None of those above it is so here.
            self.say_too(field, 0, &mut dict, room);
            dict = without(&dict, Name::PARENT);
        }
        if field.kind(self) == Some(FieldKind::Signature) {
            // What a signed one shows is who signed the template.
            if field.has(Key::Value).is_some() {
                dict = without(&dict, self.intern(b"AP"));
            }
            dict = without(&dict, self.intern(b"V"));
        }
        dict
    }

    /// Has `dict`, which is made of `field`, say what that takes from those above it that have as
    /// many above them as `from` or more (12.7.3.1).
    pub(super) fn say_too(&self, field: &Titled, from: u32, dict: &mut Dict, room: &mut usize) {
        for key in Key::ALL {
            let said = field.said.of(key.0);
            let is_from_there = said.is_some_and(|(_, depth)| (from..field.depth).contains(depth));
            if is_from_there && key.0 != Key::Options {
                self.say(field, key, dict, room);
            }
        }
    }

    /// Has `dict`, a widget that is one of `field` no more, say how that has its text shown,
    /// where it does not itself.
    pub(super) fn say_how(&self, field: &Titled, dict: &mut Dict, room: &mut usize) {
        for key in Key::ALL {
            let is_how = matches!(key.0, Key::Appearance | Key::Quadding);
            if is_how && !dict.contains_key(self.intern(key.1)) {
                self.say(field, key, dict, room);
            }
        }
    }

    /// Has `dict` say what `field` has under `key`, as far as there is `room` for that.
    fn say(&self, field: &Titled, (key, name): (Key, &[u8]), dict: &mut Dict, room: &mut usize) {
        if let Some(value) = field.has(key) {
            if self.takes(value.weight(), room) {
                dict.insert(self.intern(name), value.clone());
            }
        }
    }

    /// `value`, which is a `part` of something that a page has its own of, as `walk` has it.
    pub(super) fn walked(
        &self,
        value: &Object,
        part: Part,
        walk: &mut impl Walk,
        depth: u32,
    ) -> Object {
        // No value a file states nests so deep (the parser's own cap).
        if depth > limits::MAX_NEST_DEPTH {
            return Object::Null;
        }
        match value {
            Object::Ref(_) => walk.named(value, part),
            Object::Array(items) => {
                let part = match part {
                    Part::Action => Part::Action,
                    _ => Part::Shared,
                };
                let items = items.iter();
                let items = items.map(|item| self.walked(item, part, walk, depth + 1));
                Object::Array(items.collect())
            }
            Object::Dict(dict) => Object::Dict(self.walked_dict(dict, part, walk, depth)),
            other => other.clone(),
        }
    }

    fn walked_dict(&self, dict: &Dict, part: Part, walk: &mut impl Walk, depth: u32) -> Dict {
        let name = |key: &[u8]| Resolve::resolve_key(self, dict, self.intern(key)).as_name();
        let bytes = |name: Name| Resolve::name_bytes(self, name);
        let kind = name(b"S").and_then(bytes);
        let kind = kind.as_deref().unwrap_or_default();
        let is_lock = name(b"Action").is_some();
        let mut out = Dict::with_capacity(dict.len());
        for (key, value) in dict.iter() {
            let bytes = Resolve::name_bytes(self, *key);
            let key_bytes = bytes.as_deref().unwrap_or_default();
            let says_fields = match key_bytes {
                b"T" => kind == b"Hide",
                b"Fields" => is_lock || matches!(kind, b"ResetForm" | b"SubmitForm"),
                _ => false,
            };
            let part = match key_bytes {
                b"StructParent" | b"StructParents" => continue,
                _ if part == Part::Actions => Part::Action,
                b"A" | b"Next" | b"PA" => Part::Action,
                b"AA" => Part::Actions,
                // A thread, which is an article's.
                b"D" if kind == b"Thread" => Part::Shared,
                b"D" | b"Dest" | b"Lock" | b"Popup" => Part::List,
                b"Fields" | b"T" => Part::Fields,
                _ => Part::Shared,
            };
            if key_bytes == b"JS" {
                walk.script(value);
            }
            let said = says_fields.then(|| walk.said(value, kind == b"Hide"));
            let value = said.as_ref().unwrap_or(value);
            out.insert(*key, self.walked(value, part, walk, depth + 1));
        }
        out
    }
}
