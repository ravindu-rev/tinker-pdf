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
//! and nothing else: no matrices, no clipping, no colour state. Both go on into
//! a form that is drawn (8.10.1). A rule that needed the current transformation
//! matrix would need `tinker_pdf_content::interpret` and a `Device`, which is a
//! renderer, and a validator that rendered every file to answer a question
//! about a name would be paying for a picture nobody looks at.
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
use std::rc::Rc;

use std::sync::Arc;
use tinker_pdf_content::{Token, Tokenizer, MAX_SAVED_STATES};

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
    /// interpreter keeps ([`crate::ContentLimits::max_operands`]). It reads its
    /// own from their end, and what stands before those says nothing.
    pub(crate) operands: &'a [Token],
    /// The text rendering mode in force.
    pub(crate) mode: f64,
    /// The font in force, which the stream may have from the one that draws it.
    font: Option<&'a TextFont<'a>>,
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

/// A font that content selected: the name it did it by, and the resources that
/// have it under that name. They are those of the stream that selected it, and
/// not those of a form that is drawn with it, which may have another by that
/// name or none (7.8.3, 8.10.1).
#[derive(Clone)]
struct TextFont<'a> {
    name: Rc<[u8]>,
    scoped: Option<Scoped<'a>>,
}

/// Which font it is, for telling whether a form was drawn with it before.
type FontKey = (Option<Scope>, Rc<[u8]>);

impl TextFont<'_> {
    fn key(&self) -> FontKey {
        (self.scoped.map(|(_, scope)| scope), Rc::clone(&self.name))
    }
}

