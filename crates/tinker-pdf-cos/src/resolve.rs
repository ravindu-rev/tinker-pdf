//! Reading objects through a view of a document: the file as it was opened,
//! or an editor's overlay over it.
//!
//! Feature documentation: `docs/features/editing.md`.

use std::borrow::Cow;
use std::ops::Deref;
use std::sync::Arc;

use crate::appearance::{RichTexts, StandIns};
use crate::doc::{CosDocument, CosError};
use crate::flight::{Filled, Flights};
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};
use crate::warn::WarningKind;
use crate::work::Work;

/// Where objects are read from.
///
/// [`CosDocument`] reads the file. [`crate::edit::DocumentEditor`] reads its
/// own changes first and the file underneath them, which is what lets one
/// edit see the edits made before it: a field the editor has `put` and listed
/// in `/Fields` is in its `fields()`, and a catalog it has changed is the
/// catalog the next change starts from.
///
/// The methods carry [`CosDocument`]'s own names and types, so a walk written
/// against this trait reads exactly as it did against a document. Four are
/// required; the rest follow from them, and a document overrides those with
/// its own cycle-tracking, warning-recording versions.
pub trait Resolve {
    /// The document underneath: the name table every [`Name`] here was
    /// interned in, and the sink warnings go to.
    fn document(&self) -> &CosDocument;

    /// One object, as this view has it. An object the view has deleted, or
    /// the file never had, is null (7.3.10).
    ///
    /// # Errors
    /// As [`CosDocument::get`].
    fn get(&self, r: ObjRef) -> Result<Arc<Object>, CosError>;

    /// The trailer (7.5.5), as this view has it.
    fn trailer(&self) -> Cow<'_, Dict>;

    /// A stream's bytes with its filters applied.
    ///
    /// # Errors
    /// As [`CosDocument::stream_decoded`].
    fn stream_decoded(&self, r: ObjRef) -> Result<Vec<u8>, CosError>;

    /// Follows indirect references until something else comes back, at most
    /// [`crate::limits::MAX_RESOLVE_DEPTH`] of them.
    fn resolve(&self, object: &Object) -> Arc<Object> {
        let Some(mut at) = object.as_objref() else {
            return Arc::new(object.clone());
        };
        for _ in 0..self.document().limits().objects.max_resolve_depth {
            let Ok(next) = self.get(at) else {
                return Arc::new(Object::Null);
            };
            match next.as_objref() {
                Some(further) => at = further,
                None => return next,
            }
        }
        Arc::new(Object::Null)
    }

    /// The value of `key` in `dict`, resolved; null when absent.
    fn resolve_key(&self, dict: &Dict, key: Name) -> Arc<Object> {
        match dict.get(key) {
            Some(object) => self.resolve(object),
            None => Arc::new(Object::Null),
        }
    }

    /// Whether what `r` names is a stream. A view may hand one of its own back as
    /// its dictionary alone ([`Resolve::get`] over an editor), so it is asked here
    /// rather than read off the object.
    fn is_stream(&self, r: ObjRef) -> bool {
        self.get(r).is_ok_and(|object| object.as_stream().is_some())
    }

    /// The object `object` refers to, followed as [`Resolve::resolve`] follows it: the
    /// one that is what is resolved, and no reference further. `None` where `object` is
    /// no reference.
    fn object_named(&self, object: &Object) -> Option<ObjRef> {
        let mut at = object.as_objref()?;
        for _ in 0..self.document().limits().objects.max_resolve_depth {
            match self.get(at).ok()?.as_objref() {
                Some(further) => at = further,
                None => return Some(at),
            }
        }
        None
    }

    /// [`Resolve::object_named`] of the object `r`, with what it is.
    fn object_behind(&self, mut r: ObjRef) -> Option<(ObjRef, Arc<Object>)> {
        for _ in 0..self.document().limits().objects.max_resolve_depth {
            let object = self.get(r).ok()?;
            match object.as_objref() {
                Some(further) => r = further,
                None => return Some((r, object)),
            }
        }
        None
    }

