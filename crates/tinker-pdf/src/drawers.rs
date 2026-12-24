//! What draws each form of a document: every content stream its pages reach,
//! and the streams each of those draws, as an editor has them.
//!
//! A form is one stream however many things draw it (8.10), so writing one
//! changes every place it is drawn. Redaction ([`crate::redact`]) and page
//! objects ([`crate::page_objects`]) both write a form where nothing draws it
//! but what they are editing, and a copy of it otherwise, and
//! [`Drawers::elsewhere`] tells them which it is.
//!
//! **Drawn, not named.** A page's resources naming a form is not the page
//! drawing it: one `/Resources` dictionary shared by every page is an ordinary
//! way to write a file. So each stream is read for the operators that name
//! something it may draw, and each name is looked up in the resources the stream
//! is run with: its own, or, for one that brings none, those of whatever runs it
//! (8.10.1). Such a stream is another one for each scope that runs it.
//!
//! What a stream draws is read out of its tokens and not by running it, so a
//! form drawn inside a hidden layer, or deeper than the interpreter goes
//! ([`tinker_pdf_content::MAX_FORM_DEPTH`]), is drawn all the same: another
//! reader shows it.

use std::cell::OnceCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use tinker_pdf_content::interpret::skip_inline_image;
use tinker_pdf_content::{named_resource, Token, Tokenizer};
use tinker_pdf_cos::{limits, Dict, Name, ObjRef, Object, Resolve};

use crate::redact::appearances_on;
use crate::stats::Counter;
use crate::DocumentEditor;

/// How much one reading of a document may read again: a name looked up in one
/// more scope than the first, or an entry of a scope's resources once they were
/// let go.
///
/// What is read once is the document's size, as drawing all of it is. But a
/// stream that brings no resources is read in every scope that runs it, so a
/// file of a few megabytes whose pages each draw the same thousand forms, which
/// bring none, would ask for a thousand times what is in it (ruling 1). Past the
/// bound nothing more is read, and what draws a form is not known for certain
/// ([`Drawers::elsewhere`]).
const MAX_READ_AGAIN: usize = 1 << 24;

/// How many entries of the resources read are kept for the next stream run with
/// them; past this many they are let go before the next page.
const KEPT_ENTRIES: usize = 1 << 18;

/// How one stream draws another.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Way {
    /// As the form of a `Do` (8.10.1).
    Invoked,
    /// As the group of the soft mask a `gs` sets (11.6.5.2).
    Masks,
    /// As an appearance of an annotation of the page (12.5.5), in any of its
    /// states.
    Appearance,
    /// From the procedures of a Type 3 font a `Tf` or a `gs` selects (9.6.5),
    /// those of glyphs it does not show among them.
    Glyph,
    /// As the cell of a tiling pattern it paints with (8.7.3.1).
    Cell,
}

/// A stream as it is read: the same one is two where two scopes run it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Node {
    /// The content of a page.
    Page(ObjRef),
    Stream(ObjRef, Scope),
    /// An image (8.9), which draws the images it is masked by and nothing else.
    Image(ObjRef),
}

/// The resources a stream is run with, by where they are written.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Scope {
    /// In an object of their own.
    Shared(ObjRef),
    /// In this page, node of the page tree, stream or font.
    Within(ObjRef),
    /// In the font of this name in another scope, a font written there and not
    /// in an object of its own.
    Font(Box<Scope>, Vec<u8>),
}

/// The place of a [`Node`] among those met.
type Place = usize;

/// A node, and what is known of it.
struct Met {
    node: Node,
    is_read: bool,
    /// Whether it is in [`Drawers::streams`].
    is_listed: bool,
    /// What it draws, in order, as it was last read.
    draws: Vec<(Place, Way)>,
    /// What draws it. A node read again may draw it no longer, which its
    /// [`Met::draws`] tells.
    by: Vec<(Place, Way)>,
}

