//! The elements of the structure tree that say something of the text an edit changes, and
//! the objects that have them say it of the new one (`docs/design/text-editing.md`, "What
//! states the text").

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use tinker_pdf_cos::{Dict, Name, ObjRef, Object, PdfString, Resolve};
use tinker_pdf_shape::bidi::BaseDirection;

use super::claims::{numbered_in, Claimed, Claims, Sequence, Shown};
use super::plan::drawn_by;
use super::setting::text_string;
use super::statements::{gather, restated, Around, Arounds, Changed, Key, Runs, Says};
use super::PageObjects;
use crate::copies::{followed, value, Copies};
use crate::structure::writing_mode;
use crate::DocumentEditor;

/// The structure tree over text of a page, as an editor has it.
pub(super) struct Elements<'p> {
    editor: &'p DocumentEditor,
    page: &'p PageObjects,
    claims: &'p Claims,
    /// The numbered sequences the page shows, and what claims each.
    pub(super) shown: Shown,
    pub(super) claimed: BTreeMap<Sequence, Claimed>,
    /// Which of the kids of an element, or of none for the root of the tree, are elements
    /// written there.
    inline: RefCell<BTreeMap<Option<usize>, Rc<[usize]>>>,
    /// What may still be read of what they say.
    copies: RefCell<Copies>,
    /// Which way some are to say their text goes.
    goes: BTreeMap<usize, BaseDirection>,
}

/// What an element, or the root of the tree, is written again for.
#[derive(Default)]
struct Anew {
    says: Says,
    goes: Option<BaseDirection>,
    /// The elements written inside it that are to be other than they are, by which of all
    /// those each is.
    inline: BTreeMap<usize, usize>,
}

/// Elements to be written again, by their places, and the root of the tree by none.
type Again = BTreeMap<Option<usize>, Anew>;

