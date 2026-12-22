//! Interactive forms (12.7): a source's fields after the document's, each
//! called, drawn and worked out here as it was there.
//!
//! What a source's form is to say here is settled before any of its objects is
//! copied, since its fields say names the joined form may have for others, and
//! the fields are added after its pages, whose widgets they are. The joined form
//! is written when the merge ends, and one that no source adds to is left as it
//! is.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use tinker_pdf_cos::{
    decode_text_string, fill, form, limits, CosDocument, Dict, DocumentEditor, Name, ObjRef,
    Object, PdfString, Resolve,
};

use super::alike::Alike;
use super::copying::Copying;
use super::names::{
    first_part, retitled, Call, Entries, Held, NameKind, Names, Renaming, Sayings, Spelled,
};
use super::report::{MergeWarning, MergeWarningKind, Report};
use super::room::Room;
use super::trees::{change_in, keyed, Replaced};

/// The categories of default resources that a `/DA` says one of by its name.
const SAID: [&[u8]; 4] = [b"ColorSpace", b"ExtGState", b"Font", b"Pattern"];

/// The entries of a form that are joined each in its own way (Table 218). Any
/// other is the document's where it has one.
const JOINED: [&[u8]; 8] = [
    b"CO",
    b"DA",
    b"DR",
    b"Fields",
    b"NeedAppearances",
    b"Q",
    b"SigFlags",
    b"XFA",
];

/// What forms call the standard fonts (9.6.2.2) in their default resources,
/// which a reader knows them by where a form has nothing of the name.
const USUAL: [(&[u8], &[u8]); 14] = [
    (b"CoBO", b"Courier-BoldOblique"),
    (b"CoBo", b"Courier-Bold"),
    (b"CoOb", b"Courier-Oblique"),
    (b"Cour", b"Courier"),
    (b"HeBO", b"Helvetica-BoldOblique"),
    (b"HeBo", b"Helvetica-Bold"),
    (b"HeOb", b"Helvetica-Oblique"),
    (b"Helv", b"Helvetica"),
    (b"Symb", b"Symbol"),
    (b"TiBI", b"Times-BoldItalic"),
    (b"TiBo", b"Times-Bold"),
    (b"TiIt", b"Times-Italic"),
    (b"TiRo", b"Times-Roman"),
    (b"ZaDb", b"ZapfDingbats"),
];

/// Whether `font`, which is under `name`, is what a reader takes the name for
/// where there is nothing under it.
fn is_usual<R: Resolve + ?Sized>(view: &R, name: &[u8], font: &Object) -> bool {
    let known = USUAL.iter().find(|(usual, _)| *usual == name);
    let font = view.resolve(font);
    let (Some((_, known)), Some(font)) = (known, font.as_dict()) else {
        return false;
    };
    let base = view.resolve_key(font, view.intern(b"BaseFont")).as_name();
    base.and_then(|base| view.name_bytes(base)).as_deref() == Some(known)
}

fn is_dict<R: Resolve + ?Sized>(view: &R, r: ObjRef) -> bool {
    view.get(r).is_ok_and(|object| object.as_dict().is_some())
}

/// The entries of `form` that are not joined in a way of their own.
fn others<R: Resolve + ?Sized>(view: &R, form: &Dict) -> Entries {
    let others = keyed(view, Some(form));
    others
        .filter(|(key, value)| !JOINED.contains(&&key[..]) && !view.resolve(value).is_null())
        .collect()
}

/// The names of a field and of those it is in, innermost first.
struct Title {
    text: String,
    within: Option<Rc<Title>>,
}

impl Title {
    /// The fully qualified name (12.7.3.2), or as much of its end as there is
    /// `room` for: fields may share the names they are in.
    fn qualified(&self, room: &Room) -> String {
        let mut parts = Vec::new();
        let mut next = Some(self);
        while let Some(title) = next.filter(|title| room.takes(title.text.len())) {
            parts.push(title.text.as_str());
            next = title.within.as_deref();
        }
        parts.reverse();
        parts.join(".")
    }
}

