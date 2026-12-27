//! The outline (12.3.3): the items of every document, linked into one, each
//! still leading where it led.
//!
//! An item is copied with all that it says of itself, and what it says of the
//! items around it is written anew: the joined outline is what a reader meets of
//! each document's, from its first item on, so a link of a damaged one that leads
//! back, or nowhere, is not in it.

use std::collections::HashSet;

use tinker_pdf_cos::{
    decode_text_string, encode_text_string, limits, CosDocument, Dict, DocumentEditor, Name,
    ObjRef, Object, Resolve,
};

use super::alike::Alike;
use super::copying::Copying;
use super::names::Entries;
use super::report::Report;
use super::rest::Rest;
use super::trees::NameTrees;

/// What becomes of the outlines of documents that are put into one.
///
/// ```
/// # use tinker_pdf::bookmarks::{self, OutlineFormat};
/// # use tinker_pdf::{Document, DocumentBuilder, Merge, MergeOptions, OutlineMode};
/// # let document = |outline: &str| -> Result<Document, Box<dyn std::error::Error>> {
/// #     let mut builder = DocumentBuilder::new();
/// #     builder.add_page(200.0, 100.0, |_| {});
/// #     builder.set_outline(bookmarks::import(outline, OutlineFormat::Text)?);
/// #     Ok(Document::open(builder.finish())?)
/// # };
/// # let (one, two) = (document("Rivers\tpage 1")?, document("Lakes\tpage 1")?);
/// let titles = |outline: OutlineMode| -> Result<Vec<String>, Box<dyn std::error::Error>> {
///     let mut editor = one.editor();
///     let options = MergeOptions { outline, ..MergeOptions::default() };
///     let mut merge = Merge::new(&mut editor, options);
///     merge.append(&two, "Two")?;
///     merge.finish();
///     let book = Document::open(editor.save(&Default::default()))?;
///     Ok(book.outline().into_iter().map(|item| item.title).collect())
/// };
/// assert_eq!(titles(OutlineMode::Joined)?, ["Rivers", "Lakes"]);
/// let apart = OutlineMode::PerDocument { first: "One".to_string() };
/// assert_eq!(titles(apart)?, ["One", "Two"]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum OutlineMode {
    /// They are one outline. The items of a document put in go among the others
    /// in the order of the pages: before the first that leads to a page after
    /// its own.
    #[default]
    Joined,
    /// Each document has an item of its own, closed, that leads to its first page
    /// and holds its outline. The item is called what the document was put in as,
    /// or, where that is nothing, the title the document gives itself.
    PerDocument {
        /// What the item of the document they are put into is called.
        first: String,
    },
}

/// The entries of an outline dictionary that are not carried as they stand.
const LINKED: [&[u8]; 4] = [b"Type", b"First", b"Last", b"Count"];

/// The names read here, in one document's table.
struct Keys {
    a: Name,
    d: Name,
    dest: Name,
    first: Name,
    go_to: Name,
    last: Name,
    next: Name,
    outlines: Name,
    prev: Name,
    s: Name,
    title: Name,
}

impl Keys {
    fn of<R: Resolve + ?Sized>(view: &R) -> Keys {
        let name = |bytes: &[u8]| view.intern(bytes);
        Keys {
            a: name(b"A"),
            d: name(b"D"),
            dest: name(b"Dest"),
            first: name(b"First"),
            go_to: name(b"GoTo"),
            last: name(b"Last"),
            next: name(b"Next"),
            outlines: name(b"Outlines"),
            prev: name(b"Prev"),
            s: name(b"S"),
            title: name(b"Title"),
        }
    }
}

/// The outline dictionary of `view`, with the references that lead to it.
fn root_of<R: Resolve + ?Sized>(view: &R) -> (Vec<ObjRef>, Dict) {
    let catalog = view.catalog().unwrap_or_default();
    let mut at = Vec::new();
    let mut held = catalog.get(view.intern(b"Outlines")).cloned();
    while let Some(Object::Ref(r)) = held {
        if at.len() >= limits::MAX_RESOLVE_DEPTH as usize {
            return (at, Dict::new());
        }
        at.push(r);
        held = view.get(r).ok().map(|object| (*object).clone());
    }
    let root = held.as_ref().and_then(Object::as_dict).cloned();
    (at, root.unwrap_or_default())
}

