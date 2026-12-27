//! Files associated with a document that is there, or with something in it (ISO 32000-2 14.13):
//! put beside what it has, and taken away.
//!
//! The file is written as [`crate::DocumentBuilder::associate_file`] writes one, an embedded file
//! stream under a specification that says what the file is to its holder. A holder that shares
//! its list with another has one of its own from then on, so what is done to one is done to that
//! one. What may have files is what the object-grammar model lists (`/AF` at `0983c7d`): the
//! catalog, the structure tree's root, a page, every type of annotation, a structure element, and
//! a form or an image XObject. A document part has them too, and is written nowhere here.

use core::fmt;

use super::docops::byte_file_name;
use super::files::Detached;
use super::{without, DocumentEditor, EmbeddedFile};
use crate::build::NewAssociatedFile;
use crate::embedded;
use crate::limits;
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object, PdfString};
use crate::resolve::Resolve;
use crate::text_string::encode_text_string;

/// What a file is associated with ([`DocumentEditor::associate_file`]).
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     CosDocument, DocumentBuilder, DocumentEditor, FileHolder, FileRelationship,
/// #     NewAssociatedFile,
/// # };
/// # let mut builder = DocumentBuilder::with_version(2, 0);
/// # builder.add_page(200.0, 100.0, |_| {});
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// // What the second page was made from, and what the document says to a machine.
/// use FileRelationship::{Data, Source};
/// let page = NewAssociatedFile::new("page.md", "text/markdown", Source, b"# Page".to_vec());
/// editor.associate_file(&FileHolder::Page(1), &page)?;
/// let data = NewAssociatedFile::new("data.xml", "text/xml", Data, b"<a/>".to_vec());
/// editor.associate_file(&FileHolder::Document, &data)?;
/// assert!(editor.object_at("/Root/Pages/Kids/1/AF/0").is_ok());
/// assert!(editor.object_at("/Root/AF/0").is_ok());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum FileHolder {
    /// The document as a whole: its catalog.
    Document,
    /// Its logical structure as a whole: the structure tree's root.
    Structure,
    /// The page at this place, from zero.
    Page(u32),
    /// An annotation, a structure element, or a form or an image XObject.
    Object(ObjRef),
}

/// Why a file was not associated with something ([`DocumentEditor::associate_file`]), or was not
/// taken from it ([`DocumentEditor::remove_associated_file`]). Nothing is changed then.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     AssociateError, CosDocument, DocumentBuilder, DocumentEditor, FileHolder,
/// #     FileRelationship, NewAssociatedFile,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # let file = NewAssociatedFile::new("a.csv", "text/csv", FileRelationship::Data, vec![]);
/// // A document of PDF 1.7 has no associated files, unless it is one of PDF/A-3.
/// let refused = editor.associate_file(&FileHolder::Document, &file);
/// assert_eq!(refused, Err(AssociateError::Version((1, 7))));
/// assert!(!editor.is_dirty());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum AssociateError {
    /// The document declares this version. Associated files came with 2.0, and before it with
    /// PDF/A-3, which a document says that it is in its metadata.
    ///
    /// Remedy: save the document as 2.0 first (`WriteOptions::version`), or
    /// have it claim PDF/A-3.
    Version((u8, u8)),
    /// The document has no such page, no structure tree, or no such object; or the object is none
    /// that has files.
    ///
    /// Remedy: name a page, an object or an element that the document has and
    /// that may have files.
    NoSuchHolder(FileHolder),
    /// [`NewAssociatedFile::is_writable`] refuses the file.
    ///
    /// Remedy: give the file a name and a type, and dates that the calendar
    /// has.
    Unwritable,
    /// The holder would have more files than are read of one.
    ///
    /// Remedy: associate fewer files with one holder.
    TooMany,
    /// The holder has no file at this place.
    ///
    /// Remedy: name a place that the holder's files have. They count from 0.
    NoSuchFile(usize),
}

impl fmt::Display for AssociateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AssociateError::Version((major, minor)) => write!(
                f,
                "a document of version {major}.{minor} that is not PDF/A-3 has no associated files"
            ),
            AssociateError::NoSuchHolder(holder) => match holder {
                FileHolder::Document => f.write_str("the document has no catalog"),
                FileHolder::Structure => f.write_str("the document has no structure tree"),
                FileHolder::Page(page) => write!(f, "the document has no page {page}"),
                FileHolder::Object(object) => write!(f, "{object} is nothing that has files"),
            },
            AssociateError::Unwritable => {
                f.write_str("a file name and a MIME type are needed, and no encrypted payload")
            }
            AssociateError::TooMany => {
                write!(f, "more than {} files of one holder", limits::MAX_ARRAY_LEN)
            }
            AssociateError::NoSuchFile(at) => write!(f, "no file at place {at}"),
        }
    }
}

impl std::error::Error for AssociateError {}

