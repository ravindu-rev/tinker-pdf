//! Layers (8.11): the groups of every document in one list, each shown as it is
//! where its own document opens, and each other configuration of a document
//! deciding that document's groups and leaving the rest as they open.
//!
//! What a document says of its layers is read as a render reads it
//! (`crate::optional`) and joined when the merge ends, since what one
//! configuration is to say of the others' groups is not known before. Where the
//! document has no layers, those of the first source that has any are its, whole;
//! and where no source has, nothing is changed.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use tinker_pdf_cos::{
    decode_text_string, limits, CosDocument, Dict, DocumentEditor, Name, ObjRef, Object, Resolve,
};

use super::alike::Alike;
use super::copying::Copying;
use super::names::{retitled, Call, Entries, NameKind, Names, Renaming, Spelled};
use super::report::{MergeWarning, MergeWarningKind, Merged, Report};
use super::rest::Rest;
use super::room::Room;
use super::trees::{change_in, keyed, Replaced};
use crate::copies::followed;
use crate::optional::{counts, opened, refs_of, Intents, Stated, MAX_CONFIGURATIONS};

/// The order a configuration presents its groups in, those it lets nobody turn on
/// or off, and the uses it applies their usages for.
const ORDER: &[u8] = b"Order";
const LOCKED: &[u8] = b"Locked";
const USAGE: &[u8] = b"AS";

/// The lists of a configuration, which are each of its own document's groups and
/// follow one another in a joined one.
const LISTS: [&[u8]; 4] = [ORDER, b"RBGroups", LOCKED, USAGE];

/// How many of them, the first, are the default configuration's for one that has
/// none (Table 99).
const INHERITED: usize = 2;

/// What a configuration says that some of its groups are.
const STATES: [&[u8]; 3] = [b"BaseState", b"OFF", b"ON"];

/// The entries of the document's layers that are joined each in its own way, and
/// those of their default configuration, of which whose it is, `/Creator`, stays
/// what the document says.
const PROPERTIES: [&[u8]; 3] = [b"Configs", b"D", b"OCGs"];
const DEFAULT: [&[u8]; 11] = [
    USAGE,
    b"BaseState",
    b"Creator",
    b"Intent",
    b"ListMode",
    LOCKED,
    b"Name",
    b"OFF",
    b"ON",
    ORDER,
    b"RBGroups",
];

/// How much every configuration but the default may list in all: each names the
/// groups of its own document, and repeats what the default configurations of
/// the others have of theirs.
const MAX_LISTED_GROUPS: usize = 1 << 20;

/// The groups that `key` of `dict` lists. Many may share one list, so each time
/// is paid for, and there are none once there is no room.
fn groups_in<V: Resolve + ?Sized>(view: &V, dict: &Dict, key: &[u8], room: &Room) -> Vec<ObjRef> {
    room.read(view, dict.get(view.intern(key)));
    if room.is_spent() {
        return Vec::new();
    }
    refs_of(view, dict, key)
}

/// Whether there is room for `count` more where there is room for `left`. There
/// is none for anything once there was none for something.
fn takes(left: &mut usize, count: usize) -> bool {
    let is_room = count <= *left;
    *left = if is_room { *left - count } else { 0 };
    is_room
}

/// The dictionary that `key` of `dict` is, or an empty one.
fn dict_in<V: Resolve + ?Sized>(view: &V, dict: &Dict, key: &[u8]) -> Dict {
    let value = view.resolve_key(dict, view.intern(key));
    value.as_dict().cloned().unwrap_or_default()
}

/// What `catalog` says of the layers, where it is a dictionary.
fn properties_of<V: Resolve + ?Sized>(view: &V, catalog: &Dict) -> Option<(Object, Dict)> {
    let value = catalog.get(view.intern(b"OCProperties"))?;
    let properties = view.resolve(value).as_dict()?.clone();
    Some((value.clone(), properties))
}

/// Whether a reader is shown every group its order has, or only those of the
/// pages it is shown (Table 99).
fn list_mode<V: Resolve + ?Sized>(view: &V, default: &Dict) -> Vec<u8> {
    let mode = view
        .resolve_key(default, view.intern(b"ListMode"))
        .as_name();
    let mode = mode.and_then(|mode| view.name_bytes(mode));
    mode.map_or(b"AllPages".to_vec(), |mode| mode.to_vec())
}

fn refs(groups: &[ObjRef]) -> Object {
    Object::Array(groups.iter().copied().map(Object::Ref).collect())
}

impl Intents {
    fn join(&mut self, others: &Intents) {
        match (&mut *self, others) {
            (Intents::Named(ours), Intents::Named(theirs)) => ours.extend(theirs.iter().cloned()),
            _ => *self = Intents::All,
        }
    }

