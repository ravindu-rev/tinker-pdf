//! Output intents (14.11.5): what the colours of a document are meant for.
//!
//! One that the document has alike is the document's, and one for a use that the
//! document has none for is added. Of two for one use neither would say what a
//! colour means, so the document's stands, and from PDF 2.0 on the pages of the
//! other document say theirs (ISO 32000-2 7.7.3.3).

use std::collections::{BTreeSet, HashMap};

use tinker_pdf_cos::{
    decode_text_string, CosDocument, Dict, DocumentEditor, ObjRef, Object, Resolve,
};

use super::alike::Alike;
use super::copying::Copying;
use super::names::NameKind;
use super::report::{MergeWarningKind, Report};
use super::room::Room;
use super::trees::Replaced;

/// How many output intents of one document are looked at: each is held against
/// every one that the other has.
const MAX_INTENTS: usize = 256;

const KEY: &[u8] = b"OutputIntents";

/// The output intents `holder` has, the catalog or a page.
fn intents_in<V: Resolve + ?Sized>(view: &V, holder: &Dict) -> Vec<Object> {
    let listed = view.resolve_key(holder, view.intern(KEY));
    listed.as_array().unwrap_or_default().to_vec()
}

/// What the intent `value` is one for, by the bytes of its name; `None` where it
/// is no intent, and nothing where it does not say.
fn subtype_of<V: Resolve + ?Sized>(view: &V, value: &Object) -> Option<Vec<u8>> {
    let intent = view.resolve(value);
    let subtype = view
        .resolve_key(intent.as_dict()?, view.intern(b"S"))
        .as_name();
    let subtype = subtype.and_then(|subtype| view.name_bytes(subtype));
    Some(subtype.map_or(Vec::new(), |subtype| subtype.to_vec()))
}

/// One output intent, as it stands where it is listed.
struct Intent {
    value: Object,
    subtype: Vec<u8>,
    /// The profile it has the colours go by.
    profile: Option<ObjRef>,
}

impl Intent {
    fn of<V: Resolve + ?Sized>(view: &V, value: &Object) -> Option<Intent> {
        let subtype = subtype_of(view, value)?;
        let intent = view.resolve(value);
        let profile = intent.as_dict()?.get_ref(view.intern(b"DestOutputProfile"));
        Some(Intent {
            value: value.clone(),
            subtype,
            profile,
        })
    }

    /// The condition it names.
    fn condition<V: Resolve + ?Sized>(&self, view: &V, room: &Room) -> Option<String> {
        let intent = view.resolve(&self.value);
        let intent = intent.as_dict()?;
        [&b"OutputConditionIdentifier"[..], b"OutputCondition"]
            .into_iter()
            .find_map(|key| {
                let named = room.read(view, intent.get(view.intern(key)));
                let named = decode_text_string(&named.as_string()?.bytes);
                (!named.is_empty()).then_some(named)
            })
    }
}

/// What a source adds, nothing copied.
#[derive(Default)]
pub(super) struct Brought {
    /// The objects of it that are here already, each with what it is here.
    here: Vec<(ObjRef, ObjRef)>,
    /// Those for a use that the document has none for.
    new: Vec<Object>,
    /// Those that its pages say, each with what it is one for.
    on_pages: Vec<(Vec<u8>, Object)>,
}

/// The joined document's.
pub(super) struct OutputIntents {
    /// The document's, and then those sources added.
    held: Vec<Intent>,
    new: Vec<Object>,
}

impl OutputIntents {
    pub(super) fn of(editor: &DocumentEditor) -> OutputIntents {
        let own = intents_in(editor, &editor.catalog().unwrap_or_default());
        let own = own.iter().take(MAX_INTENTS);
        OutputIntents {
            held: own.filter_map(|value| Intent::of(editor, value)).collect(),
            new: Vec::new(),
        }
    }