/// Whether `dict` says that it is something other than a part of an outline,
/// none of which says what it is (Table 153) but the root (Table 152).
fn is_other<R: Resolve + ?Sized>(view: &R, dict: &Dict) -> bool {
    let kind = view.resolve_key(dict, Name::TYPE).as_name();
    let kind = kind.and_then(|kind| view.name_bytes(kind));
    kind.is_some_and(|kind| !kind.starts_with(b"Outline"))
}

/// Whether the outline dictionary `root`, which stands `at`, is something else as
/// well, as a damaged file has it: one of `pages`, the catalog, or what it says.
fn is_shared<R: Resolve + ?Sized>(
    view: &R,
    (at, root): (&[ObjRef], &Dict),
    pages: &HashSet<u32>,
) -> bool {
    let catalog = view.trailer().get_ref(Name::ROOT);
    let is = |at: &ObjRef| pages.contains(&at.num) || Some(*at) == catalog;
    at.iter().any(is) || is_other(view, root)
}

/// The title a document gives itself (14.3.3).
fn title_of<R: Resolve + ?Sized>(view: &R) -> String {
    let info = view.resolve_key(&view.trailer(), Name::INFO);
    let title = info
        .as_dict()
        .map(|info| view.resolve_key(info, view.intern(b"Title")));
    let title = title.as_deref().and_then(Object::as_string);
    title.map_or(String::new(), |title| decode_text_string(&title.bytes))
}

/// An item as a reader meets it.
struct Met {
    at: ObjRef,
    /// How many items it is in.
    depth: usize,
    /// Whether those in it are shown.
    is_open: bool,
}

/// The items there are from `first` on, in the order a reader has them: those in
/// an item after it, and before its next. An item is met once, and a list ends
/// where it comes to one that was.
fn read<R: Resolve + ?Sized>(view: &R, first: Option<ObjRef>) -> Vec<Met> {
    let keys = Keys::of(view);
    let mut seen = HashSet::new();
    let mut met = Vec::new();
    // What is next in each list that has not ended, the outermost first.
    let mut lists = vec![first];
    while let Some(next) = lists.last_mut() {
        let at = next.take().filter(|at| seen.insert(at.num));
        let object = at.and_then(|at| Some((at, view.get(at).ok()?)));
        let item = object
            .as_ref()
            .and_then(|(at, object)| Some((*at, object.as_dict()?)));
        let Some((at, item)) = item else {
            lists.pop();
            continue;
        };
        *next = item.get_ref(keys.next);
        met.push(Met {
            at,
            depth: lists.len() - 1,
            is_open: view
                .resolve_key(item, Name::COUNT)
                .as_int()
                .is_some_and(|count| count > 0),
        });
        if let Some(first) = item.get_ref(keys.first) {
            lists.push(Some(first));
        }
    }
    met
}

/// Has `key` of `dict` be `value`, or not be there; whether it was not so.
fn say(dict: &mut Dict, key: Name, value: Option<Object>) -> bool {
    if dict.get(key) == value.as_ref() {
        return false;
    }
    match value {
        Some(value) => {
            dict.insert(key, value);
        }
        None => {
            let others = dict.iter().filter(|(other, _)| *other != key);
            *dict = others.cloned().collect();
        }
    }
    true
}

/// Has `change` change the item `at`, which is written again where it does.
fn change(editor: &mut DocumentEditor, at: ObjRef, change: impl FnOnce(&mut Dict) -> bool) {
    if let Some(Object::Dict(mut item)) = editor.get(at) {
        if change(&mut item) {
            editor.put_stated(at, Object::Dict(item));
        }
    }
}

/// An item of a list whose links are being written.
struct Item {
    at: ObjRef,
    /// How many items in it are shown: none where it is closed.
    shown: i64,
    /// The page it leads to, or the first item in it that leads to one.
    page: Option<u32>,
}

/// How many items of `items`, and in them, are shown where they are.
fn shown(items: &[Item]) -> i64 {
    items.iter().map(|item| item.shown + 1).sum()
}

/// Has `dict`, an item or the root, hold `items`; whether it did not.
fn hold(dict: &mut Dict, keys: &Keys, items: &[Item], is_open: bool) -> bool {
    let at = |item: Option<&Item>| item.map(|item| Object::Ref(item.at));
    let count = match is_open {
        true => shown(items),
        false => -shown(items),
    };
    // One that holds none may say so.
    let is_said = count == 0 && dict.get_int(Name::COUNT) == Some(0);
    let count = (count != 0).then_some(Object::Int(count));
    let ends = say(dict, keys.first, at(items.first())) | say(dict, keys.last, at(items.last()));
    ends | (!is_said && say(dict, Name::COUNT, count))
}

