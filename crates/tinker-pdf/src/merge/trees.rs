//! What a catalog names: the trees of its `/Names` (7.7.4), and the dictionary
//! destinations were in before there were trees (12.3.2.3).
//!
//! What a source has under a name is settled before any of its objects is
//! copied, since they say the names, and copied after its pages, since it leads
//! to them. Nothing is written until the merge ends: each tree is then written
//! once, however many documents gave it entries, and one that none did is left
//! as it is.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use tinker_pdf_cos::{
    decode_text_string, limits, trees, CosDocument, Dict, DocumentEditor, Name, Object, PdfString,
    Resolve,
};

use super::alike::Alike;
use super::copying::Copying;
use super::names::{Call, Entries, Held, NameKind, Names, Renaming, Sayings, Spelled, Table};
use super::report::{MergeWarningKind, Report};
use super::rewrite::{Called, Rewriting};

/// A structure of the catalog that another has taken the place of, with the
/// keys its nodes name each other by.
pub(super) type Replaced = (Object, &'static [Name]);

/// The key of the tree of embedded files, which a go-to-embedded action says
/// one of by its name.
const FILES: &[u8] = b"EmbeddedFiles";

/// What becomes of two things of one name that are not the same.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Clash {
    /// The source's is called something else.
    Renames,
    /// The name is of both: a URL names every content set taken from it
    /// (14.10.3).
    Joins,
    /// The document's stands: a digest names the one thing it is of.
    Stands,
}

/// What the name dictionary has under `key`, what becomes of a name of it that
/// is taken, and whether the standard lists it (Table 31), so that it is a tree.
fn kept_as(key: &[u8]) -> (NameKind, Clash, bool) {
    let kind = match key {
        FILES => NameKind::EmbeddedFile,
        b"JavaScript" => NameKind::Script,
        b"AP" => NameKind::Appearance,
        b"Pages" => NameKind::Page,
        b"Templates" => NameKind::Template,
        b"Renditions" => NameKind::Rendition,
        b"AlternatePresentations" => NameKind::Presentation,
        _ => {
            let clash = match key {
                b"URLS" => Clash::Joins,
                b"IDS" => Clash::Stands,
                _ => Clash::Renames,
            };
            let kind = NameKind::Other(String::from_utf8_lossy(key).into_owned());
            return (kind, clash, clash != Clash::Renames);
        }
    };
    (kind, Clash::Renames, true)
}

/// Whether `value`, which no table says is a tree, looks like one.
fn is_tree<R: Resolve + ?Sized>(view: &R, value: &Object) -> bool {
    let value = view.resolve(value);
    let has = |key: Name| value.as_dict().is_some_and(|dict| dict.contains_key(key));
    has(Name::KIDS) || has(view.intern(b"Names"))
}

/// The content sets a URL names, `value`, which is `read` once it is resolved:
/// one, or an array of them.
fn sets_in<'v>(value: &'v Object, read: &'v Object) -> &'v [Object] {
    match read {
        Object::Array(sets) => sets,
        Object::Null => &[],
        _ => std::slice::from_ref(value),
    }
}

/// `rendition`, which is under `name`, as it is under `new`: one says its own
/// name for scripts to find it by (Table 266).
fn rendition_under<'v, R: Resolve + ?Sized>(
    view: &R,
    rendition: &'v Object,
    name: &[u8],
    new: &[u8],
) -> Cow<'v, Object> {
    let read = view.resolve(rendition);
    let n = view.intern(b"N");
    let says = |dict: &&Dict| {
        let says = view.resolve_key(dict, n);
        says.as_string()
            .is_some_and(|says| decode_text_string(&says.bytes) == decode_text_string(name))
    };
    match read.as_dict().filter(says) {
        Some(dict) if name != new => {
            let mut dict = dict.clone();
            dict.insert(n, Object::String(PdfString::literal(new.to_vec())));
            Cow::Owned(Object::Dict(dict))
        }
        _ => Cow::Borrowed(rendition),
    }
}