    /// As a configuration states them.
    fn value(&self, editor: &DocumentEditor) -> Object {
        let name = |name: &[u8]| Object::Name(editor.intern(name));
        match self {
            Intents::All => name(b"All"),
            Intents::Named(names) => {
                Object::Array(names.iter().map(|intent| name(intent)).collect())
            }
        }
    }
}

/// What an entry of an order is to the one after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Node {
    Group,
    /// An array with no label: the sublayers of the group before it.
    Sublayers,
    /// A label, or an array that has one.
    Label,
}

impl Node {
    /// `None` for what a reader passes over.
    fn of<V: Resolve + ?Sized>(view: &V, entry: &Object) -> Option<Node> {
        let mut held = None;
        match followed(view, entry, &mut held) {
            Object::String(_) => Some(Node::Label),
            Object::Array(items) => {
                let mut held = None;
                let first = items.first().map(|item| followed(view, item, &mut held));
                let is_label = first.is_some_and(|first| first.as_string().is_some());
                Some(if is_label {
                    Node::Label
                } else {
                    Node::Sublayers
                })
            }
            group => {
                let kind = view.resolve_key(group.as_dict()?, Name::TYPE).as_name();
                let is_group = entry.as_objref().is_some() && kind == Some(view.intern(b"OCG"));
                is_group.then_some(Node::Group)
            }
        }
    }
}

/// One of the [`LISTS`] of a configuration.
struct List {
    items: Vec<Object>,
    /// What an order begins with and what it ends with.
    ends: [Option<Node>; 2],
}

/// `lists` one after another.
fn one_after_another<'l>(lists: impl Iterator<Item = &'l List>) -> Vec<Object> {
    let mut all = Vec::new();
    let mut last = None;
    for list in lists {
        let [first, end] = list.ends;
        // What no group is before is not the sublayers of another document's.
        if (last, first) == (Some(Node::Group), Some(Node::Sublayers)) {
            all.push(Object::Array(Vec::new()));
        }
        all.extend(list.items.iter().cloned());
        last = end.or(last);
    }
    all
}

/// Has `locked`, what a configuration with the `intents` lets nobody turn on or
/// off, name those of `idle` too that have an effect under it: none can be turned
/// off where they have none.
fn lock(
    editor: &DocumentEditor,
    locked: &mut Vec<Object>,
    idle: impl Iterator<Item = ObjRef>,
    intents: &Intents,
) {
    let mut shared = BTreeMap::new();
    let woken = idle.filter(|group| counts(editor, *group, intents, &mut shared));
    let woken: Vec<ObjRef> = woken.collect();
    if !woken.is_empty() {
        let there = locked.iter().filter_map(Object::as_objref);
        let there: BTreeSet<ObjRef> = crate::sort::set(there);
        let new = woken.into_iter().filter(|group| !there.contains(group));
        locked.extend(new.map(Object::Ref));
    }
}

type Lists = [Option<List>; 4];

/// The [`LISTS`] of `configuration`, under which the groups `idle` have no
/// effect: the uses are applied without them, since they may have one here.
fn lists_of<V: Resolve + ?Sized>(
    view: &V,
    configuration: &Dict,
    idle: &BTreeSet<ObjRef>,
    room: &Room,
) -> Lists {
    LISTS.map(|key| {
        let value = room.read(view, configuration.get(view.intern(key)));
        let mut items = value.as_array()?.to_vec();
        let mut ends = [None; 2];
        if key == ORDER {
            let node = |item: &Object| Node::of(view, item);
            ends = [
                items.iter().find_map(node),
                items.iter().rev().find_map(node),
            ];
        }
        if key == USAGE && !idle.is_empty() {
            for item in &mut items {
                if let Some(new) = applied(view, item, idle, room) {
                    *item = new;
                }
            }
        }
        Some(List { items, ends })
    })
}

/// The groups that a use of the document applies the usages of (8.11.4.4), as
/// `configuration` has it, and which it may say nothing else of.
fn in_use<V: Resolve + ?Sized>(view: &V, configuration: &Dict, room: &Room) -> Vec<ObjRef> {
    let uses = room.read(view, configuration.get(view.intern(USAGE)));
    let mut groups = Vec::new();
    for entry in uses.as_array().unwrap_or_default() {
        let mut held = None;
        if let Some(entry) = followed(view, entry, &mut held).as_dict() {
            groups.extend(groups_in(view, entry, b"OCGs", room));
        }
    }
    groups
}

