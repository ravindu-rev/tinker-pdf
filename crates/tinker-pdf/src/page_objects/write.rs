//! Writing an edited page back. The edits are planned whole over what was
//! read, as replacements of spans of the page's content, and only then written:
//! each stream of `/Contents` whose bytes come out other than they were, and
//! nothing else.

use std::borrow::Cow;
use std::cell::{OnceCell, RefCell};
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;
use std::sync::{Arc, Mutex, PoisonError};

use tinker_pdf_content::objects::{self, StreamObjects, TextPlace, TextReads, TextRun};
use tinker_pdf_content::splice::{self, splice, Replacement, SpliceError};
use tinker_pdf_content::{write_operation, FontSource, Matrix, Token, MAX_SAVED_STATES};
use tinker_pdf_cos::pages::Contents;
use tinker_pdf_cos::{Dict, Name, ObjRef, Object, Resolve, StreamData};

use super::codes::{Codes, Lacks};
use super::read::{scope_of, Source};
use super::state::{self, Change};
use super::text::{self, Words};
use super::{
    remove, Applied, Edit, EditError, ObjectColor, ObjectId, ObjectKind, PageObjects, ShownGlyph,
};
use crate::redact::plain_stream_dict;
use crate::resources::PageResources;
use crate::{BlendMode, DocumentEditor};

/// Applies `edits` to the page `page` was read from.
///
/// The whole list applies or none of it does: it is planned over what was read
/// before anything is written, so a refusal leaves the editor as it was. Each
/// edit names its object as the page was read, whatever comes before it in the
/// list.
///
/// **What is written is what changed.** The content is spliced, every byte no
/// edit replaces copied as it is, and of the streams `/Contents` names each one
/// whose bytes come out as they were is left alone: an incremental save carries
/// the others and nothing else. A stream another page draws too is copied for
/// this one, whose `/Contents` then names the copy. Edits that change nothing
/// write nothing, and leave an untouched editor untouched.
///
/// The page is read again to edit it again: `page` says what it was, and
/// applying to a page that has changed since is refused.
///
/// # Errors
///
/// [`EditError`], naming what is refused.
pub fn apply(
    editor: &mut DocumentEditor,
    page: &PageObjects,
    edits: &[Edit],
) -> Result<Applied, EditError> {
    let source = &*page.source;
    if !Arc::ptr_eq(&editor.shared_document(), &source.shared.document) {
        return Err(EditError::OtherDocument);
    }
    unchanged(editor, source)?;
    let resources = editor.page_resources(source.page.reference);
    let mut scope = Scope::new(resources.unwrap_or_default());
    let mut rewrite = Rewrite::new(&source.read.page, &source.content.bytes);
    let resources = ReadScope::new(source);
    for (index, wanted) in wanted(page, edits)? {
        if wanted.removed {
            remove::remove(&mut rewrite, index)?;
            continue;
        }
        let Wanted { change, words, .. } = &wanted;
        if change.is_empty() && words.is_empty() {
            continue;
        }
        holds(index, change, editor, &scope, &resources)?;
        match &source.read.page.objects[index].kind {
            objects::ObjectKind::Text(run) => {
                let run = text::Run {
                    index,
                    run,
                    object: &page.objects()[index],
                    resources: &resources,
                };
                text::change(&mut rewrite, &run, change, words, editor, &mut scope)?;
            }
            _ => state::change(&mut rewrite, index, change, editor, &mut scope)?,
        }
    }
    write(editor, source, &rewrite.finish()?, &scope)
}

/// What an edit list asks of one object.
#[derive(Clone, Debug, Default)]
struct Wanted {
    removed: bool,
    change: Change,
    words: Words,
}

/// The resources a stream was read with, built where an edit first asks them
/// something of a font or a colour space.
pub(super) struct ReadScope<'s> {
    source: &'s Source,
    built: OnceCell<Arc<PageResources>>,
    /// Each font text was asked of, by its name there.
    codes: RefCell<BTreeMap<Vec<u8>, Codes>>,
}

