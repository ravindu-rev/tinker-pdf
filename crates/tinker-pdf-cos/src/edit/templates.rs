//! A page made of a page template (12.7.6 of ISO 32000-1, 12.7.7 of ISO 32000-2).
//!
//! The page has its own of what can be of one page only: its annotations, the fields that
//! their widgets are of, and what they do, where that says one of these. What is only
//! drawn, or handed on, is the template's, which both then name: the content, the
//! resources, an appearance, a file.
//!
//! A field is found by its name, so each gets one that no other has, by the scheme that
//! an FDF file's template has for it (`/Rename`, 12.7.7.3.3): in front of what it is called
//! on the template is `P5.REPEAT_0.`, for the page's number, the template's name, and how
//! many of that template's were on a page of that number before.

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap, HashSet};

use super::fields::Fields;
use super::forms::MAX_NAME_BYTES;
use super::{without, DocumentEditor};
use crate::form::inherited_in;
use crate::limits;
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::pages;
use crate::resolve::Resolve;
use crate::script::literals;
use crate::templates::{named_pages, PageTemplate};
use crate::text_string::{decode_text_string, encode_text_string};

/// A page that was made of a template ([`DocumentEditor::spawn_page`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpawnedPage {
    /// The page.
    pub page: ObjRef,
    /// What stands in front of what each of its fields is called on the template, such as
    /// `P5.REPEAT_0.`; empty where the template has no field.
    pub prefix: String,
    /// How many of its scripts say what one of the fields is called on the template, or are
    /// too long to be read for it. A script is not edited: it goes on asking for the
    /// template's field.
    pub scripts: usize,
}

/// Why no page was made of a template.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpawnError {
    /// The document has no template of this name.
    NoSuchTemplate,
    /// The page would stand past the end of the document.
    PastTheEnd {
        /// How many pages it has.
        pages: u32,
    },
    /// The page's fields would be under one that is a field to fill in, which can have
    /// none under it (12.7.3.2).
    NameTaken {
        /// What that field is called.
        field: String,
    },
}

impl std::fmt::Display for SpawnError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SpawnError::NoSuchTemplate => f.write_str("there is no page template of this name"),
            SpawnError::PastTheEnd { pages } => {
                write!(
                    f,
                    "a page would stand past the end of the {pages} there are"
                )
            }
            SpawnError::NameTaken { field } => {
                write!(
                    f,
                    "the field {field} is one to fill in and can have none under it"
                )
            }
        }
    }
}

impl std::error::Error for SpawnError {}

/// What a value of the template's is to what holds it.
#[derive(Clone, Copy, PartialEq)]
enum Part {
    /// Nothing the page has its own of: what is an object of its own both name.
    Shared,
    /// An action, or a list of them (12.6.2).
    Action,
    /// Actions, each by what it is done on (12.6.3).
    Actions,
    /// Where something goes to, or what it is done to: the page's own, where the entries
    /// that are objects of their own are not.
    List,
}

/// What a page that is being made has its own of.
#[derive(Default)]
struct Own {
    /// Each object, by what its number is on the template.
    to: HashMap<u32, ObjRef>,
    /// Those that are still to be written: where to, what they are of, and that.
    left: Vec<(ObjRef, ObjRef, Object, Part)>,
    /// What the fields are called on the template.
    names: HashSet<String>,
    /// What stands in front of that here.
    prefix: String,
    /// How many of the scripts say one of them.
    scripts: usize,
    /// How many bytes of script have been read.
    read: usize,
}

/// A field of the template, or a widget of one.
struct Titled {
    at: ObjRef,
    dict: Dict,
    /// What it is called, those above it in front (12.7.3.2); empty where none has a name.
    name: String,
    /// Whether one above it has a name.
    is_under: bool,
    /// Those under it that have a widget on the template.
    under: Vec<u32>,
}

/// The fields of the widgets of a template, and those widgets.
#[derive(Default)]
struct OfTheWidgets {
    all: HashMap<u32, Titled>,
    /// Their numbers, in the order they were met.
    order: Vec<u32>,
}

