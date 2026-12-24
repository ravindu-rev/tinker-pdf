//! One stream's content being rewritten: what stands in place of what in it,
//! gathered object by object and gap by gap, and what every one of them asks of
//! the stream.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

use tinker_pdf_content::objects::{self, ClipSource, StreamObjects, TextPlace, TextReads};
use tinker_pdf_content::splice::{self, Replacement};
use tinker_pdf_content::{write_operation, Matrix, Token, MAX_SAVED_STATES};

use super::carry::{Known, Stream};
use super::parameters::Parameters;
use super::{EditError, ObjectId, PageObject};

/// How many of the objects `counts` counts stand in each marked-content scope of
/// `read`, those in the scopes it holds among them.
pub(super) fn held(read: &StreamObjects, counts: impl Fn(usize) -> bool) -> Vec<usize> {
    let mut held = vec![0; read.scopes.len()];
    for (index, object) in read.objects.iter().enumerate() {
        if let Some(scope) = object.scope.filter(|_| counts(index)) {
            held[scope] += 1;
        }
    }
    // A scope opens after the one around it.
    for index in (0..held.len()).rev() {
        if let Some(around) = read.scopes[index].around.filter(|around| *around < index) {
            held[around] += held[index];
        }
    }
    held
}

/// What an edit asks of a stream's objects together, worked out once.
#[derive(Debug, Default)]
pub(super) struct Facts {
    /// The text objects whose outlines clip something drawn.
    pub(super) clipping: HashSet<usize>,
    /// Where the last path begins that is built on from a point left before it.
    pub(super) leans: usize,
    /// Whether text is shown outside any text object kept.
    pub(super) strays: bool,
}

impl Facts {
    pub(super) fn of(read: &StreamObjects) -> Facts {
        let mut facts = Facts::default();
        let mut used = vec![false; read.clips.len()];
        for object in &read.objects {
            let mut clip = object.state.clip;
            while let Some(index) = clip.filter(|index| !used[*index]) {
                used[index] = true;
                clip = read.clips[index].around;
            }
            match &object.kind {
                objects::ObjectKind::Path(path) if path.operators.leans => {
                    facts.leans = facts.leans.max(path.operators.paint.end);
                }
                objects::ObjectKind::Form(form) => {
                    if form.leans {
                        facts.leans = facts.leans.max(form.invoked.span.end);
                    }
                    facts.strays |= form.reads_pen;
                }
                objects::ObjectKind::Text(run) => facts.strays |= run.inside.is_none(),
                _ => {}
            }
        }
        for (clip, used) in read.clips.iter().zip(used) {
            match &clip.made_by {
                ClipSource::Text(text) if used => {
                    facts.clipping.insert(*text);
                }
                ClipSource::Path { operators, .. } if operators.leans => {
                    facts.leans = facts.leans.max(operators.paint.end);
                }
                _ => {}
            }
        }
        facts
    }
}

/// What the edits inside a form come to for the stream that draws it.
#[derive(Clone, Debug, Default)]
pub(super) struct Inside {
    /// The name of the copy to be drawn instead, where the form is not written
    /// itself.
    pub(super) name: Option<Vec<u8>>,
    /// What was drawn into it by what is in force where it is drawn, and was
    /// not by what was in it.
    pub(super) relied: Parameters,
}