/// The names in a stream that may have it draw another, each once, by the
/// sub-dictionary of 7.8.3 it is looked up in.
type Names = BTreeSet<(&'static [u8], Vec<u8>)>;

/// What draws what in a document, as an editor had it when it was read.
pub(crate) struct Drawers {
    met: Vec<Met>,
    places: HashMap<Node, Place>,
    /// The nodes of each stream that something draws, by its object number.
    streams: HashMap<u32, Vec<Place>>,
    names: Kept,
    /// How much one reading may read again, and whether one wanted more.
    most: usize,
    cut: bool,
}

/// The names of what may be read in more scopes than one: a stream that brings
/// no resources, and the procedures of a font.
#[derive(Default)]
struct Kept {
    streams: HashMap<ObjRef, Arc<Names>>,
    fonts: HashMap<Scope, Arc<Names>>,
}

impl Drawers {
    /// Reads everything `editor`'s pages draw.
    pub(crate) fn read(editor: &DocumentEditor) -> Drawers {
        Drawers::read_at_most(editor, MAX_READ_AGAIN)
    }

    pub(crate) fn read_at_most(editor: &DocumentEditor, most: usize) -> Drawers {
        let mut drawers = Drawers {
            met: Vec::new(),
            places: HashMap::new(),
            streams: HashMap::new(),
            names: Kept::default(),
            most,
            cut: false,
        };
        let pages = editor.page_refs().into_iter();
        let pages = pages.map(|page| drawers.place(Node::Page(page))).collect();
        drawers.follow(editor, pages);
        drawers
    }

    /// Reads `page` again, and each of `streams`, which are what an edit of it
    /// wrote: where `editor` was not changed otherwise, what draws what is again
    /// as it has it.
    pub(crate) fn read_again(&mut self, editor: &DocumentEditor, page: ObjRef, streams: &[ObjRef]) {
        let mut changed = vec![self.place(Node::Page(page))];
        for stream in streams {
            for place in self.streams.get(&stream.num).into_iter().flatten() {
                let met = &self.met[*place];
                if let Node::Stream(stream, _) = &met.node {
                    self.names.streams.remove(stream);
                }
                changed.push(*place);
                // One that was given resources is another node to what draws it.
                changed.extend(met.by.iter().map(|(by, _)| *by));
            }
        }
        for place in &changed {
            self.met[*place].is_read = false;
        }
        self.follow(editor, changed);
    }

    /// Whether something draws `form` that is not `page`'s own reading of what
    /// it draws, at any remove: another page, or this one by a way that reading
    /// does not go.
    ///
    /// `own` says of a way whether that reading goes it. The answer is `None`
    /// where there was more to read than is read ([`MAX_READ_AGAIN`]) and nothing
    /// that was read draws the form.
    ///
    /// The same is said of an image, and one that masks another is drawn by that, which no
    /// reading of a page goes.
    pub(crate) fn elsewhere(
        &mut self,
        form: ObjRef,
        page: ObjRef,
        own: impl Fn(Way) -> bool,
    ) -> Option<bool> {
        self.outside(form, |of| of.num == page.num, leaves(own))
    }

    /// The same of the reading of every page: whether any draws `form` by a way that
    /// reading does not go.
    pub(crate) fn beyond(&mut self, form: ObjRef, own: impl Fn(Way) -> bool) -> Option<bool> {
        self.outside(form, |_| true, leaves(own))
    }

    /// Whether a page that is none of `pages` draws `form`, by whatever way; `None` as for
    /// [`Drawers::elsewhere`].
    pub(crate) fn outside_of(&mut self, form: ObjRef, pages: &HashSet<u32>) -> Option<bool> {
        self.outside(form, |of| pages.contains(&of.num), |_, _| false)
    }

    /// Whether something draws `form` that is no reading of a page that `reads` says is
    /// read. `leaves` says whether that has another draw what is on the way to the form by
    /// this way, and so is none.
    fn outside(
        &mut self,
        form: ObjRef,
        reads: impl Fn(ObjRef) -> bool,
        leaves: impl Fn(&Node, Way) -> bool,
    ) -> Option<bool> {
        // From the form to what draws it, with whether the page's own reading
        // was left on the way.
        let mut waiting: Vec<(Place, bool)> = Vec::new();
        let mut seen: HashSet<(Place, bool)> = HashSet::new();
        let mut from = 0;
        loop {
            let Some((place, left)) = waiting.pop() else {
                let places = self.streams.get_mut(&form.num);
                let Some(place) = places.as_ref().and_then(|places| places.get(from)) else {
                    break;
                };
                let place = *place;
                if self.met[place].by.is_empty() {
                    self.met[place].is_listed = false;
                    places.map(|places| places.swap_remove(from));
                    continue;
                }
                from += 1;
                if seen.insert((place, false)) {
                    waiting.push((place, false));
                }
                continue;
            };
            let mut next = 0;
            while let Some(&(by, way)) = self.met[place].by.get(next) {
                if self.met[by].draws.binary_search(&(place, way)).is_err() {
                    self.met[place].by.swap_remove(next);
                    continue;
                }
                next += 1;
                let drawer = &self.met[by].node;
                let left = left || leaves(drawer, way);
                match drawer {
                    Node::Page(page) if left || !reads(*page) => return Some(true),
                    Node::Page(_) => {}
                    _ if seen.insert((by, left)) => waiting.push((by, left)),
                    _ => {}
                }
            }
        }
        (!self.cut).then_some(false)
    }

    /// The place of `node`, met before or now.
    fn place(&mut self, node: Node) -> Place {
        if let Some(place) = self.places.get(&node) {
            return *place;
        }
        let place = self.met.len();
        self.places.insert(node.clone(), place);
        self.met.push(Met {
            node,
            is_read: false,
            is_listed: false,
            draws: Vec::new(),
            by: Vec::new(),
        });
        place
    }

    /// Reads the nodes at `places` that are not read, and what they draw, at any
    /// remove, that is not.
    fn follow(&mut self, editor: &DocumentEditor, places: Vec<Place>) {
        let mut reading = Reading {
            editor,
            scopes: HashMap::new(),
            entries: 0,
            read: HashSet::new(),
            left: Some(self.most),
            in_part: false,
        };
        // The first is read first, and everything it draws before the next.
        let mut waiting = places;
        waiting.reverse();
        while let Some(place) = waiting.pop() {
            if self.met[place].is_read {
                continue;
            }
            let node = self.met[place].node.clone();
            if matches!(node, Node::Page(_)) {
                reading.let_go();
            }
            let mut draws = Vec::new();
            for (drawn, way) in reading.drawn(&node, &mut self.names) {
                draws.push((self.place(drawn), way));
            }
            self.cut |= reading.in_part || reading.left.is_none();
            if reading.left.is_none() {
                return;
            }
            crate::sort::ascending(&mut draws);
            draws.dedup();
            waiting.extend(draws.iter().map(|(drawn, _)| *drawn));
            self.met[place].is_read = true;
            let before = std::mem::take(&mut self.met[place].draws);
            for (drawn, way) in &draws {
                if before.binary_search(&(*drawn, *way)).is_err() {
                    self.met[*drawn].by.push((place, *way));
                    self.list(*drawn);
                }
            }
            self.met[place].draws = draws;
        }
    }

    /// Has [`Drawers::streams`] hold the node at `place`, which something draws.
    fn list(&mut self, place: Place) {
        let met = &mut self.met[place];
        let (Node::Stream(stream, _) | Node::Image(stream)) = &met.node else {
            return;
        };
        if !met.is_listed {
            met.is_listed = true;
            self.streams.entry(stream.num).or_default().push(place);
        }
    }
}

/// What a reading of a page leaves out that goes the ways `own` says: any other, and what
/// masks an image, which no reading of a page goes.
fn leaves(own: impl Fn(Way) -> bool) -> impl Fn(&Node, Way) -> bool {
    move |drawer, way| matches!(drawer, Node::Image(_)) || !own(way)
}

/// The sub-dictionaries of 7.8.3 a stream names what it draws in.
const DRAWING: [&[u8]; 4] = [b"XObject", b"ExtGState", b"Font", b"Pattern"];

/// The resources of a scope, each sub-dictionary of [`DRAWING`] as it is first
/// asked.
struct Entries {
    resources: Dict,
    tables: [OnceCell<HashMap<Name, Object>>; DRAWING.len()],
    /// Whether they were read before, and let go.
    again: bool,
}

/// A [`Drawers::follow`] under way.
struct Reading<'e> {
    editor: &'e DocumentEditor,
    /// The scopes kept, and how many entries of theirs were read.
    scopes: HashMap<Scope, Rc<Entries>>,
    entries: usize,
    /// Every scope whose resources were let go.
    read: HashSet<Scope>,
    /// How much may still be read again; `None` once more was wanted.
    left: Option<usize>,
    /// Whether a page has more content than is read.
    in_part: bool,
}

