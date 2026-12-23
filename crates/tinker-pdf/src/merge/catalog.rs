//! What else a catalog can have (7.7.2), each joined as its kind is: a list has
//! one document's after the other's, the later version is that of both, what is
//! done at an event is done for one document after the other, and what only one
//! document can say for all is what the document says.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};

use tinker_pdf_cos::outline::text_version;
use tinker_pdf_cos::{
    decode_text_string, extensions, limits, CosDocument, DeveloperExtension, Dict, DocumentEditor,
    Name, ObjRef, Object, PdfString, Resolve,
};

use super::alike::Alike;
use super::copying::Copying;
use super::names::NameKind;
use super::report::{MergeWarning, MergeWarningKind, Merged, Report};
use super::rewrite::Called;
use super::room::Room;
use super::structure::listed;
use super::trees::{change_in, keyed, Replaced};

/// How many requirements of one document are held against those of another, to
/// tell which it has as well.
const MAX_COMPARED: usize = 256;

/// How many extensions the sources can add: each is looked for among all there
/// are.
const MAX_EXTENSIONS: usize = 1024;

const THREADS: &[u8] = b"Threads";
const FILES: &[u8] = b"AF";
const REQUIREMENTS: &[u8] = b"Requirements";
const EVENTS: &[u8] = b"AA";

/// The entries of a catalog that are joined, here or in a module of their own,
/// and those that say how one document is shown and what it is, which are the
/// document's and nothing to tell of. Every other is the document's too, and one
/// of a source's that is not the same is told of.
const JOINED: [&[u8]; 23] = [
    EVENTS,
    FILES,
    b"AcroForm",
    b"Dests",
    b"Extensions",
    b"Lang",
    b"MarkInfo",
    b"Metadata",
    b"Names",
    b"NeedsRendering",
    b"OCProperties",
    b"OpenAction",
    b"Outlines",
    b"OutputIntents",
    b"PageLabels",
    b"PageLayout",
    b"PageMode",
    b"Pages",
    REQUIREMENTS,
    b"StructTreeRoot",
    THREADS,
    b"Type",
    b"Version",
];

/// What an outline that is the catalog itself has there, and is joined as the
/// outline is.
const OUTLINE: [&[u8]; 3] = [b"Count", b"First", b"Last"];

/// How one document's actions say an article thread (12.6.4.6): a source's by
/// reference, since by its number or its title it would be another document's
/// here, and the document's own as they did.
#[derive(Debug)]
pub(super) struct Threads {
    /// What says each, in the order they have there: a reference, or its number
    /// here where it is no object of its own. `None` for one that is said as it
    /// was.
    said: Vec<Option<Object>>,
    /// The first of each title.
    titles: HashMap<String, usize>,
}

impl Threads {
    /// Those `view` has: a source's, which come after `before` others, or the
    /// document's own.
    fn of<R: Resolve + ?Sized>(
        view: &R,
        threads: &[Object],
        before: Option<usize>,
        room: &Room,
    ) -> Threads {
        let mut said = Vec::with_capacity(threads.len());
        let mut titles = HashMap::new();
        for (at, thread) in threads.iter().enumerate() {
            said.push(before.map(|before| {
                let number = i64::try_from(before + at).unwrap_or(i64::MAX);
                let by_reference = thread.as_objref().map(Object::Ref);
                by_reference.unwrap_or(Object::Int(number))
            }));
            let thread = view.resolve(thread);
            let info = thread.as_dict();
            let info = info.and_then(|thread| thread.get(view.intern(b"I")));
            let info = room.read(view, info);
            let title = info.as_dict();
            let title = title.and_then(|info| info.get(view.intern(b"Title")));
            if let Some(title) = room.read(view, title).as_string() {
                let title = decode_text_string(&title.bytes);
                titles.entry(title).or_insert(at);
            }
        }
        Threads { said, titles }
    }