/// A field on the way down a form's tree, with what those it is in say for it.
struct Node {
    at: ObjRef,
    depth: u32,
    within: Option<Rc<Title>>,
    /// Whether it is a signature field.
    signs: bool,
    /// The field that has its value.
    value: Option<ObjRef>,
}

/// The fields of a form, as far as joining it to another asks.
#[derive(Default)]
struct Fields {
    /// Those the form lists.
    roots: Vec<ObjRef>,
    /// The first on the way down from each that has a name, with the name, which
    /// is what tells every field under it from another document's.
    named: Vec<(ObjRef, PdfString)>,
    /// The signature fields that have a value, by their names, each with the
    /// field that has it.
    signed: Vec<(Option<Rc<Title>>, ObjRef)>,
}

impl Fields {
    /// Those of `form`, each read once, as far as there is `room`.
    fn of<R: Resolve + ?Sized>(view: &R, form: &Dict, room: &Room) -> Fields {
        let mut fields = Fields::default();
        let listed = view.resolve_key(form, view.intern(b"Fields"));
        let mut met = HashSet::new();
        for root in listed.as_array().unwrap_or_default() {
            // What is no reference to a dictionary is no field to a reader.
            let Some(root) = root.as_objref().filter(|r| is_dict(view, *r)) else {
                continue;
            };
            fields.roots.push(root);
            let mut open = vec![Node {
                at: root,
                depth: 0,
                within: None,
                signs: false,
                value: None,
            }];
            while let Some(node) = open.pop() {
                if node.depth <= limits::MAX_NEST_DEPTH && met.insert(node.at.num) {
                    fields.read(view, node, &mut open, room);
                }
            }
        }
        fields
    }

    /// Reads one field, and leaves those in it `open`.
    fn read<R: Resolve + ?Sized>(
        &mut self,
        view: &R,
        mut node: Node,
        open: &mut Vec<Node>,
        room: &Room,
    ) {
        let Ok(object) = view.get(node.at) else {
            return;
        };
        let Some(dict) = object.as_dict() else {
            return;
        };
        let entry = |key: &[u8]| room.read(view, dict.get(view.intern(key)));
        if let Some(title) = entry(b"T").as_string() {
            let text = decode_text_string(&title.bytes);
            if !text.is_empty() {
                let within = node.within.take();
                if within.is_none() {
                    self.named.push((node.at, title.clone()));
                }
                node.within = Some(Rc::new(Title { text, within }));
            }
        }
        if let Some(kind) = entry(b"FT").as_name() {
            node.signs = kind == view.intern(b"Sig");
        }
        if !view.resolve_key(dict, view.intern(b"V")).is_null() {
            node.value = Some(node.at);
        }

        let (title, kind) = (view.intern(b"T"), view.intern(b"FT"));
        let is_field = |kid: &ObjRef| {
            let kid = view.get(*kid).ok();
            let kid = kid.as_ref().and_then(|kid| kid.as_dict());
            kid.is_some_and(|kid| kid.contains_key(title) || kid.contains_key(kind))
        };
        let kids = entry(b"Kids");
        let kids = kids.as_array().unwrap_or_default().iter();
        let kids: Vec<ObjRef> = kids
            .filter_map(Object::as_objref)
            .filter(is_field)
            .collect();
        if let (true, true, Some(value)) = (kids.is_empty(), node.signs, node.value) {
            self.signed.push((node.within.clone(), value));
        }
        open.extend(kids.into_iter().rev().map(|at| Node {
            at,
            depth: node.depth + 1,
            within: node.within.clone(),
            ..node
        }));
    }
}

/// A source's form, where it has one.
pub(super) struct Source<'s> {
    doc: &'s CosDocument,
    form: Option<Dict>,
    fields: Fields,
}

