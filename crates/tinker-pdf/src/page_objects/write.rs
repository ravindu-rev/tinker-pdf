//! Writing an edited page back. The edits are planned whole over what was
//! read, as replacements of spans of the streams they change, and only then
//! written: each form and each stream of `/Contents` whose bytes come out other
//! than they were, and nothing else.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::sync::{Arc, Mutex, PoisonError};

use tinker_pdf_content::splice::{self, splice, Replacement, SpliceError};
use tinker_pdf_cos::pages::Contents;
use tinker_pdf_cos::{Dict, Name, ObjRef, Object, ReadSince, StreamData};
use tinker_pdf_shape::bidi::BaseDirection;

use super::carry::Known;
use super::elements::Elements;
use super::faces::FaceWarning;
use super::forms::{rewritten, NewForm, Rewritten};
use super::gains::Gains;
use super::layered::are_layers;
use super::plan::{plan, Plans};
use super::read::Source;
use super::statements::{self, Changed};
use super::{Applied, Edit, EditError, Edited, ObjectKind, PageObject, PageObjects};
use crate::drawers::Drawers;
use crate::redact::plain_stream_dict;
use crate::subset::Sites;
use crate::{DocumentEditor, FontMetrics};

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
/// **What is edited inside a form changes there and nowhere else.** The form's
/// own stream is written where the placements the list changes are all that draws
/// it; where anything else does, on this page or another, they draw a copy of it
/// under a name of its own, and the rest draws what it did.
///
/// **What says something of a text says it of the new one.** Where a run is given
/// another text or taken off, the `/ActualText` of a sequence it stands in, or of an
/// element of the structure tree that claims it (14.9.4), says what is there then: the
/// new text in the place of the old, or nothing where it did not say the old one. An
/// expansion, `/E`, goes with the text it was of.
///
/// The page is read again to edit it again: `page` says what it was, and
/// applying to a page that has changed since is refused.
///
/// # Errors
///
/// [`EditError`], naming what is refused.
///
/// A picture moved up by an inch, with everything else where it was:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, ImageData};
/// use tinker_pdf::page_objects::{self, Edit, ObjectKind};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_image(b"Im", &ImageData::Gray8 { width: 1, height: 1, data: &[90] });
/// # builder.add_page(200.0, 200.0, |page| page.image(b"Im", 20.0, 20.0, 60.0, 60.0));
/// # let mut editor = Document::open(builder.finish())?.editor();
/// let page = page_objects::read(&editor, 0)?;
/// let mut edits = Vec::new();
/// for (object, drawn) in page.walk() {
///     if matches!(drawn.kind, ObjectKind::Image { .. }) {
///         let [a, b, c, d, e, f] = drawn.matrix;
///         edits.push(Edit::Matrix { object, matrix: [a, b, c, d, e, f + 72.0] });
///     }
/// }
/// page_objects::apply(&mut editor, &page, &edits)?;
/// let page = page_objects::read(&editor, 0)?;
/// assert_eq!(page.objects()[0].bbox, Some((20.0, 92.0, 80.0, 152.0)));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn apply(
    editor: &mut DocumentEditor,
    page: &PageObjects,
    edits: &[Edit],
) -> Result<Applied, EditError> {
    let _entry = editor.enter("page_objects::apply");
    let planned = |_: &Known, editor: &DocumentEditor| Planned::of(editor, page, edits, false);
    let (applied, _, ()) = applied(editor, page, &[], planned)?;
    Ok(applied)
}

