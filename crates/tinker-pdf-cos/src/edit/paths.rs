//! Objects by path: `/Root/Pages/Kids/0`, read, set and removed.
//!
//! A path starts at the trailer (7.5.5), or at an object it names, and each
//! step takes a dictionary's key or an array's position. A reference standing
//! on the way is followed, so a path says what a value is under and never how
//! many objects the file spread that over; what a set or a removal changes is
//! the one entry the last step names, in whichever object holds it.
//!
//! A path reads the document a save of the editor would write: everything the
//! editor has put, and, while a page operation's order waits for a save to
//! write it, the page tree over that order. What a save leaves out with a page
//! that a page operation took out ([`DocumentEditor::delete_page`]) a path
//! reads until then.

use std::fmt;
use std::str::FromStr;
use std::sync::Arc;

use super::DocumentEditor;
use crate::limits;
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object, StreamObj};
use crate::pages;
use crate::resolve::Resolve;

/// Where a path through a document's objects starts: the trailer, or an
/// object.
///
/// ```
/// # use tinker_pdf_cos::{EntryHolder, ObjRef, ObjectPath, ObjectPathError};
/// let from_the_trailer = ObjectPath::parse("/Root/Pages")?;
/// assert_eq!(from_the_trailer.holder, EntryHolder::Trailer);
/// let from_an_object = ObjectPath::parse("12 0 R/Kids")?;
/// assert_eq!(from_an_object.holder, EntryHolder::Object(ObjRef::new(12, 0)));
/// # Ok::<(), ObjectPathError>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum EntryHolder {
    /// The trailer (7.5.5).
    Trailer,
    /// An object in the document.
    Object(ObjRef),
}

/// One step of a path, from a value to one inside it.
///
/// ```
/// # use tinker_pdf_cos::{ObjectPath, ObjectPathError, PathStep};
/// // Which kid of the page tree's root a path goes through.
/// let path = ObjectPath::parse("/Root/Pages/Kids/3/Annots/0")?;
/// let kid = path.steps.windows(2).find_map(|pair| match pair {
///     [PathStep::Key(key), PathStep::Index(position)] if key == b"Kids" => Some(*position),
///     _ => None,
/// });
/// assert_eq!(kid, Some(3));
/// # Ok::<(), ObjectPathError>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PathStep {
    /// A dictionary key, as its bytes.
    Key(Vec<u8>),
    /// An array position, counted from zero.
    Index(usize),
}

/// A place in a document's object graph: where a path starts, and the keys and
/// positions from there down.
///
/// Its text is `/Root/Pages/Kids/0`: from the trailer, a `/` before each step,
/// a key spelled as a name is (7.3.5, so a space in one is `#20`) and a
/// position by its digits. One that starts at an object says so first,
/// `12 0 R/Kids/0`; the trailer itself is `trailer`, which may stand before
/// any path from it. [`fmt::Display`] writes that text and [`FromStr`] reads it
/// back to the same path.
///
/// A key and a position are told apart by how they are spelled, not by what
/// stands there: digits are a position, and where a path takes a position into
/// a dictionary it is the key those digits spell, so `/CharProcs/0` finds the
/// glyph named `0`. A key that must not be read as a position escapes its
/// first digit, `#30`.
///
/// ```
/// # use tinker_pdf_cos::{ObjRef, ObjectPath, ObjectPathError};
/// let kids = ObjectPath::trailer().key(b"Root").key(b"Pages").key(b"Kids");
/// let third = kids.index(2);
/// assert_eq!(third.text(), "/Root/Pages/Kids/2");
/// assert_eq!(ObjectPath::parse("/Root/Pages/Kids/2")?, third);
///
/// // A name with a space in it, and a glyph whose name is a digit.
/// let glyph = ObjectPath::object(ObjRef::new(12, 0)).key(b"Char Procs").key(b"0");
/// assert_eq!(glyph.text(), "12 0 R/Char#20Procs/#30");
/// # Ok::<(), ObjectPathError>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ObjectPath {
    /// Where it starts.
    pub holder: EntryHolder,
    /// The keys and positions from there.
    pub steps: Vec<PathStep>,
}