impl OfTheWidgets {
    /// Those that something can ask for by a name.
    fn named(&self) -> impl Iterator<Item = &Titled> {
        let all = self.order.iter().filter_map(|num| self.all.get(num));
        all.filter(|field| !field.name.is_empty())
    }
}

impl DocumentEditor {
    /// The page templates of the document as this editor has it, as
    /// [`crate::templates::page_templates`] lists a document's.
    #[must_use]
    pub fn page_templates(&self) -> Vec<PageTemplate> {
        named_pages(self, || self.page_refs())
    }

    /// Makes a page of the template that is called `name`, and puts it before the page at
    /// `index`, or after the last.
    ///
    /// It is drawn as the template is, by the same content and resources, has a copy of
    /// each of its annotations, and says which template it is of
    /// (`/TemplateInstantiated`). It is no template itself, and has no part in the
    /// document's structure tree, nor in an article that runs through the template.
    ///
    /// Each field of the template is another one there, which has the same value until one
    /// of the two is filled in, and is called what it is on the template with
    /// `P5.REPEAT_0.` in front, for the fifth page and a template called `REPEAT`. The last
    /// number is the least that no field has yet: 0 for the first page of the template that
    /// is made the fifth, and 1 for one that is made the fifth after it. A full stop in the
    /// template's name parts the name of a field as any other does. A field that is
    /// calculated is so after those that were before (`/CO`), one that is signed on the
    /// template is not on the page, and an action that hides, resets or sends one of the
    /// template's fields does that to the page's.
    ///
    /// # Errors
    /// [`SpawnError`], and then nothing was written.
    pub fn spawn_page(&mut self, name: &[u8], index: u32) -> Result<SpawnedPage, SpawnError> {
        let _entry = self.enter("spawn_page");
        let pages = self.page_count();
        let templates = self.page_templates();
        let template = templates.iter().find(|template| template.name == name);
        let template = template.and_then(|template| self.dictionary_at(template.reference));
        let template = template.ok_or(SpawnError::NoSuchTemplate)?;
        if index > pages {
            return Err(SpawnError::PastTheEnd { pages });
        }
        self.transaction(|editor| editor.spawn(template, name, index))
    }

    fn spawn(
        &mut self,
        (template, dict): (ObjRef, Dict),
        name: &[u8],
        index: u32,
    ) -> Result<SpawnedPage, SpawnError> {
        // First, since what a node above the template says inline then has an object of its
        // own, for the page to name.
        self.ensure_order();
        let page = self.allocate();
        let mut own = Own::default();
        own.to.insert(template.num, page);

        let annotations = self.intern(b"Annots");
        let listed = Resolve::resolve_key(self, &dict, annotations);
        let listed = listed.as_array().unwrap_or_default();
        let form = self.fields_of_the_form();
        let widget = self.intern(b"Widget");
        let mut fields = OfTheWidgets::default();
        let mut copied = Vec::new();
        for r in listed.iter().filter_map(Object::as_objref) {
            let Some((at, annotation)) = self.dictionary_at(r) else {
                continue;
            };
            let to = own.to.get(&at.num).copied();
            let to = to.unwrap_or_else(|| {
                let to = self.allocate();
                copied.push((to, at));
                if Resolve::resolve_key(self, &annotation, Name::SUBTYPE).as_name() == Some(widget)
                {
                    self.climb(at, &form, &mut fields);
                }
                to
            });
            own.to.extend([(at.num, to), (r.num, to)]);
        }
        for field in fields.named() {
            if let Entry::Vacant(place) = own.to.entry(field.at.num) {
                let to = self.allocate();
                place.insert(to);
                copied.push((to, field.at));
            }
            own.names.insert(field.name.clone());
        }
        let above = match own.names.is_empty() {
            true => None,
            false => self.in_front(index, name, &mut own.prefix)?,
        };

        for (to, at) in copied {
            let dict = match fields.all.get(&at.num) {
                Some(field) => self.field_here(field, above),
                None => self
                    .dictionary_at(at)
                    .map(|(_, dict)| dict)
                    .unwrap_or_default(),
            };
            own.left.push((to, at, Object::Dict(dict), Part::Shared));
        }
        let mut dict = self.page_here((template, &dict), name);
        if !listed.is_empty() {
            dict.insert(annotations, Object::Array(listed.to_vec()));
        }
        own.left
            .push((page, template, Object::Dict(dict), Part::Shared));
        while let Some((to, at, object, part)) = own.left.pop() {
            let object = self.on_the_page(&object, part, &mut own, 0);
            self.put_stated(to, object);
            self.record_copy(to, at);
        }

        let at = index as usize;
        self.ensure_order().insert(at, page);
        let tops = fields.named().filter(|field| !field.is_under);
        let tops: Vec<ObjRef> = tops
            .filter_map(|field| own.to.get(&field.at.num).copied())
            .collect();
        for top in tops {
            self.attach_field(above, top);
        }
        self.calculate_too(&own);
        Ok(SpawnedPage {
            page,
            prefix: own.prefix,
            scripts: own.scripts,
        })
    }