/// One stream's content being rewritten: what stands in place of what in it.
pub(super) struct Rewrite<'r> {
    /// The streams that draw it, the page's own first and itself last.
    pub(super) streams: &'r [Stream<'r>],
    /// Itself.
    pub(super) stream: &'r Stream<'r>,
    /// What it was read as, whose spans are of its bytes.
    pub(super) read: &'r StreamObjects,
    /// The same objects as the page has them.
    pub(super) objects: &'r [PageObject],
    /// The form it is the content of, by its place on the page; none of a page's
    /// own.
    path: &'r [usize],
    /// What of the state it is drawn in the list changes, so that it is no more
    /// what was read.
    pub(super) above: Parameters,
    pub(super) known: &'r Known,
    /// The forms it draws that something is edited in, by their place in it.
    pub(super) inside: BTreeMap<usize, Inside>,
    /// What opens the layer that an object is put in, by its place in it.
    pub(super) layers: BTreeMap<usize, Vec<u8>>,
    /// What is drawn into it by what is in force where it is drawn.
    pub(super) relied: Parameters,
    /// What puts a text object's matrices back, before the operator there that
    /// reads one, with the object they are put back after.
    places: BTreeMap<usize, (usize, Matrix)>,
    /// What is drawn in a gap, by where it is, with the object after it.
    drawn: BTreeMap<usize, (usize, Vec<u8>)>,
    /// What the marked-content scopes that are to say something else begin with instead,
    /// each with an object it is so for.
    begins: BTreeMap<usize, (usize, Vec<u8>)>,
    /// The spans replaced, each with the object it is of.
    replaced: Vec<(usize, Replacement)>,
    /// How many bytes the two write.
    with: usize,
}

