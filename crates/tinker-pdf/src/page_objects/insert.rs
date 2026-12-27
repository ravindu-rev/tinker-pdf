//! Drawing something in a gap between two objects: one of the same stream from
//! elsewhere in it, one read from any page of the document, or operators a
//! caller writes. Each is one unit, `q` to `Q`, that takes nothing from the
//! state in force there and leaves nothing behind it
//! (`docs/design/page-objects.md`, "An edit list").

use std::cmp::Ordering;
use std::collections::HashSet;
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use tinker_pdf_content::objects::{self, Gap, ObjectKind};
use tinker_pdf_content::whole::NotWhole;
use tinker_pdf_content::{
    inline_color_space, write_operation, FontSource, Matrix, Token, MAX_SAVED_STATES,
};

use super::carry::{
    apart, clips_apart, scope_at, shared, stands_alone, Carry, Clipping, Drawn, Known, Stream,
};
use super::parameters::{set_here, Taken};
use super::read::{unit_square, Area, PageObjects, Source};
use super::rewrite::{held, Inside, Rewrite};
use super::scope::Scope;
use super::state::{carrying, Change};
use super::text::{self, Shown, Words};
use super::{EditError, ObjectId};
use crate::resources::PageResources;
use crate::vector::{self, PathSegment};
use crate::DocumentEditor;

/// An object read from a page, to be drawn again in another place of its page,
/// or on another page of the document: [`Edit::Insert`](super::Edit::Insert)'s.
///
/// It is drawn as it was read, in its own colours, line, font and blend mode and
/// under its own clips and soft mask, whatever the page has become since; a
/// transparency group it was drawn inside is left behind, with the alpha, the
/// blend mode and the soft mask that shaped the group's result.
///
/// A seal of one page drawn on another as well, a little to the right of where it was:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder};
/// use tinker_pdf::page_objects::{self, Edit, Inserted, ObjectCopy};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.raw(b"1 0 0 rg 20 20 30 30 re f"));
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = Document::open(builder.finish())?.editor();
/// let first = page_objects::read(&editor, 0)?;
/// let seal: ObjectCopy = first.copy(&0.into()).ok_or("it draws nothing")?;
/// let content = Inserted::Object(seal.under([1.0, 0.0, 0.0, 1.0, 50.0, 0.0]));
///
/// let second = page_objects::read(&editor, 1)?;
/// let at_the_end = second.objects().len().into();
/// page_objects::apply(&mut editor, &second, &[Edit::Insert { before: at_the_end, content }])?;
/// let drawn = page_objects::read(&editor, 1)?;
/// assert_eq!(drawn.objects()[0].bbox, Some((70.0, 20.0, 100.0, 50.0)));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone)]
pub struct ObjectCopy {
    source: Arc<Source>,
    id: ObjectId,
    matrix: Option<Matrix>,
}

impl ObjectCopy {
    /// The same object drawn under `matrix`, `[a, b, c, d, e, f]`, from the space
    /// of the content it is drawn into: moved, scaled or turned. What it is
    /// clipped by and masked by stay where they are, as
    /// [`Edit::Matrix`](super::Edit::Matrix) has them.
    #[must_use]
    pub fn under(self, matrix: [f64; 6]) -> ObjectCopy {
        let [a, b, c, d, e, f] = matrix;
        ObjectCopy {
            matrix: Some(Matrix { a, b, c, d, e, f }),
            ..self
        }
    }

    /// The streams that draw it, the page's own content first, and the object;
    /// `page` is the content of the page it is to be drawn on.
    fn drawing<'c>(
        &'c self,
        page: &Stream<'c>,
        known: &Known,
    ) -> Option<(Vec<Stream<'c>>, &'c objects::Object)> {
        let source = &*self.source;
        let names = match std::ptr::eq(source, page.source) {
            true => Rc::clone(&page.names),
            false => known.names(source),
        };
        Stream::drawing(source, names, &self.id, known)
    }

    /// What is run where it is drawn again, `page` the content of that page.
    pub(super) fn draws(&self, page: &Stream<'_>, known: &Known) -> Vec<Rc<Taken>> {
        let Some((streams, object)) = self.drawing(page, known) else {
            return Vec::new();
        };
        let drawn = Drawn {
            streams: &streams,
            state: &object.state,
        };
        known.draws(&drawn, object)
    }
}

impl PartialEq for ObjectCopy {
    /// Two copies of one object of one reading, drawn under one matrix.
    fn eq(&self, other: &ObjectCopy) -> bool {
        Arc::ptr_eq(&self.source, &other.source)
            && self.id == other.id
            && self.matrix == other.matrix
    }
}

impl fmt::Debug for ObjectCopy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ObjectCopy")
            .field("id", &self.id)
            .field("matrix", &self.matrix)
            .finish_non_exhaustive()
    }
}