    /// The entries of the page made of the template `dict`, which is at `template` and called
    /// `name`, as they stand there, its annotations aside.
    fn page_here(&self, (template, dict): (ObjRef, &Dict), name: &[u8]) -> Dict {
        let mut out = dict.clone();
        for key in [&b"Annots"[..], b"B", b"DPart", b"Parent"] {
            out = without(&out, self.intern(key));
        }
        // A template that is shown says some of it in the nodes above it (7.7.3.4), which
        // are not above the page.
        for key in pages::inheritable_keys(self.document()) {
            if let Some(value) = inherited_in(self, template, key, |value| !value.is_null()) {
                out.insert(key, value);
            }
        }
        out.insert(Name::TYPE, self.name_object(b"Page"));
        // One that is text of two bytes a character cannot be said by a name (7.3.5).
        let is_a_name = (1..=MAX_NAME_BYTES).contains(&name.len()) && !name.contains(&0);
        if is_a_name {
            let key = self.intern(b"TemplateInstantiated");
            out.insert(key, self.name_object(name));
        }
        out
    }

    /// Reads the field or the widget `r`, and those above it, into `fields`, each once.
    fn climb(&self, r: ObjRef, form: &Fields, fields: &mut OfTheWidgets) {
        let mut way: Vec<(ObjRef, Dict)> = Vec::new();
        let mut next = Some(r);
        let mut above = None;
        while let Some(r) = next.filter(|_| way.len() <= limits::MAX_NEST_DEPTH as usize) {
            above = Some(r.num).filter(|num| fields.all.contains_key(num));
            let Some((at, dict)) = self.dictionary_at(r).filter(|_| above.is_none()) else {
                break;
            };
            above = Some(at.num).filter(|num| fields.all.contains_key(num));
            // One that is above itself ends the way as one that is above none.
            if above.is_some() || way.iter().any(|(met, _)| met.num == at.num) {
                break;
            }
            next = dict.get_ref(Name::PARENT).or_else(|| form.above(at));
            way.push((at, dict));
        }
        let title = self.intern(b"T");
        for (at, dict) in way.into_iter().rev() {
            let within = above.and_then(|num| fields.all.get_mut(&num));
            let mut name = within.map(|within| {
                within.under.push(at.num);
                within.name.clone()
            });
            let name = name.get_or_insert_default();
            let is_under = !name.is_empty();
            let own = Resolve::resolve_key(self, &dict, title);
            let own = own.as_string().map(|own| decode_text_string(&own.bytes));
            if let Some(own) = own.filter(|own| !own.is_empty()) {
                if is_under {
                    name.push('.');
                }
                name.push_str(&own);
            }
            above = Some(at.num);
            fields.order.push(at.num);
            let field = Titled {
                at,
                dict,
                name: std::mem::take(name),
                is_under,
                under: Vec::new(),
            };
            fields.all.insert(at.num, field);
        }
    }

