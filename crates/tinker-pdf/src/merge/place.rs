//! Where in a structure tree another document's elements go: among what its
//! root holds, or a `Document` in it does, in the order of the pages.

use std::collections::HashMap;
use std::ops::Range;

use tinker_pdf_cos::{Dict, DocumentEditor, Name, ObjRef, Object, PdfString, Resolve};

use super::elements::{Elements, Heading, Keys, Kid, Kind, Span};
use crate::structure::MAX_KIDS;

/// Where the elements of a source go.
#[derive(Debug, Default)]
pub(super) struct Place {
    /// The `Document`s they go in, outermost first, each by its place in what
    /// holds it.
    path: Vec<usize>,
    /// How many of what the last of those holds, or the root, come before them.
    at: usize,
    /// Whether all that the root holds goes in a new `Document`, with them.
    wraps: bool,
    /// Whether what comes before them goes in one, and what comes after in
    /// another, since there is as much as a reader reads.
    is_full: bool,
    /// Whether they are given a `Document` of their own.
    apart: bool,
    /// The namespace of the `Document`s that are made.
    namespace: Option<ObjRef>,
    /// The number of each page there was, where it is asked for, and the number
    /// the first of the source's has.
    numbers: HashMap<u32, u32>,
    index: u32,
    /// What holds them, once it is there, and the `Document` of their own.
    pub(super) holder: Option<ObjRef>,
    pub(super) own: Option<ObjRef>,
}

/// What `path` leads to in `kids`.
fn list_at<'k>(mut kids: &'k [Kid], path: &[usize]) -> &'k [Kid] {
    for nth in path {
        let within = kids.get(*nth).and_then(|kid| kid.within.as_deref());
        kids = within.unwrap_or_default();
    }
    kids
}

/// The first heading and the last in `kids`.
fn headings_in(kids: &[Kid]) -> Option<(u8, u8)> {
    let first = kids.iter().find_map(|kid| kid.span.headings)?.0;
    let last = kids.iter().rev().find_map(|kid| kid.span.headings)?.1;
    Some((first, last))
}

impl Place {
    /// Where what `theirs` has goes, for pages put in at `index`, in the tree
    /// whose root holds `kids`.
    pub(super) fn of(
        editor: &DocumentEditor,
        index: u32,
        kids: &[Kid],
        theirs: &Elements,
    ) -> Place {
        let mut place = Place {
            at: kids.len(),
            index,
            ..Place::default()
        };
        if theirs.kids.is_empty() {
            return place;
        }
        if index < editor.page_count() {
            place.number(editor);
            place.among(kids);
            if let Some((_, last)) = theirs.span().headings {
                place.past(kids, last);
            }
        }

        // A tree whose root holds one `Document` of PDF 2.0's holds one still: a
        // `Document` of `Document`s, which it may be already.
        let mut is_set = false;
        if let (true, [one]) = (place.path.is_empty(), kids) {
            if let Kind::Document(namespace @ Some(_)) = one.kind {
                match one.within.as_ref().filter(|_| one.is_set) {
                    Some(within) if within.len() < MAX_KIDS => {
                        place.path.push(0);
                        place.at = if place.at > 0 { within.len() } else { 0 };
                    }
                    _ => {
                        place.wraps = true;
                        place.namespace = namespace;
                        is_set = true;
                    }
                }
            }
        }
        let mut there = kids;
        for nth in &place.path {
            let Some(kid) = there.get(*nth) else { break };
            if let Kind::Document(namespace @ Some(_)) = kid.kind {
                place.namespace = namespace;
                is_set = kid.is_set;
            }
            there = kid.within.as_deref().unwrap_or_default();
        }

        let is_one = matches!(&theirs.kids[..], [one] if one.is_document());
        // `H` is the heading of what holds it, which others then hold too.
        let is_headed = theirs.kids.iter().any(|kid| kid.kind == Kind::Heading);
        place.is_full = !place.wraps && there.len() >= MAX_KIDS;
        let left = if place.is_full { 0 } else { there.len() };
        place.apart = (is_set && !is_one)
            || (is_headed && !there.is_empty())
            || left + theirs.kids.len() > MAX_KIDS;
        if (place.wraps || place.is_full) && place.numbers.is_empty() {
            place.number(editor);
        }
        place
    }

    fn number(&mut self, editor: &DocumentEditor) {
        for (number, page) in (0..).zip(editor.page_refs()) {
            self.numbers.entry(page.num).or_insert(number);
        }
    }

    /// Whether `page`, one there was, comes before the source's.
    fn is_before(&self, page: u32) -> bool {
        let number = self.numbers.get(&page);
        number.is_none_or(|number| *number < self.index)
    }