impl<'s> ReadScope<'s> {
    fn new(source: &'s Source) -> ReadScope<'s> {
        ReadScope {
            source,
            built: OnceCell::new(),
            codes: RefCell::default(),
        }
    }

    pub(super) fn get(&self) -> &PageResources {
        let Source { shared, page, .. } = self.source;
        self.built.get_or_init(|| scope_of(shared, page))
    }

    /// `text` as a string of the font `name`, as [`Codes::encoded`] writes one:
    /// a font is read backwards once, however many runs are shown in it.
    pub(super) fn encoded(
        &self,
        text: &str,
        own: &[ShownGlyph],
        seen: bool,
        name: &[u8],
    ) -> Result<Vec<u8>, Lacks> {
        let resources = self.get();
        let mut read = self.codes.borrow_mut();
        let codes = match read.entry(name.to_vec()) {
            Entry::Occupied(codes) => codes.into_mut(),
            Entry::Vacant(place) => {
                let first = text.chars().next().unwrap_or_default();
                let (font, _) = resources.named_font(name).ok_or(Lacks::Code(first))?;
                place.insert(Codes::of(font))
            }
        };
        codes.encoded(text, own, seen, name, resources)
    }
}

/// Refuses a change that names a colour space or a pattern the page's resources
/// do not hold, or gives a space another number of components than it has.
fn holds(
    index: usize,
    change: &Change,
    editor: &DocumentEditor,
    scope: &Scope,
    resources: &ReadScope<'_>,
) -> Result<(), EditError> {
    for color in [&change.fill, &change.stroke].into_iter().flatten() {
        let ObjectColor::In {
            space,
            components,
            pattern,
        } = color
        else {
            continue;
        };
        let object = || ObjectId::from(index);
        let missing = |name: &[u8]| EditError::NoSuchResource {
            object: object(),
            name: name.to_vec(),
        };
        // 8.6.3: the device spaces, and a pattern space that states no other,
        // are named without a resource.
        let device = matches!(
            space.as_slice(),
            b"DeviceGray" | b"DeviceRGB" | b"DeviceCMYK" | b"Pattern"
        );
        if !device && scope.named(editor, b"ColorSpace", space).is_none() {
            return Err(missing(space));
        }
        if let Some(pattern) = pattern {
            if scope.named(editor, b"Pattern", pattern).is_none() {
                return Err(missing(pattern));
            }
            continue;
        }
        let wants = FontSource::color_components(resources.get(), space);
        if wants.is_some_and(|wants| wants != components.len()) {
            return Err(EditError::BadColor { object: object() });
        }
    }
    Ok(())
}

/// The resources a stream's names resolve in, as the editor has them, with what
/// the edits planned so far add.
#[derive(Clone, Debug, Default)]
pub(super) struct Scope {
    resources: Dict,
    changed: bool,
}

impl Scope {
    fn new(resources: Dict) -> Scope {
        Scope {
            resources,
            changed: false,
        }
    }

    /// What `name` is in `category`; `None` where nothing is.
    pub(super) fn named(
        &self,
        editor: &DocumentEditor,
        category: &[u8],
        name: &[u8],
    ) -> Option<Object> {
        let table = Resolve::resolve_key(editor, &self.resources, editor.intern(category));
        table.as_dict()?.get(editor.intern(name)).cloned()
    }

    /// The name of the font `font`: one the resources have for it, or a new
    /// one.
    pub(super) fn font(&mut self, editor: &DocumentEditor, font: Object) -> Vec<u8> {
        let table = Resolve::resolve_key(editor, &self.resources, Name::FONT);
        let named = table
            .as_dict()
            .and_then(|table| table.iter().find(|(_, entry)| *entry == font))
            .and_then(|(name, _)| editor.document().name_bytes(*name));
        match named {
            Some(name) => name.to_vec(),
            None => self.register(editor, b"Font", b"F", font),
        }
    }

    /// Names `object` in `category` under a new name beginning with `prefix`.
    fn register(
        &mut self,
        editor: &DocumentEditor,
        category: &[u8],
        prefix: &[u8],
        object: Object,
    ) -> Vec<u8> {
        self.changed = true;
        editor
            .name_resource(&mut self.resources, category, prefix, object)
            .unwrap_or_default()
    }