    /// The stream `object` refers to, followed as [`Resolve::resolve`] follows it,
    /// or `None` where that is anything else.
    fn stream_named(&self, object: &Object) -> Option<ObjRef> {
        let mut at = object.as_objref()?;
        for _ in 0..self.document().limits().objects.max_resolve_depth {
            if self.is_stream(at) {
                return Some(at);
            }
            at = self.get(at).ok()?.as_objref()?;
        }
        None
    }

    /// The catalog (7.7.2): the trailer's `/Root`, as this view has it.
    fn catalog(&self) -> Option<Arc<Dict>> {
        let root = self.trailer().get_ref(Name::ROOT)?;
        let object = self.get(root).ok()?;
        object.as_dict().map(|d| Arc::new(d.clone()))
    }

    /// The symbol for `bytes` in the document's name table.
    fn intern(&self, bytes: &[u8]) -> Name {
        self.document().intern(bytes)
    }

    /// The bytes behind a symbol.
    fn name_bytes(&self, name: Name) -> Option<Arc<[u8]>> {
        self.document().name_bytes(name)
    }

    /// Records a warning against the document (ruling 10).
    fn warn(&self, kind: WarningKind) {
        self.document().warn(kind);
    }

    /// The first object number nothing uses, from which what is drawn over this
    /// view numbers the objects it brings with it ([`crate::appearance::Drawn`]).
    fn unused_number(&self) -> u32 {
        self.document().unused_number()
    }

    /// The faces this view has for text that no font of its document's draws, or
    /// `None` for a view that has none.
    fn stand_ins(&self) -> Option<&dyn StandIns> {
        None
    }

    /// Who sets the rich text (12.7.3.4) of what is drawn over this view, or `None` for
    /// a view that has nobody to.
    fn rich_texts(&self) -> Option<&dyn RichTexts> {
        None
    }
}

impl Resolve for CosDocument {
    fn document(&self) -> &CosDocument {
        self
    }

    fn get(&self, r: ObjRef) -> Result<Arc<Object>, CosError> {
        CosDocument::get(self, r)
    }

    fn trailer(&self) -> Cow<'_, Dict> {
        Cow::Borrowed(CosDocument::trailer(self))
    }

    fn stream_decoded(&self, r: ObjRef) -> Result<Vec<u8>, CosError> {
        CosDocument::stream_decoded(self, r)
    }

    fn resolve(&self, object: &Object) -> Arc<Object> {
        CosDocument::resolve(self, object)
    }

    fn resolve_key(&self, dict: &Dict, key: Name) -> Arc<Object> {
        CosDocument::resolve_key(self, dict, key)
    }

    fn catalog(&self) -> Option<Arc<Dict>> {
        CosDocument::catalog(self)
    }
}

/// `dict`'s `key` as an array, and the object that array is, where it is one of
/// its own: a direct one is read where it stands, and an indirect one into
/// `held`, so it is not copied to be read.
///
/// Any number of nodes may name one array, and each by a reference of its own
/// to it, so a walk that is to cost what the file states knows the array by the
/// object the references end at.
pub(crate) fn array_at<'a, R: Resolve + ?Sized>(
    doc: &R,
    dict: &'a Dict,
    key: Name,
    held: &'a mut Option<Arc<Object>>,
) -> Option<(Option<ObjRef>, &'a [Object])> {
    let value = dict.get(key)?;
    if let Object::Array(items) = value {
        return Some((None, items));
    }
    let mut at = value.as_objref()?;
    for _ in 0..doc.document().limits().objects.max_resolve_depth {
        let object = doc.get(at).ok()?;
        match object.as_objref() {
            Some(further) => at = further,
            None => {
                let held: &'a Arc<Object> = held.insert(object);
                return held.as_array().map(|items| (Some(at), items));
            }
        }
    }
    // The document says what it says of any chain without an end.
    doc.resolve(value);
    None
}