impl DocumentEditor {
    /// Associates `file` with `holder` (ISO 32000-2 14.13): it is embedded, and is the last of
    /// the holder's `/AF`. Returns its file specification, which
    /// [`crate::embedded::embedded_stream`] finds the bytes by.
    ///
    /// An image or a form that several pages draw has the file wherever it is drawn. The file is
    /// not one of the document's own (`/Names /EmbeddedFiles`), which
    /// [`DocumentEditor::attach_file`] adds to.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::embedded::embedded_stream;
    /// # use tinker_pdf_cos::{
    /// #     CosDocument, Detached, DocumentBuilder, DocumentEditor, FileHolder, FileRelationship,
    /// #     NewAssociatedFile, Object,
    /// # };
    /// # let mut builder = DocumentBuilder::with_version(2, 0);
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// let rows = b"month,total\nMay,120\n".to_vec();
    /// let is = FileRelationship::Data;
    /// let table = NewAssociatedFile::new("sales.csv", "text/csv", is, rows.clone());
    /// let file = editor.associate_file(&FileHolder::Page(0), &table)?;
    /// let Some(Object::Dict(file)) = editor.get(file) else { return Err("not written".into()) };
    /// let stream = embedded_stream(&editor, &file).ok_or("no bytes")?;
    /// assert_eq!(editor.stream_bytes(stream), Some(rows));
    ///
    /// assert_eq!(editor.remove_associated_file(&FileHolder::Page(0), 0)?, Detached::Deleted);
    /// assert!(editor.object_at("/Root/Pages/Kids/0/AF").is_err());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// [`AssociateError`], with nothing changed.
    pub fn associate_file(
        &mut self,
        holder: &FileHolder,
        file: &NewAssociatedFile,
    ) -> Result<ObjRef, AssociateError> {
        let _entry = self.enter("associate_file");
        let version = self.text_version();
        if version < (2, 0) && !self.is_archival_with_files() {
            return Err(AssociateError::Version(version));
        }
        if !file.is_writable() {
            return Err(AssociateError::Unwritable);
        }
        let (at, dict) = self.holder_of(holder)?;
        let (mut files, list) = self.list_in(dict.get(self.intern(b"AF")));
        if files.len() >= limits::MAX_ARRAY_LEN {
            return Err(AssociateError::TooMany);
        }
        let embedded = EmbeddedFile {
            filename: file.filename.clone(),
            mime_type: Some(file.mime_type.clone()),
            data: file.data.clone(),
            ..EmbeddedFile::default()
        };
        let stream = self.embed_file(&embedded);
        let stream = stream.map_err(|_| AssociateError::Unwritable)?;
        let specification = self.allocate();
        let spec = self.specification_of(file, stream);
        self.put(specification, Object::Dict(spec));
        files.push(Object::Ref(specification));
        self.restate_files(at, &dict, files);
        if let Some(list) = list {
            self.let_go(vec![list]);
        }
        Ok(specification)
    }

    /// Takes the file at the place `at`, from zero, from those that `holder` has, in the order
    /// that [`crate::DocumentEditor::associate_file`] and a reader have them. What of it nothing
    /// else has is deleted, its bytes above all: a save that appends to the file leaves them in
    /// the revisions before.
    ///
    /// # Errors
    ///
    /// [`AssociateError::NoSuchHolder`] and [`AssociateError::NoSuchFile`], with nothing changed.
    pub fn remove_associated_file(
        &mut self,
        holder: &FileHolder,
        at: usize,
    ) -> Result<Detached, AssociateError> {
        let _entry = self.enter("remove_associated_file");
        let (home, dict) = self.holder_of(holder)?;
        let (mut files, list) = self.list_in(dict.get(self.intern(b"AF")));
        // What is no dictionary is no file, and is not counted as one.
        let is_file = |item: &Object| Resolve::resolve(self, item).as_dict().is_some();
        let places = files.iter().enumerate().filter(|(_, item)| is_file(item));
        let place = places.map(|(place, _)| place).nth(at);
        let file = files.remove(place.ok_or(AssociateError::NoSuchFile(at))?);
        // It is its specification and the bytes that this has.
        let (own, spec) = self.dictionary_that_is(&file).unwrap_or_default();
        let its = own
            .into_iter()
            .chain(embedded::embedded_stream(self, &spec));
        let its: Vec<ObjRef> = its.collect();
        let mut left = self.referred(&file, list.or(Some(home)));
        left.extend(list);
        self.restate_files(home, &dict, files);
        let live = self.let_go(left);
        Ok(match its.iter().any(|one| live.contains(&one.num)) {
            true => Detached::HeldElsewhere,
            false => Detached::Deleted,
        })
    }

    /// Has the object `at`, whose dictionary is `dict`, have `files` for its `/AF`, or no such
    /// entry where there are none.
    fn restate_files(&mut self, at: ObjRef, dict: &Dict, files: Vec<Object>) {
        let key = self.intern(b"AF");
        let mut dict = without(dict, key);
        if !files.is_empty() {
            dict.insert(key, Object::Array(files));
        }
        self.put_dict_stated(at, dict);
    }