/// Has each of `items` say that `holder` holds it, and which are next to it.
fn chain(editor: &mut DocumentEditor, keys: &Keys, holder: ObjRef, items: &[Item]) {
    let mut before = None;
    for (nth, item) in items.iter().enumerate() {
        let after = items.get(nth + 1).map(|after| Object::Ref(after.at));
        change(editor, item.at, |item| {
            say(item, Name::PARENT, Some(Object::Ref(holder)))
                | say(item, keys.prev, before.take())
                | say(item, keys.next, after)
        });
        before = Some(Object::Ref(item.at));
    }
}

/// Where the items of one document lead.
struct Leads<'l> {
    names: &'l NameTrees,
    /// The pages it says by their numbers.
    pages: &'l [ObjRef],
    /// The pages there are.
    here: &'l HashSet<u32>,
}

/// What `read` has of what `value` is, which is not copied for it: many items may
/// say one.
fn see<T>(
    editor: &DocumentEditor,
    value: Option<&Object>,
    read: impl FnOnce(&Object) -> Option<T>,
) -> Option<T> {
    match value? {
        value @ Object::Ref(_) => read(&editor.resolve(value)),
        value => read(value),
    }
}

impl Leads<'_> {
    /// The page that `item` leads to, by a destination or by an action that goes
    /// to one (12.3.3).
    fn page(&self, editor: &DocumentEditor, keys: &Keys, item: &Dict) -> Option<u32> {
        if let Some(said) = item.get(keys.dest) {
            return self.said(editor, keys, said);
        }
        see(editor, item.get(keys.a), |action| {
            let action = action.as_dict()?;
            let does = see(editor, action.get(keys.s), Object::as_name)?;
            self.said(
                editor,
                keys,
                action.get(keys.d).filter(|_| does == keys.go_to)?,
            )
        })
    }

    /// The page that `said`, a destination or the name of one, is on.
    fn said(&self, editor: &DocumentEditor, keys: &Keys, said: &Object) -> Option<u32> {
        let named = |name: &[u8]| {
            see(editor, self.names.destination(name), |named| {
                match named.as_dict().and_then(|named| named.get(keys.d)) {
                    Some(within) => see(editor, Some(within), |within| self.first(within)),
                    None => self.first(named),
                }
            })
        };
        see(editor, Some(said), |said| match said {
            Object::String(name) => named(&name.bytes),
            Object::Name(name) => named(&editor.name_bytes(*name)?),
            said => self.first(said),
        })
    }

    /// The page that an explicit destination is on (12.3.2.2).
    fn first(&self, said: &Object) -> Option<u32> {
        match said.as_array()?.first()? {
            Object::Ref(page) => Some(page.num),
            number => {
                let number = usize::try_from(number.as_int()?).ok()?;
                self.pages.get(number).map(|page| page.num)
            }
        }
    }

    /// Links `met`, the items of a document as they are here, into lists, but the
    /// outermost, whose items it returns.
    fn link(&self, editor: &mut DocumentEditor, keys: &Keys, met: &[Met]) -> Vec<Item> {
        // The lists some of which is still to come, the outermost first, each from
        // its end: what is in an item is there before the item is.
        let mut lists: Vec<Vec<Item>> = vec![Vec::new()];
        for item in met.iter().rev() {
            let mut within = Vec::new();
            while lists.len() > item.depth + 1 {
                within = lists.pop().unwrap_or_default();
            }
            lists.resize_with(item.depth + 1, Vec::new);
            within.reverse();

            let at = self.as_item(editor, keys, item.at);
            chain(editor, keys, at, &within);
            let mut page = None;
            if let Some(Object::Dict(dict)) = editor.get(at) {
                page = self.page(editor, keys, &dict);
            }
            change(editor, at, |dict| hold(dict, keys, &within, item.is_open));
            if let Some(list) = lists.last_mut() {
                list.push(Item {
                    at,
                    shown: if item.is_open { shown(&within) } else { 0 },
                    page: page.or_else(|| within.iter().find_map(|item| item.page)),
                });
            }
        }
        lists.truncate(1);
        let mut items = lists.pop().unwrap_or_default();
        items.reverse();
        items
    }

    /// `at` as an item: itself, or, where it is something else as well, a page
    /// that the outline of a damaged file comes to, a new one that says what an
    /// item can (Table 153).
    fn as_item(&self, editor: &mut DocumentEditor, keys: &Keys, at: ObjRef) -> ObjRef {
        let says = match editor.get(at) {
            Some(Object::Dict(item)) => {
                if !self.here.contains(&at.num) && !is_other(editor, &item) {
                    return at;
                }
                item
            }
            Some(Object::Stream(stream)) => stream.dict,
            _ => return at,
        };
        let own = [b"SE".as_slice(), b"C", b"F"].map(|key| editor.intern(key));
        let own = own.into_iter().chain([keys.title, keys.dest, keys.a]);
        let item = own.filter_map(|key| Some((key, says.get(key)?.clone())));
        let mut item: Dict = item.collect();
        if !item.contains_key(keys.title) {
            let untitled = encode_text_string("", editor.text_version());
            item.insert(keys.title, Object::String(untitled));
        }
        let at = editor.allocate();
        editor.put_stated(at, Object::Dict(item));
        at
    }
}