/// `dict`'s entries, each by its key's bytes.
pub(super) fn keyed<'d, R: Resolve + ?Sized>(
    view: &'d R,
    dict: Option<&'d Dict>,
) -> impl Iterator<Item = (Vec<u8>, Object)> + 'd {
    let entries = dict.map_or(&[][..], Dict::entries);
    entries.iter().map(|(key, value)| {
        let key = view.name_bytes(*key).unwrap_or_default();
        (key.to_vec(), value.clone())
    })
}

/// What a source has in its catalog under names.
pub(super) struct Source<'s> {
    doc: &'s CosDocument,
    /// The trees, but that of the destinations, each by its key.
    trees: Entries,
    /// The destinations, those of the tree before those of the dictionary, each
    /// with whether it is one of the dictionary's.
    dests: Vec<(bool, Vec<u8>, Object)>,
}

impl<'s> Source<'s> {
    pub(super) fn of(doc: &'s CosDocument) -> Source<'s> {
        let catalog = doc.catalog().unwrap_or_default();
        let names = doc.resolve_key(&catalog, doc.intern(b"Names"));
        let mut dests = Vec::new();
        let mut trees = Vec::new();
        for (key, value) in keyed(doc, names.as_dict()) {
            if key == b"Dests" {
                let entries = trees::name_tree_of(doc, &value).into_iter();
                dests.extend(entries.map(|(name, value)| (false, name, value)));
            } else if !doc.resolve(&value).is_null() {
                trees.push((key, value));
            }
        }
        let table = doc.resolve_key(&catalog, doc.intern(b"Dests"));
        dests.extend(keyed(doc, table.as_dict()).map(|(name, value)| (true, name, value)));
        Source { doc, trees, dests }
    }
}

/// What a source adds to the joined names, each name settled and nothing
/// copied.
#[derive(Default)]
pub(super) struct Brought {
    /// Destinations, each with whether it goes to the dictionary.
    dests: Vec<(bool, Vec<u8>, Object)>,
    /// The entries of each other tree, by its key.
    trees: Vec<(Vec<u8>, Entries)>,
    /// Content sets, each URL's to be more of the ones it has.
    sets: Vec<(Vec<u8>, Vec<Object>)>,
    /// What is under a key that no table lists and is no tree.
    whole: Entries,
    /// The scripts that are here already.
    scripts: Vec<Object>,
}

/// A tree of `entries`, the document's.
fn tree(entries: Entries) -> Held {
    Held::named(entries, limits::MAX_TREE_ENTRIES)
}

/// The names of the joined document's catalog.
#[derive(Default)]
pub(super) struct NameTrees {
    /// The names of the destinations, of both the tables a reader looks one up
    /// in.
    dests: Names,
    tree: Table,
    dictionary: Table,
    /// What every other key has.
    held: BTreeMap<Vec<u8>, Held>,
}

impl NameTrees {
    /// The document's own, as `editor` has them.
    pub(super) fn of(editor: &DocumentEditor) -> NameTrees {
        let catalog = editor.catalog().unwrap_or_default();
        let names = editor.resolve_key(&catalog, editor.intern(b"Names"));
        let mut dests = Vec::new();
        let mut held = BTreeMap::from([(FILES.to_vec(), tree(Vec::new()))]);
        for (key, value) in keyed(editor, names.as_dict()) {
            if key == b"Dests" {
                dests = trees::name_tree_of(editor, &value);
            } else if !editor.resolve(&value).is_null() {
                let (.., listed) = kept_as(&key);
                let value = match listed || is_tree(editor, &value) {
                    true => tree(trees::name_tree_of(editor, &value)),
                    false => Held::Whole { value, new: false },
                };
                held.insert(key, value);
            }
        }
        let table = editor.resolve_key(&catalog, editor.intern(b"Dests"));
        let table = keyed(editor, table.as_dict()).collect();
        let mut names = NameTrees {
            dests: Names::default(),
            tree: Table::of(dests, limits::MAX_TREE_ENTRIES),
            dictionary: Table::of(table, limits::MAX_DICT_ENTRIES),
            held,
        };
        names.tree.name(&mut names.dests);
        names.dictionary.name(&mut names.dests);
        names
    }