impl PageObjects {
    /// The object `id` names, one inside a form among them, to be drawn again
    /// on any page of the document; `None` where the page draws none there.
    ///
    /// A row of the same sign, made of the one that a page has:
    ///
    /// ```
    /// # use tinker_pdf::{Document, DocumentBuilder};
    /// use tinker_pdf::page_objects::{self, Edit, Inserted};
    ///
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |page| page.raw(b"1 0 0 rg 20 20 30 30 re f"));
    /// # let mut editor = Document::open(builder.finish())?.editor();
    /// let page = page_objects::read(&editor, 0)?;
    /// let sign = page.copy(&0.into()).ok_or("it draws nothing")?;
    /// let row = [40.0, 80.0, 120.0].map(|right| {
    ///     let content = Inserted::Object(sign.clone().under([1.0, 0.0, 0.0, 1.0, right, 0.0]));
    ///     Edit::Insert { before: 1.into(), content }
    /// });
    /// page_objects::apply(&mut editor, &page, &row)?;
    /// assert_eq!(page_objects::read(&editor, 0)?.objects().len(), 4);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn copy(&self, id: &ObjectId) -> Option<ObjectCopy> {
        self.object(id)?;
        Some(ObjectCopy {
            source: Arc::clone(&self.source),
            id: id.clone(),
            matrix: None,
        })
    }
}

/// Something to be drawn in a gap.
pub(super) enum Unit<'e> {
    /// An object of the stream, which goes from where it was, with what the edit
    /// list changes of it.
    Moved(usize, &'e Change, &'e Words),
    Copy(&'e ObjectCopy),
    Operators(&'e [u8]),
}

/// A stream being drawn into, and what is worked out once for all that is.
pub(super) struct Drawing<'d> {
    /// The streams that draw it, the page's own first and itself last.
    streams: &'d [Stream<'d>],
    stream: &'d Stream<'d>,
    /// What of the page can be seen: its boxes.
    seen: Area,
    /// How many of the objects in each marked-content scope the list leaves in
    /// the stream, those it moves among them.
    kept: Vec<usize>,
}

/// A marked-content scope written round units, which the next may stand in too.
struct Opened {
    /// By its index in the stream.
    scope: usize,
    /// How many objects have been drawn in it, and the last of them.
    drawn: usize,
    last: usize,
}