    /// The object that `holder` is, and its dictionary.
    fn holder_of(&self, holder: &FileHolder) -> Result<(ObjRef, Dict), AssociateError> {
        let none = AssociateError::NoSuchHolder(*holder);
        let object = match holder {
            FileHolder::Document => self.trailer().get_ref(Name::ROOT),
            FileHolder::Structure => {
                let catalog = self.catalog();
                let root = catalog.and_then(|own| own.get_ref(self.intern(b"StructTreeRoot")));
                root.and_then(|root| self.object_named(&Object::Ref(root)))
            }
            FileHolder::Page(page) => self.page_ref(*page),
            FileHolder::Object(object) => self.object_named(&Object::Ref(*object)),
        };
        let object = object.ok_or_else(|| none.clone())?;
        let dict = self.get(object).and_then(|own| own.as_dict().cloned());
        let dict = dict.ok_or_else(|| none.clone())?;
        let is_one = match holder {
            FileHolder::Object(_) => self.may_have_files(object, &dict),
            _ => !self.is_stream(object),
        };
        is_one.then_some((object, dict)).ok_or(none)
    }

    /// Whether the object `at`, whose dictionary is `dict`, is one that files are associated
    /// with: an XObject that is a stream, or an annotation, a page or a structure element, each by
    /// what the standard asks it to say of itself.
    fn may_have_files(&self, at: ObjRef, dict: &Dict) -> bool {
        let name = |key: &[u8]| {
            let name = Resolve::resolve_key(self, dict, self.intern(key)).as_name();
            name.and_then(|name| self.name_bytes(name))
        };
        let (kind, subtype) = (name(b"Type"), name(b"Subtype"));
        let is_of = |kinds: &[&[u8]], default: bool| match &kind {
            Some(kind) => kinds.contains(&kind.as_ref()),
            None => default,
        };
        if self.is_stream(at) {
            let is_drawn = matches!(subtype.as_deref(), Some(b"Form" | b"Image"));
            return is_drawn && is_of(&[b"XObject"], true);
        }
        // Table 164 has an annotation say its subtype and its rectangle, and Table 323 a structure
        // element its type and its parent.
        let has = |key: &[u8]| dict.contains_key(self.intern(key));
        let is_annotation = subtype.is_some() && has(b"Rect");
        let is_element = name(b"S").is_some() && has(b"P");
        is_of(
            &[
                b"Annot",
                b"StructElem",
                b"Page",
                b"StructTreeRoot",
                b"Catalog",
            ],
            is_annotation || is_element,
        )
    }

    /// The specification (7.11.3) of a file whose bytes are `stream`.
    fn specification_of(&self, file: &NewAssociatedFile, stream: ObjRef) -> Dict {
        let version = self.text_version();
        let text = |text: &str| Object::String(encode_text_string(text, version));
        let mut spec = Dict::new();
        spec.insert(Name::TYPE, self.name_object(b"Filespec"));
        let mut say = |key: &[u8], value| spec.insert(self.intern(key), value);
        let plain = PdfString::literal(byte_file_name(&file.filename));
        say(b"F", Object::String(plain));
        say(b"UF", text(&file.filename));
        if let Some(description) = &file.description {
            say(b"Desc", text(description));
        }
        let streams = [&b"F"[..], b"UF"].map(|key| (self.intern(key), Object::Ref(stream)));
        say(b"EF", Object::Dict(streams.into_iter().collect()));
        say(
            b"AFRelationship",
            self.name_object(file.relationship.name()),
        );
        spec
    }

    /// Whether the document says in its metadata that it is of PDF/A-3 (ISO 19005-3 6.6.4), whose
    /// files it had before PDF 2.0 did: by the element or the attribute `pdfaid:part`.
    fn is_archival_with_files(&self) -> bool {
        let catalog = self.catalog().unwrap_or_default();
        let metadata = catalog
            .get(self.intern(b"Metadata"))
            .and_then(Object::as_objref);
        let packet = metadata.and_then(|metadata| self.stream_bytes(metadata));
        packet.is_some_and(|packet| says_part_three(&packet))
    }
}

/// Whether an XMP packet has `3` for its `pdfaid:part`.
fn says_part_three(packet: &[u8]) -> bool {
    let key = b"pdfaid:part";
    let places = packet.windows(key.len()).enumerate();
    let mut places = places
        .filter(|(_, at)| *at == key)
        .map(|(at, _)| at + key.len());
    places.any(|at| {
        let value = packet.get(at..).unwrap_or_default().iter();
        let mut value = value.skip_while(|byte| b" \t\r\n=>\"'".contains(byte));
        value.next() == Some(&b'3') && !value.next().is_some_and(u8::is_ascii_digit)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_packet_says_which_part_it_is_of_in_either_way() {
        for (packet, is_three) in [
            ("<pdfaid:part>3</pdfaid:part>", true),
            ("<pdfaid:part> 3 </pdfaid:part>", true),
            (
                "<rdf:Description pdfaid:part = \"3\" pdfaid:conformance='B'/>",
                true,
            ),
            ("<pdfaid:part>2</pdfaid:part>", false),
            ("<pdfaid:part>31</pdfaid:part>", false),
            ("<pdfaid:part/> 3", false),
            ("3", false),
            ("", false),
        ] {
            assert_eq!(says_part_three(packet.as_bytes()), is_three, "{packet}");
        }
    }
}