/// The bytes of the text that stands in the stream `r` (7.9.3), for
/// [`decode_text_string`](crate::decode_text_string): its data, and nothing of one that is
/// encrypted in a document that nobody has opened, whose strings are empty for that too.
///
/// # Errors
/// As [`CosDocument::stream_decoded`].
#[doc(hidden)]
pub fn text_stream<R: Resolve + ?Sized>(doc: &R, r: ObjRef) -> Result<Vec<u8>, CosError> {
    match doc.document().hides_stream(r) {
        true => Ok(Vec::new()),
        false => doc.stream_decoded(r),
    }
}

/// The first `N` numbers that `dict` has under `key`: [`first_numbers`] of what is there.
#[must_use]
pub fn first_numbers_at<const N: usize, R: Resolve + ?Sized>(
    doc: &R,
    dict: &Dict,
    key: Name,
) -> Option<[f64; N]> {
    first_numbers(doc, dict.get(key)?)
}

/// The first `N` items of the array `value` is, as numbers, wherever that is: the array may
/// be an object of its own, and so may each of its items (7.3.10). No more of an array is
/// read, nor any of it copied, since one can be as long as its file and the entry of any
/// number of dictionaries. `None` where one of those items is not there, or is no finite
/// number.
#[must_use]
pub fn first_numbers<const N: usize, R: Resolve + ?Sized>(
    doc: &R,
    value: &Object,
) -> Option<[f64; N]> {
    let number = |item: &Object| match item {
        Object::Ref(_) => doc.resolve(item).as_number(),
        own => own.as_number(),
    };
    let first = |value: &Object| {
        let mut numbers = [0.0; N];
        let items = value.as_array()?.get(..N)?;
        for (place, item) in numbers.iter_mut().zip(items) {
            *place = number(item).filter(|number| number.is_finite())?;
        }
        Some(numbers)
    };
    match value {
        Object::Ref(_) => first(&doc.resolve(value)),
        own => first(own),
    }
}

/// An object as it was found, which is no copy of it.
#[doc(hidden)]
pub enum Looked<'a> {
    /// The one that was asked about, or one of a set.
    Held(&'a Object),
    /// One of a document.
    Shared(Arc<Object>),
}

impl<'a> Looked<'a> {
    /// What is found where there is nothing (7.3.10).
    pub(crate) const NULL: Looked<'static> = Looked::Held(&Object::Null);

    /// `object`, or what it refers to: [`Resolve::resolve`], which copies an object that is
    /// no reference.
    pub fn at<R: Resolve + ?Sized>(doc: &R, object: &'a Object) -> Looked<'a> {
        match object {
            Object::Ref(_) => Looked::Shared(doc.resolve(object)),
            own => Looked::Held(own),
        }
    }

    /// What `dict` has under `key` ([`Looked::at`]), or null.
    pub fn key<R: Resolve + ?Sized>(doc: &R, dict: &'a Dict, key: Name) -> Looked<'a> {
        match dict.get(key) {
            Some(value) => Looked::at(doc, value),
            None => Looked::NULL,
        }
    }
}

impl Deref for Looked<'_> {
    type Target = Object;

    fn deref(&self) -> &Object {
        match self {
            Looked::Held(object) => object,
            Looked::Shared(object) => object,
        }
    }
}

/// What `read` makes of `value`, which may stand behind a reference (7.3.10): it is not
/// copied to be read.
pub(crate) fn behind<R: Resolve + ?Sized, T>(
    doc: &R,
    value: &Object,
    read: impl FnOnce(&Object) -> T,
) -> T {
    match value {
        Object::Ref(_) => read(&doc.resolve(value)),
        own => read(own),
    }
}

/// The integer `dict` has under `key`, direct or behind a reference.
pub(crate) fn integer_at<R: Resolve + ?Sized>(doc: &R, dict: &Dict, key: Name) -> Option<i64> {
    integer(doc, dict.get(key)?)
}

/// An integer, direct or behind a reference.
pub(crate) fn integer<R: Resolve + ?Sized>(doc: &R, object: &Object) -> Option<i64> {
    match object {
        Object::Int(n) => Some(*n),
        Object::Ref(_) => doc.resolve(object).as_int(),
        _ => None,
    }
}

/// A view that counts: each stream it decodes counts into an operation's
/// tally, and so does each key it is asked to look up by its bytes where a
/// constant stands for it; everything it reads is the view underneath's, read
/// the way that view reads it.
///
/// Code written against [`Resolve`] counts its decodes when it is handed
/// this view instead of the one under it — a font's CMaps and its
/// `/CIDToGIDMap`, read while a scope resolves it, are counted that way, and
/// so is every key reading the font spells out rather than takes as a
/// [`Name`] constant. Over a [`crate::DocumentEditor`] that counts its own
/// decodes, wrap it in none: each decode would count twice.
pub struct Counting<'a, R: Resolve + ?Sized> {
    inner: &'a R,
    work: &'a Work,
}