    /// What says here the thread that `value`, a number or a title, says there;
    /// null where that is none's, and `None` where `value` says it still.
    pub(super) fn called(&self, value: &Object) -> Option<Object> {
        let at = match value {
            Object::Int(number) => usize::try_from(*number).ok(),
            Object::String(title) => {
                let title = decode_text_string(&title.bytes);
                self.titles.get(&title).copied()
            }
            _ => return None,
        };
        match at.and_then(|at| self.said.get(at)) {
            Some(said) => said.clone(),
            None => Some(Object::Null),
        }
    }
}

/// `requirement`, one of `source`'s, as it is here: what handles it is a script
/// by its name (12.10.2), and `called` has those that are called something else.
fn handled<'v>(
    source: &CosDocument,
    requirement: &'v Object,
    called: &HashMap<String, Vec<u8>>,
    room: &Room,
) -> Cow<'v, Object> {
    let as_it_is = Cow::Borrowed(requirement);
    if called.is_empty() {
        return as_it_is;
    }
    let read = room.read(source, Some(requirement));
    let Some(dict) = read.as_dict() else {
        return as_it_is;
    };
    let [handlers, kind, script] = [&b"RH"[..], b"S", b"Script"].map(|key| source.intern(key));
    let listed = room.read(source, dict.get(handlers));
    let one = std::slice::from_ref(&*listed);
    let listed = listed.as_array().unwrap_or(one);
    let mut is_renamed = false;
    let new = listed.iter().map(|handler| {
        let read = room.read(source, Some(handler));
        let dict = read.as_dict();
        let runs = |dict: &&Dict| {
            let kind = source.resolve_key(dict, kind).as_name();
            kind == Some(source.intern(b"JS"))
        };
        let dict = dict.filter(runs);
        let name = dict.and_then(|dict| dict.get(script));
        let name = room.read(source, name);
        let name = name.as_string();
        let new = name.and_then(|name| called.get(&decode_text_string(&name.bytes)));
        let Some((dict, new)) = dict.zip(new) else {
            return handler.clone();
        };
        is_renamed = true;
        let mut dict = dict.clone();
        dict.insert(script, Object::String(PdfString::literal(new.clone())));
        Object::Dict(dict)
    });
    let new = Object::Array(new.collect());
    if !is_renamed {
        return as_it_is;
    }
    let mut dict = dict.clone();
    dict.insert(handlers, new);
    Cow::Owned(Object::Dict(dict))
}

/// A list of the joined document's.
#[derive(Default)]
struct List {
    /// How many the document has.
    own: usize,
    /// What came after them.
    new: Vec<Object>,
}

impl List {
    fn len(&self) -> usize {
        self.own + self.new.len()
    }

    /// Adds as many of `values` as a list has room for, each copied.
    fn add(
        &mut self,
        key: &[u8],
        values: &[Object],
        copying: &mut Copying<'_>,
        report: &mut Report<'_>,
    ) {
        let room = limits::MAX_ARRAY_LEN.saturating_sub(self.len());
        let new = values.iter().take(room);
        self.new.extend(new.map(|value| copying.value(value)));
        let past = values.len().saturating_sub(room);
        if past > 0 {
            let names = NameKind::Other(String::from_utf8_lossy(key).into_owned());
            report.warn(MergeWarningKind::EntriesDropped { names, count: past });
        }
    }

    /// The document's and then these; `None` where there are none of these.
    fn joined(self, editor: &DocumentEditor, catalog: &Dict, key: &[u8]) -> Option<Object> {
        if self.new.is_empty() {
            return None;
        }
        let mut all = listed(editor, catalog, key);
        all.extend(self.new);
        Some(Object::Array(all))
    }
}

/// What is done at one event of the document's life (Table 200).
struct Done {
    /// The document's action, or that of the first source that has one.
    first: Object,
    is_new: bool,
    /// What others do then.
    then: Vec<Object>,
}

/// What a source adds, nothing copied.
#[derive(Default)]
pub(super) struct Brought {
    threads: Vec<Object>,
    files: Vec<Object>,
    requirements: Vec<Object>,
    /// The actions, each with its event.
    done: Vec<(Vec<u8>, Object)>,
    /// Those that are here already.
    here: Vec<Object>,
}

