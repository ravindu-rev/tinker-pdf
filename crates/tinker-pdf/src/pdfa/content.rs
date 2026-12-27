//! The content-stream walk the font and colour groups both need.
//!
//! # Why this is a module and not two scans
//!
//! Two ISO 19005 clause families are about what a page *does* rather than
//! about what the file *contains*: fonts, because 6.3 constrains fonts "used
//! for rendering", and colour, because 6.2.3.3 constrains device colour spaces
//! that are used. Both need the same walk — every page's content, the form
//! XObjects it invokes, the appearance streams its annotations carry, with the
//! resource dictionary in scope and the text state tracked through `q` and `Q`
//! — and differ only in which operators they care about.
//!
//! Written twice, the two would drift, and the drift would be invisible: a
//! form-XObject cycle guard fixed on one side and not the other is a hang
//! nobody sees until a hostile file finds it. So the walk is here and the
//! groups are visitors over it.
//!
//! # What this is not
//!
//! Not an interpreter. It tracks the text rendering mode and the selected font
//! and nothing else: no matrices, no clipping, no colour state. A rule that
//! needed the current transformation matrix would need
//! `tinker_pdf_content::interpret` and a `Device`, which is a renderer, and a
//! validator that rendered every file to answer a question about a name would
//! be paying for a picture nobody looks at.
//!
//! # How far it goes
//!
//! To the last page, unless the pages read more than the verdict has room for
//! ([`crate::judged`]): a validator is asked to run on untrusted input (ruling
//! 1), and a walk whose only bound is the file's own is a denial of service
//! with a clause number. What it did not get to it notes, the page it stopped
//! at and a stream or a form that it could not go into, so that no rule passes
//! what it was not shown.

use std::collections::{BTreeMap, BTreeSet};

use std::sync::Arc;
use tinker_pdf_content::{Token, Tokenizer, MAX_FORM_DEPTH, MAX_OPERANDS, MAX_SAVED_STATES};

use tinker_pdf_cos::appearance::streams_of;
use tinker_pdf_cos::pages::{self, Contents};
use tinker_pdf_cos::{CosDocument, Dict, Name, ObjRef, Object, Resolve};

use crate::copies::followed;
use crate::judged::{Judging, UnreachedPart};

/// The text rendering mode ISO 32000-1 9.3.6 gives to invisible text.
pub(crate) const RENDER_MODE_INVISIBLE: f64 = 3.0;

/// One operator, with everything a rule needs to judge it.
pub(crate) struct Op<'a> {
    /// The resource dictionary in scope, which is the stream's own or the one
    /// it inherited from the stream that invoked it (7.8.3).
    pub(crate) resources: Option<&'a Dict>,
    /// The operator's bytes, without a leading slash — `rg`, `Do`, `Tj`.
    pub(crate) operator: &'a [u8],
    /// The operands before it, in the order they were written, as many as the
    /// interpreter keeps ([`MAX_OPERANDS`]). It reads its own from their end, and
    /// what stands before those says nothing.
    pub(crate) operands: &'a [Token],
    /// The text rendering mode in force.
    pub(crate) mode: f64,
    /// The resource name the last `Tf` selected.
    pub(crate) font: Option<&'a [u8]>,
    /// The object whose content this is: the page for a page's own stream,
    /// the form XObject or appearance stream otherwise (ruling 10's object
    /// for a finding about an operator).
    pub(crate) container: ObjRef,
    /// The XObject that a `Do` draws, where its resources have one of the name.
    pub(crate) drawn: Option<XObject>,
    /// Which dictionary `resources` is.
    scope: Option<Scope>,
    judging: &'a Judging<'a>,
}

/// An XObject that content draws (8.8).
#[derive(Clone, Copy, Debug)]
pub(crate) struct XObject {
    pub(crate) object: ObjRef,
    pub(crate) kind: XObjectKind,
}

/// What an XObject says that it is, by its `/Subtype`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum XObjectKind {
    Form,
    Image,
    PostScript,
    /// Something that no table has.
    Other,
    /// Nothing: it has no `/Subtype`, or one that is no name.
    Unstated,
}

/// Which resource dictionary is in scope, so that two streams which read one
/// are told from two which each have their own. It tells them apart during one
/// walk and says nothing beyond it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Scope {
    /// One the page tree gives its pages, by where the walk holds it.
    Page(*const Dict),
    /// An object of its own that a form names.
    Object(ObjRef),
    /// One that stands in the form.
    Form(ObjRef),
}

/// A resource dictionary, and which one it is.
type Scoped<'a> = (&'a Dict, Scope);