/// `entry`, which says what groups a use of the document applies the usages of,
/// without those that are `idle`; `None` where it names none of them.
fn applied<V: Resolve + ?Sized>(
    view: &V,
    entry: &Object,
    idle: &BTreeSet<ObjRef>,
    room: &Room,
) -> Option<Object> {
    let mut held = None;
    let dict = followed(view, entry, &mut held).as_dict()?;
    let key = b"OCGs";
    let mut groups = groups_in(view, dict, key, room);
    let all = groups.len();
    groups.retain(|group| !idle.contains(group));
    if groups.len() == all {
        return None;
    }
    let mut dict = dict.clone();
    dict.insert(view.intern(key), refs(&groups));
    Some(Object::Dict(dict))
}

/// A group, as the default configuration of its document has it.
#[derive(Clone, Copy, Debug)]
struct Group {
    at: ObjRef,
    /// Whether it is among the document's; a configuration may name others.
    is_listed: bool,
    /// Whether it is on; `None` for one it says nothing of but that a use applies
    /// the usage of.
    is_on: Option<bool>,
    /// Whether it has an effect (8.11.2.3). What is in one that has none is
    /// shown.
    counts: bool,
}

impl Group {
    /// Whether the joined default configuration has it be shown or not, where that
    /// says anything of it: of one that no list has and that has no effect it does
    /// not.
    fn is_shown(self) -> Option<bool> {
        let is_on = self.is_on.filter(|_| self.is_listed || self.counts);
        is_on.map(|is_on| is_on || !self.counts)
    }

    /// Whether it can be turned off here, where it could not be in its own
    /// document.
    fn is_idle(self) -> bool {
        self.is_listed && !self.counts
    }
}

/// A configuration that is not the default.
struct Alternate {
    /// What it says that is not of its document's groups.
    entries: Dict,
    /// The groups it says are on, and those it says are off.
    on: Vec<ObjRef>,
    off: Vec<ObjRef>,
    intents: Intents,
    /// Those that have no effect under these.
    idle: Vec<ObjRef>,
    lists: Lists,
}

impl Alternate {
    /// What `configuration` makes of `groups`, which are its document's, `listed`
    /// being those it is said to have; `None` where there is no room for it.
    fn of<V: Resolve + ?Sized>(
        view: &V,
        configuration: &Dict,
        (groups, listed): (&BTreeMap<ObjRef, Group>, &[ObjRef]),
        (room, left): (&Room, &mut usize),
    ) -> Option<Alternate> {
        if !takes(left, groups.len() + 1) {
            return None;
        }
        // Many may share the lists of what is on and what is off as well.
        for key in [b"ON".as_slice(), b"OFF"] {
            room.read(view, configuration.get(view.intern(key)));
        }
        if room.is_spent() {
            return None;
        }
        let stated = Stated::of(view, configuration);
        if !takes(left, stated.on.len() + stated.off.len()) {
            return None;
        }
        let mut states = BTreeMap::new();
        for group in groups.values() {
            if let Some(is_on) = group.is_on {
                states.insert(group.at, is_on);
            }
        }
        stated.apply(listed, &mut states);

        let named = stated.on.iter().chain(&stated.off).copied();
        let named: BTreeSet<ObjRef> = crate::sort::set(named);
        let intents = Intents::of(view, configuration);
        let mut shared = BTreeMap::new();
        let mut counts = |at: ObjRef| counts(view, at, &intents, &mut shared);
        let used = in_use(view, configuration, room).into_iter();
        let mut idle = crate::sort::set(used.filter(|at| !counts(*at)));
        let (mut on, mut off) = (Vec::new(), Vec::new());
        for (at, is_on) in states {
            let counts = counts(at);
            if !counts {
                idle.insert(at);
            }
            // One that changes only what it names goes on naming that, and what
            // the default makes something else of here than it makes of it. What
            // it does not know it goes on not knowing, where that shows it.
            let is_shown = is_on || !counts;
            let default = groups.get(&at);
            let here = default.and_then(|group| group.is_shown());
            let is_named = stated.base.is_some() || named.contains(&at);
            let is_left = match counts || default.is_some_and(|group| group.is_listed) {
                true => !is_named && here == Some(is_shown),
                false => here != Some(false),
            };
            if !is_left {
                let list = if is_shown { &mut on } else { &mut off };
                list.push(at);
            }
        }

        let lists = lists_of(view, configuration, &idle, room);
        let items = lists.iter().flatten().map(|list| list.items.len()).sum();
        if room.is_spent() || !takes(left, items) {
            return None;
        }
        let others = keyed(view, Some(configuration));
        let others = others.filter(|(key, _)| {
            let key = &&key[..];
            !LISTS.contains(key) && !STATES.contains(key)
        });
        let is_listed = |at: &ObjRef| groups.get(at).is_some_and(|group| group.is_listed);
        Some(Alternate {
            entries: others
                .map(|(key, value)| (view.intern(&key), value))
                .collect(),
            on,
            off,
            intents,
            idle: idle.into_iter().filter(is_listed).collect(),
            lists,
        })
    }