    /// The name of a graphics state that sets the blend mode to `mode` and
    /// nothing else: one the resources have, or a new one's.
    pub(super) fn blend(&mut self, editor: &DocumentEditor, mode: BlendMode) -> Vec<u8> {
        let wanted = mode.pdf_name();
        let table = Resolve::resolve_key(editor, &self.resources, editor.intern(b"ExtGState"));
        let sets_it = |entry: &Object| {
            let state = Resolve::resolve(editor, entry);
            state.as_dict().is_some_and(|state| {
                let only = state
                    .iter()
                    .all(|(key, _)| [Name::TYPE, editor.intern(b"BM")].contains(key));
                let mode = Resolve::resolve_key(editor, state, editor.intern(b"BM"));
                let mode = mode.as_name();
                only && mode == Some(editor.intern(wanted))
            })
        };
        let found = table
            .as_dict()
            .and_then(|table| table.iter().find(|(_, entry)| sets_it(entry)))
            .and_then(|(name, _)| editor.document().name_bytes(*name));
        if let Some(name) = found {
            return name.to_vec();
        }
        let mut state = Dict::new();
        state.insert(Name::TYPE, Object::Name(editor.intern(b"ExtGState")));
        state.insert(editor.intern(b"BM"), Object::Name(editor.intern(wanted)));
        self.register(editor, b"ExtGState", b"GS", Object::Dict(state))
    }
}

/// What `edits` ask of each object of the page's own content, by its place, less
/// what each already is. Of two edits that set one thing the later wins.
fn wanted(page: &PageObjects, edits: &[Edit]) -> Result<BTreeMap<usize, Wanted>, EditError> {
    let mut wanted: BTreeMap<usize, Wanted> = BTreeMap::new();
    for edit in edits {
        let object = edit.object().clone();
        if page.object(&object).is_none() {
            return Err(EditError::NoSuchObject { object });
        }
        let &[index] = object.path() else {
            return Err(EditError::InsideForm { object });
        };
        let asked = wanted.entry(index).or_default();
        if asked.removed {
            return Err(EditError::Removed { object });
        }
        let change = &mut asked.change;
        match edit {
            Edit::Remove { .. } => asked.removed = true,
            Edit::Matrix { matrix, .. } => {
                let [a, b, c, d, e, f] = *matrix;
                change.matrix = Some(Matrix { a, b, c, d, e, f });
            }
            Edit::Fill { color, .. } => change.fill = Some(color.clone()),
            Edit::Stroke { color, .. } => change.stroke = Some(color.clone()),
            Edit::Blend { mode, .. } => change.blend = Some(*mode),
            Edit::Dash { dashes, phase, .. } => change.dash = Some((dashes.clone(), *phase)),
            Edit::Text { text, .. } => asked.words.text = Some(text.clone()),
            Edit::Font { font, size, .. } => asked.words.font = Some((font.clone(), *size)),
        }
    }
    for (index, wanted) in &mut wanted {
        let Some(object) = page.objects().get(*index).filter(|_| !wanted.removed) else {
            continue;
        };
        if !wanted.change.is_writable() || !wanted.words.is_writable() {
            return Err(EditError::BadNumber {
                object: ObjectId::from(*index),
            });
        }
        wanted.change.settle(object);
        match &object.kind {
            ObjectKind::Text(run) => wanted.words.settle(run),
            _ if wanted.words.is_empty() => {}
            _ => {
                return Err(EditError::NotText {
                    object: ObjectId::from(*index),
                });
            }
        }
        // A run of no text is none.
        wanted.removed = wanted.words.text.as_deref() == Some("");
    }
    Ok(wanted)
}

/// One stream's content being rewritten: what stands in place of what in it.
pub(super) struct Rewrite<'r> {
    /// What it was read as, whose spans are of its bytes.
    pub(super) read: &'r StreamObjects,
    /// Its bytes.
    bytes: &'r [u8],
    /// What puts a text object's matrices back, before the operator there that
    /// reads one.
    places: BTreeMap<usize, Matrix>,
    /// The spans replaced, each with the object it is of.
    replaced: Vec<(usize, Replacement)>,
}