/// An extension, by what tells it from every other (7.12.4).
type Extension = (String, Option<(u8, u8)>, Option<i64>);

fn extension(declared: &DeveloperExtension) -> Extension {
    let prefix = declared.prefix.clone();
    (prefix, declared.base_version, declared.level)
}

/// The joined document's catalog, but for what has a module of its own.
pub(super) struct Catalog {
    /// The version it is of by now, and that the document said.
    version: (u8, u8),
    stated: (u8, u8),
    /// The extensions that are declared by now, and those that sources declare
    /// and the document does not, each with whose it is.
    declared: HashSet<Extension>,
    extensions: Vec<(usize, DeveloperExtension)>,
    threads: List,
    files: List,
    requirements: List,
    done: BTreeMap<Vec<u8>, Done>,
}

/// Whether the action `value` does something on its own and says nothing of its
/// document's by a name: runs a script, does what the name it says is for
/// (12.6.4.11), or goes to another file.
fn says_nothing<V: Resolve + ?Sized>(view: &V, value: &Object) -> bool {
    let action = view.resolve(value);
    let Some(action) = action.as_dict() else {
        return false;
    };
    const KINDS: [&[u8]; 5] = [b"GoToR", b"JavaScript", b"Launch", b"Named", b"URI"];
    let kind = view.resolve_key(action, view.intern(b"S")).as_name();
    let is_one = kind.is_some_and(|kind| KINDS.iter().any(|name| kind == view.intern(name)));
    is_one && !action.contains_key(view.intern(b"Next"))
}

impl Catalog {
    pub(super) fn of(editor: &DocumentEditor) -> Catalog {
        let catalog = editor.catalog().unwrap_or_default();
        let list = |key: &[u8]| List {
            own: listed(editor, &catalog, key).len(),
            new: Vec::new(),
        };
        let done = editor.resolve_key(&catalog, editor.intern(EVENTS));
        let done = keyed(editor, done.as_dict());
        let done = done.filter(|(_, action)| editor.resolve(action).as_dict().is_some());
        let own = |action: Object| Done {
            first: action,
            is_new: false,
            then: Vec::new(),
        };
        let version = editor.text_version();
        Catalog {
            version,
            stated: version,
            declared: extensions(editor).iter().map(extension).collect(),
            extensions: Vec::new(),
            threads: list(THREADS),
            files: list(FILES),
            requirements: list(REQUIREMENTS),
            done: done.map(|(event, action)| (event, own(action))).collect(),
        }
    }

    /// How the document's own actions say its article threads: as they do, and
    /// what says none goes on saying none.
    pub(super) fn own_threads(&self, editor: &DocumentEditor, room: &Room) -> Threads {
        let catalog = editor.catalog().unwrap_or_default();
        Threads::of(editor, &listed(editor, &catalog, THREADS), None, room)
    }

    /// Whether a page can have output intents of its own.
    pub(super) fn has_intents_on_pages(&self) -> bool {
        self.version >= (2, 0)
    }

    /// Settles which version the joined document is of, and which extensions it
    /// declares, with `source` in it.
    pub(super) fn declare(&mut self, source: &CosDocument, report: &mut Report<'_>) {
        let theirs = text_version(source);
        if theirs >= (2, 0) {
            self.version = self.version.max(theirs);
        }
        let mut past = 0;
        for declared in extensions(source) {
            if !self.declared.insert(extension(&declared)) {
                continue;
            }
            if self.extensions.len() >= MAX_EXTENSIONS {
                past += 1;
                continue;
            }
            // None extends a version that is later than its document's (7.12.3).
            self.version = self.version.max(declared.base_version.unwrap_or_default());
            self.extensions.push((report.document, declared));
        }
        if past > 0 {
            let names = NameKind::Other("Extensions".to_string());
            report.warn(MergeWarningKind::EntriesDropped { names, count: past });
        }
    }