    /// This, of the document that is `nth` of `parts`, as the joined document has
    /// it: it decides its own document's groups, and the others are as the
    /// default configuration has them. `None` where there is no room for it.
    fn joined(
        self,
        editor: &DocumentEditor,
        (parts, nth): (&[Part], usize),
        left: &mut usize,
    ) -> Option<Object> {
        let others = || {
            let parts = parts.iter().enumerate();
            parts.filter(|(at, _)| *at != nth).map(|(_, part)| part)
        };
        let mut dict = self.entries;
        let mut intents = self.intents.clone();
        for part in others().filter(|part| part.is_used) {
            intents.join(&part.intents);
        }
        if intents != self.intents {
            dict.insert(editor.intern(b"Intent"), intents.value(editor));
        }
        let idle = others().flat_map(|part| &part.idle).chain(&self.idle);
        if !takes(left, idle.clone().count()) {
            return None;
        }
        for (at, (key, own)) in LISTS.into_iter().zip(&self.lists).enumerate() {
            if own.is_none() && at < INHERITED {
                continue;
            }
            let more = others().filter_map(|part| part.list(at));
            if !takes(left, more.map(|list| list.items.len()).sum()) {
                return None;
            }
            let all = parts.iter().enumerate();
            let mut all = one_after_another(all.filter_map(|(of, part)| match of == nth {
                true => own.as_ref(),
                false => part.list(at),
            }));
            if key == LOCKED {
                lock(editor, &mut all, idle.clone().copied(), &intents);
            }
            if own.is_some() || !all.is_empty() {
                dict.insert(editor.intern(key), Object::Array(all));
            }
        }
        let unchanged = Object::Name(editor.intern(b"Unchanged"));
        dict.insert(editor.intern(b"BaseState"), unchanged);
        for (key, groups) in [(&b"ON"[..], self.on), (b"OFF", self.off)] {
            if !groups.is_empty() {
                dict.insert(editor.intern(key), refs(&groups));
            }
        }
        Some(Object::Dict(dict))
    }
}

/// What one document says of its layers.
pub(super) struct Part {
    /// Which document it is.
    document: usize,
    /// Every group its default configuration knows, those it lists first.
    groups: Vec<Group>,
    /// The intents of that configuration, whether a group has an effect under
    /// them, and those that have none.
    intents: Intents,
    is_used: bool,
    idle: Vec<ObjRef>,
    /// Its lists.
    lists: Lists,
    /// Its groups in an order, where it has to have one and says none.
    ordered: Option<List>,
    /// The other configurations, each with its place among them; `None` for one
    /// there was no room for.
    alternates: Vec<(usize, Option<Alternate>)>,
}

impl Part {
    /// What `properties` says, the layers of the document `view` reads.
    fn of<V: Resolve + ?Sized>(
        view: &V,
        (document, properties): (usize, &Dict),
        (room, left): (&Room, &mut usize),
    ) -> Part {
        let listed = refs_of(view, properties, b"OCGs");
        let default = dict_in(view, properties, b"D");
        let states = opened(&Stated::of(view, &default), &listed);
        let intents = Intents::of(view, &default);
        let among: BTreeSet<ObjRef> = crate::sort::set(listed.iter().copied());
        let used = in_use(view, &default, room).into_iter();
        let others = used.chain(states.keys().copied());
        let others = crate::sort::set(others.filter(|at| !among.contains(at)));
        let mut shared = BTreeMap::new();
        let groups = listed.iter().chain(&others).map(|at| Group {
            at: *at,
            is_listed: among.contains(at),
            is_on: states.get(at).copied(),
            counts: counts(view, *at, &intents, &mut shared),
        });
        let groups: Vec<Group> = groups.collect();
        let idle = groups.iter().filter(|group| !group.counts);
        let idle = crate::sort::set(idle.map(|group| group.at));
        let lists = lists_of(view, &default, &idle, room);

        let by_ref = crate::sort::map(groups.iter().map(|group| (group.at, *group)));
        let configs = room.read(view, properties.get(view.intern(b"Configs")));
        let configs = configs.as_array().unwrap_or_default().iter();
        let alternates = configs.enumerate().filter_map(|(at, config)| {
            let config = room.read(view, Some(config));
            let Some(config) = config.as_dict() else {
                // What there was no room to read may be one.
                return room.is_spent().then_some((at, None));
            };
            let groups = (&by_ref, &listed[..]);
            let alternate = Alternate::of(view, config, groups, (room, &mut *left));
            Some((at, alternate))
        });
        Part {
            document,
            alternates: alternates.collect(),
            is_used: groups.iter().any(|group| group.counts),
            idle: {
                let idle = groups.iter().filter(|group| group.is_idle());
                idle.map(|group| group.at).collect()
            },
            groups,
            intents,
            lists,
            ordered: None,
        }
    }