impl<'r> Rewrite<'r> {
    fn new(read: &'r StreamObjects, bytes: &'r [u8]) -> Rewrite<'r> {
        Rewrite {
            read,
            bytes,
            places: BTreeMap::new(),
            replaced: Vec::new(),
        }
    }

    /// What the object at `index` here is called.
    pub(super) fn id(&self, index: usize) -> ObjectId {
        ObjectId::from(index)
    }

    /// Puts `with` in place of `span`, which is of the object at `index`.
    pub(super) fn replace(&mut self, index: usize, span: Range<usize>, with: Vec<u8>) {
        self.replaced.push((index, Replacement { span, with }));
    }

    /// The bytes written at `span`.
    pub(super) fn written(&self, span: &Range<usize>) -> &'r [u8] {
        self.bytes.get(span.clone()).unwrap_or_default()
    }

    /// An operator that set part of a state, as it was written; `None` where
    /// the interpreter read less of it than that, and another reader more.
    pub(super) fn whole(&self, set: &objects::SetOperator) -> Option<&'r [u8]> {
        set.complete.then(|| self.written(&set.span))
    }

    /// Refuses a `q` round the object at `index` where the interpreter would
    /// not hold one open.
    pub(super) fn saves(&self, index: usize) -> Result<(), EditError> {
        let open = self.read.objects.get(index).map_or(0, |o| o.saves);
        if open < MAX_SAVED_STATES {
            return Ok(());
        }
        let object = self.id(index);
        Err(EditError::TooDeep { object })
    }

    pub(super) fn singular(&self, index: usize) -> EditError {
        let object = self.id(index);
        EditError::Singular { object }
    }

    pub(super) fn no_such_object(&self, index: usize) -> EditError {
        let object = self.id(index);
        EditError::NoSuchObject { object }
    }

    pub(super) fn entangled(&self, index: usize) -> EditError {
        let object = self.id(index);
        EditError::Entangled { object }
    }

    /// Where the operators after `run` first show from the pen and first move
    /// from the line matrix, as its text object leaves them. A run before any,
    /// or in one not kept whole, may be followed by either.
    pub(super) fn reads_after(&self, run: &TextRun) -> TextReads {
        let begun = |text: &objects::TextObject| text.begin.start < run.span.start;
        let texts = &self.read.texts;
        let text = texts.partition_point(begun).checked_sub(1);
        match text.and_then(|last| texts.get(last)).filter(|t| !t.cut) {
            Some(text) => text.reads_after(run.span.end),
            None => TextReads {
                pen: Some(run.span.end),
                line: Some(run.span.end),
            },
        }
    }

    /// Has what follows the run at `index` go on from `place`, the matrices no
    /// longer what the operators before it left them: the text matrix is put
    /// back where the next operator shows from it, and the line matrix where the
    /// next moves from it (9.4.2), each by a `Tm`, which sets both. What nothing
    /// reads is not put back.
    ///
    /// # Errors
    ///
    /// Where one place may read both and the two differ, which no `Tm` makes
    /// them.
    pub(super) fn put_back(
        &mut self,
        index: usize,
        reads: TextReads,
        place: &TextPlace,
    ) -> Result<(), EditError> {
        let at_once = reads.pen.is_some() && reads.pen == reads.line;
        if at_once && place.text != place.line {
            return Err(self.entangled(index));
        }
        if let Some(at) = reads.pen {
            self.places.insert(at, place.text);
        }
        if let Some(at) = reads.line {
            self.places.insert(at, place.line);
        }
        Ok(())
    }

    /// Every replacement, in the order of the stream: at one place what puts the
    /// matrices back first, then what stands for the operator that reads them.
    ///
    /// # Errors
    ///
    /// Where two objects' replacements are of one operator, which content that
    /// draws one inside another's path could ask.
    fn finish(self) -> Result<Vec<Replacement>, EditError> {
        let mut list: Vec<(usize, Replacement)> = self
            .places
            .iter()
            .map(|(at, matrix)| {
                let mut with = vec![b'\n'];
                write_matrix(&mut with, matrix, b"Tm");
                let span = *at..*at;
                (usize::MAX, Replacement { span, with })
            })
            .collect();
        list.extend(self.replaced.iter().cloned());
        crate::sort::by_key(&mut list, |(_, r)| (r.span.start, r.span.end));
        let mut end = 0;
        for (index, replacement) in &list {
            if replacement.span.start < end {
                return Err(self.entangled(*index));
            }
            end = replacement.span.end;
        }
        Ok(list
            .into_iter()
            .map(|(_, replacement)| replacement)
            .collect())
    }
}

/// `matrix` as an operator's six operands.
pub(super) fn write_matrix(out: &mut Vec<u8>, matrix: &Matrix, operator: &[u8]) {
    let Matrix { a, b, c, d, e, f } = *matrix;
    write_operation(out, &[a, b, c, d, e, f].map(Token::Number), operator);
}

/// Refuses a page the editor no longer has, or whose content is not what was
/// read: an edit made from an old reading would undo what has happened since.
fn unchanged(editor: &DocumentEditor, source: &Source) -> Result<(), EditError> {
    let page = source.page.reference;
    // Where it was, unless a page before it has come, gone or moved.
    let there = editor.page_ref(source.page.index) == Some(page);
    if !there && !editor.page_refs().contains(&page) {
        return Err(EditError::PageGone);
    }
    let streams = editor.page_contents(page);
    let read = &source.content.parts;
    if streams.len() != read.len() || streams.iter().zip(read).any(|(now, (was, _))| now != was) {
        return Err(EditError::Stale);
    }
    for (stream, span) in read {
        // What the editor has not written is the file's, as it was read.
        if editor.has_changed(*stream) {
            let was = span.clone().map(|span| &source.content.bytes[span]);
            if editor.stream_bytes(*stream).as_deref() != was {
                return Err(EditError::Stale);
            }
        }
    }
    Ok(())
}