/// Why a path was not read, set or removed. Nothing was changed.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, ObjectPathError};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// // The document has one page, and the fourth would say how it is turned.
/// let Err(ObjectPathError::Missing { at }) = editor.object_at("/Root/Pages/Kids/3/Rotate") else {
///     return Err("there is a fourth page".into());
/// };
/// assert_eq!(at.text(), "/Root/Pages/Kids/3");
/// let error = editor.object_at("Root/Pages").err();
/// assert_eq!(error, Some(ObjectPathError::Malformed { at: 0 }));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ObjectPathError {
    /// The text is no path: what stands at byte `at` is neither a step nor a
    /// place to start.
    ///
    /// Remedy: correct the path at that byte: a number with `/obj` or a name to
    /// begin with, and a key or an index for each step.
    Malformed {
        /// The offset in the text.
        at: usize,
    },
    /// Nothing stands at `at`: its dictionary has no such key, or gives it a
    /// null value, which is having none (7.3.7); its array ends before it; or
    /// there is no such object.
    ///
    /// Remedy: look at what is there with `tpdf show`, and end the path at
    /// that.
    Missing {
        /// The path as far as the step that found nothing.
        at: ObjectPath,
    },
    /// The path goes on past `at`, and what stands there holds nothing the
    /// next step can name: a number, a string or a name; a null in an array;
    /// or an array, where the step is a key.
    ///
    /// Remedy: end the path where it stands, or take an index into an array and
    /// a key into a dictionary.
    NothingInside {
        /// The path as far as that value.
        at: ObjectPath,
    },
    /// `at` is the trailer itself or an entry of it that the writer works out
    /// for every save (`/Size`, `/Prev`, `/ID`, `/Encrypt` and the
    /// cross-reference stream's own), which a caller's value could only
    /// contradict ([`DocumentEditor::set_trailer_entry`]).
    ///
    /// Remedy: leave the entry to the save, which writes it.
    WriterOwned {
        /// The path.
        at: ObjectPath,
    },
    /// The value given holds a stream, which is an object of its own (7.3.8.1)
    /// and stands in another only by reference: [`DocumentEditor::put_stream`]
    /// writes one.
    ///
    /// Remedy: write the stream by itself with `DocumentEditor::put_stream`,
    /// and give a reference to it.
    StreamInside,
    /// The entry is in the dictionary of the stream `object`, whose data
    /// cannot be read and so cannot be written with it.
    ///
    /// Remedy: write the stream again with its data, by
    /// `DocumentEditor::put_stream`.
    Unreadable {
        /// The stream.
        object: ObjRef,
    },
}

impl fmt::Display for ObjectPathError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ObjectPathError::Malformed { at } => write!(f, "not an object path, at byte {at}"),
            ObjectPathError::Missing { at } => write!(f, "nothing at {at}"),
            ObjectPathError::NothingInside { at } => {
                write!(f, "{at} holds nothing the next step names")
            }
            ObjectPathError::WriterOwned { at } => {
                write!(f, "{at} is worked out by every save and cannot be set")
            }
            ObjectPathError::StreamInside => {
                f.write_str("a stream stands in another object only by reference")
            }
            ObjectPathError::Unreadable { object } => {
                write!(f, "the data of the stream {object} cannot be read")
            }
        }
    }
}

impl std::error::Error for ObjectPathError {}

impl ObjectPath {
    /// The trailer, before any step.
    #[must_use]
    pub fn trailer() -> ObjectPath {
        ObjectPath {
            holder: EntryHolder::Trailer,
            steps: Vec::new(),
        }
    }

    /// The object `r`, before any step.
    #[must_use]
    pub fn object(r: ObjRef) -> ObjectPath {
        ObjectPath {
            holder: EntryHolder::Object(r),
            steps: Vec::new(),
        }
    }

    /// This path and one more step, a dictionary key.
    #[must_use]
    pub fn key(mut self, name: &[u8]) -> ObjectPath {
        self.steps.push(PathStep::Key(name.to_vec()));
        self
    }

    /// This path and one more step, an array position.
    #[must_use]
    pub fn index(mut self, position: usize) -> ObjectPath {
        self.steps.push(PathStep::Index(position));
        self
    }

    /// The path `text` spells, as [`ObjectPath::text`] writes one.
    ///
    /// # Errors
    ///
    /// [`ObjectPathError::Malformed`], with the step that is none.
    pub fn parse(text: &str) -> Result<ObjectPath, ObjectPathError> {
        text.parse()
    }

    /// The path as text, which every call that takes one reads.
    #[must_use]
    pub fn text(&self) -> String {
        self.to_string()
    }