    /// The names of the embedded files.
    fn files(&mut self) -> Option<&mut Names> {
        match self.held.get_mut(FILES)? {
            Held::Named { names, .. } => Some(names),
            Held::Whole { .. } => None,
        }
    }

    /// The names something may say, to hear what the document itself does.
    /// [`NameTrees::heard`] has them back.
    pub(super) fn own(&mut self) -> Called {
        Called {
            dests: Sayings::own(std::mem::take(&mut self.dests)),
            files: Sayings::own(self.files().map(std::mem::take).unwrap_or_default()),
            ..Called::default()
        }
    }

    /// Takes back the names that were lent to be said, with those that were and
    /// name nothing.
    pub(super) fn heard(&mut self, called: &Called) {
        self.dests = called.dests.end();
        if let Some(files) = self.files() {
            *files = called.files.end();
        }
    }

    /// Settles what everything `source` has under a name is called here, and
    /// what of it is not here yet. [`NameTrees::heard`] has the names back.
    pub(super) fn settle(
        &mut self,
        source: &Source<'_>,
        (renaming, label): (Renaming, &Arc<str>),
        alike: &Alike<'_>,
        report: &mut Report<'_>,
    ) -> (Called, Brought) {
        let call = |spelled| Call {
            renaming,
            label: Arc::clone(label),
            spelled,
        };
        let mut brought = Brought::default();

        // The dictionary's go to the tree together where it has no room.
        let in_dictionary = source.dests.iter().filter(|(old, ..)| *old).count();
        let dests_by_string = in_dictionary > 0 && !self.dictionary.has_room(in_dictionary);
        let theirs: HashSet<&[u8]> = source.dests.iter().map(|(_, name, _)| &name[..]).collect();
        let mut dests: HashMap<Vec<u8>, Vec<u8>> = HashMap::new();
        let mut placed = HashSet::new();
        for (old, name, value) in &source.dests {
            let called = dests.entry(name.clone()).or_insert_with(|| {
                let call = call(if *old { Spelled::Name } else { Spelled::Text });
                // It leads to a page, so it is no other document's.
                let theirs = |name: &[u8]| theirs.contains(name);
                let (called, _) = self.dests.settle(name, &call, &theirs, &|_| false);
                report.called(&NameKind::Destination, name, &called);
                called
            });
            let old = *old && !dests_by_string;
            // Of two of one name in one table, the first is what a reader finds.
            if placed.insert((old, &name[..])) {
                brought.dests.push((old, called.clone(), value.clone()));
            }
        }

        let mut files = HashMap::new();
        let (mut renditions, mut templates) = (HashMap::new(), HashMap::new());
        let mut handlers = HashMap::new();
        for (key, value) in &source.trees {
            let (kind, clash, listed) = kept_as(key);
            let is_tree = listed || is_tree(source.doc, value);
            let held = match self.held.get_mut(key) {
                Some(held) => held,
                None if is_tree => {
                    let nothing = || tree(Vec::new());
                    self.held.entry(key.clone()).or_insert_with(nothing)
                }
                None => {
                    brought.whole.push((key.clone(), value.clone()));
                    continue;
                }
            };
            let (names, table) = match held {
                Held::Named { names, table } if is_tree => (names, table),
                Held::Whole { value: ours, .. } if alike.are(ours, value) => continue,
                _ => {
                    let entry = format!("Names/{}", String::from_utf8_lossy(key));
                    report.warn(MergeWarningKind::NotCarried { entry });
                    continue;
                }
            };

            let entries = trees::name_tree_of(source.doc, value);
            let theirs: HashSet<&[u8]> = entries.iter().map(|(name, _)| &name[..]).collect();
            let theirs = |name: &[u8]| theirs.contains(name);
            let call = call(Spelled::Text);
            let mut here: HashMap<Vec<u8>, Vec<u8>> = HashMap::new();
            let mut new = Vec::new();
            // As many sets are joined as a tree has entries, however many URLs
            // name one array of them.
            let (mut joined, mut dropped) = (0, 0);
            for (name, value) in &entries {
                if here.contains_key(name) {
                    continue;
                }
                let same = |new: &[u8]| {
                    let theirs = match kind {
                        NameKind::Rendition => rendition_under(source.doc, value, name, new),
                        _ => Cow::Borrowed(value),
                    };
                    let ours = table.get(new);
                    clash != Clash::Renames || ours.is_some_and(|ours| alike.are(ours, &theirs))
                };
                let (called, is_here) = names.settle(name, &call, &theirs, &same);
                report.called(&kind, name, &called);
                if !is_here {
                    new.push((called.clone(), value.clone()));
                } else if kind == NameKind::Script {
                    brought.scripts.push(value.clone());
                } else if clash == Clash::Joins {
                    let ours = table.get(name).unwrap_or(&Object::Null);
                    let read = alike.editor.resolve(ours);
                    let ours = sets_in(ours, &read);
                    let ours = [ours.first(), ours.last()];
                    let known = |set: &Object| ours.iter().flatten().any(|o| alike.are(o, set));
                    let read = source.doc.resolve(value);
                    let mut theirs = sets_in(value, &read);
                    if joined + theirs.len() > limits::MAX_TREE_ENTRIES {
                        dropped += theirs.len();
                        theirs = &[];
                    }
                    joined += theirs.len();
                    let new = theirs.iter().filter(|set| !known(set));
                    let sets: Vec<Object> = new.cloned().collect();
                    if !sets.is_empty() {
                        brought.sets.push((name.clone(), sets));
                    }
                }
                if called != *name {
                    match kind {
                        NameKind::Rendition => {
                            renditions.insert(decode_text_string(name), called.clone());
                        }
                        NameKind::Script => {
                            handlers.insert(decode_text_string(name), called.clone());
                        }
                        // A page says what it was made from by a name object,
                        // which is the tree's string or the text it is; and what
                        // it says is a template before it is a named page.
                        NameKind::Template | NameKind::Page => {
                            let text = |name: &[u8]| decode_text_string(name).into_bytes();
                            let said =
                                [(text(name), text(&called)), (name.clone(), called.clone())];
                            for (old, new) in said {
                                if kind == NameKind::Template || !templates.contains_key(&old) {
                                    templates.insert(old, new);
                                }
                            }
                        }
                        _ => {}
                    }
                }
                here.insert(name.clone(), called);
            }
            if key == FILES {
                files = here;
            }
            if !new.is_empty() {
                brought.trees.push((key.clone(), new));
            }
            if dropped > 0 {
                let (names, count) = (kind, dropped);
                report.warn(MergeWarningKind::EntriesDropped { names, count });
            }
        }

        let names = self.files().map(std::mem::take).unwrap_or_default();
        let called = Called {
            dests: Sayings::of(dests, call(Spelled::Text), std::mem::take(&mut self.dests)),
            dests_by_string,
            files: Sayings::of(files, call(Spelled::Text), names),
            renditions,
            handlers,
            templates,
            ..Called::default()
        };
        (called, brought)
    }