/// How often the pages' `/Contents` name each stream, as an editor had them at
/// one revision.
///
/// Counted once for every page edited from one reading of a document: an apply
/// keeps it as the edits it makes leave it, and one that finds the editor
/// changed by anything else counts again.
#[derive(Debug, Default)]
pub(super) struct Uses(Mutex<Option<Counted>>);

/// The counts, and the revision of the editor they are of.
#[derive(Debug)]
struct Counted {
    revision: u64,
    named: HashMap<u32, usize>,
}

/// How often the pages name each stream, a page that stands in the document
/// twice counted once: both places draw one page.
fn named_streams(editor: &DocumentEditor) -> HashMap<u32, usize> {
    let mut pages = HashSet::new();
    let mut named = HashMap::new();
    for page in editor.page_refs() {
        if pages.insert(page.num) {
            for stream in editor.page_contents(page) {
                *named.entry(stream.num).or_insert(0) += 1;
            }
        }
    }
    named
}

/// Splices `replacements` into the page's content and puts each stream they
/// change, and the page with `scope` where the edits add to its resources.
fn write(
    editor: &mut DocumentEditor,
    source: &Source,
    replacements: &[Replacement],
    scope: &Scope,
) -> Result<Applied, EditError> {
    let Contents { bytes, parts } = &source.content;
    splice::check(bytes.len(), replacements).map_err(refused)?;
    // The streams that decode, which are the ones the content is made of.
    let drawn: Vec<(usize, Range<usize>)> = parts
        .iter()
        .enumerate()
        .filter_map(|(index, (_, span))| Some((index, span.clone()?)))
        .collect();
    let spans: Vec<Range<usize>> = drawn.iter().map(|(_, span)| span.clone()).collect();
    let own = split(&spans, replacements);
    let mut changed: Vec<(usize, Vec<u8>)> = Vec::new();
    for ((index, span), own) in drawn.iter().zip(&own) {
        let part = bytes.get(span.clone()).unwrap_or_default();
        if let Cow::Owned(bytes) = splice(part, own).map_err(refused)? {
            changed.push((*index, bytes));
        }
    }
    // A page that draws nothing has no stream to write into.
    let new: Vec<u8> = if drawn.is_empty() {
        replacements.iter().flat_map(|r| r.with.clone()).collect()
    } else {
        Vec::new()
    };
    if changed.is_empty() && new.is_empty() {
        return Ok(Applied::default());
    }

    let uses = &source.shared.uses;
    let mut uses = uses.0.lock().unwrap_or_else(PoisonError::into_inner);
    let mut named = match uses.take() {
        Some(kept) if kept.revision == editor.revision() => kept.named,
        _ => named_streams(editor),
    };
    let mut applied = Applied::default();
    let mut streams: Vec<ObjRef> = parts.iter().map(|(stream, _)| *stream).collect();
    let mut renamed = false;
    for (index, data) in changed {
        let Some(stream) = streams.get_mut(index) else {
            continue;
        };
        let dict = stream_dict(editor, *stream);
        // One that says it is an XObject as well may be drawn as one.
        let either = dict.contains_key(editor.intern(b"Subtype"));
        let used = named.entry(stream.num).or_insert(1);
        let dict = if *used > 1 || either {
            *used = used.saturating_sub(1);
            let copy = editor.allocate();
            editor.record_copy(copy, *stream);
            named.insert(copy.num, 1);
            *stream = copy;
            renamed = true;
            Dict::new()
        } else {
            plain_stream_dict(editor, &dict)
        };
        editor.put_stream(*stream, StreamData { dict, data });
        applied.written.push(*stream);
    }
    if !new.is_empty() {
        let stream = editor.allocate();
        let dict = Dict::new();
        editor.put_stream(stream, StreamData { dict, data: new });
        named.insert(stream.num, 1);
        streams.push(stream);
        applied.written.push(stream);
        renamed = true;
    }
    let page = source.page.reference;
    let named_anew = renamed || scope.changed;
    if let (true, Some(Object::Dict(mut dict))) = (named_anew, editor.get(page)) {
        if renamed {
            let contents = match streams.as_slice() {
                [stream] => Object::Ref(*stream),
                several => Object::Array(several.iter().copied().map(Object::Ref).collect()),
            };
            dict.insert(Name::CONTENTS, contents);
        }
        // Direct, and on this page alone: the dictionary it stands for may be
        // inherited from the page tree or shared with other pages (7.7.3.4).
        if scope.changed {
            dict.insert(Name::RESOURCES, Object::Dict(scope.resources.clone()));
        }
        editor.put(page, Object::Dict(dict));
        applied.written.push(page);
    }
    *uses = Some(Counted {
        revision: editor.revision(),
        named,
    });
    Ok(applied)
}