impl<'s> Source<'s> {
    /// That of `doc`, read as far as there is `room`.
    pub(super) fn of(doc: &'s CosDocument, room: &Room) -> Source<'s> {
        let form = form::acro_form(doc);
        let fields = form.as_ref().map(|form| Fields::of(doc, form, room));
        Source {
            doc,
            form,
            fields: fields.unwrap_or_default(),
        }
    }

    /// What its form has under `key`.
    fn entry(&self, key: &[u8]) -> Arc<Object> {
        let form = self.form.as_ref();
        let value = form.map(|form| self.doc.resolve_key(form, self.doc.intern(key)));
        value.unwrap_or_else(|| Arc::new(Object::Null))
    }

    /// Whether it has anything that is said by its name.
    pub(super) fn is_said(&self) -> bool {
        let resources = self.entry(b"DR");
        let resources = resources.as_dict();
        !self.fields.named.is_empty() || resources.is_some_and(|dict| !dict.is_empty())
    }
}

/// What a source adds to the joined form, each name settled and nothing copied.
#[derive(Default)]
pub(super) struct Brought {
    fields: Vec<ObjRef>,
    /// `/CO`, the order its fields are worked out in.
    order: Vec<Object>,
    /// The entries of each category of its default resources.
    resources: Vec<(Vec<u8>, Entries)>,
    /// What the joined form has nothing under yet: categories of default
    /// resources that are no dictionaries, and entries of the form itself.
    categories: Entries,
    entries: Entries,
}

/// What one field says here that it does not say there.
#[derive(Debug, Default)]
struct Told {
    title: Option<PdfString>,
    /// Whether its form lists it, so that it says what the form said for it.
    is_root: bool,
    /// Whether its value is left out: a signature.
    unsigned: bool,
}

/// What a document's fields and default resources are called in the joined form,
/// and what its fields say there.
#[derive(Debug, Default)]
pub(super) struct Called {
    /// The first part of a field's name, as text.
    fields: Sayings,
    /// The default resources of each category in [`SAID`].
    resources: BTreeMap<&'static [u8], Sayings>,
    /// What is said of its fields, by their object numbers.
    told: HashMap<u32, Told>,
    /// The `/DA` and the `/Q` its form has for a field that says none, where the
    /// joined form's is another.
    appearance: Option<PdfString>,
    quadding: Option<i64>,
}

impl Called {
    /// `object`, which is `r` there, where it is a field that says something
    /// else here.
    pub(super) fn told<R: Resolve + ?Sized>(
        &self,
        view: &R,
        r: ObjRef,
        object: &Object,
        room: &Room,
    ) -> Option<Object> {
        let told = self.told.get(&r.num)?;
        let dict = object.as_dict()?;
        let value = view.intern(b"V");
        let mut new = Dict::with_capacity(dict.len() + 2);
        for (key, held) in dict.iter() {
            if !(told.unsigned && *key == value) {
                new.insert(*key, held.clone());
            }
        }
        let title = told.title.clone().map(Object::String);
        let appearance = self.appearance.clone().map(Object::String);
        let form_says = |key: &[u8], value: Option<Object>, says: fn(&Object) -> bool| {
            let own = view.resolve_key(dict, view.intern(key));
            let value = value.filter(|_| told.is_root && !says(&own));
            value.filter(|value| room.take(value))
        };
        let is_string = |value: &Object| value.as_string().is_some();
        let is_number = |value: &Object| value.as_int().is_some();
        let entries = [
            (&b"T"[..], title),
            (b"DA", form_says(b"DA", appearance, is_string)),
            (
                b"Q",
                form_says(b"Q", self.quadding.map(Object::Int), is_number),
            ),
        ];
        for (key, entry) in entries {
            if let Some(entry) = entry {
                new.insert(view.intern(key), entry);
            }
        }
        Some(Object::Dict(new))
    }

