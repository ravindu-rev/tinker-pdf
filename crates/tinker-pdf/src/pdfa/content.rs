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

use std::collections::{BTreeMap, BTreeSet};

use std::sync::Arc;
use tinker_pdf_content::{Token, Tokenizer, MAX_OPERANDS};

use tinker_pdf_cos::appearance::streams_of;
use tinker_pdf_cos::{CosDocument, Dict, Name, ObjRef, Object, Resolve};

use crate::copies::{followed, value};

/// How many pages the walk visits.
const MAX_PAGES: usize = 1 << 14;

/// How deep a form XObject may invoke another.
const MAX_FORM_DEPTH: u32 = 12;

/// How many streams the walk tokenizes in one document.
///
/// A validator is asked to run on untrusted input (ruling 1), and a walk whose
/// only bound is the file's own is a denial of service with a clause number.
const MAX_STREAMS: usize = 1 << 14;

/// How many tokens one content stream contributes before the walk moves on.
const MAX_TOKENS: usize = 1 << 22;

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
    /// Which dictionary `resources` is.
    scope: Option<Scope>,
}

/// Which resource dictionary is in scope, so that two streams which read one
/// are told from two which each have their own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Scope {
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
/// `work` when the validation is counting.
pub(crate) fn walk(
    doc: &CosDocument,
    work: Option<&Arc<crate::stats::Work>>,
    visit: &mut impl FnMut(&Op<'_>),
) {
    let mut walker = Walker {
        doc,
        work,
        streams: MAX_STREAMS,
        visited: BTreeSet::new(),
    };
    for page in &crate::stats::pages_upto(doc, MAX_PAGES, work) {
        let resources = page
            .resources
            .as_ref()
            .map(|shared| (&**shared, Scope::Page(Arc::as_ptr(shared))));
        let content = crate::stats::content(doc, page, work);
        walker.stream(&content, page.reference, resources, 0, 0.0, visit);

        // 12.5.5: an annotation's appearance stream is drawn by the reader and
        // is as much a rendering of the file as the page's own content. A
        // widget whose `/N` is a sub-dictionary of states has one stream per
        // state and every one of them can be shown.
        let Ok(page_dict) = doc.get(page.reference) else {
            continue;
        };
        let Some(page_dict) = page_dict.as_dict() else {
            continue;
        };
        let annots = doc.resolve_key(page_dict, doc.intern(b"Annots"));
        let Some(annots) = annots.as_array() else {
            continue;
        };
        for annot in annots.iter().take(MAX_STREAMS) {
            let annot = doc.resolve(annot);
            let Some(annot) = annot.as_dict() else {
                continue;
            };
            let appearance = doc.resolve_key(annot, doc.intern(b"AP"));
            let Some(appearance) = appearance.as_dict() else {
                continue;
            };
            for (_, slot) in appearance.entries() {
                walker.appearance(slot, resources, visit);
            }
        }
    }
}

/// The XObject a resource dictionary has under `name`: a stream, and so an
/// object of its own (7.3.8).
pub(crate) fn xobject(doc: &CosDocument, resources: &Dict, name: &[u8]) -> Option<ObjRef> {
    let mut held = None;
    let table = value(doc, resources, b"XObject", &mut held)?.as_dict()?;
    doc.stream_named(table.get(doc.intern(name))?)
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
    /// What each name met so far stands for in each dictionary of names.
    met: BTreeMap<Table, BTreeMap<Vec<u8>, Which>>,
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

/// The dictionary that gives the resources of one kind their names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Table {
    /// An object of its own, which any number of resource dictionaries name.
    Object(ObjRef),
    /// One that stands in a resource dictionary.
    In(Scope),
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
        let stated = op.resources?.get(category)?;
        let table = match doc.object_named(stated) {
            Some(object) => Table::Object(object),
            None => Table::In(op.scope?),
        };
        let met = self.met.get(&table).and_then(|names| names.get(name));
        if let Some(which) = met {
            return Some(*which);
        }
        let mut held = None;
        let entry = followed(doc, stated, &mut held)
            .as_dict()?
            .get(doc.intern(name))?;
        let which = match doc.object_named(entry) {
            Some(object) => self.meet_object(doc, object)?,
            None => {
                self.within.push((entry.as_dict()?.clone(), op.container));
                Which::Within(self.within.len() - 1)
            }
        };
        self.met
            .entry(table)
            .or_default()
            .insert(name.to_vec(), which);
        Some(which)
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
        let tables = self.met.values();
        tables.flat_map(|names| names.iter().map(|(name, which)| (name.as_slice(), *which)))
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

struct Walker<'a> {
    doc: &'a CosDocument,
    /// The validation's tally, when it is counting: each stream decoded counts.
    work: Option<&'a Arc<crate::stats::Work>>,
    /// How many more streams may be tokenized.
    streams: usize,
    /// Streams already entered, so a form that invokes itself is walked once
    /// rather than until the depth bound.
    visited: BTreeSet<ObjRef>,
}

impl Walker<'_> {
    /// One `/AP` slot, which is either a stream or a dictionary of states.
    fn appearance(
        &mut self,
        slot: &Object,
        inherited: Option<Scoped<'_>>,
        visit: &mut impl FnMut(&Op<'_>),
    ) {
        for (_, stream) in streams_of(self.doc, slot) {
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
        if depth > MAX_FORM_DEPTH || !self.visited.insert(reference) {
            return;
        }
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
        let Ok(bytes) = crate::stats::decoded(self.doc, reference, self.work) else {
            return;
        };
        self.stream(&bytes, reference, own.or(inherited), depth, mode, visit);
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
        if self.streams == 0 {
            return;
        }
        self.streams -= 1;
        let (resources, scope) = scoped.unzip();

        let mut tokenizer = Tokenizer::new(bytes);
        let mut operands: Vec<Token> = Vec::new();
        let mut mode = start_mode;
        let mut font: Option<Vec<u8>> = None;
        // 8.4.2: `q` and `Q` save and restore the whole graphics state, and
        // 9.3 puts the text font and the text rendering mode in it.
        let mut saved: Vec<(f64, Option<Vec<u8>>)> = Vec::new();
        let mut seen = 0usize;

        while let Some(token) = tokenizer.next_token() {
            seen += 1;
            if seen > MAX_TOKENS {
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
                b"q" => saved.push((mode, font.clone())),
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
                    if let (Some(Token::Name(name)), Some(resources)) = (operands.last(), resources)
                    {
                        if let Some((selected, _)) =
                            crate::fonts::font_of_state(self.doc, resources, name)
                        {
                            font = Some(selected);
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

            visit(&Op {
                resources,
                operator,
                operands: &operands,
                mode,
                font: font.as_deref(),
                container,
                scope,
            });

            if operator.as_slice() == b"Do" {
                if let (Some(Token::Name(name)), Some(resources)) = (operands.last(), resources) {
                    if let Some(reference) = xobject(self.doc, resources, name) {
                        let is_form = self
                            .doc
                            .get(reference)
                            .ok()
                            .and_then(|object| {
                                object.as_stream().map(|stream| {
                                    self.doc
                                        .resolve_key(&stream.dict, self.doc.intern(b"Subtype"))
                                        .as_name()
                                        .and_then(|name| self.doc.name_bytes(name))
                                        .is_some_and(|name| name.as_ref() == b"Form")
                                })
                            })
                            .unwrap_or(false);
                        if is_form {
                            self.form(reference, scoped, depth + 1, mode, visit);
                        }
                    }
                }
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