    /// Settles which of `source`'s the joined document has, and which only its
    /// pages do, where they can (`on_pages`). The document's have one profile
    /// between them where `is_archival` (ISO 19005-1 6.2.2).
    pub(super) fn settle(
        &self,
        source: &CosDocument,
        (on_pages, is_archival): (bool, bool),
        (alike, room): (&Alike<'_>, &Room),
        report: &mut Report<'_>,
    ) -> Brought {
        let mut brought = Brought::default();
        let values = intents_in(source, &source.catalog().unwrap_or_default());
        let mut here: HashMap<ObjRef, Option<ObjRef>> = HashMap::new();
        // The one profile, here or a source's.
        let one = self.held.iter().find_map(|ours| ours.profile);
        let mut other = None;
        for value in values.iter().take(MAX_INTENTS) {
            let Some(theirs) = Intent::of(source, value) else {
                continue;
            };
            let profile = theirs.profile.and_then(|profile| {
                *here.entry(profile).or_insert_with(|| {
                    let mut ours = self.held.iter().filter_map(|ours| ours.profile);
                    ours.find(|ours| alike.are(&Object::Ref(*ours), &Object::Ref(profile)))
                })
            });
            let mut ours = self.held.iter().filter(|o| o.subtype == theirs.subtype);
            if let Some(ours) = ours.find(|ours| alike.are(&ours.value, value)) {
                let both = value.as_objref().zip(ours.value.as_objref());
                brought.here.extend(both);
                continue;
            }
            let is_taken = self.held.iter().any(|o| o.subtype == theirs.subtype);
            let is_one = match (theirs.profile, one, other) {
                (Some(_), Some(one), _) => profile == Some(one),
                (Some(theirs), None, Some(other)) => theirs == other,
                _ => true,
            };
            if !is_taken && (is_one || !is_archival) {
                other = other.or(theirs.profile);
                brought.new.push(theirs.value);
                continue;
            }
            report.warn(MergeWarningKind::OutputIntentDiffers {
                subtype: String::from_utf8_lossy(&theirs.subtype).into_owned(),
                condition: theirs.condition(source, room),
                on_pages,
            });
            if on_pages {
                brought.on_pages.push((theirs.subtype, theirs.value));
            }
        }
        let past = values.len().saturating_sub(MAX_INTENTS);
        if past > 0 {
            let names = NameKind::Other("OutputIntents".to_string());
            report.warn(MergeWarningKind::EntriesDropped { names, count: past });
        }
        let profiles = here.into_iter();
        let profiles = profiles.filter_map(|(theirs, ours)| Some((theirs, ours?)));
        brought.here.extend(profiles);
        brought
    }

    /// Has what is here already be what the copies name, before there are any.
    pub(super) fn prepare(&self, copying: &mut Copying<'_>, brought: &Brought) {
        for (theirs, ours) in &brought.here {
            copying.is_here(*theirs, *ours);
        }
    }

    /// Adds what `brought` has, each value copied, `pages` being the source's.
    pub(super) fn add(&mut self, copying: &mut Copying<'_>, brought: Brought, pages: &[ObjRef]) {
        for value in brought.new {
            let value = copying.value(&value);
            self.held.extend(Intent::of(&*copying.editor, &value));
            self.new.push(value);
        }
        let of_pages: Vec<(Vec<u8>, Object)> = brought
            .on_pages
            .into_iter()
            .map(|(subtype, value)| (subtype, one(copying, &value)))
            .collect();
        if of_pages.is_empty() {
            return;
        }
        let key = copying.editor.intern(KEY);
        for page in pages {
            let Some(Object::Dict(mut dict)) = copying.editor.get(*page) else {
                continue;
            };
            let mut intents = intents_in(&*copying.editor, &dict);
            let said = Object::Array(std::mem::take(&mut intents));
            if !copying.rewriting.affords(&said) {
                return;
            }
            if let Object::Array(said) = said {
                intents = said;
            }
            let said = intents.iter();
            let said = said.filter_map(|value| subtype_of(&*copying.editor, value));
            let said: BTreeSet<Vec<u8>> = crate::sort::set(said);
            let new = of_pages.iter().filter(|(kind, _)| !said.contains(kind));
            let new: Vec<Object> = new.map(|(_, value)| value.clone()).collect();
            if !new.is_empty() {
                intents.extend(new);
                dict.insert(key, Object::Array(intents));
                copying.editor.put_dict_stated(*page, dict);
            }
        }
    }

    /// Writes them, where a source added one, and says what of the document's
    /// that is in place of.
    pub(super) fn write(
        self,
        editor: &DocumentEditor,
        catalog: &mut Dict,
        replaced: &mut Vec<Replaced>,
    ) {
        if self.new.is_empty() {
            return;
        }
        let key = editor.intern(KEY);
        let mut intents = intents_in(editor, catalog);
        intents.extend(self.new);
        replaced.extend(catalog.get(key).map(|old| (old.clone(), &[][..])));
        catalog.insert(key, Object::Array(intents));
    }
}

/// `value`, one of the source's, as an object of its own here, which many can
/// name.
fn one(copying: &mut Copying<'_>, value: &Object) -> Object {
    let value = copying.value(value);
    if value.as_objref().is_some() {
        return value;
    }
    let at = copying.editor.allocate();
    copying.editor.put_stated(at, value);
    Object::Ref(at)
}
