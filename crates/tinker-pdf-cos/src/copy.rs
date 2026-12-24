//! Objects of one document copied into another for what is drawn there as part
//! of other content: what a page made a form and a page placed on another bring
//! with them.
//!
//! Two documents number their objects and intern their names apart, so a value
//! that travels takes what it refers to with it: every object it reaches is
//! copied, once, under a number of the target's own, and every name is
//! interned again from its bytes.
//!
//! What is drawn inside other content is no page of the target's, and no piece
//! of the structure it was written for. So the copies leave behind what finds
//! an object's place in the structure of the document it came from,
//! `/StructParent` and `/StructParents` (14.7.4.4) and a property list's
//! `/MCID` (14.7.4.2), which in the target would name elements of its own, in
//! the forms among them as in what draws those; and they gather the layers met
//! ([`Copies::layers`]). A page copied as a page is `edit/graft.rs`'s.
//!
//! Feature documentation: `docs/features/editing.md`, `docs/features/creation.md`.

use std::collections::{HashMap, HashSet};

use crate::doc::CosDocument;
use crate::limits;
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::operators::contained;
use crate::write::{stating_filters, StreamData};

/// The document copies are written into.
pub(crate) trait CopyInto {
    /// A number nothing in it has.
    fn next_number(&mut self) -> ObjRef;

    /// The symbol `bytes` has in it.
    fn symbol(&self, bytes: &[u8]) -> Name;

    /// Writes `object` at `at`.
    fn write(&mut self, at: ObjRef, object: Object);

    /// Writes a stream at `at`.
    fn write_stream(&mut self, at: ObjRef, stream: StreamData);

    /// The dictionary written at `at`, where it is one.
    fn written(&self, at: ObjRef) -> Option<&Dict>;

    /// Hears that `to` is about to be written as a copy of `from`, an object
    /// of `source`.
    fn copying(&mut self, _source: &CosDocument, _from: ObjRef, _to: ObjRef) {}

    /// Whether `object` of `source` is an object of its own already.
    fn has(&self, _source: &CosDocument, _object: ObjRef) -> bool {
        false
    }

    /// Whether what a stream refers to is looked up when the stream is written. Where it
    /// is not, a stream states in its own dictionary what its filters are.
    fn looks_up(&self) -> bool {
        true
    }

    /// What it has in the place of `value` of `source`, a dictionary or a reference,
    /// where it is to have no copy of that.
    fn instead(&mut self, _source: &CosDocument, _value: &Object) -> Option<Object> {
        None
    }
}

/// What has been copied out of one document into another: one for everything
/// brought in together, so that an object two pages share is copied once.
#[derive(Default)]
pub(crate) struct Copies {
    /// Each object's number in the source, and the copy of it.
    numbers: HashMap<u32, ObjRef>,
    /// The layers among the copies, and whether the source shows each.
    layers: Vec<(ObjRef, bool)>,
    /// Which layers the source shows, read when the first is met.
    shown: Option<Shown>,
}

impl Copies {
    /// The optional content groups (8.11.2.1) copied since this was last
    /// asked, and whether the source shows each until it is asked to do
    /// otherwise: a group no `/OCProperties` lists is one a reader shows, so
    /// the target has these to list. A group that is the target's own already
    /// is not copied and not among them: what draws in it is shown and hidden
    /// with everything else that does.
    pub(crate) fn layers(&mut self) -> Vec<(ObjRef, bool)> {
        std::mem::take(&mut self.layers)
    }

    /// Whether the layers the source shows have been read.
    pub(crate) fn knows_layers(&self) -> bool {
        self.shown.is_some()
    }

    /// Forgets every copy whose number is `first` or a later one, and what was read of the
    /// source's layers where it did not know them before (`knew_layers`).
    pub(crate) fn forget_from(&mut self, first: u32, knew_layers: bool) {
        self.numbers.retain(|_, copy| copy.num < first);
        self.layers.retain(|(layer, _)| layer.num < first);
        if !knew_layers {
            self.shown = None;
        }
    }