    /// The list it has that is `at` in [`LISTS`].
    fn list(&self, at: usize) -> Option<&List> {
        let said = self.lists.get(at)?.as_ref();
        said.or(self.ordered.as_ref().filter(|_| at == 0))
    }

    /// Whether it has nothing that the document would then have.
    fn is_empty(&self) -> bool {
        self.groups.is_empty()
            && self.alternates.is_empty()
            && self
                .lists
                .iter()
                .flatten()
                .all(|list| list.items.is_empty())
    }

    /// Whether it says an order of its groups.
    fn orders(&self) -> bool {
        self.lists.first().is_some_and(Option::is_some)
    }

    /// The groups it lists.
    fn listed(&self) -> impl Iterator<Item = ObjRef> + '_ {
        let listed = self.groups.iter().filter(|group| group.is_listed);
        listed.map(|group| group.at)
    }

    /// This, a source's, as it is here.
    fn copied(mut self, copying: &mut Copying<'_>) -> Part {
        let groups = self.groups.iter_mut().map(|group| &mut group.at);
        for group in groups.chain(&mut self.idle) {
            *group = here(copying, *group);
        }
        lists_here(copying, &mut self.lists);
        let alternates = self.alternates.iter_mut();
        for alternate in alternates.filter_map(|(_, alternate)| alternate.as_mut()) {
            let groups = alternate.on.iter_mut().chain(&mut alternate.off);
            for group in groups.chain(&mut alternate.idle) {
                *group = here(copying, *group);
            }
            lists_here(copying, &mut alternate.lists);
            let entries = Object::Dict(std::mem::take(&mut alternate.entries));
            let entries = copying.value(&entries);
            alternate.entries = entries.as_dict().cloned().unwrap_or_default();
        }
        self
    }
}

/// A group of a source, as it is here.
fn here(copying: &mut Copying<'_>, group: ObjRef) -> ObjRef {
    let copy = copying.value(&Object::Ref(group));
    copy.as_objref().unwrap_or(group)
}

fn lists_here(copying: &mut Copying<'_>, lists: &mut Lists) {
    for list in lists.iter_mut().flatten() {
        for item in &mut list.items {
            *item = copying.value(item);
        }
    }
}

/// The layers that others are joined to.
struct Own {
    part: Part,
    /// Which groups their default configuration says are on, and which intents it
    /// has by now.
    stated: Stated,
    intents: Intents,
    /// The other configurations, as they stand.
    configs: Vec<Object>,
    /// What the configurations are called, as text, whether the default is called
    /// anything, and what a source's was that is what it is called then.
    names: Names,
    is_called: bool,
    called: Option<Object>,
    list_mode: Vec<u8>,
    /// Every other entry of the layers, and of their default configuration.
    rest: [Rest; 2],
}

/// The name of a configuration, as it stands and as text; `None` where it has
/// none.
fn name_of<V: Resolve + ?Sized>(
    view: &V,
    configuration: &Dict,
    room: &Room,
) -> Option<(Arc<Object>, String)> {
    let name = room.read(view, configuration.get(view.intern(b"Name")));
    let text = decode_text_string(&name.as_string()?.bytes);
    (!text.is_empty()).then_some((name, text))
}

impl Own {
    /// Those `properties` says, which came with `document`.
    fn of(
        editor: &DocumentEditor,
        (document, properties): (usize, &Dict),
        (room, left): (&Room, &mut usize),
    ) -> Own {
        let part = Part::of(editor, (document, properties), (room, left));
        let default = dict_in(editor, properties, b"D");
        let configs = editor.resolve_key(properties, editor.intern(b"Configs"));
        let mut names = Names::default();
        let called = name_of(editor, &default, room);
        let alternates = part.alternates.iter();
        let alternates = alternates.filter_map(|(_, alternate)| alternate.as_ref());
        let others = alternates.filter_map(|alternate| name_of(editor, &alternate.entries, room));
        for (_, name) in called.iter().cloned().chain(others) {
            names.take(name.as_bytes());
        }
        Own {
            stated: Stated::of(editor, &default),
            intents: part.intents.clone(),
            configs: configs.as_array().unwrap_or_default().to_vec(),
            names,
            is_called: called.is_some(),
            called: None,
            list_mode: list_mode(editor, &default),
            rest: [
                Rest::of(editor, properties, &PROPERTIES),
                Rest::of(editor, &default, &DEFAULT),
            ],
            part,
        }
    }