/// Applies `edits` as [`apply`] does, with `faces` at hand for the text they give.
///
/// The text of an [`Edit::Text`], and that of a run an [`Edit::Font`] shows in another
/// font, is set as the value of a [`Placeholder`](super::Placeholder) is. It is a text
/// as it reads, on one line, that begins where the run's began: at its left, or at its
/// right where the run reads from there. What the font of the run has no code for it is
/// given one for, where the program it embeds has the glyph or one of `faces` is the
/// face that program was cut from; and what it cannot be given is shown in the first of
/// `faces` that draws it, in one the build carries, or by its name. [`Edited::warnings`]
/// says what is shown in another font than its run's.
///
/// ```
/// use tinker_pdf::page_objects::{self, Edit, ObjectId};
/// use tinker_pdf::{Document, DocumentBuilder, WriteOptions};
///
/// let mut builder = DocumentBuilder::new();
/// builder.add_base_font(b"F1", b"Helvetica");
/// builder.add_page(200.0, 100.0, |page| page.text(b"F1", 12.0, 20.0, 60.0, "Price: 10"));
/// let mut editor = Document::open(builder.finish())?.editor();
///
/// let page = page_objects::read(&editor, 0)?;
/// let edit = Edit::Text {
///     object: ObjectId::from(0),
///     text: "Price: 10 \u{20B4}".into(),
/// };
/// // Helvetica's encoding has no hryvnia sign.
/// assert!(page_objects::apply(&mut editor, &page, &[edit.clone()]).is_err());
/// let edited = page_objects::apply_with_faces(&mut editor, &page, &[edit], &[])?;
/// assert_eq!(edited.warnings.len(), 1);
///
/// let saved = Document::open(editor.save(&WriteOptions::default()))?;
/// let text = saved.page(0).unwrap().text().plain_text();
/// assert!(text.contains("Price: 10 \u{20B4}"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Errors
///
/// [`EditError`], naming what is refused: as [`apply`]'s, but [`EditError::NoCode`] and
/// [`EditError::NoGlyph`] only for a character of a text in a column that neither the
/// run's font nor any face at hand shows: a standard font goes down none (9.7.4.3).
pub fn apply_with_faces(
    editor: &mut DocumentEditor,
    page: &PageObjects,
    edits: &[Edit],
    faces: &[FontMetrics],
) -> Result<Edited, EditError> {
    let _entry = editor.enter("page_objects::apply_with_faces");
    let planned = |_: &Known, editor: &DocumentEditor| Planned::of(editor, page, edits, true);
    let (applied, warnings, ()) = applied(editor, page, faces, planned)?;
    Ok(Edited { applied, warnings })
}

/// What is asked of a page.
pub(super) struct Planned<'e, T> {
    pub(super) plans: Plans<'e>,
    /// The texts that take the place of others; `None` where the runs they are shown by
    /// are given them whole, and those say which.
    pub(super) texts: Option<Vec<Changed>>,
    /// Which way elements of the structure tree are to say their text goes, by the place of
    /// each there.
    pub(super) goes: BTreeMap<usize, BaseDirection>,
    /// Whether the structure tree has been read for it, and so says what claims a text;
    /// where not the parent tree says whether it is to be (14.7.4.4).
    pub(super) by_tree: bool,
    /// What was found out on the way.
    pub(super) found: T,
}

impl<'e> Planned<'e, ()> {
    /// What `edits` ask, as [`plan`] has it.
    fn of(
        editor: &DocumentEditor,
        page: &PageObjects,
        edits: &'e [Edit],
        is_set: bool,
    ) -> Result<Planned<'e, ()>, EditError> {
        let plans = plan(page, edits, is_set)?;
        are_layers(editor, edits)?;
        Ok(Planned {
            plans,
            texts: None,
            goes: BTreeMap::new(),
            by_tree: false,
            found: (),
        })
    }
}

/// Applies what `planned` asks of the page `page` was read from, as the editor
/// has it, `faces` at hand for the text it shows; and hands back what of that its
/// caller may want to know of, and what `planned` found out on the way. What says
/// something of a text another takes the place of says it of that.
///
/// It is planned again, without what a font or its program could not be given after
/// all, for as long as that happens: each time another of them is known to gain
/// nothing. And once more, with all of a paragraph shown by the runs that did, where one
/// cannot be given the state of another.
pub(super) fn applied<'e, T>(
    editor: &mut DocumentEditor,
    page: &PageObjects,
    faces: &[FontMetrics],
    planned: impl Fn(&Known, &DocumentEditor) -> Result<Planned<'e, T>, EditError>,
) -> Result<(Applied, Vec<FaceWarning>, T), EditError> {
    let source = &*page.source;
    if !Arc::ptr_eq(&editor.shared_document(), &source.shared.document) {
        return Err(EditError::OtherDocument);
    }
    let counted = &source.shared.uses.0;
    let mut counted = counted.lock().unwrap_or_else(PoisonError::into_inner);
    counted.settle(editor);
    unchanged(editor, page, &mut counted)?;
    let (mut barred, mut is_at_home) = (BTreeSet::new(), false);
    loop {
        let mut known = Known::of(editor, faces, Gains::barring(barred.clone()));
        known.is_at_home = is_at_home;
        let Planned {
            mut plans,
            texts,
            goes,
            by_tree,
            found,
        } = planned(&known, editor)?;
        let runs = statements::runs(page, &plans);
        let elements = Elements::over(page, editor, &runs, by_tree, goes);
        let texts = texts.unwrap_or_else(|| statements::texts(page, &runs, elements.is_some()));
        statements::restate(page, &texts, &mut plans);
        if plans.is_empty() {
            return Ok((Applied::default(), Vec::new(), found));
        }
        let mut rewritten = match rewritten(editor, page, &plans, &known, &mut counted) {
            Err(EditError::TiedToPlace { .. }) if !is_at_home => {
                is_at_home = true;
                continue;
            }
            rewritten => rewritten?,
        };
        rewritten.gained = match known.gains.worked_out(editor, &mut counted) {
            Ok(gained) => gained,
            Err(more) => {
                barred.extend(more);
                continue;
            }
        };
        if let Some(elements) = elements {
            rewritten.elements = elements.restated(&texts, &rewritten.copied);
        }
        let applied = write(editor, source, rewritten, &mut counted)?;
        return Ok((applied, known.faces.warnings(), found));
    }
}