impl<'a, R: Resolve + ?Sized> Counting<'a, R> {
    /// `inner`, counting each stream it decodes into `work`.
    #[must_use]
    pub fn new(inner: &'a R, work: &'a Work) -> Counting<'a, R> {
        Counting { inner, work }
    }
}

impl<R: Resolve + ?Sized> Resolve for Counting<'_, R> {
    fn document(&self) -> &CosDocument {
        self.inner.document()
    }

    fn get(&self, r: ObjRef) -> Result<Arc<Object>, CosError> {
        self.inner.get(r)
    }

    fn trailer(&self) -> Cow<'_, Dict> {
        self.inner.trailer()
    }

    /// The view underneath's decode, counted when a chain ran: on bytes
    /// handed back, or on the chain's own refusal.
    fn stream_decoded(&self, r: ObjRef) -> Result<Vec<u8>, CosError> {
        let out = self.inner.stream_decoded(r);
        if matches!(out, Ok(_) | Err(CosError::Filter(_))) {
            crate::streams::count_run(Some(self.work), r, &out);
        }
        out
    }

    fn resolve(&self, object: &Object) -> Arc<Object> {
        self.inner.resolve(object)
    }

    fn resolve_key(&self, dict: &Dict, key: Name) -> Arc<Object> {
        self.inner.resolve_key(dict, key)
    }

    fn is_stream(&self, r: ObjRef) -> bool {
        self.inner.is_stream(r)
    }

    fn catalog(&self) -> Option<Arc<Dict>> {
        self.inner.catalog()
    }

    /// The view underneath's symbol, counted as a key looked up by its bytes
    /// when it is one the table pre-interns ([`Name::is_preinterned`]): a
    /// lookup its constant would have answered.
    fn intern(&self, bytes: &[u8]) -> Name {
        let name = self.inner.intern(bytes);
        if name.is_preinterned() {
            self.work.add(crate::work::Counter::KeysLookedUp, 1);
        }
        name
    }

    fn name_bytes(&self, name: Name) -> Option<Arc<[u8]>> {
        self.inner.name_bytes(name)
    }

    fn warn(&self, kind: WarningKind) {
        self.inner.warn(kind);
    }

    fn unused_number(&self) -> u32 {
        self.inner.unused_number()
    }

    fn stand_ins(&self) -> Option<&dyn StandIns> {
        self.inner.stand_ins()
    }

    fn rich_texts(&self) -> Option<&dyn RichTexts> {
        self.inner.rich_texts()
    }
}

/// What one decode of a stream answered: its bytes, or its chain's refusal.
type Decode = Result<Arc<Vec<u8>>, CosError>;