    /// Adds what `brought` has, each value copied.
    pub(super) fn add(
        &mut self,
        copying: &mut Copying<'_>,
        brought: Brought,
        report: &mut Report<'_>,
    ) {
        let mut dropped = 0;
        for (old, name, value) in brought.dests {
            let table = match old {
                true => &mut self.dictionary,
                false => &mut self.tree,
            };
            if !table.has_room(1) {
                dropped += 1;
                continue;
            }
            table.add(name, copying.named(&value));
        }
        let mut spent = |names: NameKind, count: usize| {
            if count > 0 {
                report.warn(MergeWarningKind::EntriesDropped { names, count });
            }
        };
        spent(NameKind::Destination, dropped);

        for (key, entries) in brought.trees {
            let Some(Held::Named { table, .. }) = self.held.get_mut(&key) else {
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
            spent(kept_as(&key).0, dropped);
        }
        let mut dropped = 0;
        for (url, sets) in brought.sets {
            let Some(Held::Named { table, .. }) = self.held.get_mut(&b"URLS"[..]) else {
                continue;
            };
            // The array is written for each URL there is one of.
            let ours = table.get(&url).cloned().unwrap_or(Object::Null);
            let joined = (!copying.rewriting.is_cut()).then(|| {
                let read = copying.editor.resolve(&ours);
                let mut joined = sets_in(&ours, &read).to_vec();
                joined.extend(sets.iter().map(|set| copying.value(set)));
                Object::Array(joined)
            });
            let joined = joined.filter(|joined| copying.rewriting.affords(joined));
            if !joined.is_some_and(|joined| table.set(&url, joined)) {
                dropped += sets.len();
            }
        }
        spent(kept_as(b"URLS").0, dropped);
        for (key, value) in brought.whole {
            let value = copying.value(&value);
            self.held.insert(key, Held::Whole { value, new: true });
        }
        for script in brought.scripts {
            copying.read_script(&script);
        }
    }

    /// What the destination `name` is, by whichever table has it.
    pub(super) fn destination(&self, name: &[u8]) -> Option<&Object> {
        self.tree.get(name).or_else(|| self.dictionary.get(name))
    }

    /// Has the document's own destinations be what `own` makes of them, before
    /// the pages they say by their numbers have others.
    pub(super) fn change_own(&mut self, editor: &DocumentEditor, own: &Rewriting) {
        for table in [&mut self.tree, &mut self.dictionary] {
            table.change_own(|value| own.named(editor, value));
        }
    }

    /// Writes what is not as the document has it, and says what it is in place
    /// of.
    pub(super) fn write(
        self,
        editor: &mut DocumentEditor,
        catalog: &mut Dict,
        replaced: &mut Vec<Replaced>,
    ) {
        let dests = editor.intern(b"Dests");
        let mut trees = vec![(dests, self.tree)];
        let mut new = Vec::new();
        for (key, held) in self.held {
            let key = editor.intern(&key);
            match held {
                Held::Named { table, .. } => trees.push((key, table)),
                Held::Whole { value, new: true } => new.push((key, value)),
                Held::Whole { .. } => {}
            }
        }
        for (key, table) in trees {
            // No name is there twice and no table is over what is read, which
            // is all a tree is refused for.
            let root = table.changed().map(|e| editor.add_name_tree_stated(e));
            if let Some(Ok(root)) = root {
                new.push((key, Object::Ref(root)));
            }
        }
        if !new.is_empty() {
            let names = editor.intern(b"Names");
            change_in(editor, catalog, names, |names| {
                for (key, value) in new {
                    if let Some(old) = names.get(key) {
                        replaced.push((old.clone(), &[Name::KIDS]));
                    }
                    names.insert(key, value);
                }
            });
        }
        if let Some(entries) = self.dictionary.changed() {
            let entries = entries.into_iter();
            let entries: Vec<(Name, Object)> = entries
                .map(|(name, value)| (editor.intern(&name), value))
                .collect();
            change_in(editor, catalog, dests, |dests| {
                for (name, value) in entries {
                    dests.insert(name, value);
                }
            });
        }
    }
}

/// Has `change` change the dictionary that `key` of `dict` is, where it stands:
/// in `dict`, or as an object of its own. Where there is none, one is made in
/// `dict`. Every number in what it leaves is one a file states.
pub(super) fn change_in(
    editor: &mut DocumentEditor,
    dict: &mut Dict,
    key: Name,
    change: impl FnOnce(&mut Dict),
) {
    let mut at = None;
    let mut held = dict.get(key).cloned().unwrap_or(Object::Null);
    for _ in 0..limits::MAX_RESOLVE_DEPTH {
        let Object::Ref(r) = held else {
            break;
        };
        at = Some(r);
        held = editor.get(r).unwrap_or(Object::Null);
    }
    match (at, held) {
        (Some(r), Object::Dict(mut held)) => {
            change(&mut held);
            editor.put_stated(r, Object::Dict(held));
        }
        (_, held) => {
            let mut held = match held {
                Object::Dict(held) => held,
                _ => Dict::new(),
            };
            change(&mut held);
            dict.insert(key, Object::Dict(held));
        }
    }
}