    /// `value` of `source` as `into` says it, with everything it reaches
    /// copied there.
    ///
    /// Capped in depth, and guarded against a cycle by the numbers already
    /// given: a page whose resources refer back to it is unusual but legal,
    /// and following it blindly does not terminate.
    pub(crate) fn value<T: CopyInto>(
        &mut self,
        into: &mut T,
        source: &CosDocument,
        value: &Object,
        depth: u32,
    ) -> Option<Object> {
        if depth > limits::MAX_NEST_DEPTH {
            return Some(Object::Null);
        }
        if matches!(value, Object::Ref(_) | Object::Dict(_)) {
            if let Some(other) = into.instead(source, value) {
                return Some(other);
            }
        }
        match value {
            Object::Ref(r) => {
                if let Some(copied) = self.numbers.get(&r.num) {
                    return Some(Object::Ref(*copied));
                }
                let loaded = source.get(*r).ok()?;
                let is_layer = matches!(loaded.as_ref(), Object::Dict(dict)
                    if source.resolve_key(dict, Name::TYPE).as_name()
                        == Some(source.intern(b"OCG")));
                if is_layer && into.has(source, *r) {
                    self.numbers.insert(r.num, *r);
                    return Some(Object::Ref(*r));
                }
                let target = into.next_number();
                // Recorded before what it holds is followed, so a cycle finds
                // the number rather than allocating forever.
                self.numbers.insert(r.num, target);
                into.copying(source, *r, target);
                match loaded.as_ref() {
                    Object::Stream(stream) => {
                        let copied = self.stream(into, source, *r, &stream.dict, depth + 1)?;
                        into.write_stream(target, copied);
                    }
                    other => {
                        if is_layer {
                            let shown = self.shown.get_or_insert_with(|| Shown::of(source));
                            self.layers.push((target, shown.has(*r)));
                        }
                        let copied = self.value(into, source, other, depth + 1)?;
                        into.write(target, copied);
                    }
                }
                Some(Object::Ref(target))
            }
            Object::Array(items) => {
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    out.push(self.value(into, source, item, depth + 1)?);
                }
                Some(Object::Array(out))
            }
            Object::Dict(dict) => {
                let copied = self.dict(into, source, dict, depth + 1)?;
                Some(Object::Dict(copied))
            }
            // Names are interned per document, so the bytes travel and the
            // number is derived again. Copying the number would name whatever
            // the target happens to have at that index.
            Object::Name(name) => Some(Object::Name(into.symbol(&source.name_bytes(*name)?))),
            other => Some(other.clone()),
        }
    }

    /// `dict` of `source` as `into` says it: [`Copies::value`] for each of its
    /// entries.
    pub(crate) fn dict<T: CopyInto>(
        &mut self,
        into: &mut T,
        source: &CosDocument,
        dict: &Dict,
        depth: u32,
    ) -> Option<Dict> {
        let mut out = Dict::with_capacity(dict.len());
        for (key, value) in dict.iter() {
            let key = source.name_bytes(*key)?;
            // A resource may be called so too, and is no number.
            if matches!(&*key, b"StructParent" | b"StructParents" | b"MCID")
                && source.resolve(value).as_int().is_some()
            {
                continue;
            }
            let copied = self.value(into, source, value, depth + 1)?;
            out.insert(into.symbol(&key), copied);
        }
        Some(out)
    }

    /// The group `page` of `source` says it is (11.4.7), as `into` says it: what a form
    /// made of the page is too. `None` where it says nothing of one, or something that is
    /// no dictionary.
    pub(crate) fn group_of<T: CopyInto>(
        &mut self,
        into: &mut T,
        source: &CosDocument,
        page: &Dict,
    ) -> Option<Object> {
        let group = page.get(source.intern(b"Group"))?;
        if !matches!(source.resolve(group).as_ref(), Object::Dict(_)) {
            return None;
        }
        self.value(into, source, group, 0)
    }

    /// A copy of the form at `form` of `source` whose dictionary says `unsaid` too, in
    /// the source's names: one beside the copy of the form as it is, for whatever else
    /// draws that.
    pub(crate) fn saying<T: CopyInto>(
        &mut self,
        into: &mut T,
        source: &CosDocument,
        form: ObjRef,
        unsaid: impl IntoIterator<Item = (Name, Object)>,
    ) -> Option<Object> {
        let loaded = source.get(form).ok()?;
        let mut dict = loaded.as_stream()?.dict.clone();
        for (key, value) in unsaid {
            dict.insert(key, value);
        }
        let copied = self.stream(into, source, form, &dict, 1)?;
        let target = into.next_number();
        into.write_stream(target, copied);
        Some(Object::Ref(target))
    }

    /// The stream at `r`, whose dictionary is `dict`: its raw bytes, which are
    /// plaintext once the source has been authenticated, under its dictionary
    /// with the references inside it remapped — and a form's content
    /// ([`contained`]) decoded, where it has marks of its document's structure
    /// to leave behind.
    fn stream<T: CopyInto>(
        &mut self,
        into: &mut T,
        source: &CosDocument,
        r: ObjRef,
        dict: &Dict,
        depth: u32,
    ) -> Option<StreamData> {
        let is_form = || {
            let subtype = source.resolve_key(dict, source.intern(b"Subtype"));
            subtype.as_name() == Some(source.intern(b"Form"))
        };
        if is_form() {
            let content = source.stream_decoded(r).ok();
            if let Some(data) = content.and_then(|content| contained(&content)) {
                let stored = [b"Filter".as_slice(), b"DecodeParms", b"Length"];
                let stored = stored.map(|key| source.intern(key));
                let mut plain = Dict::with_capacity(dict.len());
                for (key, value) in dict.iter().filter(|(key, _)| !stored.contains(key)) {
                    plain.insert(*key, value.clone());
                }
                let dict = self.dict(into, source, &plain, depth)?;
                return Some(StreamData { dict, data });
            }
        }
        let data = source.stream_raw(r).unwrap_or_default();
        let stated = match into.looks_up() {
            true => None,
            false => stating_filters(dict, source.names_table(), source),
        };
        let dict = self.dict(into, source, stated.as_ref().unwrap_or(dict), depth)?;
        Some(StreamData { dict, data })
    }
}