    /// `value`, what an action or a lock says fields by, as they are called
    /// here: a name, or an array of names and references. `read` reads one that
    /// is an object of its own.
    pub(super) fn said(
        &self,
        value: &Object,
        read: &dyn Fn(&Object) -> Arc<Object>,
    ) -> Option<Object> {
        let Some(items) = value.as_array() else {
            return self.name(value.as_string()?);
        };
        let mut new: Option<Vec<Object>> = None;
        for (at, item) in items.iter().enumerate() {
            let name = read(item);
            let Some(name) = name.as_string().and_then(|name| self.name(name)) else {
                continue;
            };
            let new = new.get_or_insert_with(|| items.to_vec());
            if let Some(item) = new.get_mut(at) {
                *item = name;
            }
        }
        new.map(Object::Array)
    }

    /// The name of a field, as it is called here.
    fn name(&self, name: &PdfString) -> Option<Object> {
        let text = decode_text_string(&name.bytes);
        let old = first_part(&text);
        let new = self.fields.called(old.as_bytes())?;
        let new = String::from_utf8(new).ok()?;
        Some(Object::String(retitled(name, old, &new)))
    }

    /// `da`, a default appearance, with the default resources it names as they
    /// are called here.
    pub(super) fn appearance(&self, da: &Object) -> Option<Object> {
        let da = da.as_string()?;
        let new = fill::appearance_naming(&da.bytes, |category, name| {
            self.resources.get(category)?.called(name)
        });
        let hex = da.hex;
        new.map(|bytes| Object::String(PdfString { bytes, hex }))
    }
}

/// The joined document's form.
#[derive(Default)]
pub(super) struct Forms {
    /// Whether there is one by now, the document's or the first that came.
    is_there: bool,
    /// The first part of each field's name, as text.
    names: Names,
    /// The categories of the default resources.
    resources: BTreeMap<Vec<u8>, Held>,
    /// What a field that says no `/DA` and no `/Q` takes for them.
    appearance: Option<PdfString>,
    quadding: i64,
    /// Every entry that is not joined in a way of its own.
    entries: BTreeMap<Vec<u8>, Held>,
    /// How many fields the document's own lists.
    own: usize,
    /// Those that came, and the order they are worked out in.
    fields: Vec<Object>,
    order: Vec<Object>,
    /// Whether one that came asks its reader to draw its fields again, and
    /// whether one has signature fields.
    rebuilds: bool,
    signs: bool,
    /// Whether the document's own has an XFA form that knows every field so far.
    is_xfa: bool,
    changed: bool,
}

impl Forms {
    /// The document's own, as `editor` has it.
    pub(super) fn of(editor: &DocumentEditor, room: &Room) -> Forms {
        let mut forms = Forms::default();
        let Some(form) = form::acro_form_in(editor) else {
            return forms;
        };
        forms.is_there = true;
        for (_, title) in Fields::of(editor, &form, room).named {
            let title = decode_text_string(&title.bytes);
            forms.names.take(first_part(&title).as_bytes());
        }
        let entry = |key: &[u8]| editor.resolve_key(&form, editor.intern(key));
        for (category, value) in keyed(editor, entry(b"DR").as_dict()) {
            let held = match editor.resolve(&value).as_dict() {
                Some(names) => {
                    let entries: Entries = keyed(editor, Some(names)).collect();
                    let usual = entries.iter().filter(|_| category == b"Font");
                    let usual = usual.filter(|(name, font)| is_usual(editor, name, font));
                    let usual: Vec<Vec<u8>> = usual.map(|(name, _)| name.clone()).collect();
                    let mut held = Held::named(entries, limits::MAX_DICT_ENTRIES);
                    if let Held::Named { names, .. } = &mut held {
                        usual.iter().for_each(|name| names.pass(name));
                    }
                    held
                }
                None => Held::Whole { value, new: false },
            };
            forms.resources.insert(category, held);
        }
        forms.appearance = entry(b"DA").as_string().cloned();
        forms.quadding = entry(b"Q").as_int().unwrap_or(0);
        forms.own = entry(b"Fields").as_array().map_or(0, <[Object]>::len);
        forms.is_xfa = !entry(b"XFA").is_null();
        for (key, value) in others(editor, &form) {
            let held = Held::Whole { value, new: false };
            forms.entries.insert(key, held);
        }
        forms
    }