/// The streams one operation has decoded, each by its reference in the
/// document the operation reads (`docs/design/performance.md`, P-03, "The
/// cache: who holds it, and its key"): what lets an operation decode each
/// stream once however many of its readers ask for it.
///
/// It keeps what a chain answered — the bytes, behind an `Arc` so that a later
/// read is handed them rather than a copy, or the chain's refusal — and
/// nothing else. A reference that names no stream ran no chain and is not
/// kept. A later read runs nothing, so it raises none of the warnings the
/// first raised, as a second read of a cached object raises none.
///
/// One an operation, made by the door the operation goes through and dropped
/// when it returns: it holds every stream the operation reads until then.
/// **Single-flight**, a map of leaf fills ([`Flights::of_leaves`]): a decode
/// runs a stream's chain and waits on nothing, so the threads of one pooled
/// operation that read one stream at once decode it once — the first runs
/// the chain, outside the lock, and the others wait for its answer, from
/// inside fills of their own too, as a scope's font program is filled — and a
/// read made inside another decode never waits, so no read can deadlock, a
/// stream whose own `/Length` points into it included.
#[derive(Debug)]
pub struct DecodedStreams {
    streams: Flights<ObjRef, Decode>,
}

impl Default for DecodedStreams {
    fn default() -> Self {
        DecodedStreams {
            streams: Flights::of_leaves(),
        }
    }
}

impl DecodedStreams {
    /// Streams of an operation that has decoded none yet.
    #[must_use]
    pub fn new() -> DecodedStreams {
        DecodedStreams::default()
    }

    /// `r`'s bytes with its filters applied, read once an operation: what
    /// the operation's first read of `r` answered, and on that first read
    /// what `decode` answers, kept when a chain ran — the bytes, or the
    /// chain's refusal ([`CosError::Filter`]).
    ///
    /// Two threads that read one stream at once run `decode` once: the
    /// second waits for the first's answer, whatever fills of other maps it
    /// has open, unless it is itself decoding a stream, when it decodes this
    /// one for itself and keeps nothing. `decode` waits on nothing (rule 6 of
    /// [`Flights`]): it runs a stream's chain, and every single-flight read it
    /// makes computes rather than waits.
    ///
    /// # Errors
    /// What `decode` answered, now or at the first read.
    pub fn read(
        &self,
        r: ObjRef,
        decode: impl FnOnce() -> Result<Vec<u8>, CosError>,
    ) -> Result<Arc<Vec<u8>>, CosError> {
        self.streams.read(r, || {
            let read = decode().map(Arc::new);
            // A reference that names no stream ran no chain: nothing is kept,
            // and the next read asks again.
            if matches!(read, Ok(_) | Err(CosError::Filter(_))) {
                Filled::Keep(read)
            } else {
                Filled::Once(read)
            }
        })
    }
}

/// A view that decodes each stream once an operation: its `stream_decoded`
/// answers from the operation's [`DecodedStreams`], and asks the view
/// underneath only for a stream the operation has not read yet. Everything
/// else is the view underneath's, read the way that view reads it — a
/// [`Counting`] view's count of the keys it looks up included.
///
/// Code written against [`Resolve`] decodes each stream once an operation when
/// it is handed this view: a font's CMaps and its `/CIDToGIDMap`, read again by
/// every scope of a render, a text extraction or a save that reads the font,
/// are decoded by the first. Over a [`Counting`] view, only the reads that run
/// a chain count.
pub struct Cached<'a, R: Resolve + ?Sized> {
    inner: &'a R,
    streams: &'a DecodedStreams,
}

impl<'a, R: Resolve + ?Sized> Cached<'a, R> {
    /// `inner`, decoding each stream through `streams`.
    #[must_use]
    pub fn new(inner: &'a R, streams: &'a DecodedStreams) -> Cached<'a, R> {
        Cached { inner, streams }
    }
}