    /// Settles what of `source`'s catalog is not here yet, and how its actions
    /// say its threads. `called` has what its scripts are called.
    pub(super) fn settle(
        &self,
        source: &CosDocument,
        called: &Called,
        (alike, room): (&Alike<'_>, &Room),
        report: &mut Report<'_>,
    ) -> (Threads, Brought) {
        let editor = alike.editor;
        let theirs = source.catalog().unwrap_or_default();
        let ours = editor.catalog().unwrap_or_default();
        let mut brought = Brought {
            threads: listed(source, &theirs, THREADS),
            files: listed(source, &theirs, FILES),
            ..Brought::default()
        };
        let before = Some(self.threads.len());
        let threads = Threads::of(source, &brought.threads, before, room);

        let known = listed(editor, &ours, REQUIREMENTS);
        let known = known.iter().chain(&self.requirements.new);
        let known: Vec<&Object> = known.take(MAX_COMPARED).collect();
        let requirements = listed(source, &theirs, REQUIREMENTS);
        for (at, requirement) in requirements.into_iter().enumerate() {
            let is_here = at < MAX_COMPARED && {
                let here = handled(source, &requirement, &called.handlers, room);
                known.iter().any(|known| alike.are(known, &here))
            };
            if !is_here {
                brought.requirements.push(requirement);
            }
        }

        let done = source.resolve_key(&theirs, source.intern(EVENTS));
        for (event, action) in keyed(source, done.as_dict()) {
            if source.resolve(&action).as_dict().is_none() {
                continue;
            }
            let ours = self.done.get(&event);
            let ours = ours.map(|done| [Some(&done.first), done.then.last()]);
            let mut ours = ours.into_iter().flatten().flatten();
            // A script that is the same runs once.
            let is_here = says_nothing(source, &action) && ours.any(|o| alike.are(o, &action));
            match is_here {
                true => brought.here.push(action),
                false => brought.done.push((event, action)),
            }
        }

        let mut tell = |entry: &[u8]| {
            let entry = String::from_utf8_lossy(entry).into_owned();
            report.warn(MergeWarningKind::NotCarried { entry });
        };
        let root = Resolve::trailer(source).get_ref(Name::ROOT);
        let outline = theirs.get_ref(source.intern(b"Outlines"));
        let in_catalog = outline.is_some() && outline == root;
        for (key, value) in keyed(source, Some(&theirs)) {
            let is_joined = JOINED.contains(&&key[..]);
            let is_joined = is_joined || (in_catalog && OUTLINE.contains(&&key[..]));
            if is_joined || source.resolve(&value).is_null() {
                continue;
            }
            let ours = ours.get(editor.intern(&key));
            if !ours.is_some_and(|ours| alike.are(ours, &value)) {
                tell(&key);
            }
        }
        let key = b"OpenAction";
        if let Some(action) = theirs.get(source.intern(key)) {
            let ours = ours.get(editor.intern(key));
            let is_here =
                says_nothing(source, action) && ours.is_some_and(|ours| alike.are(ours, action));
            if !is_here && !is_place(source, action) {
                tell(key);
            }
        }
        (threads, brought)
    }

    /// Adds what `brought` has, each value copied.
    pub(super) fn add(
        &mut self,
        copying: &mut Copying<'_>,
        brought: Brought,
        report: &mut Report<'_>,
    ) {
        (self.threads).add(THREADS, &brought.threads, copying, report);
        (self.files).add(FILES, &brought.files, copying, report);
        (self.requirements).add(REQUIREMENTS, &brought.requirements, copying, report);
        for (event, action) in brought.done {
            let action = copying.value(&action);
            match self.done.get_mut(&event) {
                Some(done) => done.then.push(action),
                None => {
                    let done = Done {
                        first: action,
                        is_new: true,
                        then: Vec::new(),
                    };
                    self.done.insert(event, done);
                }
            }
        }
        for action in brought.here {
            copying.read_script(&action);
        }
    }

    /// Has the document be of the version it is of by now, and declare what the
    /// sources did.
    pub(super) fn write_version(&self, editor: &mut DocumentEditor, merged: &mut Merged) {
        if self.version != self.stated {
            let (major, minor) = self.version;
            let version = editor.intern(format!("{major}.{minor}").as_bytes());
            let key = editor.intern(b"Version");
            editor.update_catalog(|catalog| {
                catalog.insert(key, Object::Name(version));
            });
        }
        for (document, declared) in &self.extensions {
            if !editor.declare_extension(declared) {
                let entry = format!("Extensions/{}", declared.prefix);
                merged.warnings.push(MergeWarning {
                    document: *document,
                    kind: MergeWarningKind::NotCarried { entry },
                });
            }
        }
    }

    /// Writes what is not as the document has it, and says what of the document's
    /// it is in place of. The pages the document had are `own_pages`.
    pub(super) fn write(
        self,
        editor: &mut DocumentEditor,
        catalog: &mut Dict,
        own_pages: &[ObjRef],
        replaced: &mut Vec<Replaced>,
    ) {
        let mut put = |catalog: &mut Dict, key: Name, value: Object| {
            replaced.extend(catalog.get(key).map(|old| (old.clone(), &[][..])));
            catalog.insert(key, value);
        };
        if let Some(threads) = self.threads.joined(editor, catalog, THREADS) {
            // The one of these lists that is to be an object of its own.
            let at = editor.allocate();
            editor.put_stated(at, threads);
            put(catalog, editor.intern(THREADS), Object::Ref(at));
        }
        for (key, list) in [(FILES, self.files), (REQUIREMENTS, self.requirements)] {
            if let Some(list) = list.joined(editor, catalog, key) {
                put(catalog, editor.intern(key), list);
            }
        }

        let next = editor.intern(b"Next");
        let mut new = Vec::new();
        for (event, done) in self.done {
            let event = editor.intern(&event);
            if done.then.is_empty() {
                new.extend(done.is_new.then_some((event, done.first)));
                continue;
            }
            let first = editor.resolve(&done.first);
            let Some(mut first) = first.as_dict().cloned() else {
                continue;
            };
            let mut after = listed(editor, &first, b"Next");
            after.extend(done.then);
            first.insert(next, Object::Array(after));
            // The action may be something else's as well, which goes on doing it
            // alone.
            let at = editor.allocate();
            editor.put_stated(at, Object::Dict(first));
            new.push((event, Object::Ref(at)));
        }
        if !new.is_empty() {
            let events = editor.intern(EVENTS);
            change_in(editor, catalog, events, |events| {
                for (event, action) in new {
                    put(events, event, action);
                }
            });
        }

        let preferences = editor.intern(b"ViewerPreferences");
        let said = editor.resolve_key(catalog, preferences);
        let key = editor.intern(b"PrintPageRange");
        let ranges = said.as_dict().map(|said| editor.resolve_key(said, key));
        let ranges = ranges.as_deref().and_then(Object::as_array);
        if let Some(ranges) = ranges {
            let ranges = ranges.iter().map(|page| (*editor.resolve(page)).clone());
            let ranges: Vec<Object> = ranges.collect();
            let new = printed(&ranges, own_pages, &editor.page_refs());
            if new != ranges {
                change_in(editor, catalog, preferences, |preferences| {
                    put(preferences, key, Object::Array(new));
                });
            }
        }
    }
}

/// Whether to do `action` as a document opens is to go to a place in it, and no
/// more: a destination, or the action that goes to one.
fn is_place(source: &CosDocument, action: &Object) -> bool {
    let action = source.resolve(action);
    let Some(action) = action.as_dict() else {
        return true;
    };
    let kind = source.resolve_key(action, source.intern(b"S")).as_name();
    let goes = kind.is_none_or(|kind| kind == source.intern(b"GoTo"));
    goes && !action.contains_key(source.intern(b"Next"))
}

/// The pages that `ranges`, pairs of a first and a last page each by its number
/// from one (Table 147), have a document with the pages `own` print, by the
/// numbers they have in `pages`: a pair that others came into is as many as it is
/// in now, and one that names no page is none.
fn printed(ranges: &[Object], own: &[ObjRef], pages: &[ObjRef]) -> Vec<Object> {
    let mut at: HashMap<u32, usize> = HashMap::with_capacity(pages.len());
    for (index, page) in pages.iter().enumerate() {
        at.entry(page.num).or_insert(index);
    }
    let places: Vec<Option<usize>> = own.iter().map(|page| at.get(&page.num).copied()).collect();
    // Where a page does not follow the one before it any more.
    let mut breaks = Vec::new();
    for (index, pair) in places.windows(2).enumerate() {
        let follows = matches!(pair, [Some(one), Some(next)] if one.checked_add(1) == Some(*next));
        if !follows {
            breaks.push(index + 1);
        }
    }

    let number = |value: Option<&Object>| usize::try_from(value?.as_int()?).ok();
    let pairs = ranges.chunks_exact(2).filter_map(|pair| {
        let (first, last) = (number(pair.first())?, number(pair.get(1))?);
        let last = last.min(own.len());
        let start = first.checked_sub(1)?;
        (start < last).then_some((start, last))
    });
    let within = |first: usize, last: usize| {
        let from = breaks.partition_point(|at| *at <= first);
        let to = breaks.partition_point(|at| *at < last);
        breaks.get(from..to).unwrap_or_default()
    };
    let pairs: Vec<(usize, usize)> = pairs.collect();
    let parts = pairs.iter();
    let parts = parts.fold(0_usize, |sum, (first, last)| {
        sum.saturating_add(within(*first, *last).len() + 1)
    });
    let is_split = parts <= limits::MAX_ARRAY_LEN / 2;
    let mut new = Vec::new();
    for (first, last) in pairs {
        let within = if is_split { within(first, last) } else { &[] };
        let starts = std::iter::once(first).chain(within.iter().copied());
        let ends = within.iter().copied().chain(std::iter::once(last));
        for (start, end) in starts.zip(ends) {
            let place = |index: usize| places.get(index).copied().flatten();
            let part = place(start).zip(end.checked_sub(1).and_then(place));
            let Some((start, end)) = part else {
                continue;
            };
            let number = |index: usize| i64::try_from(index + 1).unwrap_or(i64::MAX);
            new.extend([Object::Int(number(start)), Object::Int(number(end))]);
        }
    }
    new
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The numbers of a print range follow the pages they were of, wherever
    /// others came.
    #[test]
    fn a_print_range_follows_its_pages() {
        let page = |num: u32| ObjRef::new(num, 0);
        let own: Vec<ObjRef> = (1..=5).map(page).collect();
        let now = |pages: &[u32], ranges: &[i64]| -> Vec<i64> {
            let pages: Vec<ObjRef> = pages.iter().copied().map(page).collect();
            let ranges: Vec<Object> = ranges.iter().copied().map(Object::Int).collect();
            let new = printed(&ranges, &own, &pages);
            new.iter().filter_map(Object::as_int).collect()
        };
        // 90 and on are other documents' pages.
        assert_eq!(now(&[1, 2, 3, 4, 5, 90], &[1, 2, 4, 4]), [1, 2, 4, 4]);
        assert_eq!(now(&[90, 1, 2, 3, 4, 5], &[1, 2, 4, 5]), [2, 3, 5, 6]);
        let parted = [1, 2, 90, 91, 3, 4, 92, 5];
        assert_eq!(now(&parted, &[1, 5]), [1, 2, 5, 6, 8, 8]);
        assert_eq!(now(&parted, &[2, 3, 3, 4, 1, 1]), [2, 2, 5, 5, 5, 6, 1, 1]);
        // What names no page names none of another's, and one past the last is to
        // the last.
        let wrong = [0, 2, 3, 1, 6, 7, -1, 1, 4, 9, 5];
        assert_eq!(now(&[1, 2, 3, 4, 5, 90, 91], &wrong), [4, 5]);
        // A page that is gone is not printed.
        assert_eq!(now(&[1, 2, 4, 5], &[1, 5]), [1, 2, 3, 4]);
        assert!(now(&[90], &[1, 5]).is_empty());
    }
}