/// Refuses a page the editor no longer has, or whose content, or a form it
/// draws, is not what was read: an edit made from an old reading would undo what
/// has happened since.
fn unchanged(
    editor: &DocumentEditor,
    read: &PageObjects,
    counted: &mut Counted,
) -> Result<(), EditError> {
    let source = &*read.source;
    if source.shared.is_current(editor) {
        return Ok(());
    }
    let page = source.page.reference;
    // Where it was, unless a page before it has come, gone or moved.
    let there = editor.page_ref(source.page.index) == Some(page);
    if !there && !counted.pages(editor).contains(&page) {
        return Err(EditError::PageGone);
    }
    let streams = editor.page_contents(page);
    let parts = &source.content.parts;
    if streams.len() != parts.len() || streams.iter().zip(parts).any(|(now, (was, _))| now != was) {
        return Err(EditError::Stale);
    }
    for (stream, span) in parts {
        if !source.shared.is_untouched(editor, *stream) {
            let was = span.clone().map(|span| &source.content.bytes[span]);
            if editor.stream_bytes(*stream).as_deref() != was {
                return Err(EditError::Stale);
            }
        }
    }
    let mut forms = BTreeSet::new();
    forms_of(read.objects(), &mut forms);
    match forms
        .iter()
        .all(|form| source.shared.as_read(editor, *form))
    {
        true => Ok(()),
        false => Err(EditError::Stale),
    }
}

/// Adds to `forms` each one drawn among `objects`, at any remove.
fn forms_of(objects: &[PageObject], forms: &mut BTreeSet<ObjRef>) {
    for object in objects {
        if let ObjectKind::Form {
            reference: Some(form),
            children,
            passed_over: false,
            ..
        } = &object.kind
        {
            forms.insert(*form);
            forms_of(children, forms);
        }
    }
}

/// What draws the streams of a document, as far as an edit has asked.
///
/// Read once for every page edited from one reading of the document: an apply
/// keeps it as the edits it makes leave it, and one that finds the editor
/// changed by anything else reads it again.
#[derive(Default)]
pub(super) struct Uses(Mutex<Counted>);

/// What draws the streams of a document, and what its fonts are, as an editor had it
/// at one revision.
#[derive(Default)]
pub(super) struct Counted {
    revision: u64,
    /// What has been read of the document since they were first counted.
    read: ReadSince,
    /// Every page there is.
    pages: Option<HashSet<ObjRef>>,
    /// How often the pages' `/Contents` name each stream.
    named: Option<HashMap<u32, usize>>,
    /// What draws each form.
    drawers: Option<Drawers>,
    /// The fonts that name each program.
    sites: Option<Sites>,
    /// The `/ToUnicode` each font was given by an edit, which names it alone.
    maps: HashMap<ObjRef, ObjRef>,
}

impl Counted {
    /// Lets go of what is not of `editor` as it stands, and of what was counted
    /// without some of the document's bytes.
    fn settle(&mut self, editor: &DocumentEditor) {
        let revision = editor.revision();
        if self.revision != revision || !self.read.is_whole() {
            *self = Counted {
                revision,
                read: editor.document().misses().from_now(),
                ..Counted::default()
            };
        }
    }