impl Op<'_> {
    /// Which dictionary its resources are.
    pub(crate) fn scope(&self) -> Option<Scope> {
        self.scope
    }

    /// Its resources, and which dictionary they are.
    fn scoped(&self) -> Option<Scoped<'_>> {
        self.resources.zip(self.scope)
    }

    /// The last operand, when it is a name: what an operator that takes one reads.
    pub(crate) fn name(&self) -> Option<&[u8]> {
        match self.operands.last() {
            Some(Token::Name(name)) => Some(name),
            _ => None,
        }
    }
}

/// Calls `visit` for every operator of every content stream the document
/// renders: one walk of the page tree and each stream it decodes, counted into
/// `judging`'s tally when the validation is counting.
///
/// It is one of the verdict's walks ([`Judging::begin`]), and what `visit`
/// reads for itself it takes from the same.
pub(crate) fn walk(doc: &CosDocument, judging: &Judging<'_>, visit: &mut impl FnMut(&Op<'_>)) {
    judging.begin();
    let mut walker = Walker {
        doc,
        judging,
        page: 0,
        visited: BTreeSet::new(),
        deep: BTreeMap::new(),
        xobjects: Known::default(),
        states: Known::default(),
    };
    for page in &judging.pages(doc) {
        walker.page = page.index;
        walker.page(page, visit);
        if judging.is_spent() {
            judging.miss(UnreachedPart::Content, Some(page.index), None);
            break;
        }
    }
    for ((form, ..), page) in &walker.deep {
        judging.miss(UnreachedPart::Form, Some(*page), Some(*form));
    }
}

/// What the names of the resources of one kind stand for, each read once out of
/// each dictionary that gives them: content may name one as often as it is
/// long, and a dictionary of names is gone through for a name.
///
/// What is kept is as much as the document has of names that stand for
/// something. A name that is new to it counts as a look at one thing, whatever
/// comes of it.
pub(crate) struct Known<T> {
    met: BTreeMap<Table, BTreeMap<Vec<u8>, T>>,
}

impl<T> Default for Known<T> {
    fn default() -> Known<T> {
        Known {
            met: BTreeMap::new(),
        }
    }
}

/// The dictionary that gives the resources of one kind their names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Table {
    /// An object of its own, which any number of resource dictionaries name.
    Object(ObjRef),
    /// One that stands in a resource dictionary.
    In(Scope),
}

impl<T> Known<T> {
    /// What `op`'s resources of the kind `category` have under `name`, as `read`
    /// makes it of their entry the first time; `None` where they have no such
    /// entry, and where it makes nothing of it.
    pub(crate) fn of(
        &mut self,
        doc: &CosDocument,
        op: &Op<'_>,
        category: Name,
        name: &[u8],
        read: impl FnOnce(&Object) -> Option<T>,
    ) -> Option<&T> {
        self.within(doc, op.judging, op.scoped()?, (category, name), read)
    }

    /// [`Known::of`], in the resources `scoped`.
    fn within(
        &mut self,
        doc: &CosDocument,
        judging: &Judging<'_>,
        (resources, scope): Scoped<'_>,
        (category, name): (Name, &[u8]),
        read: impl FnOnce(&Object) -> Option<T>,
    ) -> Option<&T> {
        let stated = resources.get(category)?;
        let table = match doc.object_named(stated) {
            Some(object) => Table::Object(object),
            None => Table::In(scope),
        };
        let names = self.met.entry(table).or_default();
        if !names.contains_key(name) {
            if !judging.looks() {
                return None;
            }
            let mut held = None;
            let table = followed(doc, stated, &mut held).as_dict()?;
            let entry = table.get(doc.name_table().lookup(name)?)?;
            names.insert(name.to_vec(), read(entry)?);
        }
        names.get(name)
    }

    /// Each that there is, by each name it has. The order is that of the walk's
    /// own tables and says nothing of the document.
    fn each(&self) -> impl Iterator<Item = (&[u8], &T)> {
        let tables = self.met.values();
        tables.flat_map(|names| names.iter().map(|(name, known)| (name.as_slice(), known)))
    }
}

/// The dictionaries the content names among its resources of one kind, each of
/// them once.
///
/// Any resource but a stream may stand in the resource dictionary itself
/// (7.3.10), and has no number of its own there. Such a one is told by the
/// dictionary it stands in and the name it has there, and what is found wrong
/// with it names the object whose content first used it.
#[derive(Default)]
pub(crate) struct Named {
    /// Those that are objects of their own.
    objects: BTreeSet<ObjRef>,
    /// Those that are not, in the order the walk met them, each with the object
    /// whose content it was met in.
    within: Vec<(Dict, ObjRef)>,
    /// What each name met so far stands for.
    met: Known<Which>,
}