    /// Settles what the configurations of `part`, which is `source`'s, are called:
    /// no two of one document's are called alike that others tell apart.
    fn call(
        &mut self,
        source: &CosDocument,
        (default, part): (&Dict, &mut Part),
        (call, room): (&Call, &Room),
        report: &mut Report<'_>,
    ) {
        let theirs = name_of(source, default, room).filter(|_| !self.is_called);
        let alternates = part.alternates.iter_mut();
        let mut alternates: Vec<(&mut Alternate, Arc<Object>, String)> = alternates
            .filter_map(|(_, alternate)| {
                let alternate = alternate.as_mut()?;
                let (name, text) = name_of(source, &alternate.entries, room)?;
                Some((alternate, name, text))
            })
            .collect();
        let all = alternates.iter().map(|(.., text)| text);
        let all = all.chain(theirs.iter().map(|(_, text)| text));
        let all: HashSet<Vec<u8>> = all.map(|text| text.as_bytes().to_vec()).collect();

        let mut here: HashMap<String, String> = HashMap::new();
        let mut called = |name: &Object, text: &str| {
            let new = here.entry(text.to_string()).or_insert_with(|| {
                let is_theirs = |name: &[u8]| all.contains(name);
                let settled = self
                    .names
                    .settle(text.as_bytes(), call, &is_theirs, &|_| false);
                report.called(&NameKind::LayerConfiguration, text.as_bytes(), &settled.0);
                String::from_utf8_lossy(&settled.0).into_owned()
            });
            let name = name.as_string().filter(|_| new != text);
            name.map(|name| Object::String(retitled(name, text, new)))
        };
        if let Some((name, text)) = &theirs {
            let new = called(name, text);
            self.called = Some(new.unwrap_or_else(|| Object::clone(name)));
            self.is_called = true;
        }
        for (alternate, name, text) in &mut alternates {
            if let Some(new) = called(name, text) {
                alternate.entries.insert(source.intern(b"Name"), new);
            }
        }
    }
}

/// What a source adds to the layers, each name settled and nothing copied.
pub(super) enum Brought {
    /// All of them, to a document that has none.
    Whole(Object),
    /// Its own, and what the document's have nothing under yet.
    Part(Box<Part>, [Entries; 2]),
}

/// The layers of a source that came to a document that has none.
struct Whole {
    value: Object,
    /// Which document they were of, and how many bytes it has.
    document: usize,
    bytes: u64,
}

/// The joined document's layers.
pub(super) struct Layers {
    /// The first that came to a document that has none.
    whole: Option<Whole>,
    /// The document's own or those, from the first that is joined to them on.
    own: Option<Own>,
    /// Those that are joined to them.
    parts: Vec<Part>,
    /// How many groups there are.
    groups: usize,
    /// How much the configurations may list yet.
    left: usize,
}

impl Default for Layers {
    fn default() -> Layers {
        Layers {
            whole: None,
            own: None,
            parts: Vec::new(),
            groups: 0,
            left: MAX_LISTED_GROUPS,
        }
    }
}