/// What of the graphics state is tracked: the text rendering mode and the text
/// font (9.3.1).
#[derive(Clone, Default)]
struct Text<'a> {
    mode: f64,
    font: Option<TextFont<'a>>,
    /// Whether the font is the one the stream began with, or none: nothing in it
    /// has selected another.
    is_lent: bool,
}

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
        visited: BTreeMap::new(),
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
    for ((form, font), page) in &walker.deep {
        // It may have been entered elsewhere, not so deep.
        if walker.said(form, font).is_none() {
            judging.miss(UnreachedPart::Form, Some(*page), Some(form.0));
        }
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
        self.meet_in(doc, op, op.scoped()?, (category, name))
    }

    /// Takes in the font that `op` is met with, and says which one it is: what
    /// the resources of the stream that selected it have under its name, or the
    /// object that a reserved name a graphics state gave spells
    /// (`fonts::reserved_reference`). `None` where that is no dictionary.
    pub(crate) fn meet_font(&mut self, doc: &CosDocument, op: &Op<'_>) -> Option<Which> {
        let font = op.font?;
        let met = font
            .scoped
            .and_then(|scoped| self.meet_in(doc, op, scoped, (Name::FONT, &font.name)));
        met.or_else(|| {
            let object = crate::fonts::reserved_reference(&font.name)?;
            doc.get(object).ok()?.as_dict()?;
            self.objects.insert(object);
            Some(Which::Object(object))
        })
    }

    /// [`Named::meet`], in the resources `scoped`.
    fn meet_in(
        &mut self,
        doc: &CosDocument,
        op: &Op<'_>,
        scoped: Scoped<'_>,
        named: (Name, &[u8]),
    ) -> Option<Which> {
        let Named {
            objects,
            within,
            met,
        } = self;
        let which = met.within(doc, op.judging, scoped, named, |entry| {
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
/// drawn in is invisible. Drawn so again it says what it said, but for the text
/// that it shows in the font it is drawn with ([`Walked`]).
type Drawn = (ObjRef, Option<Scope>, bool);

/// What is known of a form that was entered.
#[derive(Default)]
struct Walked {
    /// Whether it, or a form that it draws, shows text in the font that it is
    /// drawn with. Not said before it was gone through.
    shows_lent: bool,
    /// The fonts that it was drawn with when it was entered.
    fonts: BTreeSet<Option<FontKey>>,
}

struct Walker<'a> {
    doc: &'a CosDocument,
    judging: &'a Judging<'a>,
    /// The page whose content is being walked, from 0.
    page: u32,
    /// The forms already entered, so one that invokes itself is walked once
    /// rather than until the depth bound.
    visited: BTreeMap<Drawn, Walked>,
    /// The forms that were met too deep to be entered, each with the font that it
    /// was drawn with and the page that it was met on first.
    deep: BTreeMap<(Drawn, Option<FontKey>), u32>,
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
        let text = Text::default();
        self.stream(&content.bytes, page.reference, resources, 0, text, visit);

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
            self.form(stream, inherited, 0, &Text::default(), visit);
        }
    }

    /// Whether the form `drawn` shows text in the font that it is drawn with,
    /// where everything that it says when it is drawn with `font` was said.
    fn said(&self, drawn: &Drawn, font: &Option<FontKey>) -> Option<bool> {
        let walked = self.visited.get(drawn)?;
        let is_said = !walked.shows_lent || walked.fonts.contains(font);
        is_said.then_some(walked.shows_lent)
    }

    /// One form XObject or appearance stream, with its own resources when it
    /// has them and the invoking stream's when it does not (7.8.3), and with the
    /// text state that it is drawn in (8.10.1). Whether it shows text in the font
    /// of that.
    fn form(
        &mut self,
        reference: ObjRef,
        inherited: Option<Scoped<'_>>,
        depth: u32,
        text: &Text<'_>,
        visit: &mut impl FnMut(&Op<'_>),
    ) -> bool {
        let Ok(object) = self.doc.get(reference) else {
            return false;
        };
        let Some(stream) = object.as_stream() else {
            return false;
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
        let drawn = (reference, lent, text.mode == RENDER_MODE_INVISIBLE);
        let font = text.font.as_ref().map(TextFont::key);
        if let Some(shows_lent) = self.said(&drawn, &font) {
            return shows_lent;
        }
        if depth > crate::limits::of(self.doc).content.max_form_depth {
            let deep = (drawn, font);
            if !self.deep.contains_key(&deep) && self.judging.looks() {
                self.deep.insert(deep, self.page);
            }
            return false;
        }
        if !self.judging.looks() {
            return false;
        }
        self.visited.entry(drawn).or_default().fonts.insert(font);
        let page = Some(self.page);
        let Some(bytes) = self.judging.decoded(self.doc, reference, page) else {
            return false;
        };
        let text = Text {
            is_lent: true,
            ..text.clone()
        };
        let scoped = own.or(inherited);
        let shows_lent = self.stream(&bytes, reference, scoped, depth, text, visit);
        self.visited.entry(drawn).or_default().shows_lent |= shows_lent;
        shows_lent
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

    /// Tokenizes one content stream, tracking the text state from `text` on, and
    /// says whether it shows text in the font of that.
    ///
    /// The state is **carried into a form XObject**, because 8.10.1 makes a
    /// form's content part of the invoking stream's rendering rather than a
    /// fresh one: a form invoked while mode 3 is in force paints nothing
    /// either, and one that selects no font shows its text in the font that was
    /// selected where it is drawn.
    fn stream<'s>(
        &mut self,
        bytes: &[u8],
        container: ObjRef,
        scoped: Option<Scoped<'s>>,
        depth: u32,
        text: Text<'s>,
        visit: &mut impl FnMut(&Op<'_>),
    ) -> bool {
        let (resources, scope) = scoped.unzip();
        let selected = |name: &[u8]| TextFont {
            name: Rc::from(name),
            scoped,
        };

        let mut tokenizer = Tokenizer::new(bytes);
        let most = crate::limits::of(self.doc).content.max_operands;
        let mut operands: Vec<Token> = Vec::new();
        let mut text = text;
        let mut shows_lent = false;
        // 8.4.2: `q` and `Q` save and restore the whole graphics state, and
        // 9.3 puts the text font and the text rendering mode in it. As many are
        // open as the interpreter has of one stream.
        let mut saved: Vec<Text<'s>> = Vec::new();

        while let Some(token) = tokenizer.next_token() {
            if self.judging.is_spent() {
                return shows_lent;
            }
            let Token::Operator(operator) = &token else {
                operands.push(token);
                if operands.len() >= most.saturating_mul(2) {
                    operands.drain(..operands.len() - most);
                }
                continue;
            };
            match operator.as_slice() {
                b"q" if saved.len() < MAX_SAVED_STATES => saved.push(text.clone()),
                b"Q" => text = saved.pop().unwrap_or(text),
                b"Tf" => {
                    if let [.., Token::Name(name), Token::Number(_)] = operands.as_slice() {
                        text.font = Some(selected(name));
                        text.is_lent = false;
                    }
                }
                b"Tj" | b"TJ" | b"'" | b"\"" => shows_lent |= text.is_lent,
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
                        if let Some(Some(font)) = known {
                            text.font = Some(selected(font));
                            text.is_lent = false;
                        }
                    }
                }
                b"Tr" => {
                    if let Some(Token::Number(value)) = operands.last() {
                        text.mode = *value;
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
                mode: text.mode,
                font: text.font.as_ref(),
                container,
                drawn,
                scope,
                judging: self.judging,
            });
            if let Some(form) = drawn.filter(|drawn| drawn.kind == XObjectKind::Form) {
                let shows = self.form(form.object, scoped, depth + 1, &text, visit);
                shows_lent |= shows && text.is_lent;
            }
            operands.clear();
        }
        shows_lent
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