impl<'p> Elements<'p> {
    /// Those over what `runs` show of `page`, as `editor` has them, some of which are to say
    /// that their text goes as `goes` has it; `None` where none does and none says anything
    /// of what is shown. The structure tree is read for that where it has been, `by_tree`,
    /// or the parent tree says that one may.
    pub(super) fn over(
        page: &'p PageObjects,
        editor: &'p DocumentEditor,
        runs: &Runs,
        by_tree: bool,
        goes: BTreeMap<usize, BaseDirection>,
    ) -> Option<Elements<'p>> {
        if runs.is_empty() {
            return None;
        }
        let shown = Shown::on(page);
        let sequences = runs.iter().flat_map(|(path, runs)| {
            let objects = drawn_by(page, path).unwrap_or_default();
            let objects = runs.keys().filter_map(|run| objects.get(*run));
            objects.filter_map(|run| shown.around(run))
        });
        let sequences = crate::sort::set(sequences);
        let source = &page.source;
        if !by_tree && !source.shared.may_say(source.page.reference, &sequences) {
            return None;
        }
        let elements = Elements::of(page, editor, shown, goes);
        let runs = runs.iter();
        let runs = runs.flat_map(|(path, runs)| runs.keys().map(move |run| (&**path, *run)));
        let is_said = elements.around(runs).values().any(Around::is_said);
        (is_said || !elements.goes.is_empty()).then_some(elements)
    }

    /// Those of the whole of `page`, as `editor` has them.
    pub(super) fn on(page: &'p PageObjects, editor: &'p DocumentEditor) -> Elements<'p> {
        Elements::of(page, editor, Shown::on(page), BTreeMap::new())
    }

    fn of(
        page: &'p PageObjects,
        editor: &'p DocumentEditor,
        shown: Shown,
        goes: BTreeMap<usize, BaseDirection>,
    ) -> Elements<'p> {
        let claims = page.source.claims();
        let most = crate::limits::of(editor.document())
            .reading
            .max_structure_bytes;
        Elements {
            editor,
            page,
            claims,
            claimed: claims.on(page.index(), &shown.all()),
            shown,
            inline: RefCell::default(),
            copies: RefCell::new(Copies::new(most)),
            goes,
        }
    }

    /// The sequence the run at `run` of the stream at `path` stands in that is claimed, and
    /// what claims it.
    fn claimed(&self, path: &[usize], run: usize) -> Option<(Sequence, Claimed)> {
        let sequence = self.shown.around(drawn_by(self.page, path)?.get(run)?)?;
        Some((sequence, *self.claimed.get(&sequence)?))
    }

    /// Those around each of `runs`, a run by the stream it is in and its place there.
    fn around<'r>(&self, runs: impl Iterator<Item = (&'r [usize], usize)>) -> Arounds {
        let mut all = Arounds::new();
        for (path, run) in runs {
            let claimed = self.claimed(path, run);
            if let Some(at) = claimed.and_then(|(_, claimed)| claimed.element) {
                gather(&mut all, at, |at| self.read(at));
            }
        }
        all
    }

    /// What the element at `at` says, and the one around it.
    fn read(&self, at: usize) -> Option<Around> {
        let own = self.claims.element(at)?;
        let says = self.dict(Some(at), &mut |dict| {
            let text = |key: Key| {
                let mut copies = self.copies.borrow_mut();
                copies.text(self.editor, dict, key.name())
            };
            Some(Key::ALL.map(text))
        });
        Some(Around {
            around: own.around,
            says: says.unwrap_or_default(),
            is_whole: own.is_on_one_page,
        })
    }

    /// Whether the element at `at` has a writing mode of its own: one it states, or a class
    /// it is of does (14.7.6).
    pub(super) fn has_writing_mode(&self, at: usize) -> bool {
        let editor = self.editor;
        let mode = self.dict(None, &mut |root| {
            let mut held = None;
            let classes = value(editor, root, b"ClassMap", &mut held);
            let classes = classes.and_then(Object::as_dict);
            self.dict(Some(at), &mut |own| writing_mode(editor, own, classes))
        });
        mode.is_some()
    }

    /// What `read` makes of the dictionary of `element`, or of the root of the tree.
    fn dict<T>(
        &self,
        element: Option<usize>,
        read: &mut dyn FnMut(&Dict) -> Option<T>,
    ) -> Option<T> {
        let mut held = None;
        let Some(at) = element else {
            let catalog = self.editor.catalog()?;
            let root = value(self.editor, &catalog, b"StructTreeRoot", &mut held)?;
            return read(root.as_dict()?);
        };
        let own = self.claims.element(at)?;
        if let Some(reference) = own.reference {
            let object = self.editor.resolve(&Object::Ref(reference));
            return read(object.as_dict()?);
        }
        self.dict(own.around, &mut |around| {
            let place = *self.inline(own.around, around).get(own.nth)?;
            let mut held = None;
            let kid = match value(self.editor, around, b"K", &mut held)? {
                Object::Array(kids) => kids.get(place)?,
                one => one,
            };
            read(kid.as_dict()?)
        })
    }

    /// Which of the kids of `element`, whose dictionary is `dict`, are elements written
    /// there: every dictionary but one that names marked content or an object is (14.7.4.2,
    /// 14.7.4.3).
    fn inline(&self, element: Option<usize>, dict: &Dict) -> Rc<[usize]> {
        if let Some(known) = self.inline.borrow().get(&element) {
            return Rc::clone(known);
        }
        let own = dict.get(self.editor.intern(b"K"));
        let mut held = None;
        let kids = own.map(|own| followed(self.editor, own, &mut held));
        let kids = match (own, kids) {
            (_, Some(Object::Array(kids))) => &kids[..],
            // One alone, which has an object of its own where it is a reference.
            (Some(one @ Object::Dict(_)), _) => std::slice::from_ref(one),
            _ => &[],
        };
        let [content, object] = [&b"MCR"[..], b"OBJR"].map(|name| self.editor.intern(name));
        let is_element = |kid: &Object| match kid {
            Object::Dict(dict) => {
                let kind = self.editor.resolve_key(dict, Name::TYPE);
                let kind = kind.as_name();
                kind != Some(content) && kind != Some(object)
            }
            _ => false,
        };
        let places = kids.iter().enumerate();
        let places = places.filter_map(|(at, kid)| is_element(kid).then_some(at));
        let places: Rc<[usize]> = places.collect();
        let mut known = self.inline.borrow_mut();
        Rc::clone(known.entry(element).or_insert(places))
    }

    /// The objects that have those which say something of the texts `changed` say it of what
    /// takes their place, each with what it is to be; `copied` are the forms that are drawn
    /// as copies then, by where they are.
    ///
    /// What an element claims in a form by the stream that is (14.7.4.2) it goes on claiming
    /// there and not in a copy, and what is drawn in several places it says of all of them:
    /// it is made to say something else only where each of them does.
    pub(super) fn restated(
        &self,
        changed: &[Changed],
        copied: &BTreeSet<Vec<usize>>,
    ) -> BTreeMap<ObjRef, Object> {
        let runs = || {
            let texts = changed.iter();
            texts.flat_map(|text| text.runs().map(|run| (&*text.path, run)))
        };
        // By which drawings of the stream it is numbered in each sequence changes.
        let mut places: BTreeMap<Sequence, BTreeSet<&[usize]>> = BTreeMap::new();
        for (path, run) in runs() {
            if let Some((sequence, _)) = self.claimed(path, run) {
                let place = numbered_in(self.page, path, sequence);
                places.entry(sequence).or_default().insert(place);
            }
        }
        let mut of: BTreeMap<(&[usize], usize), (usize, usize)> = BTreeMap::new();
        for (path, run) in runs() {
            let Some((sequence, claimed)) = self.claimed(path, run) else {
                continue;
            };
            let (Some(places), Some(element)) = (places.get(&sequence), claimed.element) else {
                continue;
            };
            let place = numbered_in(self.page, path, sequence);
            let is_first = places.first() == Some(&place);
            let is_all = places.len() == self.shown.times(sequence);
            let is_there = !claimed.names_stream || !copied.contains(place);
            if is_first && is_all && is_there {
                of.insert((path, run), (claimed.place, element));
            }
        }
        let of = |text: &Changed, run: usize| of.get(&(&*text.path, run)).copied();
        let mut changed: Vec<&Changed> = changed.iter().collect();
        crate::sort::by_key(&mut changed, |text| {
            let places = text.runs().filter_map(|run| of(text, run));
            places.map(|(place, _)| place).min()
        });
        let all = self.around(runs());
        let says = restated(&changed, &all, &|text, run| Some(of(text, run)?.1));
        self.written(says)
    }

    /// The objects that have each element of `says` say what that has for it, and each that
    /// is to say which way its text goes that.
    fn written(&self, says: BTreeMap<usize, Says>) -> BTreeMap<ObjRef, Object> {
        let mut anew = Again::new();
        for (element, says) in says {
            anew.entry(Some(element)).or_default().says = says;
        }
        for (element, goes) in &self.goes {
            anew.entry(Some(*element)).or_default().goes = Some(*goes);
        }
        // Those with an object of their own that say something else, or have one written
        // inside them that does.
        let mut owners: BTreeSet<Option<usize>> = BTreeSet::new();
        let elements: Vec<Option<usize>> = anew.keys().copied().collect();
        for element in elements {
            let mut at = element;
            while let Some((inner, own)) = at.and_then(|at| Some((at, self.claims.element(at)?))) {
                if own.reference.is_some() {
                    break;
                }
                let around = anew.entry(own.around).or_default();
                around.inline.insert(own.nth, inner);
                at = own.around;
            }
            owners.insert(at);
        }
        let mut out = BTreeMap::new();
        for owner in owners {
            let reference = owner.and_then(|at| self.claims.element(at)?.reference);
            // A stream is a dictionary as well, and one that an element is not made to be.
            if reference.is_some_and(|own| self.editor.stream_bytes(own).is_some()) {
                continue;
            }
            let with = self.dict(owner, &mut |dict| {
                let with = self.with(owner, dict, &anew, &mut out);
                (with != *dict).then_some(with)
            });
            let own = with.and_then(|with| match reference {
                Some(reference) => Some((reference, Object::Dict(with))),
                None => self.root(with),
            });
            out.extend(own);
        }
        out
    }

    /// The object that has `dict` for the root of the tree: the catalog where that has it
    /// written inside it.
    fn root(&self, dict: Dict) -> Option<(ObjRef, Object)> {
        let catalog = self.editor.catalog()?;
        let key = self.editor.intern(b"StructTreeRoot");
        if let Some(Object::Ref(root)) = catalog.get(key) {
            return Some((*root, Object::Dict(dict)));
        }
        let mut catalog = Dict::clone(&catalog);
        catalog.insert(key, Object::Dict(dict));
        let own = self.editor.trailer().get_ref(Name::ROOT)?;
        Some((own, Object::Dict(catalog)))
    }

    /// The dictionary `dict` of `element`, or of the root of the tree, with what `anew` has
    /// it say, and those written inside it; `out` gets what of it is an object of its own.
    fn with(
        &self,
        element: Option<usize>,
        dict: &Dict,
        anew: &Again,
        out: &mut BTreeMap<ObjRef, Object>,
    ) -> Dict {
        let Some(own) = anew.get(&element) else {
            return dict.clone();
        };
        let says = own.says.iter();
        let says = says.map(|(key, text)| (self.editor.intern(key.name()), text));
        let says: Vec<(Name, &Option<String>)> = says.collect();
        let kids = self.editor.intern(b"K");
        let mut with = Dict::with_capacity(dict.len() + 1);
        let attributes = self.editor.intern(b"A");
        let goes = own.goes.and_then(|goes| self.attributes(dict, goes));
        for (key, value) in dict.iter() {
            let value = match says.iter().find(|(own, _)| own == key) {
                // One that has nothing left to say leaves what it holds to speak for
                // itself.
                Some((_, text)) => match text.as_ref().filter(|text| !text.is_empty()) {
                    Some(text) => Object::String(PdfString::hex(text_string(text))),
                    None => continue,
                },
                None if *key == kids && !own.inline.is_empty() => {
                    let places = self.inline(element, dict);
                    let inline = own.inline.iter();
                    let inline = inline.filter_map(|(nth, at)| Some((*places.get(*nth)?, *at)));
                    self.kids(value, &crate::sort::map(inline), anew, out)
                }
                None => value.clone(),
            };
            with.insert(*key, value);
        }
        if let Some(goes) = goes {
            with.insert(attributes, goes);
        }
        with
    }

    /// The `/A` that has the element whose dictionary is `dict` say its text goes as `goes`
    /// has it (ISO 32000-2 14.8.5.4.2), after all the attributes it has; `None` where those
    /// are more than may still be copied.
    fn attributes(&self, dict: &Dict, goes: BaseDirection) -> Option<Object> {
        let editor = self.editor;
        let own = dict.get(editor.intern(b"A"));
        let mut held = None;
        let own = match own.map(|own| (own, followed(editor, own, &mut held))) {
            Some((_, Object::Array(own))) => &own[..],
            Some((_, Object::Null)) | None => &[],
            Some((own, _)) => std::slice::from_ref(own),
        };
        // What another element may have as well is written once more.
        if !self.copies.borrow_mut().charge(size_of_val(own)) {
            return None;
        }
        let way: &[u8] = match goes {
            BaseDirection::RightToLeft => b"RlTb",
            _ => b"LrTb",
        };
        let mut anew = Dict::with_capacity(2);
        anew.insert(editor.intern(b"O"), Object::Name(editor.intern(b"Layout")));
        let mode = editor.intern(b"WritingMode");
        anew.insert(mode, Object::Name(editor.intern(way)));
        // ISO 32000-2 14.7.6.3: attributes are of the element as its revision has it, the
        // first unless it says another.
        let revision = editor.resolve_key(dict, editor.intern(b"R")).as_int();
        let revision = revision.filter(|revision| *revision > 0);
        if own.is_empty() && revision.is_none() {
            return Some(Object::Dict(anew));
        }
        let mut all = own.to_vec();
        all.push(Object::Dict(anew));
        all.extend(revision.map(Object::Int));
        Some(Object::Array(all))
    }

    /// The `/K` `kids` with the elements `inline`, by which kid each is, as `anew` has them.
    fn kids(
        &self,
        kids: &Object,
        inline: &BTreeMap<usize, usize>,
        anew: &Again,
        out: &mut BTreeMap<ObjRef, Object>,
    ) -> Object {
        let mut each = |(place, kid): (usize, &Object)| match (inline.get(&place), kid) {
            (Some(at), Object::Dict(dict)) => Object::Dict(self.with(Some(*at), dict, anew, out)),
            _ => kid.clone(),
        };
        match kids {
            Object::Array(kids) => Object::Array(kids.iter().enumerate().map(each).collect()),
            Object::Ref(array) => {
                if let Object::Array(own) = &*self.editor.resolve(kids) {
                    let own = own.iter().enumerate().map(each).collect();
                    out.insert(*array, Object::Array(own));
                }
                kids.clone()
            }
            one => each((0, one)),
        }
    }
}