/// The outline of one source.
pub(super) struct Source {
    /// Where it stands there.
    at: Vec<ObjRef>,
    root: Dict,
    items: Vec<Met>,
    /// The title the document gives itself.
    title: String,
    has_pages: bool,
}

impl Source {
    /// That of `doc`, whose pages are `pages`.
    pub(super) fn of(doc: &CosDocument, pages: &[ObjRef]) -> Source {
        let (mut at, root) = root_of(doc);
        let items = read(doc, root.get_ref(doc.intern(b"First")));
        let pages: HashSet<u32> = pages.iter().map(|page| page.num).collect();
        let is_shared = is_shared(doc, (&at, &root), &pages);
        // Whatever names a page names the page.
        at.retain(|at| !pages.contains(&at.num));
        Source {
            at,
            root: if is_shared { Dict::new() } else { root },
            items,
            title: title_of(doc),
            has_pages: !pages.is_empty(),
        }
    }

    /// Whether the joined outline has something for it.
    pub(super) fn is_there(&self, mode: &OutlineMode) -> bool {
        !self.items.is_empty() || (*mode != OutlineMode::Joined && self.has_pages)
    }
}

/// What a source adds to the joined outline.
#[derive(Default)]
pub(super) struct Brought {
    at: Vec<ObjRef>,
    items: Vec<Met>,
    /// What else its root has.
    rest: Entries,
    title: String,
}

/// The outline of the joined document, once a source has something for it.
#[derive(Default)]
pub(super) struct Outline {
    tree: Option<Tree>,
}

/// What is known of it.
struct Tree {
    /// The outline dictionary.
    root: ObjRef,
    /// What that holds, in order.
    items: Vec<Item>,
    /// What else it has.
    rest: Rest,
}

/// An item for a document called `name`, whose first page is `first`, that holds
/// `items`, closed.
fn document(
    editor: &mut DocumentEditor,
    keys: &Keys,
    (name, first): (&str, Option<ObjRef>),
    items: &[Item],
) -> Item {
    let at = editor.allocate();
    let title = encode_text_string(name, editor.text_version());
    let mut item = Dict::from_iter([(keys.title, Object::String(title))]);
    if let Some(first) = first {
        let fit = Object::Name(editor.intern(b"Fit"));
        item.insert(keys.dest, Object::Array(vec![Object::Ref(first), fit]));
    }
    hold(&mut item, keys, items, false);
    editor.put_stated(at, Object::Dict(item));
    chain(editor, keys, at, items);
    Item {
        at,
        shown: 0,
        page: first.map(|first| first.num),
    }
}

impl Outline {
    /// Reads the document's own outline, once, for others to be joined to: one is
    /// made where it has none. `pages` are its own, and `here` all there are.
    pub(super) fn begin(
        &mut self,
        editor: &mut DocumentEditor,
        (names, pages, here): (&NameTrees, &[ObjRef], &HashSet<u32>),
        mode: &OutlineMode,
    ) {
        if self.tree.is_some() {
            return;
        }
        let keys = Keys::of(editor);
        let (at, root) = root_of(editor);
        let met = read(editor, root.get_ref(keys.first));
        let leads = Leads { names, pages, here };
        let mut items = leads.link(editor, &keys, &met);
        if let OutlineMode::PerDocument { first } = mode {
            let title = match first.is_empty() {
                true => title_of(editor),
                false => first.clone(),
            };
            let first = pages.first().copied();
            if first.is_some() || !items.is_empty() {
                items = vec![document(editor, &keys, (&title, first), &items)];
            }
        }

        // One that is something else as well stays that and nothing more.
        let is_shared = is_shared(editor, (&at, &root), here);
        let at = at.last().filter(|_| !is_shared).copied();
        let root = if is_shared { Dict::new() } else { root };
        let rest = Rest::of(editor, &root, &LINKED);
        let root = at.unwrap_or_else(|| {
            let at = editor.allocate();
            let mut root = root;
            root.insert(Name::TYPE, Object::Name(keys.outlines));
            editor.put_stated(at, Object::Dict(root));
            at
        });
        self.tree = Some(Tree { root, items, rest });
    }