    /// The names of `category`, which there is a table for from now on; `None`
    /// where the document has something else in its place.
    fn category(&mut self, category: &[u8]) -> Option<&mut Names> {
        let nothing = || Held::named(Vec::new(), limits::MAX_DICT_ENTRIES);
        match self
            .resources
            .entry(category.to_vec())
            .or_insert_with(nothing)
        {
            Held::Named { names, .. } => Some(names),
            Held::Whole { .. } => None,
        }
    }

    /// The names something may say, to hear what the document itself does.
    /// [`Forms::heard`] has them back.
    pub(super) fn own(&mut self) -> Called {
        let mut called = Called {
            fields: Sayings::own(std::mem::take(&mut self.names)),
            ..Called::default()
        };
        for category in SAID {
            let names = self.category(category).map(std::mem::take);
            let sayings = Sayings::own(names.unwrap_or_default());
            called.resources.insert(category, sayings);
        }
        called
    }

    /// Takes back the names that were lent to be said, with those that were and
    /// name nothing.
    pub(super) fn heard(&mut self, called: &Called) {
        self.names = called.fields.end();
        for (category, sayings) in &called.resources {
            if let Some(names) = self.category(category) {
                *names = sayings.end();
            }
        }
    }

    /// Settles what everything of `source`'s form is called here, what its
    /// fields say here that the form said for them there, and what of it is not
    /// here yet. [`Forms::heard`] has the names back.
    pub(super) fn settle(
        &mut self,
        source: &Source<'_>,
        (renaming, label): (Renaming, &Arc<str>),
        (alike, room): (&Alike<'_>, &Room),
        report: &mut Report<'_>,
    ) -> (Called, Brought) {
        let mut brought = Brought::default();
        let mut called = Called::default();
        // A full stop would say that the name is a field's in another.
        let call = Call {
            renaming,
            label: label.replace('.', "_").into(),
            spelled: Spelled::Part,
        };
        self.settle_fields(source, call, &mut called, report);
        let call = Call {
            renaming,
            label: Arc::clone(label),
            spelled: Spelled::Name,
        };
        self.settle_resources(source, call, alike, (&mut called, &mut brought), report);
        if source.form.is_some() {
            self.settle_form(source, (&mut called, &mut brought), (alike, room), report);
        }
        (called, brought)
    }

    /// Settles what `source`'s fields are called.
    fn settle_fields(
        &mut self,
        source: &Source<'_>,
        call: Call,
        called: &mut Called,
        report: &mut Report<'_>,
    ) {
        let named = source.fields.named.iter();
        let named: Vec<(ObjRef, &PdfString, String)> = named
            .map(|(r, title)| (*r, title, decode_text_string(&title.bytes)))
            .collect();
        let theirs: HashSet<&[u8]> = named
            .iter()
            .map(|(.., text)| first_part(text).as_bytes())
            .collect();
        let mut here: HashMap<Vec<u8>, Vec<u8>> = HashMap::new();
        for (r, title, text) in &named {
            let old = first_part(text);
            let new = here.entry(old.as_bytes().to_vec()).or_insert_with(|| {
                let theirs = |name: &[u8]| theirs.contains(name);
                // Two fields are two, however alike they are.
                let (new, _) = (self.names).settle(old.as_bytes(), &call, &theirs, &|_| false);
                report.called(&NameKind::Field, old.as_bytes(), &new);
                new
            });
            if *new != old.as_bytes() {
                let title = retitled(title, old, &String::from_utf8_lossy(new));
                called.told.entry(r.num).or_default().title = Some(title);
            }
        }
        called.fields = Sayings::of(here, call, std::mem::take(&mut self.names));
    }

    /// Settles what `source`'s default resources are called.
    fn settle_resources(
        &mut self,
        source: &Source<'_>,
        call: Call,
        alike: &Alike<'_>,
        (called, brought): (&mut Called, &mut Brought),
        report: &mut Report<'_>,
    ) {
        let doc = source.doc;
        let mut called_here: BTreeMap<Vec<u8>, HashMap<Vec<u8>, Vec<u8>>> = BTreeMap::new();
        for (category, value) in keyed(doc, source.entry(b"DR").as_dict()) {
            let read = doc.resolve(&value);
            if read.is_null() {
                continue;
            }
            let entries = read.as_dict();
            if entries.is_some() {
                self.category(&category);
            }
            let (names, table) = match (self.resources.get_mut(&category), entries) {
                (Some(Held::Named { names, table }), Some(_)) => (names, table),
                (None, _) => {
                    brought.categories.push((category, value));
                    continue;
                }
                // The procedure sets are one list.
                (Some(Held::Whole { .. }), _) if category == b"ProcSet" => {
                    brought.categories.push((category, value));
                    continue;
                }
                (Some(Held::Whole { value: ours, .. }), _) if alike.are(ours, &value) => continue,
                _ => {
                    let entry = format!("AcroForm/DR/{}", String::from_utf8_lossy(&category));
                    report.warn(MergeWarningKind::NotCarried { entry });
                    continue;
                }
            };
            let entries: Entries = keyed(doc, entries).collect();
            let theirs: HashSet<&[u8]> = entries.iter().map(|(name, _)| &name[..]).collect();
            let theirs = |name: &[u8]| theirs.contains(name);
            let kind = NameKind::Resource(String::from_utf8_lossy(&category).into_owned());
            let mut here = HashMap::new();
            let mut new = Vec::new();
            for (name, value) in &entries {
                let usual = category == b"Font" && is_usual(doc, name, value);
                if usual && table.get(name).is_none() {
                    names.unsay(name);
                }
                let same = |name: &[u8]| {
                    let ours = table.get(name);
                    ours.is_some_and(|ours| alike.are(ours, value))
                };
                let (called, is_here) = names.settle(name, &call, &theirs, &same);
                report.called(&kind, name, &called);
                if !is_here {
                    if usual && called == *name {
                        names.pass(name);
                    }
                    new.push((called.clone(), value.clone()));
                }
                here.insert(name.clone(), called);
            }
            if !new.is_empty() {
                brought.resources.push((category.clone(), new));
            }
            called_here.insert(category, here);
        }
        for category in SAID {
            let here = called_here.remove(category).unwrap_or_default();
            let names = self.category(category).map(std::mem::take);
            let sayings = Sayings::of(here, call.clone(), names.unwrap_or_default());
            called.resources.insert(category, sayings);
        }
    }

    /// Settles what `source`'s form itself says. What it says for its fields that
    /// the joined one does not is said by the fields it lists, and what is left
    /// out of it is told of.
    fn settle_form(
        &mut self,
        source: &Source<'_>,
        (called, brought): (&mut Called, &mut Brought),
        (alike, room): (&Alike<'_>, &Room),
        report: &mut Report<'_>,
    ) {
        let doc = source.doc;
        let appearance = source.entry(b"DA");
        let restyled = called.appearance(&appearance);
        let appearance = restyled.as_ref().unwrap_or(&appearance).as_string();
        let quadding = source.entry(b"Q").as_int().unwrap_or(0);
        if !self.is_there {
            // It is the form, and says it still.
            (self.appearance, self.quadding) = (appearance.cloned(), quadding);
        }
        let ours = self.appearance.as_ref().map(|da| &da.bytes);
        let appearance = appearance.filter(|da| Some(&da.bytes) != ours);
        called.appearance = appearance.cloned();
        called.quadding = Some(quadding).filter(|q| *q != self.quadding);
        if called.appearance.is_some() || called.quadding.is_some() {
            for root in &source.fields.roots {
                called.told.entry(root.num).or_default().is_root = true;
            }
        }
        for (field, holder) in &source.fields.signed {
            called.told.entry(holder.num).or_default().unsigned = true;
            let field = field.as_ref().map(|title| title.qualified(room));
            let field = field.unwrap_or_default();
            report.warn(MergeWarningKind::SignatureDropped { field });
        }

        brought.fields.clone_from(&source.fields.roots);
        let order = source.entry(b"CO");
        let order = order.as_array().unwrap_or_default().iter();
        let order = order.filter(|field| field.as_objref().is_some_and(|r| is_dict(doc, r)));
        brought.order.extend(order.cloned());
        for (key, value) in source
            .form
            .iter()
            .flat_map(|form| others(doc, form).into_iter())
        {
            match self.entries.get(&key) {
                None => brought.entries.push((key, value)),
                Some(Held::Whole { value: ours, .. }) if alike.are(ours, &value) => {}
                Some(_) => {
                    let entry = format!("AcroForm/{}", String::from_utf8_lossy(&key));
                    report.warn(MergeWarningKind::NotCarried { entry });
                }
            }
        }

        self.rebuilds |= source.entry(b"NeedAppearances").as_bool() == Some(true);
        self.signs |= source.entry(b"SigFlags").as_int().unwrap_or(0) & 1 != 0;
        if !source.entry(b"XFA").is_null() {
            report.warn(MergeWarningKind::XfaNotJoined);
        }
        if self.is_xfa && !source.fields.roots.is_empty() {
            self.is_xfa = false;
            let kind = MergeWarningKind::XfaNotJoined;
            let warning = MergeWarning { document: 0, kind };
            report.merged.warnings.push(warning);
        }
        self.is_there = true;
        self.changed = true;
    }

    /// Adds what `brought` has, each value copied.
    pub(super) fn add(
        &mut self,
        copying: &mut Copying<'_>,
        brought: Brought,
        report: &mut Report<'_>,
    ) {
        let mut spent = |names: NameKind, count: usize| {
            if count > 0 {
                report.warn(MergeWarningKind::EntriesDropped { names, count });
            }
        };
        let room = limits::MAX_ARRAY_LEN.saturating_sub(self.own + self.fields.len());
        spent(NameKind::Field, brought.fields.len().saturating_sub(room));
        for field in brought.fields.into_iter().take(room) {
            self.fields.push(copying.value(&Object::Ref(field)));
        }
        for field in brought.order {
            self.order.push(copying.value(&field));
        }
        for (category, entries) in brought.resources {
            let Some(Held::Named { table, .. }) = self.resources.get_mut(&category) else {
                continue;
            };
            let mut dropped = 0;
            for (name, value) in entries {
                if !table.has_room(1) {
                    dropped += 1;
                    continue;
                }
                table.add(name, copying.value(&value));
            }
            let category = String::from_utf8_lossy(&category).into_owned();
            spent(NameKind::Resource(category), dropped);
        }
        for (category, value) in brought.categories {
            let mut value = copying.value(&value);
            if let Some(Held::Whole { value: ours, .. }) = self.resources.get(&category) {
                let Some(both) = both(copying.editor, ours, &value) else {
                    continue;
                };
                value = both;
            }
            let held = Held::Whole { value, new: true };
            self.resources.insert(category, held);
        }
        for (key, value) in brought.entries {
            let value = copying.value(&value);
            self.entries.insert(key, Held::Whole { value, new: true });
        }
    }

    /// Writes the form, where a source added to it, and says what of the
    /// document's it is in place of.
    pub(super) fn write(
        self,
        editor: &mut DocumentEditor,
        catalog: &mut Dict,
        replaced: &mut Vec<Replaced>,
    ) {
        if !self.changed {
            return;
        }
        let own = form::acro_form_in(editor);
        let is_new = own.is_none();
        let own = own.unwrap_or_default();
        let mut new: Vec<(Name, Object)> = Vec::new();

        // Written in the form itself: an array or a dictionary that is an object
        // may be a page's resources too, or the fields and their order in one.
        for (key, more) in [(&b"Fields"[..], self.fields), (b"CO", self.order)] {
            if !more.is_empty() {
                let key = editor.intern(key);
                let listed = editor.resolve_key(&own, key);
                let mut listed = listed.as_array().unwrap_or_default().to_vec();
                listed.extend(more);
                new.push((key, Object::Array(listed)));
            }
        }
        let key = editor.intern(b"DR");
        let was = editor.resolve_key(&own, key);
        let mut resources = was.as_dict().cloned().unwrap_or_default();
        for (category, held) in self.resources {
            let value = match held {
                Held::Named { table, .. } => table.changed().map(|entries| {
                    let mut names = Dict::with_capacity(entries.len());
                    for (name, value) in entries {
                        names.insert(editor.intern(&name), value);
                    }
                    Object::Dict(names)
                }),
                Held::Whole { value, new } => new.then_some(value),
            };
            if let Some(value) = value {
                let category = editor.intern(&category);
                let old = resources.get(category).cloned();
                replaced.extend(old.map(|old| (old, &[][..])));
                resources.insert(category, value);
            }
        }
        if Some(&resources) != was.as_dict() && !resources.is_empty() {
            new.push((key, Object::Dict(resources)));
        }
        if self.rebuilds {
            new.push((editor.intern(b"NeedAppearances"), Object::Bool(true)));
        }
        let key = editor.intern(b"SigFlags");
        let flags = editor.resolve_key(&own, key).as_int().unwrap_or(0);
        if self.signs && flags & 1 == 0 {
            new.push((key, Object::Int(flags | 1)));
        }
        for (key, held) in self.entries {
            if let Held::Whole { value, new: true } = held {
                new.push((editor.intern(&key), value));
            }
        }
        if new.is_empty() {
            return;
        }

        let key = editor.intern(b"AcroForm");
        if is_new {
            let mut form = Dict::with_capacity(new.len() + 3);
            // Required, though there may be none (Table 218).
            form.insert(editor.intern(b"Fields"), Object::Array(Vec::new()));
            for (key, value) in new {
                form.insert(key, value);
            }
            if let Some(appearance) = self.appearance {
                form.insert(editor.intern(b"DA"), Object::String(appearance));
            }
            if self.quadding != 0 {
                form.insert(editor.intern(b"Q"), Object::Int(self.quadding));
            }
            let at = editor.allocate();
            editor.put_stated(at, Object::Dict(form));
            catalog.insert(key, Object::Ref(at));
            return;
        }
        change_in(editor, catalog, key, |form| {
            for (key, value) in new {
                if let Some(old) = form.get(key) {
                    replaced.push((old.clone(), &[]));
                }
                form.insert(key, value);
            }
        });
    }
}

/// The names in `ours` and then those of `theirs` it has not; `None` where it
/// has them all.
fn both(editor: &DocumentEditor, ours: &Object, theirs: &Object) -> Option<Object> {
    let ours = editor.resolve(ours);
    let theirs = editor.resolve(theirs);
    let mut all = ours.as_array().unwrap_or_default().to_vec();
    let had = all.len();
    for name in theirs.as_array().unwrap_or_default() {
        // There are five (14.2), and a list of more says nothing of them.
        if name.as_name().is_some() && all.len() < 16 && !all.contains(name) {
            all.push(name.clone());
        }
    }
    (all.len() > had).then_some(Object::Array(all))
}