    /// Goes before the first of `kids` that is all about pages after the
    /// source's, and into a `Document` on the way that is about pages on both
    /// sides of them.
    fn among(&mut self, mut kids: &[Kid]) {
        'level: loop {
            self.at = kids.len();
            for (at, kid) in kids.iter().enumerate() {
                let Some((first, last)) = kid.span.pages else {
                    continue;
                };
                if !self.is_before(first) {
                    self.at = at;
                    return;
                }
                if let (false, Some(within)) = (self.is_before(last), &kid.within) {
                    self.path.push(at);
                    kids = within;
                    continue 'level;
                }
            }
            return;
        }
    }

    /// Goes on past what would come after a heading of the level `last` and
    /// begins with one more than a level below it: headings go down one level at
    /// a time (ISO 14289-1 7.4.2), and what was a section's goes on being it.
    fn past(&mut self, kids: &[Kid], last: u8) {
        let (mut path, mut at) = (self.path.clone(), self.at);
        loop {
            let Some(kid) = list_at(kids, &path).get(at) else {
                match path.pop() {
                    Some(up) => at = up + 1,
                    None => return,
                }
                continue;
            };
            at += 1;
            match kid.span.headings {
                None => {}
                Some((first, _)) if first <= last.saturating_add(1) => return,
                Some(_) => (self.path, self.at) = (path.clone(), at),
            }
        }
    }

    /// Whether a `Document` is made that is in no namespace, so that it is one by
    /// what the role map has for the type.
    pub(super) fn makes_documents(&self) -> bool {
        self.namespace.is_none() && (self.wraps || self.is_full || self.apart)
    }

    /// Makes the `Document`s there are to be in the tree of `root`, which holds
    /// `kids`, and returns what holds the source's elements.
    pub(super) fn open(
        &mut self,
        editor: &mut DocumentEditor,
        keys: &Keys,
        root: ObjRef,
        kids: &mut Vec<Kid>,
    ) -> ObjRef {
        if self.wraps {
            let all = 0..kids.len();
            self.gather(editor, keys, (root, kids), all);
            self.path = vec![0];
        }
        let mut there = (root, kids);
        for nth in &self.path {
            let kid = there.1.get_mut(*nth);
            let within = kid.and_then(|kid| Some((kid.value.as_objref()?, kid.within.as_mut()?)));
            // Every step of the way was one.
            let Some(within) = within else { return root };
            there = within;
        }
        let (holder, kids) = there;
        if self.is_full {
            let (before, after) = (0..self.at, self.at..kids.len());
            self.gather(editor, keys, (holder, kids), after);
            self.gather(editor, keys, (holder, kids), before);
            self.at = usize::from(self.at > 0);
        }
        self.holder = Some(holder);
        if self.apart {
            self.own = Some(editor.allocate());
        }
        self.own.unwrap_or(holder)
    }

    /// Puts those of `kids`, which `holder` holds, that are in `range` in a new
    /// `Document` there.
    fn gather(
        &self,
        editor: &mut DocumentEditor,
        keys: &Keys,
        (holder, kids): (ObjRef, &mut Vec<Kid>),
        range: Range<usize>,
    ) {
        let at = range.start;
        let within: Vec<Kid> = kids.drain(range).collect();
        if within.is_empty() {
            return;
        }
        let document = editor.allocate();
        for kid in &within {
            hang(editor, keys, kid, document, None);
        }
        let dict = self.document(editor, keys, holder, None);
        editor.put_stated(document, Object::Dict(dict));
        let number = |page: &u32| self.numbers.get(page).copied();
        let pages = || within.iter().filter_map(|kid| kid.span.pages);
        let first = pages().map(|(first, _)| first).min_by_key(number);
        let last = pages().map(|(_, last)| last).max_by_key(number);
        let span = Span {
            pages: first.zip(last),
            headings: headings_in(&within),
        };
        kids.insert(at, self.kid(document, within, span));
    }

    /// The `Document` that `document` is, which holds `within` and is not yet
    /// written so.
    pub(super) fn kid(&self, document: ObjRef, within: Vec<Kid>, span: Span) -> Kid {
        Kid {
            value: Object::Ref(document),
            kind: Kind::Document(self.namespace),
            span,
            is_set: within.iter().all(Kid::is_document),
            within: Some(within),
            changed: true,
            headings: Vec::new(),
        }
    }

    /// A `Document` that `holder` holds, in the language `lang` where that is
    /// given.
    pub(super) fn document(
        &self,
        editor: &DocumentEditor,
        keys: &Keys,
        holder: ObjRef,
        lang: Option<PdfString>,
    ) -> Dict {
        let name = |name: &[u8]| Object::Name(editor.intern(name));
        let entries = [
            Some((Name::TYPE, name(b"StructElem"))),
            Some((keys.s, name(b"Document"))),
            self.namespace.map(|r| (keys.ns, Object::Ref(r))),
            Some((keys.p, Object::Ref(holder))),
            lang.map(|lang| (keys.lang, Object::String(lang))),
        ];
        entries.into_iter().flatten().collect()
    }

    /// Puts `new`, which `span` is about, in `kids`, which the root holds.
    pub(super) fn put(&self, kids: &mut Vec<Kid>, new: Vec<Kid>, span: Span) {
        self.put_at(kids, &self.path, new, span);
    }

    /// Puts `new` where `path` leads in `kids`, and says whether it is the last
    /// of them, or in the last.
    fn put_at(&self, kids: &mut Vec<Kid>, path: &[usize], new: Vec<Kid>, span: Span) -> bool {
        let Some((nth, path)) = path.split_first() else {
            let at = self.at.min(kids.len());
            let is_last = at == kids.len();
            kids.splice(at..at, new);
            return is_last;
        };
        let is_last = nth + 1 == kids.len();
        let Some(kid) = kids.get_mut(*nth) else {
            return false;
        };
        let Some(within) = &mut kid.within else {
            return false;
        };
        if path.is_empty() {
            kid.changed = true;
            kid.is_set &= new.iter().all(Kid::is_document);
        }
        let is_end = self.put_at(within, path, new, span);
        kid.span = Span {
            pages: self.both(kid.span.pages, span.pages),
            headings: match is_end {
                true => kid.span.headings_and(span),
                false => headings_in(within),
            },
        };
        is_last && is_end
    }

    /// The first and the last page of `ours`, which there were, and of `theirs`,
    /// the source's.
    fn both(&self, ours: Option<(u32, u32)>, theirs: Option<(u32, u32)>) -> Option<(u32, u32)> {
        let (Some(ours), Some(theirs)) = (ours, theirs) else {
            return ours.or(theirs);
        };
        let [first, last] = [ours.0, ours.1].map(|page| self.is_before(page));
        Some((
            if first { ours.0 } else { theirs.0 },
            if last { theirs.1 } else { ours.1 },
        ))
    }
}