    /// Settles what stands in front of the names of the fields of a page at `index`, made of
    /// the template that is called `name`, into `prefix`, and returns the field that they
    /// are under for it.
    fn in_front(
        &mut self,
        index: u32,
        name: &[u8],
        prefix: &mut String,
    ) -> Result<Option<ObjRef>, SpawnError> {
        let name = decode_text_string(name);
        let mut parts = vec![format!("P{}", u64::from(index) + 1)];
        parts.extend(
            name.split('.')
                .filter(|part| !part.is_empty())
                .map(str::to_string),
        );
        if parts.len() == 1 {
            parts.push(String::new());
        }
        let title = parts.join(".");
        let mut taken = HashSet::new();
        for field in self
            .fields()
            .into_iter()
            .filter(|field| !field.name.is_empty())
        {
            let after = title.strip_prefix(&field.name);
            if after.is_some_and(|after| after.starts_with('.')) {
                return Err(SpawnError::NameTaken { field: field.name });
            }
            let after = field.name.strip_prefix(&title);
            let after = after.and_then(|after| after.strip_prefix('_')?.split('.').next());
            taken.extend(after.and_then(|ordinal| ordinal.parse::<u64>().ok()));
        }
        let ordinal = (0..)
            .find(|ordinal| !taken.contains(ordinal))
            .unwrap_or(u64::MAX);
        if let Some(last) = parts.last_mut() {
            last.push_str(&format!("_{ordinal}"));
        }
        *prefix = parts.join(".") + ".";
        let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
        let above = self.field_ancestors(&parts);
        let above = above.map_err(|field| SpawnError::NameTaken { field })?;
        Ok(above.last().copied())
    }