impl Layers {
    /// Settles what `source`'s configurations are called, and what of its layers
    /// is not here yet.
    pub(super) fn settle(
        &mut self,
        source: &CosDocument,
        (renaming, label): (Renaming, &Arc<str>),
        (alike, room): (&Alike<'_>, &Room),
        report: &mut Report<'_>,
    ) -> Option<Brought> {
        let catalog = source.catalog().unwrap_or_default();
        let (value, properties) = properties_of(source, &catalog)?;
        if self.own.is_none() {
            let editor = alike.editor;
            let (document, bytes, there) = match &self.whole {
                Some(whole) => {
                    let there = editor.resolve(&whole.value).as_dict().cloned();
                    (whole.document, whole.bytes, there)
                }
                None => {
                    let catalog = editor.catalog().unwrap_or_default();
                    let there = properties_of(editor, &catalog);
                    let bytes = editor.document().bytes().len() as u64;
                    (0, bytes, there.map(|(_, properties)| properties))
                }
            };
            self.own = there.map(|properties| {
                let room = Room::of(bytes);
                let own = Own::of(editor, (document, &properties), (&room, &mut self.left));
                if room.is_spent() {
                    let kind = MergeWarningKind::NotAllRewritten;
                    (report.merged.warnings).push(MergeWarning { document, kind });
                }
                own
            });
            self.groups = self.own.as_ref().map_or(0, |own| own.part.groups.len());
        }
        let Some(own) = &mut self.own else {
            return Some(Brought::Whole(value));
        };

        let whose = (report.document, &properties);
        let mut part = Part::of(source, whose, (room, &mut self.left));
        let default = dict_in(source, &properties, b"D");
        let call = Call {
            renaming,
            label: Arc::clone(label),
            spelled: Spelled::Part,
        };
        own.call(source, (&default, &mut part), (&call, room), report);
        let mut shared = BTreeMap::new();
        let is_lost =
            |group: &Group| group.counts && !counts(source, group.at, &own.intents, &mut shared);
        if part.groups.iter().any(is_lost) {
            own.intents.join(&part.intents);
        }
        if part.orders() && list_mode(source, &default) != own.list_mode {
            let entry = "OCProperties/D/ListMode".to_string();
            report.warn(MergeWarningKind::NotCarried { entry });
        }
        let [of_all, of_default] = &own.rest;
        let joined = (&PROPERTIES[..], "OCProperties/");
        let of_all = of_all.settle((source, &properties), joined, alike, report);
        let joined = (&DEFAULT[..], "OCProperties/D/");
        let of_default = of_default.settle((source, &default), joined, alike, report);
        Some(Brought::Part(Box::new(part), [of_all, of_default]))
    }

    /// Adds what `brought` has, each value copied.
    pub(super) fn add(
        &mut self,
        copying: &mut Copying<'_>,
        brought: Option<Brought>,
        report: &mut Report<'_>,
    ) {
        let (mut part, new) = match brought {
            Some(Brought::Part(part, new)) => (*part, new),
            Some(Brought::Whole(value)) => {
                self.whole = Some(Whole {
                    value: copying.value(&value),
                    document: report.document,
                    bytes: copying.source().bytes().len() as u64,
                });
                return;
            }
            None => return,
        };
        let rest = self.own.iter_mut().flat_map(|own| &mut own.rest);
        for (rest, new) in rest.zip(new) {
            rest.add(copying, new);
        }
        let room = limits::MAX_ARRAY_LEN.saturating_sub(self.groups);
        let dropped = part.groups.len().saturating_sub(room);
        if dropped > 0 {
            part.groups.truncate(room);
            let names = NameKind::Other("OCGs".to_string());
            let count = dropped;
            report.warn(MergeWarningKind::EntriesDropped { names, count });
        }
        self.groups += part.groups.len();
        if !part.is_empty() {
            self.parts.push(part.copied(copying));
        }
    }

    /// Writes them, where a source added to them, and says what of the document's
    /// that is in place of. Where an order of layers is one of all of them
    /// (`orders_all`), a document that says none has its groups in it as they are
    /// listed.
    pub(super) fn write(
        self,
        editor: &mut DocumentEditor,
        catalog: &mut Dict,
        orders_all: bool,
        (replaced, merged): (&mut Vec<Replaced>, &mut Merged),
    ) {
        let key = editor.intern(b"OCProperties");
        if let Some(whole) = self.whole {
            catalog.insert(key, whole.value);
        }
        let there = properties_of(editor, catalog);
        let (Some(own), Some((_, mut properties))) = (self.own, there) else {
            return;
        };
        let was = properties.clone();
        let (stated, intents) = (own.stated, own.intents);
        let is_joined = !self.parts.is_empty();
        let mut parts = vec![own.part];
        parts.extend(self.parts);
        if orders_all {
            for part in parts.iter_mut().filter(|part| !part.orders()) {
                let items: Vec<Object> = part.listed().map(Object::Ref).collect();
                let ends = [(!items.is_empty()).then_some(Node::Group); 2];
                part.ordered = Some(List { items, ends });
            }
        }

        let mut new: Entries = Vec::new();
        if is_joined {
            new = default_of(editor, &parts, (&stated, &intents));
        }
        new.extend(own.called.map(|name| (b"Name".to_vec(), name)));
        let [of_all, of_default] = own.rest;
        new.extend(of_default.brought());
        if !new.is_empty() {
            let new = interned(editor, new);
            let default = editor.intern(b"D");
            change_in(editor, &mut properties, default, |default| {
                put(default, new, replaced);
            });
        }

        let mut new: Entries = of_all.brought().collect();
        if parts
            .iter()
            .skip(1)
            .any(|part| part.listed().next().is_some())
        {
            let listed: Vec<ObjRef> = parts.iter().flat_map(Part::listed).collect();
            new.push((b"OCGs".to_vec(), refs(&listed)));
        }
        if is_joined {
            let mut left = self.left;
            let own = own.configs;
            let configs = alternates_of(editor, &mut parts, own, &mut left, (replaced, merged));
            new.extend(configs.map(|configs| (b"Configs".to_vec(), Object::Array(configs))));
        }
        put(&mut properties, interned(editor, new), replaced);
        if properties != was {
            change_in(editor, catalog, key, |held| *held = properties);
        }
    }
}

fn interned(editor: &DocumentEditor, entries: Entries) -> Vec<(Name, Object)> {
    let entries = entries.into_iter();
    entries
        .map(|(key, value)| (editor.intern(&key), value))
        .collect()
}

/// Puts `new` in `dict`, and says what of it that is in place of.
fn put(dict: &mut Dict, new: Vec<(Name, Object)>, replaced: &mut Vec<Replaced>) {
    for (key, value) in new {
        if let Some(old) = dict.get(key) {
            replaced.push((old.clone(), &[]));
        }
        dict.insert(key, value);
    }
}

/// What the default configuration of the layers of `parts` says that the first,
/// whose it is, does not: that says what is `stated` as it opens, and has the
/// `intents` by now.
fn default_of(
    editor: &DocumentEditor,
    parts: &[Part],
    (stated, intents): (&Stated, &Intents),
) -> Entries {
    let mut new: Entries = Vec::new();
    let own = parts.first();
    // One of its own that is off and has no effect may come to have one, here or
    // in another's configuration, and is on then.
    let is_other = own.is_some_and(|own| {
        let mut idle = own.groups.iter().filter(|group| !group.counts);
        idle.any(|group| group.is_on == Some(false))
    });
    let (mut on, mut off) = match is_other {
        true => Default::default(),
        false => (stated.on.clone(), stated.off.clone()),
    };
    let base = stated.base != Some(false);
    let named = parts.iter().skip(usize::from(!is_other));
    for group in named.flat_map(|part| &part.groups) {
        // `/BaseState` is of the groups the document lists.
        let is_left = |is_shown: &bool| group.is_listed && *is_shown == base;
        if let Some(is_shown) = group.is_shown().filter(|is_shown| !is_left(is_shown)) {
            let list = if is_shown { &mut on } else { &mut off };
            list.push(group.at);
        }
    }
    for (key, groups, was) in [
        (b"ON".to_vec(), on, &stated.on),
        (b"OFF".to_vec(), off, &stated.off),
    ] {
        if groups != *was {
            new.push((key, refs(&groups)));
        }
    }

    let is_wider = own.is_some_and(|own| own.intents != *intents);
    if is_wider {
        new.push((b"Intent".to_vec(), intents.value(editor)));
    }
    for (at, key) in LISTS.into_iter().enumerate() {
        if key == ORDER && !parts.iter().any(Part::orders) {
            continue;
        }
        let came = parts.iter().enumerate().filter(|(nth, part)| {
            let is_new = *nth > 0 || (key == ORDER && !part.orders());
            is_new && part.list(at).is_some_and(|list| !list.items.is_empty())
        });
        let mut is_new = came.count() > 0;
        if key == USAGE && is_wider {
            is_new |= own.is_some_and(|own| own.groups.iter().any(|group| !group.counts));
        }
        let mut all = one_after_another(parts.iter().filter_map(|part| part.list(at)));
        if key == LOCKED {
            let before = all.len();
            let idle = parts.iter().flat_map(|part| part.idle.iter().copied());
            lock(editor, &mut all, idle, intents);
            is_new |= all.len() > before;
        }
        if is_new {
            new.push((key.to_vec(), Object::Array(all)));
        }
    }
    new
}

/// The configurations of `parts` but the default, `own` being the first's as they
/// stand; `None` where there are none.
fn alternates_of(
    editor: &DocumentEditor,
    parts: &mut [Part],
    own: Vec<Object>,
    left: &mut usize,
    (replaced, merged): (&mut Vec<Replaced>, &mut Merged),
) -> Option<Vec<Object>> {
    let mut configs = own;
    let was = configs.len();
    let mut is_new = false;
    for nth in 0..parts.len() {
        let part = parts.get_mut(nth)?;
        let (document, alternates) = (part.document, std::mem::take(&mut part.alternates));
        let mut dropped = 0;
        for (at, alternate) in alternates {
            is_new = true;
            let joined = alternate.and_then(|a| a.joined(editor, (parts, nth), left));
            dropped += usize::from(joined.is_none());
            if nth > 0 {
                let has_room = configs.len() < MAX_CONFIGURATIONS;
                dropped += usize::from(joined.is_some() && !has_room);
                configs.extend(joined.filter(|_| has_room));
            } else if let Some(config) = configs.get_mut(at) {
                // A render says one by its place, which the others keep.
                let old = std::mem::replace(config, joined.unwrap_or(Object::Null));
                let lists = editor.resolve(&old);
                let lists = keyed(editor, lists.as_dict());
                let lists: Vec<Replaced> = lists
                    .filter(|(key, _)| LISTS.contains(&&key[..]) || STATES.contains(&&key[..]))
                    .map(|(_, list)| (list, &[][..]))
                    .collect();
                replaced.push((old, &[]));
                replaced.extend(lists);
            }
        }
        if dropped > 0 {
            let names = NameKind::LayerConfiguration;
            let count = dropped;
            let kind = MergeWarningKind::EntriesDropped { names, count };
            merged.warnings.push(MergeWarning { document, kind });
        }
    }
    (is_new && (configs.len() > was || was > 0)).then_some(configs)
}