    /// Settles what of `source`'s outline is not here yet, which was put in as
    /// `label`.
    pub(super) fn settle(
        &self,
        source: Source,
        label: &str,
        alike: &Alike<'_>,
        report: &mut Report<'_>,
    ) -> Brought {
        let Some(tree) = &self.tree else {
            return Brought::default();
        };
        let mut rest = Entries::new();
        if !source.items.is_empty() {
            let root = (alike.source, &source.root);
            rest = tree
                .rest
                .settle(root, (&LINKED, "Outlines/"), alike, report);
        }
        Brought {
            at: source.at,
            items: source.items,
            rest,
            title: match label.is_empty() {
                true => source.title,
                false => label.to_string(),
            },
        }
    }

    /// Has what of a source names its outline name the joined one.
    pub(super) fn prepare(&self, copying: &mut Copying<'_>, brought: &Brought) {
        if let Some(tree) = self.tree.as_ref().filter(|_| !brought.items.is_empty()) {
            for at in &brought.at {
                copying.is_here(*at, tree.root);
            }
        }
    }

    /// Adds what `brought` has, each item copied, `copies` being the source's
    /// pages, which are at `index` on.
    pub(super) fn add(
        &mut self,
        copying: &mut Copying<'_>,
        mut brought: Brought,
        (names, copies, here): (&NameTrees, &[ObjRef], &HashSet<u32>),
        (mode, index): (&OutlineMode, u32),
    ) {
        let Some(tree) = &mut self.tree else {
            return;
        };
        for item in &mut brought.items {
            let copy = copying.value(&Object::Ref(item.at));
            item.at = copy.as_objref().unwrap_or(item.at);
        }
        tree.rest.add(copying, brought.rest);
        let editor = &mut *copying.editor;
        let keys = Keys::of(editor);
        // A copy that says a page by its number says the page.
        let pages = &[];
        let mut items = Leads { names, pages, here }.link(editor, &keys, &brought.items);
        if *mode != OutlineMode::Joined {
            let called = (&brought.title[..], copies.first().copied());
            if called.1.is_some() || !items.is_empty() {
                items = vec![document(editor, &keys, called, &items)];
            }
        }
        if !items.is_empty() {
            let at = tree.place(editor, index as usize, copies.len());
            tree.items.splice(at..at, items);
        }
    }

    /// Writes how it hangs together, where a source added to it.
    pub(super) fn write(self, editor: &mut DocumentEditor, catalog: &mut Dict) {
        let Some(tree) = self.tree else {
            return;
        };
        let keys = Keys::of(editor);
        chain(editor, &keys, tree.root, &tree.items);
        let Some(Object::Dict(mut root)) = editor.get(tree.root) else {
            return;
        };
        hold(&mut root, &keys, &tree.items, true);
        for (key, value) in tree.rest.brought() {
            root.insert(editor.intern(&key), value);
        }
        editor.put_stated(tree.root, Object::Dict(root));
        if root_of(editor).0.last() != Some(&tree.root) {
            catalog.insert(keys.outlines, Object::Ref(tree.root));
        }
    }
}

impl Tree {
    /// Where the items of a document go whose `count` pages were put in at
    /// `index`: before the first that leads to a page after them.
    fn place(&self, editor: &DocumentEditor, index: usize, count: usize) -> usize {
        let end = self.items.len();
        if index + count >= editor.page_count() as usize {
            return end;
        }
        let pages = editor.page_refs();
        let mut after: HashSet<u32> = pages
            .iter()
            .skip(index + count)
            .map(|page| page.num)
            .collect();
        for page in pages.iter().take(index) {
            after.remove(&page.num);
        }
        let leads = |item: &Item| item.page.is_some_and(|page| after.contains(&page));
        self.items.iter().position(leads).unwrap_or(end)
    }
}