/// Has `kid`, where it is an element, say that `holder` holds it, and that it is
/// in the language `lang` where that is given and it says none.
pub(super) fn hang(
    editor: &mut DocumentEditor,
    keys: &Keys,
    kid: &Kid,
    holder: ObjRef,
    lang: Option<&PdfString>,
) {
    let element = kid.value.as_objref().filter(|_| kid.kind != Kind::Content);
    let Some((r, Some(Object::Dict(mut dict)))) = element.map(|r| (r, editor.get(r))) else {
        return;
    };
    let mut changed = false;
    if dict.get_ref(keys.p) != Some(holder) {
        dict.insert(keys.p, Object::Ref(holder));
        changed = true;
    }
    let says = editor.resolve_key(&dict, keys.lang);
    if let Some(lang) = lang.filter(|_| says.as_string().is_none()) {
        dict.insert(keys.lang, Object::String(lang.clone()));
        changed = true;
    }
    if changed {
        editor.put_stated(r, Object::Dict(dict));
    }
}

/// Has each element that is written in what holds it, in `kids`, which `holder`
/// holds, or in a `Document` of them, be an object of its own, as every one is
/// to be (Table 323). `made` is told each, with the headings in it that say no
/// level. Returns whether there was one in `kids`.
pub(super) fn make_objects(
    editor: &mut DocumentEditor,
    keys: &Keys,
    (holder, kids): (ObjRef, &mut [Kid]),
    made: &mut dyn FnMut(ObjRef, Vec<Heading>),
) -> bool {
    let mut changed = false;
    for kid in kids {
        let at = kid.value.as_objref();
        if let (Some(r), Some(within)) = (at, &mut kid.within) {
            kid.changed |= make_objects(editor, keys, (r, within), made);
        } else if kid.kind != Kind::Content && (at.is_none() || !kid.headings.is_empty()) {
            // One of a source's that says a page by its number is one by now.
            let at = at.unwrap_or_else(|| {
                let at = editor.allocate();
                let element = std::mem::replace(&mut kid.value, Object::Ref(at));
                editor.put_stated(at, element);
                at
            });
            made(at, std::mem::take(&mut kid.headings));
            hang(editor, keys, kid, holder, None);
            changed = true;
        }
    }
    changed
}

/// Writes what each `Document` in `kids` holds that is to hold something else
/// than it says.
pub(super) fn write_lists(editor: &mut DocumentEditor, keys: &Keys, kids: &[Kid]) {
    for kid in kids {
        let Some(within) = &kid.within else {
            continue;
        };
        write_lists(editor, keys, within);
        let r = kid.value.as_objref().filter(|_| kid.changed);
        if let Some((r, Some(Object::Dict(mut dict)))) = r.map(|r| (r, editor.get(r))) {
            dict.insert(keys.k, list(within));
            editor.put_stated(r, Object::Dict(dict));
        }
    }
}

/// `kids`, as what holds them says them.
pub(super) fn list(kids: &[Kid]) -> Object {
    Object::Array(kids.iter().map(|kid| kid.value.clone()).collect())
}