/// Which optional content groups a document shows until it is asked to do
/// otherwise: its default configuration's `/BaseState`, `/ON` and `/OFF`
/// (8.11.4.3, Table 101).
#[derive(Clone)]
pub(crate) struct Shown {
    /// Whether a group neither list names is shown.
    base: bool,
    /// The groups the base state is not that of.
    others: HashSet<u32>,
}

impl Shown {
    pub(crate) fn of(source: &CosDocument) -> Shown {
        let dict = |dict: Option<&Dict>, key: &[u8]| {
            let value = source.resolve_key(dict?, source.intern(key));
            value.as_dict().cloned()
        };
        let catalog = source.catalog();
        let properties = dict(catalog.as_deref(), b"OCProperties");
        let configuration = dict(properties.as_ref(), b"D").unwrap_or_default();
        let base = source.resolve_key(&configuration, source.intern(b"BaseState"));
        let base = base.as_name() != Some(source.intern(b"OFF"));
        let listed = |key: &[u8]| -> HashSet<u32> {
            let list = source.resolve_key(&configuration, source.intern(key));
            let list = list.as_array().unwrap_or_default().iter();
            list.filter_map(Object::as_objref).map(|r| r.num).collect()
        };
        let (on, off) = (listed(b"ON"), listed(b"OFF"));
        // `/OFF` is read after `/ON`, so a group in both is hidden.
        let others = match base {
            true => off,
            false => on.difference(&off).copied().collect(),
        };
        Shown { base, others }
    }

    /// Whether the document shows `group`.
    pub(crate) fn has(&self, group: ObjRef) -> bool {
        self.base != self.others.contains(&group.num)
    }
}