/// One dictionary of a [`Named`]. The objects come before the others, in the
/// order of their numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Which {
    /// The object it is.
    Object(ObjRef),
    /// Its place among those that are none.
    Within(usize),
}

impl Named {
    /// Takes in what `op`'s resources of the kind `category` have under `name`,
    /// and says which one it is; `None` where that is no dictionary.
    pub(crate) fn meet(
        &mut self,
        doc: &CosDocument,
        op: &Op<'_>,
        category: Name,
        name: &[u8],
    ) -> Option<Which> {
        let Named {
            objects,
            within,
            met,
        } = self;
        let which = met.of(doc, op, category, name, |entry| {
            if let Some(object) = doc.object_named(entry) {
                doc.get(object).ok()?.as_dict()?;
                objects.insert(object);
                return Some(Which::Object(object));
            }
            within.push((entry.as_dict()?.clone(), op.container));
            Some(Which::Within(within.len() - 1))
        });
        which.copied()
    }

    /// Takes in the dictionary that is the object `object`.
    pub(crate) fn meet_object(&mut self, doc: &CosDocument, object: ObjRef) -> Option<Which> {
        doc.get(object).ok()?.as_dict()?;
        self.objects.insert(object);
        Some(Which::Object(object))
    }

    /// Every one of them that a dictionary of names has, by each name it has there. The order
    /// is that of the walk's own tables and says nothing of the document.
    pub(crate) fn by_name(&self) -> impl Iterator<Item = (&[u8], Which)> {
        self.met.each().map(|(name, which)| (name, *which))
    }

    /// Calls `visit` with every dictionary and the object a finding about it
    /// names, in the order of [`Which`].
    pub(crate) fn each(&self, doc: &CosDocument, mut visit: impl FnMut(&Dict, ObjRef)) {
        for object in &self.objects {
            self.read(doc, Which::Object(*object), &mut visit);
        }
        for (dict, container) in &self.within {
            visit(dict, *container);
        }
    }

    /// What stands for one of them where it is named: a reference to the object
    /// it is, or the dictionary itself.
    pub(crate) fn entry(&self, which: Which) -> Option<Object> {
        match which {
            Which::Object(object) => Some(Object::Ref(object)),
            Which::Within(place) => {
                let (dict, _) = self.within.get(place)?;
                Some(Object::Dict(dict.clone()))
            }
        }
    }

    /// What `read` makes of one of them and of the object a finding about it
    /// names.
    pub(crate) fn read<T>(
        &self,
        doc: &CosDocument,
        which: Which,
        read: impl FnOnce(&Dict, ObjRef) -> T,
    ) -> Option<T> {
        match which {
            Which::Object(object) => {
                let held = doc.get(object).ok()?;
                held.as_dict().map(|dict| read(dict, object))
            }
            Which::Within(place) => {
                let (dict, container) = self.within.get(place)?;
                Some(read(dict, *container))
            }
        }
    }
}

/// A form as it is drawn: by its object, with the resources of whoever draws it
/// where it has none of its own, and whether text it shows in the mode it is
/// drawn in is invisible. Drawn so again it says what it said.
type Drawn = (ObjRef, Option<Scope>, bool);

struct Walker<'a> {
    doc: &'a CosDocument,
    judging: &'a Judging<'a>,
    /// The page whose content is being walked, from 0.
    page: u32,
    /// The forms already entered, so one that invokes itself is walked once
    /// rather than until the depth bound.
    visited: BTreeSet<Drawn>,
    /// The forms that were met too deep to be entered and nowhere else yet,
    /// with the page that each was met on first.
    deep: BTreeMap<Drawn, u32>,
    /// The XObjects that are drawn.
    xobjects: Known<XObject>,
    /// The font that each graphics state selects, where it does.
    states: Known<Option<Vec<u8>>>,
}