impl<'d> Drawing<'d> {
    /// Drawing into the stream `rewrite` rewrites, `gone` the objects of it that
    /// the list takes off the page.
    pub(super) fn new(rewrite: &Rewrite<'d>, gone: impl Fn(usize) -> bool) -> Drawing<'d> {
        let page = &rewrite.stream.source.page;
        let (crop, media) = (page.crop_box, page.media_box);
        Drawing {
            streams: rewrite.streams,
            stream: rewrite.stream,
            seen: (
                crop.x0.min(media.x0),
                crop.y0.min(media.y0),
                crop.x1.max(media.x1),
                crop.y1.max(media.y1),
            ),
            kept: held(rewrite.read, |index| !gone(index)),
        }
    }

    /// Draws `units`, one after another, in the gap before the object at
    /// `index`.
    pub(super) fn draw(
        &self,
        rewrite: &mut Rewrite<'_>,
        index: usize,
        units: &[Unit<'_>],
        editor: &DocumentEditor,
        scope: &mut Scope,
    ) -> Result<(), EditError> {
        let before = rewrite.id(index);
        let read = rewrite.read;
        let gap = read.gaps.get(index);
        let gap = gap.ok_or_else(|| rewrite.no_such_object(index))?;
        admits(rewrite, index, gap)?;
        let place = Drawn {
            streams: self.streams,
            state: &gap.state,
        };
        // What the list changes where the stream is run is not what it was read
        // with, unless it sets that itself.
        let unknown = rewrite.above.less(set_here(&gap.state));
        let mut out = vec![b'\n'];
        if gap.inside.is_some() {
            out.extend_from_slice(b"ET\n");
        }
        let mut open: Vec<Opened> = Vec::new();
        // Whether a text object begins among them, which resets the matrices.
        let mut begun = gap.inside.is_some();
        for unit in units {
            let object = match unit {
                Unit::Moved(index, ..) => rewrite.id(*index),
                Unit::Copy(_) | Unit::Operators(_) => before.clone(),
            };
            let known = rewrite.known;
            let of_unit = &mut Carry::new(place, editor, &mut *scope, known, &object, unknown);
            let scopes = match unit {
                Unit::Moved(index, ..) => {
                    let stood_in = read.objects.get(*index).and_then(|object| object.scope);
                    self.hidden(gap, self.streams, stood_in, &before)?;
                    self.scopes_moved(gap, stood_in)
                }
                Unit::Copy(_) | Unit::Operators(_) => Vec::new(),
            };
            let both = open.iter().zip(&scopes);
            let both = both.take_while(|(open, scope)| open.scope == **scope);
            let both = both.count();
            self.close(rewrite, &mut open, both, &mut out)?;
            for scope in &scopes[both..] {
                out.extend_from_slice(rewrite.begins(*scope));
                out.push(b'\n');
                open.push(Opened {
                    scope: *scope,
                    drawn: 0,
                    last: 0,
                });
            }
            if let Unit::Moved(index, ..) = unit {
                for scope in &mut open {
                    scope.drawn += 1;
                    scope.last = *index;
                }
            }
            match unit {
                Unit::Moved(index, change, words) => {
                    let object = &read.objects[*index];
                    let state = &object.state;
                    let shown = match (&object.kind, words.is_empty()) {
                        (ObjectKind::Text(run), false) => {
                            let run = text::Run::of(rewrite, *index, run);
                            let run = run.ok_or_else(|| rewrite.no_such_object(*index))?;
                            let of = &mut *of_unit.scope;
                            Some(text::reworded(rewrite, &run, state, words, editor, of)?)
                        }
                        _ => None,
                    };
                    let drawn = Drawn { state, ..place };
                    let matrix = change.matrix;
                    let asked = Asked {
                        matrix,
                        change: Some(change),
                        shown: shown.as_ref(),
                        inside: rewrite.inside.get(index),
                    };
                    self.unit(of_unit, &drawn, object, &asked, &before)?;
                    let own = std::mem::take(&mut of_unit.out);
                    of_unit.out = rewrite.layered(*index, own);
                    begun |= matches!(object.kind, ObjectKind::Text(_));
                }
                Unit::Copy(copy) => {
                    begun |= self.copy(of_unit, copy, gap, &before)?;
                }
                Unit::Operators(content) => {
                    begun |= self.operators(of_unit, content, gap, &before)?;
                }
            }
            out.append(&mut of_unit.out);
            out.push(b'\n');
            // What the stream set itself is there wherever it is run.
            let relied = of_unit.relied.less(set_here(&gap.state));
            rewrite.relied = rewrite.relied | relied;
            rewrite.room(out.len())?;
        }
        self.close(rewrite, &mut open, 0, &mut out)?;
        match &gap.inside {
            Some(inside) => {
                out.extend_from_slice(b"BT");
                rewrite.put_back(index, rewrite.reads_from(gap.at), &inside.place)?;
            }
            None => {
                // White space or a delimiter ends every operator but the first,
                // which stands after none.
                if gap.at > 0 {
                    out.pop();
                }
                if begun && rewrite.reads_from(gap.at) != objects::TextReads::default() {
                    return Err(rewrite.entangled(index));
                }
            }
        }
        rewrite.draw(index, gap.at, out)
    }

    /// Closes the scopes `open` past the first `kept` of them. One that every
    /// object of it on the page was drawn in is the scope itself, whose brackets
    /// then go from where it was; and one that says which sequence it is, or
    /// what its content stands for, cannot be written twice.
    fn close(
        &self,
        rewrite: &mut Rewrite<'_>,
        open: &mut Vec<Opened>,
        kept: usize,
        out: &mut Vec<u8>,
    ) -> Result<(), EditError> {
        while open.len() > kept {
            let Some(Opened { scope, drawn, last }) = open.pop() else {
                break;
            };
            out.extend_from_slice(b"EMC\n");
            let props = rewrite.read.scopes[scope].props.as_ref();
            if self.kept.get(scope) == Some(&drawn) {
                rewrite.unbracket(scope, last)?;
            } else if props.is_some_and(is_one) {
                let object = rewrite.id(last);
                return Err(EditError::SharedSequence { object });
            }
        }
        Ok(())
    }

    /// The scopes an object standing in `scope` is written in, moved to `gap`:
    /// the ones the gap is not in, outermost first.
    fn scopes_moved(&self, gap: &Gap, scope: Option<usize>) -> Vec<usize> {
        let scopes = &self.stream.read.scopes;
        let around = |index: usize| scopes.get(index).and_then(|scope| scope.around);
        apart(gap.scope, scope, around).1
    }

    /// Refuses a gap that stands in a layer which hides what is in it and which
    /// what is drawn in `scope` of the last of `drawn` does not stand in: by a
    /// scope of this stream or of one that runs it, or by a form's own layer.
    fn hidden(
        &self,
        gap: &Gap,
        drawn: &[Stream<'_>],
        scope: Option<usize>,
        before: &ObjectId,
    ) -> Result<(), EditError> {
        let both = shared(self.streams, drawn);
        for (at, stream) in self.streams.iter().enumerate() {
            let scopes = &stream.read.scopes;
            let around = |index: usize| scopes.get(index).and_then(|scope| scope.around);
            let theirs = match at < both {
                true => scope_at(drawn, at, scope),
                false => None,
            };
            let (only, _) = apart(scope_at(self.streams, at, gap.scope), theirs, around);
            let by_form = at >= both && stream.hidden_by().is_some();
            if by_form || only.iter().any(|at| scopes[*at].hidden_by.is_some()) {
                let before = before.clone();
                return Err(EditError::Hidden { before });
            }
        }
        Ok(())
    }

    /// Draws `object`, which was drawn in `drawn`, as one unit.
    fn unit(
        &self,
        carry: &mut Carry<'_, '_>,
        drawn: &Drawn<'_, '_>,
        object: &objects::Object,
        asked: &Asked<'_>,
        before: &ObjectId,
    ) -> Result<(), EditError> {
        let (Some(stream), Some(own)) = (drawn.stream(), carry.place.stream()) else {
            return Err(carry.entangled());
        };
        let (under, clips) = clips_apart(&carry.place, drawn);
        // Where it is asked to be is in the space it is drawn into.
        let (frame, matrix, ctm) = match &asked.matrix {
            Some(matrix) => (own, matrix, matrix.then(&own.read.frame)),
            None => (stream, &object.state.matrix, object.state.graphics.ctm),
        };
        if !under.is_empty() {
            let boxes = clips.iter().filter_map(|clip| {
                let (segments, _) = drawn.outline(*clip)?;
                Some(grown(vector::points_box(segments)?, 1.0))
            });
            let reach = boxes.chain(reach(object, &ctm)).reduce(within);
            self.clears(&carry.place, &under, reach, before)?;
        }
        for runs in carry.known.draws(drawn, object) {
            carry.is_deep_enough(&runs)?;
        }
        carry.out.extend_from_slice(b"q\n");
        carry.surround(drawn, &clips)?;
        let changed = asked.change.map(Change::parameters).unwrap_or_default();
        let relied = asked.inside.map(|inside| inside.relied).unwrap_or_default();
        let shown = carry.known.shows(stream, object).by | relied;
        carry.settle(drawn, shown.less(changed))?;
        carry.under(frame, matrix, &ctm)?;
        if let Some(change) = asked.change {
            let set = change.operators(carry.editor, carry.scope);
            carry.out.extend(set);
        }
        own_operators(carry, stream, object, asked)?;
        carry.out.extend_from_slice(b"\nQ");
        Ok(())
    }

    /// Refuses a gap under a clip, of `under`, that could cut what is drawn: any
    /// but one of three or four straight sides that holds all that can be seen, or
    /// all that `reach` says the object paints.
    fn clears(
        &self,
        place: &Drawn<'_, '_>,
        under: &[Clipping],
        reach: Option<Area>,
        before: &ObjectId,
    ) -> Result<(), EditError> {
        for clipping in under {
            let clip = place.outline(*clipping);
            let clip = clip.and_then(|(segments, _)| corners(segments));
            let clears = clip.is_some_and(|clip| {
                holds(&clip, self.seen) || reach.is_some_and(|reach| holds(&clip, reach))
            });
            if !clears {
                let before = before.clone();
                return Err(EditError::Clipped { before });
            }
        }
        Ok(())
    }

    /// Draws a copy, in the layers and the scopes of its own it can take along:
    /// 14.7.4.2 has an `/MCID` name one sequence of a stream, and which element
    /// claims the copy is the structure tree's to say. Says whether it is text.
    fn copy(
        &self,
        carry: &mut Carry<'_, '_>,
        copy: &ObjectCopy,
        gap: &Gap,
        before: &ObjectId,
    ) -> Result<bool, EditError> {
        let source = &*copy.source;
        if !Arc::ptr_eq(&source.shared.document, &carry.editor.shared_document()) {
            return Err(EditError::OtherDocument);
        }
        let found = copy.drawing(&self.streams[0], carry.known);
        let (streams, object) = found.ok_or_else(|| carry.entangled())?;
        self.hidden(gap, &streams, object.scope, before)?;
        if copy.matrix.is_some_and(|matrix| !matrix.is_finite()) {
            let object = before.clone();
            return Err(EditError::BadNumber { object });
        }
        for stream in &streams {
            carry.same_defaults(&stream.names)?;
        }
        let drawn = Drawn {
            streams: &streams,
            state: &object.state,
        };
        for runs in carry.known.draws(&drawn, object) {
            carry.known.runs_as_read(&runs, source, carry.editor)?;
        }
        let scopes = self.scopes_copied(carry, &streams, object, gap)?;
        let asked = Asked {
            matrix: copy.matrix,
            change: None,
            shown: None,
            inside: None,
        };
        carry.out.extend_from_slice(&scopes.concat());
        self.unit(carry, &drawn, object, &asked, before)?;
        for _ in scopes {
            carry.out.extend_from_slice(b"\nEMC");
        }
        Ok(matches!(object.kind, ObjectKind::Text(_)))
    }

    /// What opens each scope a copy of `object` is written in.
    fn scopes_copied(
        &self,
        carry: &mut Carry<'_, '_>,
        streams: &[Stream<'_>],
        object: &objects::Object,
        gap: &Gap,
    ) -> Result<Vec<Vec<u8>>, EditError> {
        let editor = carry.editor;
        let both = shared(self.streams, streams);
        let mut opened = Vec::new();
        for (at, stream) in streams.iter().enumerate() {
            // 8.11.4.4: a form's own layer hides all that it draws, which where
            // the place is in the same form it is in already.
            let around = at.checked_sub(1).filter(|_| at >= both);
            let around = around.and_then(|around| streams.get(around));
            let form = stream.run_by.map(|form| &form.kind);
            if let (Some(around), Some(ObjectKind::Form(form))) = (around, form) {
                let intern = |bytes: &[u8]| editor.intern(bytes);
                if let Some(layer) = around.names.layer_of(&form.invoked.name, &intern) {
                    let name = carry.scope.bind(editor, b"Properties", b"MC0", layer);
                    let mut open = Vec::new();
                    let operands = [Token::Name(b"OC".to_vec()), Token::Name(name)];
                    write_operation(&mut open, &operands, b"BDC");
                    opened.push(open);
                }
            }
            let scope = scope_at(streams, at, object.scope);
            let scopes = &stream.read.scopes;
            let outer = match at < both {
                true => scope_at(self.streams, at, gap.scope),
                false => None,
            };
            let around = |index: usize| scopes.get(index).and_then(|scope| scope.around);
            let mut counted = None;
            for index in apart(outer, scope, around).1 {
                let scope = &scopes[index];
                if let Some(props) = &scope.props {
                    let whole = || {
                        let held = counted.get_or_insert_with(|| held(stream.read, |_| true));
                        held.get(index) == Some(&1)
                    };
                    if props.mcid.is_some() || (is_one(props) && !{ whole }()) {
                        continue;
                    }
                }
                let mut open = Vec::new();
                match &scope.named {
                    Some(name) if !carry.alike(&stream.names) => {
                        let name = carry.named(&stream.names, b"Properties", name)?;
                        let operands = [Token::Name(scope.tag.clone()), Token::Name(name)];
                        write_operation(&mut open, &operands, b"BDC");
                    }
                    _ => {
                        open.extend_from_slice(stream.written(&scope.begin));
                        open.push(b'\n');
                    }
                }
                opened.push(open);
            }
        }
        Ok(opened)
    }

    /// Draws operators a caller wrote, which begin in the state a page does and
    /// have to be whole objects by themselves. Says whether text is among them.
    fn operators(
        &self,
        carry: &mut Carry<'_, '_>,
        content: &[u8],
        gap: &Gap,
        before: &ObjectId,
    ) -> Result<bool, EditError> {
        self.hidden(gap, &[], None, before)?;
        let names = &self.stream.names;
        let editor = carry.editor;
        let read = carry.known.written(content, self.stream);
        let written = read.map_err(|NotWhole { at }| EditError::NotWhole {
            before: before.clone(),
            at,
        })?;
        let read = &written.whole;
        for (category, name) in &read.names {
            let then = names.entry(category, name, &|bytes| editor.intern(bytes));
            let now = carry.scope.named(editor, category, name);
            if then.is_none() || now.is_none() {
                return Err(EditError::NoSuchResource {
                    object: before.clone(),
                    name: name.clone(),
                });
            }
        }
        if gap.saves + 1 + read.saves > MAX_SAVED_STATES {
            let object = before.clone();
            return Err(EditError::TooDeep { object });
        }
        carry.is_deep_enough(&written.taken)?;
        let source = self.stream.source;
        carry.known.runs_as_read(&written.taken, source, editor)?;
        // No stream's operators set any of what they begin in.
        let begin = Drawn {
            streams: &[],
            state: &written.begin,
        };
        let (under, _) = clips_apart(&carry.place, &begin);
        if !under.is_empty() {
            for object in &read.objects.page.objects {
                let reach = reach(object, &object.state.graphics.ctm);
                self.clears(&carry.place, &under, reach, before)?;
            }
        }
        carry.out.extend_from_slice(b"q\n");
        carry.settle(&begin, written.taken.by)?;
        let frame = &self.stream.read.frame;
        carry.under(self.stream, &Matrix::IDENTITY, frame)?;
        carry.out.extend_from_slice(content);
        carry.out.extend_from_slice(b"\nQ");
        Ok(read.text)
    }
}

/// What is asked of an object drawn anew.
struct Asked<'a> {
    /// The matrix it is to be drawn under, from the frame of the stream it is
    /// drawn into; `None` for the one it was.
    matrix: Option<Matrix>,
    change: Option<&'a Change>,
    /// What a run is to show in place of what it does.
    shown: Option<&'a Shown>,
    /// What the edits inside a form come to.
    inside: Option<&'a Inside>,
}

/// Whether a property list says something one sequence alone can: which it is,
/// or what all it holds stands for (14.9.3 to 14.9.5).
fn is_one(props: &tinker_pdf_content::MarkedProps) -> bool {
    props.mcid.is_some()
        || props.actual_text.is_some()
        || props.alt.is_some()
        || props.expansion.is_some()
}

/// Refuses a gap nothing can be drawn in that is read as written, or that
/// drawing in changes what comes after it.
fn admits(rewrite: &Rewrite<'_>, index: usize, gap: &Gap) -> Result<(), EditError> {
    let read = rewrite.read;
    let before = read.objects.get(..index).unwrap_or(&read.objects);
    let unended = |object: &objects::Object| {
        matches!(object.kind, ObjectKind::InlineImage { ended: false, .. })
    };
    // A path built on from a point left before it is built on from the last one
    // left, whichever stream left it.
    let leans = |(at, stream): (usize, &Stream<'_>)| {
        let next = rewrite.streams.get(at + 1).and_then(|next| next.run_by);
        let ends = next.map(|form| form.spans().last().map_or(0, |span| span.end));
        ends.unwrap_or(gap.at) < rewrite.known.facts(stream.read).leans
    };
    let depth = std::iter::successors(gap.scope, |scope| read.scopes[*scope].around).count();
    if gap.in_path
        || gap.scopes != depth
        || before.last().is_some_and(unended)
        || rewrite.streams.iter().enumerate().any(leans)
    {
        return Err(rewrite.entangled(index));
    }
    let object = rewrite.id(index);
    if gap.saves >= MAX_SAVED_STATES {
        return Err(EditError::TooDeep { object });
    }
    let Some(inside) = &gap.inside else {
        return Ok(());
    };
    // The text object ends for what is drawn, and another goes on after it.
    let text = inside.object.and_then(|text| read.texts.get(text));
    let Some(text) = text.filter(|text| !text.cut) else {
        return Err(rewrite.entangled(index));
    };
    if text.clips {
        return Err(EditError::ClippingText { object });
    }
    let innermost = gap.scope.and_then(|scope| read.scopes.get(scope));
    if innermost.is_some_and(|scope| scope.begin.start >= text.begin.end) {
        return Err(EditError::SplitsSequence { object });
    }
    Ok(())
}

/// The operators that draw `object` and nothing else of its stream's, in a text
/// object of its own where it is a run, its names the ones of where it is drawn.
fn own_operators(
    carry: &mut Carry<'_, '_>,
    stream: &Stream<'_>,
    object: &objects::Object,
    asked: &Asked<'_>,
) -> Result<(), EditError> {
    let names: &PageResources = &stream.names;
    let named = |carry: &mut Carry<'_, '_>, category: &[u8], name: &[u8], operator: &[u8]| {
        let name = Token::Name(carry.named(names, category, name)?);
        write_operation(&mut carry.out, &[name], operator);
        carry.out.pop();
        Ok(())
    };
    match &object.kind {
        ObjectKind::Path(path) => {
            let operators = &path.operators;
            if !stands_alone(operators) {
                return Err(carry.entangled());
            }
            // Without its `W`: what it clips, it clips where it was.
            for span in &operators.construction {
                carry.out.extend_from_slice(stream.written(span));
            }
            let paint = stream.written(&operators.paint);
            carry.out.extend_from_slice(paint);
            Ok(())
        }
        ObjectKind::Text(run) => {
            // 9.6.5: the procedures of a Type 3 font that brings no resources
            // take the names of whatever shows them.
            let font = object.state.graphics.text.font.as_deref();
            let font = font.filter(|_| !carry.alike(names)).unwrap_or_default();
            let mut codes = HashSet::new();
            for glyph in run.glyphs.iter().filter(|glyph| codes.insert(glyph.code)) {
                let Some(procedure) = names.type3_glyph(font, glyph.code) else {
                    continue;
                };
                if FontSource::type3_scope(names, procedure.font).is_none() {
                    carry.takes_names(&procedure.content, names)?;
                }
            }
            carry.out.extend_from_slice(b"BT\n");
            let place = text::begins(run, asked.shown);
            let own = text::shown_from(stream.written(&run.span), run, asked.shown, &place);
            carry.out.extend(own);
            carry.out.extend_from_slice(b"\nET");
            Ok(())
        }
        ObjectKind::Image(image) => named(carry, b"XObject", &image.name, b"Do"),
        ObjectKind::Form(form) => {
            // It takes something of the stream that draws it, or leaves
            // something there.
            if form.leaves_clip || form.leans || form.reads_pen {
                return Err(carry.entangled());
            }
            // The copy that draws it, whose name is the place's own.
            if let Some(name) = asked.inside.and_then(|inside| inside.name.as_ref()) {
                write_operation(&mut carry.out, &[Token::Name(name.clone())], b"Do");
                carry.out.pop();
                return Ok(());
            }
            let name = &form.invoked.name;
            if !carry.alike(names) && names.form_resources(name).is_none() {
                let content = FontSource::form(names, name).map(|form| form.content);
                carry.takes_names(&content.unwrap_or_default(), names)?;
            }
            named(carry, b"XObject", name, b"Do")
        }
        ObjectKind::Shading { name, .. } => named(carry, b"Shading", name, b"sh"),
        ObjectKind::InlineImage { span, ended } => {
            let mut image = stream.written(span);
            let space = inline_color_space(image).filter(|_| !carry.alike(names));
            if let Some((at, name)) = space {
                let name = carry.named(names, b"ColorSpace", &name)?;
                carry.out.extend_from_slice(&image[..at.start]);
                write_operation(&mut carry.out, &[Token::Name(name)], b"");
                image = &image[at.end..];
            }
            carry.out.extend_from_slice(image);
            // The stream ends in its samples.
            if !ended {
                carry.out.extend_from_slice(b"\nEI");
            }
            Ok(())
        }
    }
}

/// The box of all that `object` paints, drawn under `ctm`, a unit wider on every
/// side than it could be; `None` where nothing of its own bounds it.
fn reach(object: &objects::Object, ctm: &Matrix) -> Option<Area> {
    let state = &object.state.graphics;
    // 8.4.3.5: a join reaches at most the miter limit's share of the width, and a
    // square cap's corner the root of two's.
    let pen = |strokes: bool| match strokes {
        true => state.line_width * stretch(&state.ctm) * state.miter_limit.max(1.5) / 2.0,
        false => 0.0,
    };
    let (x0, y0, x1, y1) = match &object.kind {
        ObjectKind::Path(path) => grown(vector::points_box(&path.segments)?, pen(path.stroke)),
        // A glyph may be drawn past its em box; none goes an em past it.
        ObjectKind::Text(run) => {
            let of = |glyph: &objects::RunGlyph| {
                let quad = glyph.em_box(state.text.size, run.vertical);
                let em = stretch(&glyph.transform) + pen(state.text.render_mode.strokes());
                quad.is_finite().then(|| grown(quad.bounds(), em))
            };
            let boxes: Option<Vec<Area>> = run.glyphs.iter().map(of).collect();
            boxes?.into_iter().reduce(both)?
        }
        ObjectKind::Image(_) | ObjectKind::InlineImage { .. } => unit_square(&state.ctm)?,
        ObjectKind::Form(form) => {
            let content = form.content.as_deref()?;
            vector::points_box(content.bbox.as_deref()?)?
        }
        ObjectKind::Shading { .. } => return None,
    };
    if *ctm == state.ctm {
        return Some(grown((x0, y0, x1, y1), 1.0));
    }
    // What stood at a point stands where the new matrix takes it.
    let moved = carrying(&state.ctm, &Matrix::IDENTITY)?.then(ctm);
    let corners = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)].map(|(x, y)| {
        let (x, y) = moved.apply(x, y);
        PathSegment::LineTo { x, y }
    });
    Some(grown(vector::points_box(&corners)?, 1.0))
}

fn grown((x0, y0, x1, y1): Area, by: f64) -> Area {
    (x0 - by, y0 - by, x1 + by, y1 + by)
}

fn both(a: Area, b: Area) -> Area {
    (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3))
}