/// Names to look up, and where.
struct Wanted {
    names: Arc<Names>,
    scope: Scope,
    /// Whether they are those of a font's procedures.
    glyphs: bool,
    /// Whether they were looked up in another scope before.
    again: bool,
}

impl Reading<'_> {
    /// What `node` draws, and how.
    fn drawn(&mut self, node: &Node, kept: &mut Kept) -> Vec<(Node, Way)> {
        let mut drawn = Vec::new();
        let mut waiting = vec![match node {
            Node::Image(image) => return self.masks(*image),
            Node::Page(page) => {
                let scope = self.page_scope(*page);
                for appearance in appearances_on(self.editor, *page) {
                    let shown = self.stream(&Object::Ref(appearance.stream), &scope, |_| true);
                    drawn.extend(shown.map(|shown| (shown, Way::Appearance)));
                }
                Wanted {
                    names: Arc::new(names_in(&self.content(*page), self.editor)),
                    scope,
                    glyphs: false,
                    again: false,
                }
            }
            Node::Stream(stream, scope) => {
                let read = kept.streams.get(stream).cloned();
                Wanted {
                    again: read.is_some(),
                    names: read.unwrap_or_else(|| {
                        let content = self.editor.stream_bytes(*stream);
                        let names = names_in(&content.unwrap_or_default(), self.editor);
                        let names = Arc::new(names);
                        kept.streams.insert(*stream, Arc::clone(&names));
                        names
                    }),
                    scope: scope.clone(),
                    glyphs: false,
                }
            }
        }];
        // The Type 3 fonts it selects draw for it, whatever their procedures
        // draw: each is met once in each scope it is selected in.
        let mut fonts: HashSet<(Scope, Scope)> = HashSet::new();
        while let Some(wanted) = waiting.pop() {
            if wanted.again {
                self.read_again(wanted.names.len());
            }
            let entries = self.entries(&wanted.scope);
            for (category, name) in wanted.names.iter() {
                if self.left.is_none() {
                    return drawn;
                }
                let Some(entry) = self.entry(&entries, category, name) else {
                    continue;
                };
                let by = |way| if wanted.glyphs { Way::Glyph } else { way };
                let mut selected = None;
                match *category {
                    b"XObject" => {
                        let shown = |subtype| {
                            let is_one = |dict: &Dict| self.says(dict, Name::SUBTYPE, subtype);
                            self.stream(&entry, &wanted.scope, is_one)
                        };
                        // An image names nothing, and is the same one in every scope.
                        let image = entry.as_objref().filter(|_| shown(b"Image").is_some());
                        let shown = shown(b"Form").or(image.map(Node::Image));
                        drawn.extend(shown.map(|shown| (shown, by(Way::Invoked))));
                    }
                    b"Pattern" => {
                        // 8.7.4: a shading pattern has no content.
                        let cell = self.stream(&entry, &wanted.scope, |dict| {
                            self.key(dict, b"PatternType").as_int() == Some(1)
                        });
                        drawn.extend(cell.map(|cell| (cell, by(Way::Cell))));
                    }
                    b"ExtGState" => {
                        let state = Resolve::resolve(self.editor, &entry);
                        let Some(state) = state.as_dict() else {
                            continue;
                        };
                        let mask = self.key(state, b"SMask");
                        let group = mask.as_dict();
                        let group = group.and_then(|mask| mask.get(self.editor.intern(b"G")));
                        let group = group.and_then(|g| self.stream(g, &wanted.scope, |_| true));
                        drawn.extend(group.map(|group| (group, by(Way::Masks))));
                        // 8.4.5: a font, by reference, and its size.
                        let font = Resolve::resolve_key(self.editor, state, Name::FONT);
                        let font = font.as_array().and_then(|font| font.first().cloned());
                        selected = font.filter(|font| font.as_objref().is_some());
                    }
                    _ => selected = Some(entry),
                }
                let Some(font) = selected else {
                    continue;
                };
                let id = match font.as_objref() {
                    Some(font) => Scope::Within(font),
                    None => Scope::Font(Box::new(wanted.scope.clone()), name.clone()),
                };
                if fonts.insert((id.clone(), wanted.scope.clone())) {
                    self.face(&font, id, &wanted.scope, kept, &mut waiting);
                }
            }
        }
        drawn
    }

    /// The images that mask `image`: its soft mask (11.6.5.3) and its stencil (8.9.6.3).
    fn masks(&self, image: ObjRef) -> Vec<(Node, Way)> {
        let image = Resolve::get(self.editor, image).ok();
        let dict = image.as_ref().and_then(|image| image.as_dict());
        let mask = |key: &[u8]| {
            let mask = self
                .editor
                .stream_named(dict?.get(self.editor.intern(key))?)?;
            Some((Node::Image(mask), Way::Masks))
        };
        [b"SMask".as_slice(), b"Mask"]
            .into_iter()
            .filter_map(mask)
            .collect()
    }

    /// Has the names of the procedures of `font` looked up for the stream that
    /// selects it in `scope`, where it is a Type 3 font: there, where the
    /// interpreter runs those of a font that brings no resources, and in the
    /// resources it brings, where 9.6.5 has them.
    fn face(
        &self,
        font: &Object,
        id: Scope,
        scope: &Scope,
        kept: &mut Kept,
        waiting: &mut Vec<Wanted>,
    ) {
        let object = Resolve::resolve(self.editor, font);
        let Some(dict) = object.as_dict() else {
            return;
        };
        if !self.says(dict, Name::SUBTYPE, b"Type3") {
            return;
        }
        let own = self.brings(dict, || id.clone());
        let read = kept.fonts.get(&id).cloned();
        let again = read.is_some();
        let names = read.unwrap_or_else(|| {
            let mut names = Names::new();
            let procedures = self.key(dict, b"CharProcs");
            for (_, procedure) in procedures.as_dict().into_iter().flat_map(Dict::iter) {
                let content = procedure.as_objref();
                let content = content.and_then(|r| self.editor.stream_bytes(r));
                names.extend(names_in(&content.unwrap_or_default(), self.editor));
            }
            let names = Arc::new(names);
            kept.fonts.insert(id, Arc::clone(&names));
            names
        });
        if names.is_empty() {
            return;
        }
        for scope in std::iter::once(scope.clone()).chain(own) {
            waiting.push(Wanted {
                names: Arc::clone(&names),
                scope,
                glyphs: true,
                again,
            });
        }
    }

    /// The stream `object` refers to, where `is` says of its dictionary that it
    /// is one drawn so, as `scope` runs it.
    fn stream(&self, object: &Object, scope: &Scope, is: impl Fn(&Dict) -> bool) -> Option<Node> {
        let stream = object.as_objref()?;
        let found = Resolve::get(self.editor, stream).ok()?;
        let dict = found.as_dict().filter(|dict| is(dict))?;
        let own = self.brings(dict, || Scope::Within(stream));
        Some(Node::Stream(stream, own.unwrap_or_else(|| scope.clone())))
    }

    /// The content of a page, as far as it is read.
    fn content(&mut self, page: ObjRef) -> Vec<u8> {
        let content = self.editor.joined_contents(page);
        self.in_part |= content.is_cut;
        content.bytes
    }

    /// The scope a page's content is run in: its own resources, or the nearest
    /// ancestor's (7.7.3.4).
    fn page_scope(&self, page: ObjRef) -> Scope {
        let mut at = page;
        for _ in 0..=limits::MAX_NEST_DEPTH {
            let Ok(node) = Resolve::get(self.editor, at) else {
                break;
            };
            let Some(node) = node.as_dict() else {
                break;
            };
            if let Some(resources) = node.get(Name::RESOURCES) {
                let shared = resources.as_objref().map(Scope::Shared);
                return shared.unwrap_or(Scope::Within(at));
            }
            let Some(parent) = node.get_ref(Name::PARENT) else {
                break;
            };
            at = parent;
        }
        Scope::Within(page)
    }

    /// The scope of the resources `dict` brings; `own`, where they are written
    /// in it.
    fn brings(&self, dict: &Dict, own: impl Fn() -> Scope) -> Option<Scope> {
        let resources = dict.get(Name::RESOURCES)?;
        let is_one = Resolve::resolve(self.editor, resources).as_dict().is_some();
        let shared = resources.as_objref().map(Scope::Shared);
        is_one.then(|| shared.unwrap_or_else(own))
    }

    /// The resources of `scope`.
    fn entries(&mut self, scope: &Scope) -> Rc<Entries> {
        if let Some(entries) = self.scopes.get(scope) {
            return Rc::clone(entries);
        }
        let own = |dict: &Dict| {
            let own = Resolve::resolve_key(self.editor, dict, Name::RESOURCES);
            own.as_dict().cloned()
        };
        let resources = match scope {
            Scope::Shared(resources) => {
                let resources = Resolve::resolve(self.editor, &Object::Ref(*resources));
                resources.as_dict().cloned()
            }
            Scope::Within(object) => {
                let object = Resolve::get(self.editor, *object).ok();
                object.and_then(|object| object.as_dict().and_then(own))
            }
            Scope::Font(around, name) => {
                let around = self.entries(around);
                let font = self.entry(&around, b"Font", name);
                font.and_then(|font| font.as_dict().and_then(own))
            }
        };
        let entries = Rc::new(Entries {
            resources: resources.unwrap_or_default(),
            tables: Default::default(),
            again: self.read.contains(scope),
        });
        self.scopes.insert(scope.clone(), Rc::clone(&entries));
        entries
    }

    /// What `name` is in `category` of a scope's resources.
    fn entry(&mut self, entries: &Entries, category: &[u8], name: &[u8]) -> Option<Object> {
        let at = DRAWING.iter().position(|table| *table == category)?;
        if entries.tables[at].get().is_none() {
            let table = self.key(&entries.resources, category);
            let table = table.as_dict().into_iter().flat_map(Dict::iter);
            let table: HashMap<Name, Object> = table.cloned().collect();
            self.entries = self.entries.saturating_add(table.len());
            if entries.again {
                self.read_again(table.len());
            }
            // Set nowhere else, so never set before.
            let _ = entries.tables[at].set(table);
        }
        let table = entries.tables[at].get()?;
        table.get(&self.editor.intern(name)).cloned()
    }

    fn read_again(&mut self, much: usize) {
        self.left = self.left.and_then(|left| left.checked_sub(much));
    }

    /// Lets go of the resources kept, where they are many.
    fn let_go(&mut self) {
        if self.entries > KEPT_ENTRIES {
            self.read
                .extend(self.scopes.drain().map(|(scope, _)| scope));
            self.entries = 0;
        }
    }

    fn says(&self, dict: &Dict, key: Name, name: &[u8]) -> bool {
        let value = Resolve::resolve_key(self.editor, dict, key);
        value.as_name() == Some(self.editor.intern(name))
    }

    fn key(&self, dict: &Dict, key: &[u8]) -> Arc<Object> {
        Resolve::resolve_key(self.editor, dict, self.editor.intern(key))
    }
}