impl Walker<'_> {
    /// One page: its content, and what its annotations look like.
    fn page(&mut self, page: &pages::Page, visit: &mut impl FnMut(&Op<'_>)) {
        if !self.judging.looks() {
            return;
        }
        let doc = self.doc;
        let resources = page
            .resources
            .as_ref()
            .map(|shared| (&**shared, Scope::Page(Arc::as_ptr(shared))));
        let mut read = 0;
        let parts = pages::contents(doc, page);
        let content = Contents::joined(doc, page.reference, parts, |part| {
            let data = self.judging.decoded(doc, part, Some(page.index));
            read += data.as_ref().map_or(0, Vec::len);
            data
        });
        // A part that the page names again is content again.
        let again = content.bytes.len().saturating_sub(read);
        if !self.judging.takes(again) {
            return;
        }
        // One that there is no room for beside the parts before it.
        let left = content.parts.iter().find(|(_, span)| span.is_none());
        if let Some((part, _)) = left.filter(|_| content.is_cut) {
            let (page, part) = (Some(page.index), Some(*part));
            self.judging.miss(UnreachedPart::Stream, page, part);
        }
        self.stream(&content.bytes, page.reference, resources, 0, 0.0, visit);

        // 12.5.5: an annotation's appearance stream is drawn by the reader and
        // is as much a rendering of the file as the page's own content. A
        // widget whose `/N` is a sub-dictionary of states has one stream per
        // state and every one of them can be shown.
        let Ok(page_dict) = doc.get(page.reference) else {
            return;
        };
        let Some(page_dict) = page_dict.as_dict() else {
            return;
        };
        let annots = doc.resolve_key(page_dict, doc.intern(b"Annots"));
        for annot in annots.as_array().unwrap_or_default() {
            if !self.judging.looks() {
                return;
            }
            let annot = doc.resolve(annot);
            let Some(annot) = annot.as_dict() else {
                continue;
            };
            let appearance = doc.resolve_key(annot, doc.intern(b"AP"));
            let Some(appearance) = appearance.as_dict() else {
                continue;
            };
            for (_, slot) in appearance.entries() {
                self.appearance(slot, resources, visit);
            }
        }
    }

    /// One `/AP` slot, which is either a stream or a dictionary of states.
    fn appearance(
        &mut self,
        slot: &Object,
        inherited: Option<Scoped<'_>>,
        visit: &mut impl FnMut(&Op<'_>),
    ) {
        for (_, stream) in streams_of(self.doc, slot) {
            if !self.judging.looks() {
                return;
            }
            self.form(stream, inherited, 0, 0.0, visit);
        }
    }

    /// One form XObject or appearance stream, with its own resources when it
    /// has them and the invoking stream's when it does not (7.8.3).
    fn form(
        &mut self,
        reference: ObjRef,
        inherited: Option<Scoped<'_>>,
        depth: u32,
        mode: f64,
        visit: &mut impl FnMut(&Op<'_>),
    ) {
        let Ok(object) = self.doc.get(reference) else {
            return;
        };
        let Some(stream) = object.as_stream() else {
            return;
        };
        let mut held = None;
        let own = stream.dict.get(Name::RESOURCES).and_then(|stated| {
            let scope = match self.doc.object_named(stated) {
                Some(object) => Scope::Object(object),
                None => Scope::Form(reference),
            };
            let dict = followed(self.doc, stated, &mut held).as_dict()?;
            Some((dict, scope))
        });
        let lent = inherited.filter(|_| own.is_none()).map(|(_, scope)| scope);
        let drawn = (reference, lent, mode == RENDER_MODE_INVISIBLE);
        if depth > MAX_FORM_DEPTH {
            let is_known = self.visited.contains(&drawn) || self.deep.contains_key(&drawn);
            if !is_known && self.judging.looks() {
                self.deep.insert(drawn, self.page);
            }
            return;
        }
        if self.visited.contains(&drawn) || !self.judging.looks() {
            return;
        }
        self.visited.insert(drawn);
        self.deep.remove(&drawn);
        let page = Some(self.page);
        let Some(bytes) = self.judging.decoded(self.doc, reference, page) else {
            return;
        };
        self.stream(&bytes, reference, own.or(inherited), depth, mode, visit);
    }

    /// The XObject that the resources `scoped` have under `name`: a stream, and so
    /// an object of its own (7.3.8).
    fn xobject(&mut self, scoped: Scoped<'_>, name: &[u8]) -> Option<XObject> {
        let doc = self.doc;
        let read = |entry: &Object| {
            let object = doc.stream_named(entry)?;
            let held = doc.get(object).ok()?;
            let subtype = doc.resolve_key(&held.as_stream()?.dict, doc.intern(b"Subtype"));
            let subtype = subtype.as_name().and_then(|name| doc.name_bytes(name));
            let kind = match subtype.as_deref() {
                Some(b"Form") => XObjectKind::Form,
                Some(b"Image") => XObjectKind::Image,
                Some(b"PS") => XObjectKind::PostScript,
                Some(_) => XObjectKind::Other,
                None => XObjectKind::Unstated,
            };
            Some(XObject { object, kind })
        };
        let named = (Name::XOBJECT, name);
        let known = self.xobjects.within(doc, self.judging, scoped, named, read);
        known.copied()
    }

    /// Tokenizes one content stream, tracking the text state.
    ///
    /// The rendering mode is **carried into a form XObject**, because 8.10.1
    /// makes a form's content part of the invoking stream's rendering rather
    /// than a fresh one: a form invoked while mode 3 is in force paints
    /// nothing either.
    fn stream(
        &mut self,
        bytes: &[u8],
        container: ObjRef,
        scoped: Option<Scoped<'_>>,
        depth: u32,
        start_mode: f64,
        visit: &mut impl FnMut(&Op<'_>),
    ) {
        let (resources, scope) = scoped.unzip();

        let mut tokenizer = Tokenizer::new(bytes);
        let mut operands: Vec<Token> = Vec::new();
        let mut mode = start_mode;
        let mut font: Option<Vec<u8>> = None;
        // 8.4.2: `q` and `Q` save and restore the whole graphics state, and
        // 9.3 puts the text font and the text rendering mode in it. As many are
        // open as the interpreter has of one stream.
        let mut saved: Vec<(f64, Option<Vec<u8>>)> = Vec::new();

        while let Some(token) = tokenizer.next_token() {
            if self.judging.is_spent() {
                return;
            }
            let Token::Operator(operator) = &token else {
                operands.push(token);
                if operands.len() >= 2 * MAX_OPERANDS {
                    operands.drain(..operands.len() - MAX_OPERANDS);
                }
                continue;
            };
            match operator.as_slice() {
                b"q" if saved.len() < MAX_SAVED_STATES => saved.push((mode, font.clone())),
                b"Q" => {
                    if let Some((old_mode, old_font)) = saved.pop() {
                        mode = old_mode;
                        font = old_font;
                    }
                }
                b"Tf" => {
                    if let [.., Token::Name(name), Token::Number(_)] = operands.as_slice() {
                        font = Some(name.clone());
                    }
                }
                // 8.4.5: a graphics state that sets `/Font [font size]`
                // selects the text font as `Tf` does, under the name the
                // interpreter gives it (`fonts::state_font`).
                b"gs" => {
                    if let (Some(Token::Name(name)), Some(scoped)) = (operands.last(), scoped) {
                        let named = (Name::EXT_G_STATE, name.as_slice());
                        let state = |_: &Object| {
                            let selected = crate::fonts::font_of_state(self.doc, scoped.0, name);
                            Some(selected.map(|(font, _)| font))
                        };
                        let known = &mut self.states;
                        let known = known.within(self.doc, self.judging, scoped, named, state);
                        if let Some(Some(selected)) = known {
                            font = Some(selected.clone());
                        }
                    }
                }
                b"Tr" => {
                    if let Some(Token::Number(value)) = operands.last() {
                        mode = *value;
                    }
                }
                // 8.9.7: an inline image's data is not tokenizable, so it is
                // skipped at the byte level. A byte scan for `EI`, not a second
                // parser: the tokenizer keeps its own position and this moves
                // it past the picture.
                b"BI" => {
                    let consumed = skip_inline_image(tokenizer.rest());
                    let at = tokenizer.position() + consumed;
                    tokenizer.seek(at);
                }
                _ => {}
            }

            let drawn = match (operator.as_slice(), operands.last(), scoped) {
                (b"Do", Some(Token::Name(name)), Some(scoped)) => self.xobject(scoped, name),
                _ => None,
            };
            visit(&Op {
                resources,
                operator,
                operands: &operands,
                mode,
                font: font.as_deref(),
                container,
                drawn,
                scope,
                judging: self.judging,
            });
            if let Some(form) = drawn.filter(|drawn| drawn.kind == XObjectKind::Form) {
                self.form(form.object, scoped, depth + 1, mode, visit);
            }
            operands.clear();
        }
    }
}

/// How many bytes of `rest` an inline image occupies, up to and including its
/// `EI`.
///
/// The `EI` has to be delimited on both sides: the two bytes appear inside
/// compressed image data often enough that an undelimited match resumes
/// tokenizing in the middle of a picture.
pub(crate) fn skip_inline_image(rest: &[u8]) -> usize {
    let mut i = 0usize;
    while i + 1 < rest.len() {
        if rest[i] == b'E' && rest[i + 1] == b'I' {
            let before = i == 0
                || rest
                    .get(i - 1)
                    .is_some_and(|b| b.is_ascii_whitespace() || *b == 0);
            let after = rest
                .get(i + 2)
                .is_none_or(|b| b.is_ascii_whitespace() || *b == 0);
            if before && after {
                return i + 2;
            }
        }
        i += 1;
    }
    rest.len()
}