    /// `field` as the page is to have it, with what it names by the numbers of the template:
    /// under `above`, or what it was under there.
    fn field_here(&self, field: &Titled, above: Option<ObjRef>) -> Dict {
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
            let place: BTreeMap<u32, usize> = listed.map(|(kid, at)| (kid.num, at)).collect();
            let mut under = field.under.clone();
            under.sort_by_key(|kid| place.get(kid).copied().unwrap_or(usize::MAX));
            let kids = under.iter().map(|kid| Object::Ref(ObjRef::new(*kid, 0)));
            dict.insert(Name::KIDS, Object::Array(kids.collect()));
        }
        if let Some(above) = above.filter(|_| !field.is_under) {
            // What one above it says for it (12.7.3.1), which has no name and so is not
            // there.
            for key in [&b"FT"[..], b"Ff", b"V", b"DV", b"MaxLen", b"DA", b"Q"] {
                let key = self.intern(key);
                if let Some(value) = inherited_in(self, field.at, key, |value| !value.is_null()) {
                    dict.insert(key, value);
                }
            }
            dict.insert(Name::PARENT, Object::Ref(above));
        }
        let value = self.intern(b"V");
        let kind = inherited_in(self, field.at, self.intern(b"FT"), |kind| !kind.is_null());
        let kind = kind.and_then(|kind| self.resolve(&kind).as_name());
        if kind == Some(self.intern(b"Sig")) {
            // What a signed one shows is who signed the template.
            if inherited_in(self, field.at, value, |value| !value.is_null()).is_some() {
                dict = without(&dict, self.intern(b"AP"));
            }
            dict = without(&dict, value);
        }
        dict
    }

    /// `value`, which is a `part` of something of the template's, as the page has it.
    fn on_the_page(&mut self, value: &Object, part: Part, own: &mut Own, depth: u32) -> Object {
        // No value a file states nests so deep (the parser's own cap).
        if depth > limits::MAX_NEST_DEPTH {
            return Object::Null;
        }
        match value {
            Object::Ref(r) => {
                let last = || own.to.get(&self.object_named(value)?.num);
                if let Some(to) = own.to.get(&r.num).or_else(last) {
                    return Object::Ref(*to);
                }
                let behind = (part != Part::Shared).then_some(*r);
                let behind = behind
                    .and_then(|r| self.object_behind(r))
                    .filter(|(at, object)| {
                        let is_copied = matches!(**object, Object::Dict(_) | Object::Array(_));
                        is_copied && !self.is_stream(*at)
                    });
                let Some((at, object)) = behind else {
                    return value.clone();
                };
                let to = own.to.get(&at.num).copied();
                let to = to.unwrap_or_else(|| {
                    let to = self.allocate();
                    own.left.push((to, at, object.as_ref().clone(), part));
                    to
                });
                own.to.extend([(at.num, to), (r.num, to)]);
                Object::Ref(to)
            }
            Object::Array(items) => {
                let part = match part {
                    Part::Action => Part::Action,
                    _ => Part::Shared,
                };
                let items = items.iter();
                let items = items.map(|item| self.on_the_page(item, part, own, depth + 1));
                Object::Array(items.collect())
            }
            Object::Dict(dict) => Object::Dict(self.dict_on_the_page(dict, part, own, depth)),
            other => other.clone(),
        }
    }

    fn dict_on_the_page(&mut self, dict: &Dict, part: Part, own: &mut Own, depth: u32) -> Dict {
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
                b"D" | b"Dest" | b"Fields" | b"Lock" | b"Popup" | b"T" => Part::List,
                _ => Part::Shared,
            };
            if key_bytes == b"JS" && self.says_a_field(value, own) {
                own.scripts = own.scripts.saturating_add(1);
            }
            let said = says_fields.then(|| self.said_here(value, own));
            let value = said.as_ref().unwrap_or(value);
            let value = self.on_the_page(value, part, own, depth + 1);
            out.insert(*key, value);
        }
        out
    }

    /// `said`, what an action says of the fields it is done to, where the template's are
    /// said by what the page's are called.
    fn said_here(&self, said: &Object, own: &Own) -> Object {
        let version = self.text_version();
        let renamed = |object: &Object| {
            let name = decode_text_string(&Resolve::resolve(self, object).as_string()?.bytes);
            let name = own
                .names
                .contains(&name)
                .then(|| format!("{}{name}", own.prefix))?;
            Some(Object::String(encode_text_string(&name, version)))
        };
        let list = Resolve::resolve(self, said);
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

    /// Whether `script`, the `/JS` of an action, says what a field of the template is called
    /// there, or is one more than are read.
    fn says_a_field(&self, script: &Object, own: &mut Own) -> bool {
        if own.names.is_empty() {
            return false;
        }
        let bytes = match Resolve::resolve(self, script).as_string() {
            Some(text) => text.bytes.clone(),
            None => {
                let stream = script.as_objref().and_then(|r| self.object_behind(r));
                let read = stream.map(|(at, _)| Resolve::stream_decoded(self, at));
                read.and_then(Result::ok).unwrap_or_default()
            }
        };
        own.read = own.read.saturating_add(bytes.len());
        if own.read > limits::MAX_SCRIPT_TOTAL {
            return true;
        }
        let mut says = false;
        literals(&decode_text_string(&bytes), &mut |text| {
            // Several are said in one text, with commas between them.
            says |= text.split(',').any(|name| own.names.contains(name.trim()));
        });
        says
    }

    /// Has each of the page's fields that is calculated on the template be so here, after
    /// all that are (12.7.2, `/CO`).
    fn calculate_too(&mut self, own: &Own) {
        let Some((home, mut form)) = self.acroform() else {
            return;
        };
        let key = self.intern(b"CO");
        let listed = Resolve::resolve_key(self, &form, key);
        let listed = listed.as_array().unwrap_or_default().iter();
        let listed = listed.filter_map(|field| self.object_named(field));
        let new: Vec<ObjRef> = listed.filter_map(|r| own.to.get(&r.num).copied()).collect();
        let mut is_other = false;
        for field in new {
            is_other |= self.push_to_list(&mut form, key, Object::Ref(field));
        }
        if is_other {
            self.put_acroform(home, form);
        }
    }
}