impl<'r> Rewrite<'r> {
    /// Nothing changed of the last of `streams`; `None` of none.
    pub(super) fn new(
        streams: &'r [Stream<'r>],
        objects: &'r [PageObject],
        path: &'r [usize],
        above: Parameters,
        known: &'r Known,
    ) -> Option<Rewrite<'r>> {
        let stream = streams.last()?;
        Some(Rewrite {
            streams,
            stream,
            read: stream.read,
            objects,
            path,
            above,
            known,
            inside: BTreeMap::new(),
            layers: BTreeMap::new(),
            relied: Parameters::default(),
            places: BTreeMap::new(),
            drawn: BTreeMap::new(),
            begins: BTreeMap::new(),
            replaced: Vec::new(),
            with: 0,
        })
    }

    pub(super) fn facts(&self) -> Rc<Facts> {
        self.known.facts(self.read)
    }

    /// Refuses to write `bytes` more where that is more than one splice may.
    pub(super) fn room(&self, bytes: usize) -> Result<(), EditError> {
        let bytes = self.with.saturating_add(bytes);
        match bytes > splice::MAX_REPLACED_BYTES {
            true => Err(EditError::TooLarge { bytes }),
            false => Ok(()),
        }
    }

    /// Counts `bytes` more written, where there is room for them.
    fn writes(&mut self, bytes: usize) -> Result<(), EditError> {
        self.room(bytes)?;
        self.with += bytes;
        Ok(())
    }

    /// Writes `with` at `at`, in the gap before the object at `index`.
    pub(super) fn draw(&mut self, index: usize, at: usize, with: Vec<u8>) -> Result<(), EditError> {
        self.writes(with.len())?;
        self.drawn.insert(at, (index, with));
        Ok(())
    }

    /// Has the scope at `scope`, which the object at `index` stands in, begin with `with`.
    pub(super) fn begin(
        &mut self,
        scope: usize,
        index: usize,
        with: Vec<u8>,
    ) -> Result<(), EditError> {
        self.writes(with.len())?;
        self.begins.insert(scope, (index, with));
        Ok(())
    }

    /// What the scope at `scope` begins with, wherever that is.
    pub(super) fn begins(&self, scope: usize) -> &[u8] {
        match self.begins.get(&scope) {
            Some((_, with)) => with,
            None => self.written(&self.read.scopes[scope].begin),
        }
    }

    /// Takes the brackets of the scope at `scope` from where they are, the object at
    /// `index` the last that stood between them.
    pub(super) fn unbracket(&mut self, scope: usize, index: usize) -> Result<(), EditError> {
        self.begins.remove(&scope);
        let own = &self.read.scopes[scope];
        for bracket in [Some(&own.begin), own.end.as_ref()].into_iter().flatten() {
            self.replace(index, bracket.clone(), Vec::new())?;
        }
        Ok(())
    }

    /// What the object at `index` here is called.
    pub(super) fn id(&self, index: usize) -> ObjectId {
        ObjectId::within(self.path, index)
    }

    /// Puts `with` in place of `span`, which is of the object at `index`.
    pub(super) fn replace(
        &mut self,
        index: usize,
        span: Range<usize>,
        with: Vec<u8>,
    ) -> Result<(), EditError> {
        self.writes(with.len())?;
        self.replaced.push((index, Replacement { span, with }));
        Ok(())
    }

    /// The bytes written at `span`.
    pub(super) fn written(&self, span: &Range<usize>) -> &'r [u8] {
        self.stream.written(span)
    }

    /// What draws the object at `index` where `span` does, of a form the copy it
    /// is to be drawn by.
    pub(super) fn draws(&self, index: usize, span: &Range<usize>) -> Cow<'r, [u8]> {
        let inside = self.inside.get(&index);
        match inside.and_then(|inside| inside.name.as_ref()) {
            Some(name) => {
                let mut out = vec![b'\n'];
                write_operation(&mut out, &[Token::Name(name.clone())], b"Do");
                out.pop();
                Cow::Owned(out)
            }
            None => Cow::Borrowed(self.written(span)),
        }
    }

    /// Whether the object at `index` is put in a layer that it is not in as it was read.
    pub(super) fn is_layered(&self, index: usize) -> bool {
        self.layers.contains_key(&index)
    }

    /// `own`, which draws the object at `index`, in the layer that is put in; as it is where that
    /// is in none that it was not in.
    pub(super) fn layered(&self, index: usize, own: Vec<u8>) -> Vec<u8> {
        let Some(opens) = self.layers.get(&index) else {
            return own;
        };
        let is_apart = own.first().is_some_and(u8::is_ascii_whitespace);
        let apart: &[u8] = if is_apart { b"" } else { b"\n" };
        [b"\n", &opens[..], apart, &own, b"\nEMC"].concat()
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

    /// Where the operators from `at` on, a boundary between two, first show
    /// from the pen and first move from the line matrix, as the text object
    /// begun last before it leaves them. After one not kept whole, and before
    /// the first where a stream shows text outside any, either may be.
    pub(super) fn reads_from(&self, at: usize) -> TextReads {
        let texts = &self.read.texts;
        let begun = texts.partition_point(|text| text.begin.end <= at);
        let last = begun.checked_sub(1).and_then(|last| texts.get(last));
        match last {
            Some(text) if !text.cut => text.reads_after(at),
            None if !self.facts().strays => TextReads::default(),
            _ => TextReads {
                pen: Some(at),
                line: Some(at),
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
            self.places.insert(at, (index, place.text));
        }
        if let Some(at) = reads.line {
            self.places.insert(at, (index, place.line));
        }
        Ok(())
    }

    /// Every replacement, in the order of the stream: at one place what is drawn
    /// there first, then what puts the matrices back, and then what stands for
    /// the operator that reads them.
    ///
    /// # Errors
    ///
    /// Where two objects' replacements are of one operator, which content that
    /// draws one inside another's path could ask.
    pub(super) fn finish(self) -> Result<Vec<Replacement>, EditError> {
        let mut list: Vec<(usize, Replacement)> = Vec::new();
        for (at, (index, with)) in &self.drawn {
            let (span, with) = (*at..*at, with.clone());
            list.push((*index, Replacement { span, with }));
        }
        for (at, (index, matrix)) in &self.places {
            let mut with = vec![b'\n'];
            write_matrix(&mut with, matrix, b"Tm");
            let span = *at..*at;
            list.push((*index, Replacement { span, with }));
        }
        for (scope, (index, with)) in &self.begins {
            let (span, with) = (self.read.scopes[*scope].begin.clone(), with.clone());
            list.push((*index, Replacement { span, with }));
        }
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