impl<R: Resolve + ?Sized> Resolve for Cached<'_, R> {
    fn document(&self) -> &CosDocument {
        self.inner.document()
    }

    fn get(&self, r: ObjRef) -> Result<Arc<Object>, CosError> {
        self.inner.get(r)
    }

    fn trailer(&self) -> Cow<'_, Dict> {
        self.inner.trailer()
    }

    /// The operation's read of `r`, made through the view underneath the
    /// first time it is asked.
    fn stream_decoded(&self, r: ObjRef) -> Result<Vec<u8>, CosError> {
        self.streams
            .read(r, || self.inner.stream_decoded(r))
            .map(|bytes| bytes.as_ref().clone())
    }

    fn resolve(&self, object: &Object) -> Arc<Object> {
        self.inner.resolve(object)
    }

    fn resolve_key(&self, dict: &Dict, key: Name) -> Arc<Object> {
        self.inner.resolve_key(dict, key)
    }

    fn is_stream(&self, r: ObjRef) -> bool {
        self.inner.is_stream(r)
    }

    fn catalog(&self) -> Option<Arc<Dict>> {
        self.inner.catalog()
    }

    fn intern(&self, bytes: &[u8]) -> Name {
        self.inner.intern(bytes)
    }

    fn name_bytes(&self, name: Name) -> Option<Arc<[u8]>> {
        self.inner.name_bytes(name)
    }

    fn warn(&self, kind: WarningKind) {
        self.inner.warn(kind);
    }

    fn unused_number(&self) -> u32 {
        self.inner.unused_number()
    }

    fn stand_ins(&self) -> Option<&dyn StandIns> {
        self.inner.stand_ins()
    }

    fn rich_texts(&self) -> Option<&dyn RichTexts> {
        self.inner.rich_texts()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::appearance::tests::{form_doc, parsed};

    /// An array and each of its items may be an object of its own (7.3.10), and nothing
    /// past the numbers asked for has a say.
    #[test]
    fn the_first_numbers_of_an_array_are_read_wherever_they_are() {
        let doc = form_doc("", &["2.5", "[1 4 0 R 3]"]);
        let read = |entry: &str| {
            let dict = parsed(&doc, &format!("<< /K {entry} >>"));
            first_numbers_at::<3, _>(&doc, &dict, doc.intern(b"K"))
        };
        for entry in [
            "[1 2.5 3]",
            "[1 4 0 R 3]",
            "5 0 R",
            "[1 2.5 3 /No]",
            "[1 4 0 R 3 9 0 R]",
        ] {
            assert_eq!(read(entry), Some([1.0, 2.5, 3.0]), "{entry}");
        }
        for entry in [
            "null",
            "9 0 R",
            "4 0 R",
            "[]",
            "[1 2.5]",
            "[1 /No 2.5 3]",
            "[1 9 0 R 3]",
            "[1 5 0 R 3]",
        ] {
            assert_eq!(read(entry), None, "{entry}");
        }
        assert_eq!(
            first_numbers_at::<3, _>(&doc, &Dict::new(), Name::TYPE),
            None
        );
    }

    /// 1 the catalog, 2 a flate stream of `PLAIN`, 3 the same stream under
    /// `/DecodeParms` that describe no stream — a predictor row of no
    /// columns — 4 a number.
    fn document() -> CosDocument {
        let deflated = tinker_pdf_filters::zlib_compress(PLAIN);
        let flate = |parms: &str| {
            let mut out = format!(
                "<< /Filter /FlateDecode{parms} /Length {} >>\nstream\n",
                deflated.len()
            )
            .into_bytes();
            out.extend_from_slice(&deflated);
            out.extend_from_slice(b"\nendstream");
            out
        };
        let objects: Vec<Vec<u8>> = vec![
            b"<< /Type /Catalog >>".to_vec(),
            flate(""),
            flate(" /DecodeParms << /Predictor 12 /Columns 0 >>"),
            b"42".to_vec(),
        ];
        let mut out = b"%PDF-1.7\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
            out.extend_from_slice(body);
            out.extend_from_slice(b"\nendobj\n");
        }
        let xref = out.len();
        out.extend_from_slice(
            format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
        );
        for offset in offsets {
            out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
                objects.len() + 1
            )
            .as_bytes(),
        );
        CosDocument::open(out).expect("the fixture opens")
    }

    const PLAIN: &[u8] = b"0 0 m 10 10 l S";

    #[test]
    fn a_counting_view_counts_each_decode_and_reads_what_its_inner_view_reads() {
        let doc = document();
        let work = Work::new();
        let view = Counting::new(&doc, &work);
        let stream = ObjRef::new(2, 0);
        for _ in 0..2 {
            assert_eq!(view.stream_decoded(stream).expect("it decodes"), PLAIN);
        }
        assert_eq!(view.get(stream).ok(), doc.get(stream).ok());
        assert_eq!(*view.trailer(), *Resolve::trailer(&doc));
        let stats = work.stats();
        assert_eq!(stats.streams_decoded, 2);
        assert_eq!(stats.most_decodes_of_one_stream, 2);
        assert_eq!(stats.bytes_decoded, 2 * PLAIN.len() as u64);
    }

    #[test]
    fn a_refusal_is_a_run_and_a_reference_to_no_stream_is_not() {
        let doc = document();
        let work = Work::new();
        let view = Counting::new(&doc, &work);
        let refused = view.stream_decoded(ObjRef::new(3, 0));
        let not_a_stream = view.stream_decoded(ObjRef::new(4, 0));
        let missing = view.stream_decoded(ObjRef::new(9, 0));
        assert!(
            matches!(refused, Err(CosError::Filter(_))),
            "{refused:?}: the chain refuses its parameters"
        );
        assert!(not_a_stream.is_err() && missing.is_err());
        let stats = work.stats();
        assert_eq!(stats.streams_decoded, 1, "the refusal alone ran a chain");
        assert_eq!(stats.bytes_decoded, 0);
    }

    /// A pre-interned key looked up by its bytes counts, the symbol being the
    /// constant's; any other name looked up does not.
    #[test]
    fn a_key_looked_up_by_its_bytes_counts_and_a_resource_name_does_not() {
        let doc = document();
        let work = Work::new();
        let view = Counting::new(&doc, &work);
        assert_eq!(view.intern(b"Font"), Name::FONT);
        assert_eq!(view.intern(b"Type"), Name::TYPE);
        assert_eq!(view.intern(b"F0"), doc.intern(b"F0"));
        assert_eq!(work.stats().keys_looked_up, 2);
        assert_eq!(work.stats().work(), 2);
    }

    /// A stream read three times through the cached view over a counting
    /// one runs its chain once, and every read hands back what that run
    /// decoded; another stream is another run.
    #[test]
    fn a_cached_view_decodes_each_stream_once_an_operation() {
        let doc = document();
        let work = Work::new();
        let counting = Counting::new(&doc, &work);
        let streams = DecodedStreams::new();
        let view = Cached::new(&counting, &streams);
        let stream = ObjRef::new(2, 0);
        for _ in 0..3 {
            assert_eq!(view.stream_decoded(stream).expect("it decodes"), PLAIN);
        }
        let stats = work.stats();
        assert_eq!(stats.streams_decoded, 1, "one run for three reads");
        assert_eq!(stats.most_decodes_of_one_stream, 1);
        assert_eq!(stats.bytes_decoded, PLAIN.len() as u64);

        // The same streams under a second view of the operation: kept already.
        let again = Cached::new(&counting, &streams);
        assert_eq!(again.stream_decoded(stream).expect("it decodes"), PLAIN);
        assert_eq!(work.stats().streams_decoded, 1, "the operation's read");
        // Everything else is the view underneath's, its count of keys too.
        assert_eq!(view.get(stream).ok(), doc.get(stream).ok());
        assert_eq!(view.intern(b"Font"), Name::FONT);
        assert_eq!(work.stats().keys_looked_up, 1);
    }

    /// A chain's refusal is kept as firmly as bytes, and its warning raised
    /// once; a reference that names no stream ran no chain, and is asked of
    /// the view underneath at every read.
    #[test]
    fn a_refusal_is_kept_and_a_reference_to_no_stream_is_not() {
        let doc = document();
        let streams = DecodedStreams::new();
        let refused = ObjRef::new(3, 0);
        let mut runs = 0;
        for _ in 0..2 {
            let read = streams.read(refused, || {
                runs += 1;
                doc.stream_decoded(refused)
            });
            assert!(matches!(read, Err(CosError::Filter(_))), "{read:?}");
        }
        assert_eq!(runs, 1, "the refusal is the operation's answer");
        let bad = doc
            .warnings()
            .iter()
            .filter(|warning| warning.kind == WarningKind::FilterParamsBad)
            .count();
        assert_eq!(bad, 1, "the refusal's warning, raised by its one run");

        let not_a_stream = ObjRef::new(4, 0);
        let mut asked = 0;
        for _ in 0..2 {
            let read = streams.read(not_a_stream, || {
                asked += 1;
                doc.stream_decoded(not_a_stream)
            });
            assert!(matches!(read, Err(CosError::NotAStream(_))), "{read:?}");
        }
        assert_eq!(asked, 2, "nothing ran, so nothing was kept");
    }

    /// Bytes kept are handed out, never copied: two reads of one stream are
    /// one allocation.
    #[test]
    fn a_kept_stream_is_handed_out_rather_than_copied() {
        let doc = document();
        let streams = DecodedStreams::new();
        let stream = ObjRef::new(2, 0);
        let first = streams
            .read(stream, || doc.stream_decoded(stream))
            .expect("it decodes");
        let second = streams
            .read(stream, || panic!("a kept stream is not decoded again"))
            .expect("it is kept");
        assert!(Arc::ptr_eq(&first, &second));
        assert_eq!(first.as_slice(), PLAIN);
    }

    /// The streams of one operation are shared between threads.
    #[test]
    fn decoded_streams_are_shared_between_threads() {
        fn shared<T: Send + Sync>() {}
        shared::<DecodedStreams>();
        let doc = document();
        let streams = DecodedStreams::new();
        let stream = ObjRef::new(2, 0);
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    let read = streams
                        .read(stream, || doc.stream_decoded(stream))
                        .expect("it decodes");
                    assert_eq!(read.as_slice(), PLAIN);
                });
            }
        });
    }

    /// **A stream two scopes read at once from inside fills of their own is
    /// decoded once** (`Flights`' rule 6): two threads, each inside a fill of
    /// a map of its own — two pages' scopes filling one font's program — read
    /// one stream through the operation's streams, every decode slow enough
    /// that the second read comes while the first decodes, and the second
    /// waits for that decode rather than running the chain again.
    #[test]
    fn a_stream_read_from_inside_fills_of_other_maps_is_decoded_once() {
        let doc = document();
        let work = Work::new();
        let streams = DecodedStreams::new();
        let stream = ObjRef::new(2, 0);
        let started = std::sync::Barrier::new(2);
        let scopes: [Flights<u32, Vec<u8>>; 2] = [Flights::new(), Flights::new()];
        std::thread::scope(|threads| {
            for scope in &scopes {
                let (doc, work, streams, started) = (&doc, &work, &streams, &started);
                threads.spawn(move || {
                    let program = scope.read(1, || {
                        started.wait();
                        let read = streams.read(stream, || {
                            std::thread::sleep(std::time::Duration::from_millis(100));
                            doc.stream_decoded_counted(stream, Some(work))
                        });
                        Filled::Keep(read.expect("it decodes").as_ref().clone())
                    });
                    assert_eq!(program, PLAIN);
                });
            }
        });
        let stats = work.stats();
        assert_eq!(stats.streams_decoded, 1, "one run for both scopes");
        assert_eq!(stats.most_decodes_of_one_stream, 1);
    }
}