fn within(a: Area, b: Area) -> Area {
    (a.0.max(b.0), a.1.max(b.1), a.2.min(b.2), a.3.min(b.3))
}

/// How much longer than it is a length may come out under `m`, at most.
fn stretch(m: &Matrix) -> f64 {
    (m.a * m.a + m.b * m.b + m.c * m.c + m.d * m.d).sqrt()
}

/// The corners of the shape `segments` outline, in order round it; `None` for
/// any but one of three or four straight sides.
pub(super) fn corners(segments: &[PathSegment]) -> Option<Vec<(f64, f64)>> {
    let mut corners: Vec<(f64, f64)> = Vec::new();
    for (at, segment) in segments.iter().enumerate() {
        match *segment {
            PathSegment::MoveTo { x, y } if at == 0 => corners.push((x, y)),
            PathSegment::LineTo { x, y } if at > 0 && at < 5 => corners.push((x, y)),
            PathSegment::Close if at + 1 == segments.len() => {}
            _ => return None,
        }
    }
    if corners.len() > 3 && corners.last() == corners.first() {
        corners.pop();
    }
    (3..=4).contains(&corners.len()).then_some(corners)
}

/// Whether the shape with these three or four `corners` has all of `area` inside
/// it, by either rule: every side has it on the one hand, which of so few sides
/// go round it once.
fn holds(corners: &[(f64, f64)], area: Area) -> bool {
    let sides = || corners.iter().zip(corners.iter().cycle().skip(1));
    let turn = |(a, b): (&(f64, f64), &(f64, f64)), (x, y): (f64, f64)| {
        (b.0 - a.0) * (y - a.1) - (b.1 - a.1) * (x - a.0)
    };
    let first = corners.first().copied().unwrap_or_default();
    // Twice what it covers, less than nothing where it is walked clockwise.
    let covers: f64 = sides().map(|side| turn(side, first)).sum();
    let all = [
        (area.0, area.1),
        (area.2, area.1),
        (area.2, area.3),
        (area.0, area.3),
    ];
    let mut turns = sides().flat_map(|side| all.map(|corner| turn(side, corner)));
    match covers.partial_cmp(&0.0) {
        Some(Ordering::Greater) => turns.all(|turn| turn >= 0.0),
        Some(Ordering::Less) => turns.all(|turn| turn <= 0.0),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::super::Reader;
    use super::*;
    use crate::subset::tests_support::{face, written_support::authored};
    use crate::{Document, DocumentBuilder, FormXObject, ImageData, RenderOptions};

    fn lines(points: &[(f64, f64)], closes: bool) -> Vec<PathSegment> {
        let line = |(at, &(x, y)): (usize, &(f64, f64))| match at {
            0 => PathSegment::MoveTo { x, y },
            _ => PathSegment::LineTo { x, y },
        };
        let mut lines: Vec<PathSegment> = points.iter().enumerate().map(line).collect();
        lines.extend(closes.then_some(PathSegment::Close));
        lines
    }

    /// A shape of three or four sides holds what is inside it, up to its sides,
    /// whichever corner it begins at, whichever way round it goes and however it
    /// ends, turned or not; and none holds what a side cuts, nor does one that
    /// covers nothing, crosses itself or has a corner pushed in past it.
    #[test]
    fn a_shape_of_straight_sides_holds_what_is_inside_it() {
        let square = [(2.0, 3.0), (9.0, 3.0), (9.0, 7.0), (2.0, 7.0)];
        let turned = [(5.0, 0.0), (10.0, 5.0), (5.0, 10.0), (0.0, 5.0)];
        let three = [(0.0, 0.0), (12.0, 0.0), (0.0, 12.0)];
        for (shape, inside, cut) in [
            (&square[..], (2.0, 3.0, 9.0, 7.0), (2.0, 3.0, 9.1, 7.0)),
            (&turned, (3.0, 2.0, 7.0, 7.0), (3.0, 1.9, 7.0, 7.0)),
            (&three, (0.0, 0.0, 6.0, 6.0), (0.0, 0.0, 6.0, 6.1)),
        ] {
            for turn in 0..shape.len() {
                let mut round = shape.to_vec();
                round.rotate_left(turn);
                for _ in 0..2 {
                    round.reverse();
                    let ended: Vec<(f64, f64)> = round.iter().chain(&round[..1]).copied().collect();
                    for segments in [
                        lines(&round, false),
                        lines(&round, true),
                        lines(&ended, false),
                        lines(&ended, true),
                    ] {
                        let corners = corners(&segments).expect("so few sides");
                        assert_eq!(corners.len(), shape.len());
                        assert!(holds(&corners, inside), "{corners:?}");
                        assert!(!holds(&corners, cut), "{corners:?}");
                    }
                }
            }
        }
        let [a, b, c, d] = square;
        for none in [
            [a, c, b, d],
            [a, a, a, a],
            [a, b, a, b],
            [a, b, c, (8.9, 3.1)],
        ] {
            let corners = corners(&lines(&none, true)).expect("so few sides");
            assert!(!holds(&corners, (5.0, 4.0, 6.0, 5.0)), "{none:?}");
        }

        let curve = PathSegment::CurveTo {
            x1: 9.0,
            y1: 3.0,
            x2: 9.0,
            y2: 3.0,
            x3: 9.0,
            y3: 3.0,
        };
        for other in [
            Vec::new(),
            lines(&[a, b], true),
            lines(&[a, b, c, d, (3.0, 3.0)], true),
            lines(&[a, b, c, d, a, b], true),
            [lines(&square, true), lines(&square, true)].concat(),
            [lines(&[a], false), vec![curve], lines(&[c, d], true)].concat(),
        ] {
            assert_eq!(corners(&other), None, "{other:?}");
        }
    }

    /// **What is said to bound an object holds all that a render paints of it**,
    /// where it stands and drawn under another matrix: a join drawn out to a
    /// point, a cap's corners, a glyph as tall as its line, an image turned, a
    /// form by its box. A shading's bound is not its own.
    #[test]
    fn what_an_object_reaches_holds_its_ink() {
        let mut builder = DocumentBuilder::new();
        builder.set_subset_fonts(false);
        assert!(builder.add_embedded_font(b"F0", b"Serif", &face()));
        let dark = ImageData::Gray8 {
            width: 1,
            height: 1,
            data: &[0],
        };
        assert!(builder.add_image(b"Im0", &dark));
        let form = FormXObject {
            bbox: [0.0, 0.0, 60.0, 30.0],
            matrix: Some([1.0, 0.0, 0.4, 1.0, 90.0, 90.0]),
            group: None,
            content: b"-50 -50 300 300 re f",
        };
        assert!(builder.add_form(b"Fm0", &form));
        let cases = [
            "120 130 40 20 re f",
            // As long a point as a miter limit of 20 lets it have.
            "6 w 20 M 90 140 m 150 143 l 90 146 l S",
            "2 0 0 0.5 0 0 cm 20 w 2 J 60 240 m 75 300 l S",
            "BT /F0 40 Tf 90 140 Td (fjgQ) Tj ET",
            "BT /F0 1 Tf 2 Tr 0.1 w 50 0 20 40 110 140 Tm (W) Tj ET",
            "50 20 -20 50 140 120 cm /Im0 Do",
            "/Fm0 Do",
        ];
        let turned = Matrix {
            a: 0.6,
            b: 0.5,
            c: -0.7,
            d: 0.6,
            e: 90.0,
            f: -20.0,
        };
        for drawn in cases {
            let under = |m: Matrix| {
                let Matrix { a, b, c, d, e, f } = m;
                format!("q {a} {b} {c} {d} {e} {f} cm {drawn} Q")
            };
            for content in [under(Matrix::IDENTITY), under(turned)] {
                builder.add_page(300.0, 300.0, |page| page.raw(content.as_bytes()));
            }
        }
        let document = authored("what objects reach", builder.finish());
        let reader = Reader::new(&Document::editor(&document)).expect("a reader");
        for (case, drawn) in cases.iter().enumerate() {
            let pages = [0, 1].map(|page| 2 * case as u32 + page);
            let page = reader.page(pages[0]).expect("the page reads");
            let [object] = &page.source.read.page.objects[..] else {
                panic!("one object");
            };
            let ctm = object.state.graphics.ctm;
            for (index, ctm) in pages.into_iter().zip([ctm, ctm.then(&turned)]) {
                let page = document.page(index).expect("the page");
                let picture = page.render(&RenderOptions::default());
                let (x0, y0, x1, y1) = reach(object, &ctm).expect("it is bounded");
                let mut ink = 0;
                for (at, pixel) in picture.data.chunks_exact(3).enumerate() {
                    if pixel != [255; 3] {
                        let (x, y) = ((at % 300) as f64, 299.0 - (at / 300) as f64);
                        let holds = x0 <= x && y0 <= y && x1 >= x + 1.0 && y1 >= y + 1.0;
                        assert!(holds, "{drawn}, page {index}: {x}, {y}");
                        ink += 1;
                    }
                }
                assert!(ink > 100, "{drawn}, page {index}: {ink} pixels");
            }
        }
    }
}