/// The names in `content` that may have it draw another stream, its tokens
/// counted into the tally of `editor` when it is counting.
fn names_in(content: &[u8], editor: &DocumentEditor) -> Names {
    let mut names = Names::new();
    let mut tokens = Tokenizer::new(content);
    let mut read = 0;
    // The last two operands: a resource is named by one of them.
    let mut operands: Vec<Token> = Vec::with_capacity(2);
    while let Some(token) = tokens.next_token() {
        read += 1;
        let Token::Operator(operator) = &token else {
            if operands.len() == 2 {
                operands.remove(0);
            }
            operands.push(token);
            continue;
        };
        // 8.9.7: the samples of an inline image are no tokens.
        if operator == b"BI" {
            let image = skip_inline_image(tokens.rest());
            tokens.seek(tokens.position().saturating_add(image));
        }
        let named = named_resource(operator, &operands);
        let named = named.filter(|(category, _)| DRAWING.contains(category));
        if let Some((category, at)) = named {
            if let Some(Token::Name(name)) = operands.get_mut(at) {
                names.insert((category, std::mem::take(name)));
            }
        }
        operands.clear();
    }
    if let Some(work) = editor.work() {
        work.add(Counter::ContentTokensRead, read);
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;
    use tinker_pdf_cos::{CosDocument, StreamData};

    fn at(num: u32) -> ObjRef {
        ObjRef::new(num, 0)
    }

    fn stream(entries: &str, content: &str) -> String {
        let length = content.len();
        format!("<< {entries} /Length {length} >>\nstream\n{content}\nendstream")
    }

    fn form(entries: &str, content: &str) -> String {
        stream(&format!("/Subtype /Form {entries}"), content)
    }

    /// A document of `objects` whose pages are the first of them, objects 3 and
    /// on, each its entries; `tree` is what the node above them has beside.
    fn document(tree: &str, pages: &[&str], objects: &[(u32, String)]) -> DocumentEditor {
        let kids: Vec<String> = (0..pages.len()).map(|n| format!("{} 0 R", 3 + n)).collect();
        let (count, kids) = (pages.len(), kids.join(" "));
        let mut file =
            String::from("%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        file +=
            &format!("2 0 obj\n<< /Type /Pages /Count {count} /Kids [{kids}] {tree} >>\nendobj\n");
        for (n, page) in pages.iter().enumerate() {
            file += &format!(
                "{} 0 obj\n<< /Type /Page /Parent 2 0 R {page} >>\nendobj\n",
                3 + n
            );
        }
        for (num, object) in objects {
            file += &format!("{num} 0 obj\n{object}\nendobj\n");
        }
        file += "trailer\n<< /Size 200 /Root 1 0 R >>\n%%EOF\n";
        let document = CosDocument::open(file.into_bytes()).expect("it opens");
        DocumentEditor::new(Arc::new(document))
    }

    const WAYS: [Way; 5] = [
        Way::Invoked,
        Way::Masks,
        Way::Appearance,
        Way::Glyph,
        Way::Cell,
    ];

    /// The ways between `page` and `form`, where nothing but the page draws it.
    fn ways(drawers: &mut Drawers, form: u32, page: u32) -> Vec<Way> {
        let every = others(drawers, form, page);
        assert_eq!(every, Some(false), "{form} is drawn by {page} alone");
        let mut goes = |way: &Way| drawers.elsewhere(at(form), at(page), |w| w != *way);
        let ways = WAYS.iter().filter(|way| goes(way) == Some(true));
        ways.copied().collect()
    }

    /// Whether anything but `page` draws `form`.
    fn others(drawers: &mut Drawers, form: u32, page: u32) -> Option<bool> {
        drawers.elsewhere(at(form), at(page), |_| true)
    }

    const FACE: &str = "/Type /Font /Subtype /Type3 /FontMatrix [1 0 0 1 0 0]";

    /// **Each way a page draws a form is told from the others**, at any remove;
    /// and a form its resources name and nothing draws is drawn by nothing.
    #[test]
    fn each_way_a_page_draws_a_form_is_said() {
        let resources = "/XObject << /A 20 0 R /B 21 0 R /I 40 0 R /N 39 0 R /J 46 0 R >> \
             /ExtGState << /M << /SMask << /S /Alpha /G 22 0 R >> >> /T << /Font [31 0 R 9] >> >> \
             /Font << /F 30 0 R /G << /Subtype /Type3 /CharProcs << /a 43 0 R >> \
             /Resources << /XObject << /C 28 0 R >> >> >> >> \
             /Pattern << /P 45 0 R /S << /PatternType 2 >> >>";
        let page = format!(
            "/Resources << {resources} >> /Contents [10 0 R 11 0 R] \
             /Annots [<< /Rect [0 0 9 9] /AP << /N << /On 24 0 R /Off 25 0 R >> >> >>]"
        );
        let own = "/Resources << /XObject << /C 23 0 R >> >>";
        let objects = [
            (
                10,
                stream(
                    "",
                    "/A Do /I Do BI /W 1 /H 9 /BPC 8 /CS /G ID /N Do 12 EI /M gs /F",
                ),
            ),
            (
                11,
                stream("", "9 Tf /T gs /G 9 Tf /Pattern cs /P scn /S SCN"),
            ),
            (20, form(own, "/C Do")),
            (21, form("", "")),
            (
                22,
                form("/Resources << /XObject << /C 26 0 R >> >>", "/C Do"),
            ),
            (23, form("", "")),
            (24, form("", "")),
            (
                25,
                form("/Resources << /XObject << /C 27 0 R >> >>", "/C Do"),
            ),
            (26, form("", "")),
            (27, form("", "")),
            (28, form("", "")),
            (29, form("", "")),
            (39, form("", "")),
            (
                30,
                format!("<< {FACE} /CharProcs << /a 41 0 R /b 42 0 R >> >>"),
            ),
            (31, format!("<< {FACE} /CharProcs << /a 44 0 R >> >>")),
            (40, stream("/Subtype /Image /Width 1 /Height 1", "0")),
            (41, stream("", "9 0 d0 /B Do /J Do")),
            (42, stream("", "9 0 d0")),
            (43, stream("", "9 0 d0 /C Do")),
            (44, stream("", "9 0 d0 /F 9 Tf")),
            (
                45,
                stream(
                    "/PatternType 1 /Resources << /XObject << /C 29 0 R >> >>",
                    "/C Do",
                ),
            ),
            (
                46,
                stream("/Subtype /Image /SMask 47 0 R /Mask 48 0 R", "/A Do"),
            ),
            (47, stream("/Subtype /Image", "0")),
            (48, stream("/Subtype /Image /Mask [0 1]", "0")),
        ];
        let editor = document("", &[&page, "/Contents 10 0 R"], &objects);
        let mut drawers = Drawers::read(&editor);
        for (form, by) in [
            (20, vec![Way::Invoked]),
            (23, vec![Way::Invoked]),
            (22, vec![Way::Masks]),
            (26, vec![Way::Invoked, Way::Masks]),
            (24, vec![Way::Appearance]),
            (25, vec![Way::Appearance]),
            (27, vec![Way::Invoked, Way::Appearance]),
            // By a procedure of `/F`, which `/T` selects too, through one of its
            // own font's.
            (21, vec![Way::Glyph]),
            // In the resources of a font written into the page's.
            (28, vec![Way::Glyph]),
            (45, vec![Way::Cell]),
            (29, vec![Way::Invoked, Way::Cell]),
            // Named, and spelled by an image's samples.
            (39, vec![]),
            (40, vec![Way::Invoked]),
            (46, vec![Way::Glyph]),
        ] {
            assert_eq!(ways(&mut drawers, form, 3), by, "{form}");
        }
        assert_eq!(others(&mut drawers, 45, 4), Some(true));
        // An image's masks are drawn by the image, which no reading of a page goes.
        for mask in [47, 48] {
            assert_eq!(others(&mut drawers, mask, 3), Some(true), "{mask}");
        }
    }

    /// Page three's form brings no resources, so what it draws is what each page
    /// that runs it calls by the name.
    fn drawn_in_two_scopes() -> DocumentEditor {
        let pages = [
            "/Resources << /XObject << /A 20 0 R /B 21 0 R >> >> /Contents 10 0 R",
            "/Resources << /XObject << /A 20 0 R /B 22 0 R >> >> /Contents 10 0 R",
            "/Resources 9 0 R /Contents 10 0 R",
            "/Resources 9 0 R /Contents 11 0 R",
        ];
        let objects = [
            (9, String::from("<< /XObject << /A 20 0 R /B 23 0 R >> >>")),
            (10, stream("", "/A Do")),
            (11, stream("", "/A Do")),
            (20, form("", "/B Do")),
            (21, form("", "")),
            (22, form("", "")),
            (23, form("", "")),
        ];
        document("", &pages, &objects)
    }

    /// **A stream that brings no resources draws what each scope that runs it
    /// has it draw**, and no page the forms of another's.
    #[test]
    fn a_stream_without_resources_is_read_in_every_scope() {
        let mut drawers = Drawers::read(&drawn_in_two_scopes());
        assert_eq!(others(&mut drawers, 21, 3), Some(false));
        assert_eq!(others(&mut drawers, 21, 4), Some(true));
        assert_eq!(others(&mut drawers, 22, 4), Some(false));
        assert_eq!(others(&mut drawers, 22, 3), Some(true));
        assert_eq!(others(&mut drawers, 23, 5), Some(true), "page six");
        assert_eq!(others(&mut drawers, 20, 3), Some(true));
        assert_eq!(others(&mut drawers, 99, 3), Some(false), "nothing's");
    }

    /// Past [`MAX_READ_AGAIN`] what was found is still said, and the rest is not
    /// known. Pages that share one dictionary of resources ask for nothing twice.
    #[test]
    fn past_its_bound_the_reading_says_it_does_not_know() {
        let editor = drawn_in_two_scopes();
        let known = |most: usize| {
            let mut drawers = Drawers::read_at_most(&editor, most);
            [(21, 3), (21, 4), (20, 3)].map(|(form, page)| others(&mut drawers, form, page))
        };
        // The one name of form twenty, in two scopes more.
        assert_eq!(known(2), [Some(false), Some(true), Some(true)]);
        assert_eq!(known(1), [None, Some(true), Some(true)]);
        assert_eq!(known(0), [None, Some(true), Some(true)]);

        let page = "/Contents 10 0 R";
        let objects = [
            (10, stream("", "/A Do")),
            (20, form("", "/B Do")),
            (21, form("", "")),
        ];
        let tree = "/Resources << /XObject << /A 20 0 R /B 21 0 R >> >>";
        let editor = document(tree, &[page; 9], &objects);
        let mut drawers = Drawers::read_at_most(&editor, 0);
        assert_eq!(others(&mut drawers, 21, 3), Some(true));
        assert_eq!(others(&mut drawers, 99, 3), Some(false));
    }

    /// Resources let go and read again are counted against the bound, and say
    /// what they said.
    #[test]
    fn resources_let_go_are_read_again() {
        let editor = drawn_in_two_scopes();
        let mut reading = Reading {
            editor: &editor,
            scopes: HashMap::new(),
            entries: 0,
            read: HashSet::new(),
            left: Some(3),
            in_part: false,
        };
        let scope = Scope::Shared(at(9));
        for left in [Some(3), Some(1), None] {
            let entries = reading.entries(&scope);
            let form = reading.entry(&entries, b"XObject", b"B");
            assert_eq!(form, Some(Object::Ref(at(23))));
            assert_eq!(reading.left, left);
            reading.entries = KEPT_ENTRIES + 1;
            reading.let_go();
            assert!(reading.scopes.is_empty() && reading.entries == 0);
        }
    }

    /// A form that draws itself, and two that draw each other, end the reading.
    #[test]
    fn forms_that_draw_one_another_are_read_once() {
        let own = "/Resources << /XObject << /A 20 0 R /B 21 0 R >> >>";
        let page = format!("{own} /Contents 10 0 R");
        let objects = [
            (10, stream("", "/A Do")),
            (20, form(own, "/A Do /B Do")),
            (21, form("", "/A Do")),
        ];
        let mut drawers = Drawers::read(&document("", &[&page, ""], &objects));
        assert_eq!(ways(&mut drawers, 20, 3), [Way::Invoked]);
        assert_eq!(others(&mut drawers, 21, 4), Some(true));
    }

    /// **Read again after an edit, it answers as one that read the edited
    /// document whole**: of a page and a form that draw something else than they
    /// did, of a form given resources of its own, and of one taken back.
    #[test]
    fn what_was_edited_is_read_again_as_a_fresh_reading_has_it() {
        let mut editor = drawn_in_two_scopes();
        let mut drawers = Drawers::read(&editor);
        let write = |editor: &mut DocumentEditor, num: u32, own: Option<u32>, content: &str| {
            let mut dict = Dict::new();
            let is_form = Object::Name(editor.intern(b"Form"));
            dict.insert(Name::SUBTYPE, is_form);
            if let Some(own) = own {
                let mut forms = Dict::new();
                forms.insert(editor.intern(b"B"), Object::Ref(at(own)));
                let mut resources = Dict::new();
                resources.insert(Name::XOBJECT, Object::Dict(forms));
                dict.insert(Name::RESOURCES, Object::Dict(resources));
            }
            let data = content.as_bytes().to_vec();
            editor.put_stream(at(num), StreamData { dict, data });
        };
        let agree = |drawers: &mut Drawers, editor: &DocumentEditor, step: &str| {
            let mut fresh = Drawers::read(editor);
            for form in 20..=24 {
                for page in 3..=6 {
                    for way in WAYS {
                        let own = |w| w == way;
                        assert_eq!(
                            drawers.elsewhere(at(form), at(page), own),
                            fresh.elsewhere(at(form), at(page), own),
                            "{step}: {form} on {page} but by {way:?}"
                        );
                    }
                }
            }
        };
        agree(&mut drawers, &editor, "unchanged");
        // Page three draws its form no longer, and then again.
        write(&mut editor, 12, None, "/B Do");
        let page = editor.get(at(3)).expect("page three");
        let (Object::Dict(mut page), was) = (page.clone(), page) else {
            panic!("a dictionary");
        };
        page.insert(Name::CONTENTS, Object::Ref(at(12)));
        editor.put(at(3), Object::Dict(page));
        drawers.read_again(&editor, at(3), &[at(12)]);
        agree(&mut drawers, &editor, "page three draws another form");
        assert_eq!(others(&mut drawers, 21, 3), Some(false));
        editor.put(at(3), was);
        drawers.read_again(&editor, at(3), &[]);
        agree(&mut drawers, &editor, "page three as it was");
        // A form is written, for every page that draws it, and then with a scope
        // of its own.
        write(&mut editor, 20, None, "");
        drawers.read_again(&editor, at(3), &[at(20)]);
        agree(&mut drawers, &editor, "a form that draws nothing");
        assert_eq!(others(&mut drawers, 23, 3), Some(false));
        write(&mut editor, 24, None, "");
        write(&mut editor, 20, Some(24), "/B Do");
        drawers.read_again(&editor, at(3), &[at(20)]);
        agree(&mut drawers, &editor, "a form with its own resources");
        assert_eq!(others(&mut drawers, 24, 3), Some(true));
        assert_eq!(others(&mut drawers, 22, 3), Some(false));
        write(&mut editor, 24, None, "/B Do");
        drawers.read_again(&editor, at(3), &[at(24)]);
        agree(
            &mut drawers,
            &editor,
            "a form run in another's scope draws itself",
        );
    }
}