    fn pages(&mut self, editor: &DocumentEditor) -> &HashSet<ObjRef> {
        let pages = || editor.page_refs().into_iter().collect();
        self.pages.get_or_insert_with(pages)
    }

    pub(super) fn named(&mut self, editor: &DocumentEditor) -> &mut HashMap<u32, usize> {
        self.named.get_or_insert_with(|| named_streams(editor))
    }

    pub(super) fn drawers(&mut self, editor: &DocumentEditor) -> &mut Drawers {
        self.drawers.get_or_insert_with(|| Drawers::read(editor))
    }

    /// The fonts that name each program, `fonts` among them, which a resource dictionary
    /// names as such.
    pub(super) fn sites(
        &mut self,
        editor: &DocumentEditor,
        fonts: impl IntoIterator<Item = ObjRef>,
    ) -> &Sites {
        let sites = self.sites.get_or_insert_with(|| Sites::of(editor));
        sites.name(editor, fonts);
        sites
    }
}

/// How often the pages name each stream, a page that stands in the document
/// twice counted once: both places draw one page.
pub(crate) fn named_streams(editor: &DocumentEditor) -> HashMap<u32, usize> {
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

/// Puts each form that changed, splices what replaces what into the page's
/// content and puts each stream of it that changes, and the page where it names
/// another stream or the edits add to its resources; and before all that what the
/// structure tree says of it.
fn write(
    editor: &mut DocumentEditor,
    source: &Source,
    rewritten: Rewritten,
    counted: &mut Counted,
) -> Result<Applied, EditError> {
    let Rewritten {
        named: new_objects,
        fonts,
        gained,
        forms,
        page: replacements,
        resources,
        copied: _,
        elements,
    } = rewritten;
    let parts = PartsWritten::of(&source.content, &replacements).map_err(refused)?;
    if forms.is_empty() && parts.is_empty() {
        return Ok(Applied::default());
    }

    let mut applied = Applied::default();
    // What is written names these already.
    for _ in 0..new_objects {
        editor.allocate();
    }
    for (element, object) in elements {
        editor.put_stated(element, object);
        applied.written.push(element);
    }
    gained.write(editor, &mut counted.maps, &mut applied.written);
    let named = counted.named(editor);
    for font in fonts {
        font.write(editor);
        applied.written.push(font.object);
    }
    for NewForm { form, copy, stream } in forms {
        let to = match copy {
            Some(copy) => {
                editor.record_copy(copy, form);
                copy
            }
            None => form,
        };
        // Its resources may be copied from an object of their own, and every
        // number among them is one the file states, as is all it said before.
        editor.put_stream_stated(to, stream);
        applied.written.push(to);
    }
    let page = source.page.reference;
    let copies = &mut Copies::default();
    parts.write(
        editor,
        (page, &source.content),
        resources,
        named,
        copies,
        &mut applied,
    );
    counted.revision = editor.revision();
    if let Some(drawers) = &mut counted.drawers {
        drawers.read_again(editor, page, &applied.written);
    }
    Ok(applied)
}

/// The streams of a page's content that replacements of its spans change, as
/// they come out.
#[derive(Default)]
pub(crate) struct PartsWritten {
    /// Each that changes, by its place in `/Contents`.
    changed: Vec<(usize, Vec<u8>)>,
    /// What a page that draws nothing, and has no stream to write into, is to
    /// draw.
    new: Vec<u8>,
}

/// The copies made of streams that several pages draw, for the pages of one
/// run over a document that have them come out as something else.
#[derive(Default)]
pub(crate) struct Copies(HashMap<u32, Vec<ObjRef>>);

impl PartsWritten {
    /// `content` with `replacements`, spans of its joined bytes.
    pub(crate) fn of(
        content: &Contents,
        replacements: &[Replacement],
    ) -> Result<PartsWritten, SpliceError> {
        let Contents { bytes, parts, .. } = content;
        splice::check(bytes.len(), replacements)?;
        // The streams that decode, which are the ones the content is made of.
        let drawn: Vec<(usize, Range<usize>)> = parts
            .iter()
            .enumerate()
            .filter_map(|(index, (_, span))| Some((index, span.clone()?)))
            .collect();
        let spans: Vec<Range<usize>> = drawn.iter().map(|(_, span)| span.clone()).collect();
        let own = split(&spans, replacements);
        let mut written = PartsWritten::default();
        for ((index, span), own) in drawn.iter().zip(&own) {
            let part = bytes.get(span.clone()).unwrap_or_default();
            if let Cow::Owned(bytes) = splice(part, own)? {
                written.changed.push((*index, bytes));
            }
        }
        if drawn.is_empty() {
            written.new = replacements.iter().flat_map(|r| r.with.clone()).collect();
        }
        Ok(written)
    }

    /// Whether every stream comes out as it was.
    pub(crate) fn is_empty(&self) -> bool {
        self.changed.is_empty() && self.new.is_empty()
    }

    /// How many bytes those that change are.
    pub(crate) fn bytes(&self) -> usize {
        let changed = self.changed.iter().map(|(_, data)| data.len());
        changed.sum::<usize>() + self.new.len()
    }

    /// Takes out what the stream at `place` in `/Contents` comes out as, where it
    /// changes: the caller puts it.
    pub(crate) fn take(&mut self, place: usize) -> Option<Vec<u8>> {
        let at = self.changed.iter().position(|(index, _)| *index == place)?;
        Some(self.changed.remove(at).1)
    }

    /// Puts each stream that changes, and the page where it then names another
    /// than it did or where `resources` are given for it to name; what is put is
    /// added to `applied`.
    ///
    /// A stream another page names too, by the count in `named`, is copied for
    /// this one: into one of `copies`, where a page before came to the same. How many
    /// bytes were put.
    pub(crate) fn write(
        self,
        editor: &mut DocumentEditor,
        (page, content): (ObjRef, &Contents),
        resources: Option<Dict>,
        named: &mut HashMap<u32, usize>,
        copies: &mut Copies,
        applied: &mut Applied,
    ) -> usize {
        let mut bytes = 0;
        let mut streams: Vec<ObjRef> = content.parts.iter().map(|(stream, _)| *stream).collect();
        let mut renamed = false;
        for (index, data) in self.changed {
            let Some(stream) = streams.get_mut(index) else {
                continue;
            };
            let made = copies.0.get(&stream.num);
            let same = |copy: &&ObjRef| editor.stream_bytes(**copy).as_deref() == Some(&*data);
            if let Some(copy) = made.and_then(|made| made.iter().find(same)) {
                if let Some(used) = named.get_mut(&stream.num) {
                    *used = used.saturating_sub(1);
                }
                *named.entry(copy.num).or_insert(0) += 1;
                *stream = *copy;
                renamed = true;
                continue;
            }
            let used = named.entry(stream.num).or_insert(1);
            let is_own = *used <= 1 && !is_drawn_too(editor, *stream);
            if !is_own {
                *used = used.saturating_sub(1);
            }
            bytes += data.len();
            let put = put_part(editor, *stream, data, is_own);
            if !is_own {
                named.insert(put.num, 1);
                copies.0.entry(stream.num).or_default().push(put);
                *stream = put;
                renamed = true;
            }
            applied.written.push(put);
        }
        if !self.new.is_empty() {
            bytes += self.new.len();
            let stream = editor.allocate();
            let (dict, data) = (Dict::new(), self.new);
            editor.put_stream(stream, StreamData { dict, data });
            named.insert(stream.num, 1);
            streams.push(stream);
            applied.written.push(stream);
            renamed = true;
        }
        let named_anew = renamed || resources.is_some();
        if let (true, Some(Object::Dict(mut dict))) = (named_anew, editor.get(page)) {
            if renamed {
                dict.insert(Name::CONTENTS, naming(&streams));
            }
            // Direct, and on this page alone: the dictionary it stands for may be
            // inherited from the page tree or shared with other pages (7.7.3.4),
            // and its numbers stay the ones the file states there.
            if let Some(resources) = resources {
                dict.insert(Name::RESOURCES, Object::Dict(resources));
            }
            editor.put_stated(page, Object::Dict(dict));
            applied.written.push(page);
        }
        bytes
    }
}

/// Whether `stream`, one of a page's `/Contents`, says it is an XObject as well,
/// and so may be drawn as one.
pub(crate) fn is_drawn_too(editor: &DocumentEditor, stream: ObjRef) -> bool {
    stream_dict(editor, stream).contains_key(editor.intern(b"Subtype"))
}

/// Puts `data` as what `stream`, one of a page's `/Contents`, draws; in a copy
/// where the stream is not the page's own to change. The object put.
pub(crate) fn put_part(
    editor: &mut DocumentEditor,
    stream: ObjRef,
    data: Vec<u8>,
    is_own: bool,
) -> ObjRef {
    let (to, dict) = if is_own {
        let dict = stream_dict(editor, stream);
        (stream, plain_stream_dict(editor, &dict))
    } else {
        let copy = editor.allocate();
        editor.record_copy(copy, stream);
        (copy, Dict::new())
    };
    editor.put_stream(to, StreamData { dict, data });
    to
}

/// The `/Contents` of a page that draws `streams`.
pub(crate) fn naming(streams: &[ObjRef]) -> Object {
    match streams {
        [stream] => Object::Ref(*stream),
        several => Object::Array(several.iter().copied().map(Object::Ref).collect()),
    }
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

pub(super) fn stream_dict(editor: &DocumentEditor, stream: ObjRef) -> Dict {
    editor
        .get(stream)
        .and_then(|object| object.as_dict().cloned())
        .unwrap_or_default()
}

pub(super) fn refused(error: SpliceError) -> EditError {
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

    /// Has `list` stand in the content of `page`, and nothing in its forms.
    fn write(
        editor: &mut DocumentEditor,
        page: &PageObjects,
        list: &[Replacement],
    ) -> Result<Applied, EditError> {
        let source = &*page.source;
        let mut counted = source.shared.uses.0.lock().expect("held");
        counted.settle(editor);
        let rewritten = Rewritten {
            page: list.to_vec(),
            ..Rewritten::default()
        };
        super::write(editor, source, rewritten, &mut counted)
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
        let applied = write(&mut editor, &page, &list).expect("it applies");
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
        let applied = write(&mut editor, &page, &list).expect("it applies");
        assert_eq!(applied.written, [stream(101), stream(102)]);
        assert_eq!(text(&editor, 101), "1 1 8 8 re S");
        assert_eq!(text(&editor, 102), " 0 0 7 7 re f");
        assert!(!editor.has_changed(stream(100)) && !editor.has_changed(stream(103)));

        // A span that begins at the line feed is the stream's after it.
        let mut editor = document(&parts, &contents);
        let (page, list) = replacing(&editor, 0, "\n3 w", "\n4 w");
        let applied = write(&mut editor, &page, &list).expect("it applies");
        assert_eq!(applied.written, [stream(103)]);
        assert_eq!(text(&editor, 103), "\n4 w");
    }

    /// Nothing replaced, and a span replaced by its own bytes, write nothing.
    #[test]
    fn a_result_equal_to_what_was_read_writes_nothing() {
        let mut editor = document(&["1 g 0 0 5 5 re f"], &["/Contents 100 0 R"]);
        let (page, list) = replacing(&editor, 0, "1 g", "1 g");
        for list in [Vec::new(), list] {
            let applied = write(&mut editor, &page, &list).expect("it applies");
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
        let applied = write(&mut editor, &first, &grey(&first)).expect("it applies");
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
        let applied = write(&mut editor, &second, &grey(&second)).expect("it applies");
        assert_eq!(applied.written, [stream(100)]);
        assert_eq!(editor.page_contents(stream(4)), [stream(100), stream(101)]);

        let mut editor = document(&["1 g"], &["/Contents [100 0 R 100 0 R]"]);
        let page = Reader::new(&editor)
            .and_then(|reader| reader.page(0))
            .expect("a page");
        write(&mut editor, &page, &grey(&page)).expect("it applies");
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
            let applied = write(&mut editor, &page, &drawn).expect("it applies");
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
        write(&mut editor, &page, &list).expect("it applies");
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

        // A page read as an edit left it, and the edit taken back: the editor
        // has the file's own content again, which is not what was read.
        let mut editor = fresh();
        let before = editor.checkpoint();
        assert!(editor.append_content(0, b"1 w"));
        let page = read(&editor);
        assert_eq!(apply(&mut editor, &page, &[]), Ok(Applied::default()));
        editor.restore(&before);
        assert_eq!(apply(&mut editor, &page, &[]), Err(EditError::Stale));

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
            write(&mut editor, &page, &list).expect("it applies");
            let kept = page.source.shared.uses.0.lock().expect("held");
            assert_eq!(kept.revision, editor.revision());
            let named = kept.named.as_ref().expect("counted");
            for (stream, times) in &named_streams(&editor) {
                assert_eq!(
                    named.get(stream),
                    Some(times),
                    "{stream} after page {index}"
                );
            }
        }
    }
}