/// `replacements`, spans of the joined content, as each stream's own: the
/// streams stand at `spans` in it, apart by the line feed that joins them,
/// which is neither's.
///
/// What a replacement writes goes to the first stream its span holds a byte
/// of, and every other gives up what of the span is its own: an operator whose
/// operands end one stream and which begins the next is written in the first
/// and gone from the second. An insertion goes to the stream it stands in, or
/// ends.
fn split(spans: &[Range<usize>], replacements: &[Replacement]) -> Vec<Vec<Replacement>> {
    let mut own: Vec<Vec<Replacement>> = vec![Vec::new(); spans.len()];
    for Replacement { span, with } in replacements {
        let within = |part: &Range<usize>| {
            let at = |place: usize| place.clamp(part.start, part.end) - part.start;
            at(span.start)..at(span.end)
        };
        let first = spans.partition_point(|part| part.end <= span.start);
        let mut held = spans
            .iter()
            .enumerate()
            .skip(first)
            .take_while(|(_, part)| part.start < span.end)
            .peekable();
        if held.peek().is_none() {
            let before = spans.partition_point(|part| part.start <= span.start);
            let at = before.saturating_sub(1);
            if let (Some(part), Some(own)) = (spans.get(at), own.get_mut(at)) {
                own.push(Replacement {
                    span: within(part),
                    with: with.clone(),
                });
            }
            continue;
        }
        let mut with = Some(with.clone());
        for (index, part) in held {
            own[index].push(Replacement {
                span: within(part),
                with: with.take().unwrap_or_default(),
            });
        }
    }
    own
}

fn stream_dict(editor: &DocumentEditor, stream: ObjRef) -> Dict {
    editor
        .get(stream)
        .and_then(|object| object.as_dict().cloned())
        .unwrap_or_default()
}

fn refused(error: SpliceError) -> EditError {
    match error {
        SpliceError::TooLarge { bytes } => EditError::TooLarge { bytes },
        // The spans are of these bytes and apart, or this is not the reading
        // they were planned over.
        _ => EditError::Stale,
    }
}

#[cfg(test)]
mod tests {
    use super::super::Reader;
    use super::*;
    use tinker_pdf_cos::CosDocument;