    /// This path as far as its first `steps` steps.
    fn upto(&self, steps: usize) -> ObjectPath {
        ObjectPath {
            holder: self.holder.clone(),
            steps: self.steps.iter().take(steps).cloned().collect(),
        }
    }
}

/// The position `digits` spell: decimal, with no zero before others, and no
/// larger than any target counts, so that a path means the same on each.
fn position(digits: &[u8]) -> Option<usize> {
    let shaped =
        matches!(digits, [b'0'] | [b'1'..=b'9', ..]) && digits.iter().all(u8::is_ascii_digit);
    let number: u32 = std::str::from_utf8(digits)
        .ok()
        .filter(|_| shaped)?
        .parse()
        .ok()?;
    usize::try_from(number).ok()
}

impl fmt::Display for ObjectPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.holder {
            EntryHolder::Trailer if self.steps.is_empty() => f.write_str("trailer")?,
            EntryHolder::Trailer => {}
            EntryHolder::Object(r) => write!(f, "{r}")?,
        }
        for step in &self.steps {
            f.write_str("/")?;
            match step {
                PathStep::Index(position) => write!(f, "{position}")?,
                PathStep::Key(name) => {
                    let digits = position(name).is_some();
                    for (at, &byte) in name.iter().enumerate() {
                        // 7.3.5: a regular character stands for itself, and
                        // anything else, the number sign among them, is
                        // written by its code.
                        let regular = byte.is_ascii_graphic() && !b"#/%()<>[]{}".contains(&byte);
                        if regular && !(digits && at == 0) {
                            write!(f, "{}", char::from(byte))?;
                        } else {
                            write!(f, "#{byte:02X}")?;
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

impl FromStr for ObjectPath {
    type Err = ObjectPathError;

    fn from_str(text: &str) -> Result<ObjectPath, ObjectPathError> {
        let start = text.split('/').next().unwrap_or_default();
        let holder = match start {
            "" | "trailer" => EntryHolder::Trailer,
            _ => EntryHolder::Object(reference(start).ok_or(ObjectPathError::Malformed { at: 0 })?),
        };
        let mut path = ObjectPath {
            holder,
            steps: Vec::new(),
        };
        let mut at = start.len();
        for step in text.split('/').skip(1) {
            at += 1;
            path.steps.push(match position(step.as_bytes()) {
                Some(position) => PathStep::Index(position),
                None => PathStep::Key(
                    unescaped(step.as_bytes())
                        .map_err(|within| ObjectPathError::Malformed { at: at + within })?,
                ),
            });
            at += step.len();
        }
        Ok(path)
    }
}

/// `12 0 R`, read.
fn reference(text: &str) -> Option<ObjRef> {
    let mut parts = text.split(' ');
    let num = position(parts.next()?.as_bytes())?;
    let gen = position(parts.next()?.as_bytes())?;
    if parts.next() != Some("R") || parts.next().is_some() {
        return None;
    }
    Some(ObjRef::new(num.try_into().ok()?, gen.try_into().ok()?))
}

/// The bytes a name's spelling stands for (7.3.5), or where a `#` in it is
/// followed by anything but two hexadecimal digits.
fn unescaped(spelled: &[u8]) -> Result<Vec<u8>, usize> {
    let mut out = Vec::with_capacity(spelled.len());
    let mut at = 0;
    while let Some(&byte) = spelled.get(at) {
        if byte != b'#' {
            out.push(byte);
            at += 1;
            continue;
        }
        let code = spelled
            .get(at + 1..at + 3)
            .filter(|digits| digits.iter().all(u8::is_ascii_hexdigit))
            .and_then(|digits| std::str::from_utf8(digits).ok())
            .and_then(|digits| u8::from_str_radix(digits, 16).ok())
            .ok_or(at)?;
        out.push(code);
        at += 3;
    }
    Ok(out)
}

/// Where a value stands: in `holder`, under `inside`, none of whose steps
/// crosses a reference.
struct Place {
    holder: EntryHolder,
    inside: Vec<PathStep>,
}

/// The entry `step` names in `value`, and in what kind of thing.
enum Entry<'o> {
    /// A dictionary's.
    Of(&'o Object),
    /// An array's.
    At(&'o Object),
    /// None: the dictionary or the array does not hold it.
    Absent,
    /// None, for `value` holds nothing `step` can name.
    NothingInside,
}

fn entry<'o>(editor: &DocumentEditor, value: &'o Object, step: &PathStep) -> Entry<'o> {
    match (value.as_dict(), value, step) {
        (Some(dict), _, step) => {
            // A name no object has been read with is in no dictionary, and
            // looking it up is no reason to keep it.
            match editor
                .document()
                .names_table()
                .lookup(&spelled(step))
                .and_then(|name| dict.get(name))
            {
                Some(Object::Null) | None => Entry::Absent,
                Some(value) => Entry::Of(value),
            }
        }
        (None, Object::Array(items), PathStep::Index(at)) => match items.get(*at) {
            Some(value) => Entry::At(value),
            None => Entry::Absent,
        },
        _ => Entry::NothingInside,
    }
}

/// The key a step names in a dictionary: a position's is its digits.
fn spelled(step: &PathStep) -> Vec<u8> {
    match step {
        PathStep::Key(name) => name.clone(),
        PathStep::Index(position) => position.to_string().into_bytes(),
    }
}

/// Whether a stream stands anywhere in `value`.
fn holds_a_stream(value: &Object) -> bool {
    match value {
        Object::Stream(_) => true,
        Object::Array(items) => items.iter().any(holds_a_stream),
        Object::Dict(dict) => dict.iter().any(|(_, value)| holds_a_stream(value)),
        _ => false,
    }
}

impl DocumentEditor {
    /// The object at `path`, a reference that stands there followed to what it
    /// names.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, Object};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let doc = Arc::new(CosDocument::open(builder.finish())?);
    /// let mut editor = DocumentEditor::new(doc);
    /// assert_eq!(editor.object_at("/Root/Pages/Count")?, Object::Int(1));
    /// editor.set_entry("/Root/Pages/Kids/0/Rotate", Object::Int(90))?;
    /// assert_eq!(editor.object_at("/Root/Pages/Kids/0/Rotate")?, Object::Int(90));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// A stream of the file's comes back whole and one this editor wrote as
    /// its dictionary, as [`DocumentEditor::get`] returns them;
    /// [`DocumentEditor::entry_at`] names the object, whose data
    /// [`DocumentEditor::stream_bytes`] reads.
    ///
    /// While a page operation's order waits for a save, a path into the page
    /// tree costs a pass over the pages.
    ///
    /// # Errors
    ///
    /// [`ObjectPathError`], which names the step that failed.
    pub fn object_at(&self, path: &str) -> Result<Object, ObjectPathError> {
        self.reach(&path.parse()?, |object| object.clone())
            .map(|(_, object)| object)
    }

    /// The entry `path` names as it is written: a reference, where one stands
    /// there, not what it names.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, Object};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |page| page.raw(b"0 0 100 50 re f"));
    /// # let document = Arc::new(CosDocument::open(builder.finish())?);
    /// let editor = DocumentEditor::new(document);
    /// // The content of the first page, by the object it is.
    /// let Object::Ref(content) = editor.entry_at("/Root/Pages/Kids/0/Contents")? else {
    ///     return Err("written in the page".into());
    /// };
    /// let operators = editor.stream_bytes(content).ok_or("no stream")?;
    /// assert!(operators.starts_with(b"0 0 100 50 re f"));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// As [`DocumentEditor::object_at`], but that a reference to no object is
    /// an entry all the same.
    pub fn entry_at(&self, path: &str) -> Result<Object, ObjectPathError> {
        let path: ObjectPath = path.parse()?;
        let Some((last, above)) = path.steps.split_last() else {
            return self
                .reach(&path, |object| object.clone())
                .map(|(_, object)| object);
        };
        let found = self.reach(&path.upto(above.len()), |object| {
            match entry(self, object, last) {
                Entry::Of(value) | Entry::At(value) => Ok(value.clone()),
                Entry::Absent => Err(ObjectPathError::Missing { at: path.clone() }),
                Entry::NothingInside => Err(ObjectPathError::NothingInside {
                    at: path.upto(above.len()),
                }),
            }
        })?;
        found.1
    }

    /// Sets the entry `path` names to `value`, and hands back what stood there.
    ///
    /// A dictionary's key is added where it has none. An array's position is
    /// replaced, and the one past its last is added; one further on is refused.
    /// What stands on the way is not made: a dictionary that is not there is
    /// set first. A path that names an object and no step, `12 0 R`, replaces
    /// the object, or writes the one a number from
    /// [`DocumentEditor::allocate`] was taken for.
    ///
    /// Only the entry changes: a reference standing there is replaced, and the
    /// object it named is as it was. The object that holds the entry is
    /// written again, a stream's with its data as it stands, and every number
    /// in it and in `value` as it is stated. A null given to a dictionary's
    /// key, or the trailer's, takes the key out (7.3.7).
    ///
    /// Setting an entry that decides which pages the page tree reaches, a
    /// node's `/Kids` or the way to the tree, makes the tree's pages this
    /// editor's page order, as a page operation does, and a save writes the
    /// tree over it.
    ///
    /// # Errors
    ///
    /// [`ObjectPathError`], the editor as it was.
    pub fn set_entry(
        &mut self,
        path: &str,
        value: Object,
    ) -> Result<Option<Object>, ObjectPathError> {
        let _entry = self.enter("set_entry");
        if holds_a_stream(&value) {
            return Err(ObjectPathError::StreamInside);
        }
        self.change_entry(&path.parse()?, Some(value))
    }

    /// Takes the entry `path` names out, and hands back what stood there.
    ///
    /// The key leaves its dictionary; an array's position leaves the array, and
    /// those after it move down by one. An object the entry named stays, for
    /// anything else that names it. A path that names an object and no step,
    /// `12 0 R`, deletes the object.
    ///
    /// Taking out an entry that decides which pages the page tree reaches makes
    /// the pages still there the page order, as [`DocumentEditor::set_entry`]
    /// says.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, Object};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |page| {
    /// #     page.set_rotation(90);
    /// # });
    /// # let document = Arc::new(CosDocument::open(builder.finish())?);
    /// let mut editor = DocumentEditor::new(document);
    /// assert_eq!(editor.remove_entry("/Root/Pages/Kids/0/Rotate")?, Object::Int(90));
    /// assert_eq!(editor.page_rotation(0), Some(0));
    /// assert!(editor.remove_entry("/Root/Pages/Kids/0/Rotate").is_err(), "it is gone");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// [`ObjectPathError`], the editor as it was.
    pub fn remove_entry(&mut self, path: &str) -> Result<Object, ObjectPathError> {
        let _entry = self.enter("remove_entry");
        let path: ObjectPath = path.parse()?;
        self.change_entry(&path, None)?
            .ok_or(ObjectPathError::Missing { at: path })
    }

    /// The one change both make: the entry at `path` set to `value`, or taken
    /// out where there is none, and what stood there.
    fn change_entry(
        &mut self,
        path: &ObjectPath,
        value: Option<Object>,
    ) -> Result<Option<Object>, ObjectPathError> {
        let Some((last, above)) = path.steps.split_last() else {
            return self.change_whole(path, value);
        };
        // Whether a reference stands there, or why nothing can be changed.
        let (place, checked) = self.reach(&path.upto(above.len()), |object| {
            match (entry(self, object, last), object, last) {
                (Entry::Of(was) | Entry::At(was), ..) => Ok(matches!(was, Object::Ref(_))),
                (Entry::NothingInside, ..) => Err(ObjectPathError::NothingInside {
                    at: path.upto(above.len()),
                }),
                (Entry::Absent, Object::Array(items), PathStep::Index(at))
                    if *at > items.len() || value.is_none() =>
                {
                    Err(ObjectPathError::Missing { at: path.clone() })
                }
                // A null value standing there is an entry a removal can take.
                (Entry::Absent, object, _) if value.is_none() => {
                    let written = self.document().names_table().lookup(&spelled(last));
                    let there = object
                        .as_dict()
                        .zip(written)
                        .is_some_and(|(dict, name)| dict.contains_key(name));
                    match there {
                        true => Ok(false),
                        false => Err(ObjectPathError::Missing { at: path.clone() }),
                    }
                }
                (Entry::Absent, ..) => Ok(false),
            }
        })?;
        let is_reference = checked? || matches!(value, Some(Object::Ref(_)));

        // The key or position the change starts at in its holder.
        let first = place.inside.first().unwrap_or(last);
        let shapes = self.shapes_pages(&place, first, is_reference);
        match place.holder {
            EntryHolder::Trailer => {
                let key = self.intern(&spelled(first));
                if !self.may_set_trailer_entry(key) {
                    return Err(ObjectPathError::WriterOwned { at: path.upto(1) });
                }
                let mut trailer = Object::Dict(self.merged_trailer());
                let was = self.change_inside(&mut trailer, &place.inside, last, value);
                let changed = trailer.as_dict().and_then(|dict| dict.get(key)).cloned();
                self.shaping(shapes, |editor| {
                    editor.set_trailer_entry(key, changed.unwrap_or(Object::Null));
                });
                Ok(was)
            }
            EntryHolder::Object(r) => {
                let unreadable = ObjectPathError::Unreadable { object: r };
                if shapes && self.stored_data(r).is_err() {
                    return Err(unreadable);
                }
                let mut was = None;
                let mut written = true;
                self.shaping(shapes, |editor| {
                    let object = editor.as_saved(r);
                    let mut object = object.map_or(Object::Null, |object| (*object).clone());
                    was = editor.change_inside(&mut object, &place.inside, last, value);
                    match object {
                        Object::Dict(dict) | Object::Stream(StreamObj { dict, .. }) => {
                            written = editor.put_dict_stated(r, dict);
                        }
                        other => editor.put_stated(r, other),
                    }
                });
                match written {
                    true => Ok(was),
                    false => Err(unreadable),
                }
            }
        }
    }

    /// [`DocumentEditor::change_entry`] for a path of no steps: the object it
    /// names set, or deleted.
    fn change_whole(
        &mut self,
        path: &ObjectPath,
        value: Option<Object>,
    ) -> Result<Option<Object>, ObjectPathError> {
        let EntryHolder::Object(r) = path.holder else {
            return Err(ObjectPathError::WriterOwned { at: path.clone() });
        };
        let was = self.as_saved(r).filter(|object| !object.is_null());
        // Object 0 heads the free list (7.5.4), and a number past those in use
        // is one an allocation has yet to hand out, for something else.
        let given = r.num != 0 && r.num < self.upcoming().num;
        if was.is_none() && (value.is_none() || !given) {
            return Err(ObjectPathError::Missing { at: path.clone() });
        }
        self.shaping(true, |editor| match value {
            Some(value) => editor.put_stated(r, value),
            None => editor.delete(r),
        });
        Ok(was.map(|object| (*object).clone()))
    }

    /// Walks `path` and hands `then` what stands at its end, references
    /// followed, with where that is.
    fn reach<T>(
        &self,
        path: &ObjectPath,
        then: impl FnOnce(&Object) -> T,
    ) -> Result<(Place, T), ObjectPathError> {
        let missing = |steps: usize| ObjectPathError::Missing {
            at: path.upto(steps),
        };
        let mut holder = path.holder.clone();
        let mut object = match holder {
            EntryHolder::Trailer => Arc::new(Object::Dict(self.merged_trailer())),
            EntryHolder::Object(r) => match self.as_saved(r) {
                Some(object) if !object.is_null() => object,
                _ => return Err(missing(0)),
            },
        };
        // The steps before `from` led to the object in hand; `of` is whether
        // the last of them was a dictionary's key.
        let mut from = 0;
        let mut of = false;
        let mut follows = 0;
        loop {
            let mut at: &Object = &object;
            let mut taken = from;
            let next = loop {
                if let Object::Ref(r) = at {
                    break *r;
                }
                let Some(step) = path.steps.get(taken) else {
                    if at.is_null() && of {
                        return Err(missing(taken));
                    }
                    let inside = path.steps.get(from..taken).unwrap_or_default().to_vec();
                    return Ok((Place { holder, inside }, then(at)));
                };
                at = match entry(self, at, step) {
                    Entry::Of(value) => {
                        of = true;
                        value
                    }
                    Entry::At(value) => {
                        of = false;
                        value
                    }
                    // A null where a dictionary's key names it is no entry at
                    // all, so the step that found nothing is the one before.
                    Entry::NothingInside if at.is_null() && of => return Err(missing(taken)),
                    Entry::NothingInside => {
                        return Err(ObjectPathError::NothingInside {
                            at: path.upto(taken),
                        })
                    }
                    Entry::Absent => return Err(missing(taken + 1)),
                };
                taken += 1;
                follows = 0;
            };
            // 7.3.10, and no further than any other resolution goes: a
            // reference that leads round to itself is null.
            follows += 1;
            object = match self.as_saved(next) {
                Some(object) if follows <= limits::MAX_RESOLVE_DEPTH => object,
                _ => Arc::new(Object::Null),
            };
            holder = EntryHolder::Object(next);
            from = taken;
        }
    }

    /// Changes the entry `last` of what stands at `inside` in `object`: set to
    /// `value`, or taken out where there is none. What stood there.
    ///
    /// The place has been walked, so it is there.
    fn change_inside(
        &self,
        object: &mut Object,
        inside: &[PathStep],
        last: &PathStep,
        value: Option<Object>,
    ) -> Option<Object> {
        let mut at = object;
        for step in inside {
            at = match at {
                Object::Array(items) => match step {
                    PathStep::Index(position) => items.get_mut(*position)?,
                    PathStep::Key(_) => return None,
                },
                Object::Dict(dict) => dict.get_mut(self.intern(&spelled(step)))?,
                Object::Stream(stream) => stream.dict.get_mut(self.intern(&spelled(step)))?,
                _ => return None,
            };
        }
        match at {
            Object::Array(items) => {
                let PathStep::Index(position) = last else {
                    return None;
                };
                match value {
                    Some(value) => match items.get_mut(*position) {
                        Some(held) => Some(std::mem::replace(held, value)),
                        None => {
                            items.push(value);
                            None
                        }
                    },
                    None if *position < items.len() => Some(items.remove(*position)),
                    None => None,
                }
            }
            Object::Dict(dict) => change_key(dict, self.intern(&spelled(last)), value),
            Object::Stream(stream) => {
                change_key(&mut stream.dict, self.intern(&spelled(last)), value)
            }
            _ => None,
        }
    }

    /// Whether a change at `place`, which starts at `first` in its holder, can
    /// change which pages the page tree reaches: the trailer's `/Root`, the
    /// catalog's `/Pages`, any node's `/Kids`, which alone makes a node of it
    /// (7.7.3.3), or a reference in an array that is an object of its own, as
    /// a node's list of kids may be. `is_reference` is whether one stands
    /// where the change is, or is to.
    fn shapes_pages(&self, place: &Place, first: &PathStep, is_reference: bool) -> bool {
        match (&place.holder, first) {
            (EntryHolder::Trailer, first) => matches!(first, PathStep::Key(key) if key == b"Root"),
            (EntryHolder::Object(_), PathStep::Index(_)) => is_reference && place.inside.is_empty(),
            (EntryHolder::Object(r), PathStep::Key(key)) => {
                key == b"Kids"
                    || (key == b"Pages" && Resolve::trailer(self).get_ref(Name::ROOT) == Some(*r))
            }
        }
    }

    /// Makes `change`, one to the page tree's shape where `shapes`.
    ///
    /// Such a change is of the tree a save would write, so an order waiting
    /// for a save is written into the tree first; and the pages the tree
    /// reaches afterwards are the page order from then on, where they are
    /// others than before.
    fn shaping(&mut self, shapes: bool, change: impl FnOnce(&mut DocumentEditor)) {
        if !shapes {
            change(self);
            return;
        }
        for (num, object) in self.page_tree_updates() {
            self.put_stated(ObjRef::new(num, 0), object);
        }
        let before = self.page_refs();
        change(self);
        let after = pages::references_of(self, self.work.as_deref());
        if after != before {
            self.share_resources_of_nodes(&after);
            // One that a page operation took out may be back.
            for page in &after {
                self.removed_pages.remove(&page.num);
            }
            self.page_order = Some(Arc::new(after));
        }
    }
}

/// `dict`'s `key` set to `value`, or taken out where there is none or a null.
/// What stood there.
fn change_key(dict: &mut Dict, key: Name, value: Option<Object>) -> Option<Object> {
    let was = dict.get(key).cloned();
    match value {
        Some(value) if !value.is_null() => {
            dict.insert(key, value);
        }
        _ => {
            if was.is_some() {
                *dict = super::without(dict, key);
            }
        }
    }
    was
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_read_from_the_text_it_writes() {
        for text in ["trailer", "/Root/Pages/Kids/0", "12 0 R/Annots/3/A#20B"] {
            let path = ObjectPath::parse(text).expect("it is one");
            assert_eq!(ObjectPath::parse(&path.text()), Ok(path));
        }
        let wrong = ObjectPath::parse("nowhere/A").expect_err("it begins nowhere");
        assert_eq!(wrong, ObjectPathError::Malformed { at: 0 });
    }
}