    /// A document whose pages draw `pages`, each a list of the content streams
    /// it names by their place in `streams`, the first of them object 100.
    fn document(streams: &[&str], pages: &[&str]) -> DocumentEditor {
        let mut out =
            String::from("%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        let kids: Vec<String> = (0..pages.len())
            .map(|at| format!("{} 0 R", 3 + at))
            .collect();
        out += &format!(
            "2 0 obj\n<< /Type /Pages /Count {} /Kids [{}] /MediaBox [0 0 99 99] >>\nendobj\n",
            pages.len(),
            kids.join(" ")
        );
        for (at, contents) in pages.iter().enumerate() {
            out += &format!(
                "{} 0 obj\n<< /Type /Page /Parent 2 0 R {contents} >>\nendobj\n",
                3 + at
            );
        }
        for (at, stream) in streams.iter().enumerate() {
            out += &format!(
                "{} 0 obj\n<< /Length {} /Mine {at} >>\nstream\n{stream}\nendstream\nendobj\n",
                100 + at,
                stream.len()
            );
        }
        out += "trailer\n<< /Size 200 /Root 1 0 R >>\n%%EOF\n";
        DocumentEditor::new(Arc::new(
            CosDocument::open(out.into_bytes()).expect("it opens"),
        ))
    }

    fn stream(num: u32) -> ObjRef {
        ObjRef::new(num, 0)
    }

    /// A replacement of the first `from` in what page `index` draws.
    fn replacing(
        editor: &DocumentEditor,
        index: u32,
        from: &str,
        with: &str,
    ) -> (PageObjects, Vec<Replacement>) {
        let page = Reader::new(editor)
            .and_then(|reader| reader.page(index))
            .expect("the page reads");
        let content = &page.source.content.bytes;
        let at = content
            .windows(from.len())
            .position(|window| window == from.as_bytes())
            .expect("the page writes it");
        let replacement = Replacement {
            span: at..at + from.len(),
            with: with.as_bytes().to_vec(),
        };
        (page, vec![replacement])
    }

    fn text(editor: &DocumentEditor, num: u32) -> String {
        String::from_utf8(editor.stream_bytes(stream(num)).expect("a stream")).expect("ASCII")
    }

    /// **A replacement rewrites the stream it is in and no other**: each keeps
    /// its object, its dictionary's entries and its bytes; and one whose
    /// operands end one stream and whose operator begins the next rewrites
    /// both, what it writes going to the first.
    #[test]
    fn a_replacement_rewrites_only_its_own_part() {
        let parts = ["1 g 0 0 5 5 re f", "0 0 9 9", "re S 0 0 7 7 re f", "3 w"];
        let contents = ["/Contents [100 0 R 101 0 R 102 0 R 103 0 R]"];
        let mut editor = document(&parts, &contents);
        let (page, list) = replacing(&editor, 0, "0 0 5 5 re f", "0 0 6 6 re f");
        let applied =
            write(&mut editor, &page.source, &list, &Scope::default()).expect("it applies");
        assert_eq!(applied.written, [stream(100)]);
        assert_eq!(text(&editor, 100), "1 g 0 0 6 6 re f");
        for untouched in [101, 102, 103, 3] {
            assert!(!editor.has_changed(stream(untouched)), "{untouched}");
        }
        let Some(Object::Dict(dict)) = editor.get(stream(100)) else {
            panic!("a stream");
        };
        assert_eq!(dict.get_int(editor.intern(b"Mine")), Some(0));
        assert!(dict.get(Name::LENGTH).is_none(), "the save's to compute");

        // Across the line feed that joins them.
        let mut editor = document(&parts, &contents);
        let (page, list) = replacing(&editor, 0, "0 0 9 9\nre S", "1 1 8 8 re S");
        let applied =
            write(&mut editor, &page.source, &list, &Scope::default()).expect("it applies");
        assert_eq!(applied.written, [stream(101), stream(102)]);
        assert_eq!(text(&editor, 101), "1 1 8 8 re S");
        assert_eq!(text(&editor, 102), " 0 0 7 7 re f");
        assert!(!editor.has_changed(stream(100)) && !editor.has_changed(stream(103)));

        // A span that begins at the line feed is the stream's after it.
        let mut editor = document(&parts, &contents);
        let (page, list) = replacing(&editor, 0, "\n3 w", "\n4 w");
        let applied =
            write(&mut editor, &page.source, &list, &Scope::default()).expect("it applies");
        assert_eq!(applied.written, [stream(103)]);
        assert_eq!(text(&editor, 103), "\n4 w");
    }

    /// Nothing replaced, and a span replaced by its own bytes, write nothing.
    #[test]
    fn a_result_equal_to_what_was_read_writes_nothing() {
        let mut editor = document(&["1 g 0 0 5 5 re f"], &["/Contents 100 0 R"]);
        let (page, list) = replacing(&editor, 0, "1 g", "1 g");
        for list in [Vec::new(), list] {
            let applied =
                write(&mut editor, &page.source, &list, &Scope::default()).expect("it applies");
            assert_eq!(applied, Applied::default());
            assert!(!editor.is_dirty());
        }
    }

    /// A stream another page draws, or this one draws twice, is copied for the
    /// place edited: what else draws it draws what it did. The copy is recorded
    /// as one, and the stream nothing else draws any more is written where it is.
    #[test]
    fn a_stream_something_else_draws_is_copied() {
        let mut editor = document(
            &["1 g 0 0 5 5 re f", "0 0 7 7 re f"],
            &[
                "/Contents 100 0 R",
                "/Contents [100 0 R 101 0 R]",
                "/Contents 101 0 R",
            ],
        );
        let reader = Reader::new(&editor).expect("a reader");
        let first = reader.page(0).expect("a page");
        let second = reader.page(1).expect("a page");
        let grey = |page: &PageObjects| {
            let content = &page.source.content.bytes;
            assert!(content.starts_with(b"1 g"));
            vec![Replacement {
                span: 0..3,
                with: b"0.5 g".to_vec(),
            }]
        };
        let applied = write(&mut editor, &first.source, &grey(&first), &Scope::default())
            .expect("it applies");
        let page = stream(3);
        let [copy] = editor.page_contents(page)[..] else {
            panic!("one stream");
        };
        assert_eq!(applied.written, [copy, page]);
        assert_eq!(
            editor.stream_bytes(copy).as_deref(),
            Some(&b"0.5 g 0 0 5 5 re f"[..])
        );
        assert_eq!(editor.copies(), [(copy, stream(100))]);
        assert!(!editor.has_changed(stream(100)), "the second page draws it");

        // Which is now the only one that does.
        let applied = write(
            &mut editor,
            &second.source,
            &grey(&second),
            &Scope::default(),
        )
        .expect("it applies");
        assert_eq!(applied.written, [stream(100)]);
        assert_eq!(editor.page_contents(stream(4)), [stream(100), stream(101)]);

        let mut editor = document(&["1 g"], &["/Contents [100 0 R 100 0 R]"]);
        let page = Reader::new(&editor)
            .and_then(|reader| reader.page(0))
            .expect("a page");
        write(&mut editor, &page.source, &grey(&page), &Scope::default()).expect("it applies");
        let [copy, same] = editor.page_contents(stream(3))[..] else {
            panic!("two streams");
        };
        assert_eq!(same, stream(100));
        assert_eq!(editor.stream_bytes(copy).as_deref(), Some(&b"0.5 g"[..]));
    }

    /// A page with no content is given a stream, and one whose content does not
    /// decode keeps it beside the new one.
    #[test]
    fn a_page_with_no_content_is_given_a_stream() {
        let drawn = [Replacement {
            span: 0..0,
            with: b"\n1 g\n".to_vec(),
        }];
        for (contents, kept) in [("", vec![]), ("/Contents [2 0 R]", vec![stream(2)])] {
            let mut editor = document(&[], &[contents]);
            let page = Reader::new(&editor)
                .and_then(|reader| reader.page(0))
                .expect("a page");
            let applied =
                write(&mut editor, &page.source, &drawn, &Scope::default()).expect("it applies");
            let streams = editor.page_contents(stream(3));
            let (new, before) = streams.split_last().expect("a stream");
            assert_eq!(before, kept);
            assert_eq!(applied.written, [*new, stream(3)]);
            assert_eq!(editor.stream_bytes(*new).as_deref(), Some(&b"\n1 g\n"[..]));
        }
    }

    /// An edit from an old reading is refused, whatever changed the page since:
    /// an edit of its own, a stream written over, or another stream named.
    #[test]
    fn an_old_reading_is_refused() {
        let contents = ["/Contents 100 0 R", "/Contents 101 0 R"];
        let fresh = || document(&["1 g 0 0 5 5 re f", "2 w"], &contents);
        let read = |editor: &DocumentEditor| {
            Reader::new(editor)
                .and_then(|reader| reader.page(0))
                .expect("a page")
        };

        let mut editor = fresh();
        let page = read(&editor);
        assert_eq!(apply(&mut editor, &page, &[]), Ok(Applied::default()));
        let (_, list) = replacing(&editor, 0, "1 g", "0 g");
        write(&mut editor, &page.source, &list, &Scope::default()).expect("it applies");
        assert_eq!(apply(&mut editor, &page, &[]), Err(EditError::Stale));
        let again = read(&editor);
        assert_eq!(apply(&mut editor, &again, &[]), Ok(Applied::default()));

        let mut editor = fresh();
        let page = read(&editor);
        assert!(editor.append_content(0, b"1 w"));
        assert_eq!(apply(&mut editor, &page, &[]), Err(EditError::Stale));

        let mut editor = fresh();
        let page = read(&editor);
        assert!(editor.append_content(1, b"1 w"), "another page");
        assert_eq!(apply(&mut editor, &page, &[]), Ok(Applied::default()));
        assert!(editor.move_page(0, 1), "moved, it is the page it was");
        assert_eq!(apply(&mut editor, &page, &[]), Ok(Applied::default()));
        assert!(editor.delete_page(1));
        assert_eq!(apply(&mut editor, &page, &[]), Err(EditError::PageGone));

        let mut other = fresh();
        assert_eq!(apply(&mut other, &page, &[]), Err(EditError::OtherDocument));
    }

    /// The counts an apply keeps are the ones a count over the editor gives, so
    /// pages edited one after another are counted once between them.
    #[test]
    fn what_the_pages_share_is_counted_once() {
        let mut editor = document(
            &["1 g", "2 g", "3 g"],
            &[
                "/Contents [100 0 R 101 0 R]",
                "/Contents [100 0 R 102 0 R]",
                "",
            ],
        );
        let reader = Reader::new(&editor).expect("a reader");
        for index in 0..3 {
            let page = reader.page(index).expect("a page");
            let list = [Replacement {
                span: 0..page.source.content.bytes.len().min(1),
                with: b"0.5".to_vec(),
            }];
            write(&mut editor, &page.source, &list, &Scope::default()).expect("it applies");
            let uses = page.source.shared.uses.0.lock().expect("held");
            let kept = uses.as_ref().expect("counted");
            assert_eq!(kept.revision, editor.revision());
            for (stream, times) in &named_streams(&editor) {
                assert_eq!(
                    kept.named.get(stream),
                    Some(times),
                    "{stream} after page {index}"
                );
            }
        }
    }
}
