//! The files that a document has as a whole (7.11.4): attached, read back, replaced and
//! detached, each by the name that the catalog's `/Names /EmbeddedFiles` tree has it under;
//! and the ones that an annotation has instead (12.5.6.15).
//!
//! What is written reads back through [`crate::outline::attachments`] and the calls of
//! [`crate::embedded`]. A call that refuses writes nothing.

use std::collections::{BTreeMap, HashMap, HashSet};

use super::docops::{byte_file_name, pdf_date};
use super::save::refs_in;
use super::{without, DocumentEditor};
use crate::build::{FileRelationship, PayloadEncryption};
use crate::embedded::{self, EmbeddedFileInfo, FileChecksum};
use crate::name::Name;
use crate::object::{Dict, ObjRef, Object, PdfString};
use crate::resolve::Resolve;
use crate::text_string::{decode_text_string, encode_text_string, Date};
use crate::trees::{self, TreeWriteError};
use crate::write::StreamData;

/// A file to embed in the document (7.11.4), filed under `name` in the
/// catalog's `/Names /EmbeddedFiles` tree.
///
/// The table that a chart in a report is drawn from goes with the report:
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     attachments, CosDocument, DocumentBuilder, DocumentEditor, EmbeddedFile, WriteOptions,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// let table = EmbeddedFile {
///     name: "sales".to_string(),
///     filename: "sales.csv".to_string(),
///     description: Some("The numbers of the chart on page 1".to_string()),
///     mime_type: Some("text/csv".to_string()),
///     data: b"month,total\nMay,120\n".to_vec(),
///     ..EmbeddedFile::default()
/// };
/// editor.attach_file(&table)?;
/// let saved = CosDocument::open(editor.save(&WriteOptions::default()))?;
/// let listed = attachments(&saved);
/// assert_eq!(listed[0].filename, "sales.csv");
/// assert_eq!(listed[0].size, Some(20));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EmbeddedFile {
    /// The key it is filed under, which is what a viewer's attachment panel
    /// lists it by.
    pub name: String,
    /// The file name to offer when it is saved out: `/UF` as a text string,
    /// and `/F` beside it for the readers that predate `/UF` (7.11.3).
    pub filename: String,
    /// `/Desc`.
    pub description: Option<String>,
    /// The stream's `/Subtype`: a MIME type such as `text/csv` (7.11.4
    /// Table 44). Printable ASCII with no spaces, since it is written as a
    /// name.
    pub mime_type: Option<String>,
    /// `/Params /CreationDate`.
    pub created: Option<Date>,
    /// `/Params /ModDate`.
    pub modified: Option<Date>,
    /// The file's bytes, unencoded. `/Params /Size` and the MD5 `/CheckSum`
    /// Table 45 asks for are computed from them.
    pub data: Vec<u8>,
}

/// Why a call that attaches, reads back, replaces or detaches a file did not, and wrote
/// nothing.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     AttachError, CosDocument, DocumentBuilder, DocumentEditor, EmbeddedFile,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # let notes = EmbeddedFile { name: "notes".to_string(), ..EmbeddedFile::default() };
/// let mut file = EmbeddedFile { name: "notes".to_string(), ..notes };
/// editor.attach_file(&file)?;
/// // Another of that name goes in under the next that is free.
/// let mut number = 2;
/// while let Err(AttachError::NameTaken(_)) = editor.attach_file(&file) {
///     file.name = format!("notes {number}");
///     number += 1;
/// }
/// assert_eq!(file.name, "notes 2");
/// assert!(editor.attached_file("notes 2").is_ok());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AttachError {
    /// The trailer has no `/Root` naming a catalog.
    ///
    /// Remedy: repair the document first (`Document::repaired`), or open a
    /// whole copy of it.
    NoCatalog,
    /// A file is already filed under this name. Two entries under one key is
    /// a tree a reader resolves by whichever it reaches first, so which file
    /// the caller meant is theirs to decide.
    ///
    /// Remedy: attach the file under another name, or replace the one there
    /// with `DocumentEditor::replace_attached_file`.
    NameTaken(String),
    /// No file is filed under this name.
    ///
    /// Remedy: ask for a file by a name that `Document::attachments` lists.
    NotAttached(String),
    /// The document has more than one file filed under this name, and which of them is
    /// meant is not to be told by it.
    ///
    /// Remedy: detach the files of that name with
    /// `DocumentEditor::detach_files`, and attach each under a name of its own.
    NameShared(String),
    /// What is filed under this name has no bytes to read: the specification of a file that
    /// is not in the document, or a stream that is missing or that this build cannot
    /// decode.
    ///
    /// Remedy: get the file from where it came, since the document has no bytes
    /// of it.
    Unreadable(String),
    /// The MIME type is empty or carries a byte a name should not: a space,
    /// a control character or anything outside ASCII.
    ///
    /// Remedy: give a type such as `text/csv`, or none.
    MimeType(String),
    /// A date with a field out of range (7.9.4): a year outside 0 to 9999, a
    /// month outside 1 to 12, and so on.
    ///
    /// Remedy: give a date that the calendar has.
    Date(Date),
    /// The tree writer refused the entries: more than a reader walks, or a tree
    /// in the document that goes on past what is read of it.
    Tree(TreeWriteError),
}

impl core::fmt::Display for AttachError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            AttachError::NoCatalog => f.write_str("the document has no catalog"),
            AttachError::NameTaken(name) => write!(f, "a file is already attached as {name:?}"),
            AttachError::NotAttached(name) => write!(f, "no file is attached as {name:?}"),
            AttachError::NameShared(name) => {
                write!(f, "more than one file is attached as {name:?}")
            }
            AttachError::Unreadable(name) => {
                write!(f, "what is attached as {name:?} has no bytes to read")
            }
            AttachError::MimeType(mime) => write!(f, "{mime:?} cannot be written as a name"),
            AttachError::Date(date) => write!(f, "{date:?} is not a date 7.9.4 can spell"),
            AttachError::Tree(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for AttachError {}

/// What became of a file that [`DocumentEditor::detach_file`] took out of the document's.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     CosDocument, Detached, DocumentBuilder, DocumentEditor, EmbeddedFile, Object,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # for name in ["a", "b"] {
/// #     editor.attach_file(&EmbeddedFile { name: name.to_string(), ..Default::default() })?;
/// # }
/// // The first of the document's files is one of its first page's as well (14.13).
/// let specification = editor.entry_at("/Root/Names/EmbeddedFiles/Names/1")?;
/// editor.set_entry("/Root/Pages/Kids/0/AF", Object::Array(vec![specification]))?;
/// assert_eq!(editor.detach_file("a")?, Detached::HeldElsewhere);
/// assert_eq!(editor.detach_file("b")?, Detached::Deleted);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use = "a file that something else has is still in the document"]
pub enum Detached {
    /// Nothing else had it, and it is deleted. A save that appends to the file leaves the
    /// bytes that were in it before; a rewrite has none of them.
    Deleted,
    /// It is still in the document, in which something else has it: an annotation that
    /// attaches it to a place on a page (12.5.6.15), or an object that names it in its
    /// `/AF` (14.13).
    HeldElsewhere,
}

/// The entries of a stream that say how its bytes are written (7.3.8.2, Table 5), and not
/// what they are.
const HOW_STORED: [&[u8]; 7] = [
    b"Length",
    b"Filter",
    b"DecodeParms",
    b"F",
    b"FFilter",
    b"FDecodeParms",
    b"DL",
];

/// The stream of a file the document has, as it is before the file is replaced.
struct Before {
    stream: ObjRef,
    dict: Dict,
    info: EmbeddedFileInfo,
    /// The file, where it can be read.
    data: Option<Vec<u8>>,
}

impl Before {
    /// Whether the stream is one of `file` as it stands, and says nothing wrong of it.
    fn is_of(&self, file: &EmbeddedFile) -> bool {
        self.has_bytes_of(file)
            && self.info.mime_type == file.mime_type
            && self.info.created == file.created
            && self.info.modified == file.modified
            && self.info.check(&file.data) != FileChecksum::Differs
            && self
                .info
                .size
                .is_none_or(|size| u64::try_from(size) == Ok(file.data.len() as u64))
    }

    fn has_bytes_of(&self, file: &EmbeddedFile) -> bool {
        self.data.as_ref() == Some(&file.data)
    }
}

impl DocumentEditor {
    /// Embeds a file (7.11.4) and files it under `file.name` in the catalog's
    /// `/Names /EmbeddedFiles` tree, beside whatever is filed there already —
    /// in a tree of its own objects or one written directly into `/Names`,
    /// whose entries are carried into the new tree all the same. The old
    /// tree's nodes are deleted where nothing else reaches them; the file
    /// specifications they held are not.
    ///
    /// The file specification carries `/F`, `/UF` and `/Desc`, and an `/EF`
    /// naming one embedded file stream under both `/F` and `/UF`. The stream
    /// is `/Type /EmbeddedFile` with the `/Subtype` given, and `/Params`
    /// holding `/Size`, the MD5 `/CheckSum` of the bytes (Table 45) and the
    /// dates given. It is written unencoded; a save with `compress` deflates
    /// it like any other stream.
    ///
    /// Returns the embedded file stream — what
    /// [`crate::outline::Attachment::stream`] names when the tree is read
    /// back.
    ///
    /// # Errors
    ///
    /// [`AttachError`], and then **nothing was written**: the name is taken,
    /// the MIME type cannot be a name, a date cannot be spelled, the tree is
    /// or would be longer than a reader walks, or there is no catalog.
    pub fn attach_file(&mut self, file: &EmbeddedFile) -> Result<ObjRef, AttachError> {
        let _entry = self.enter("attach_file");
        self.attach(file, None)
    }

    /// Attaches `file`, an encrypted document, as an encrypted payload of this one
    /// (ISO 32000-2 7.6.7): as [`DocumentEditor::attach_file`] does, with
    /// `/AFRelationship /EncryptedPayload` in its file specification and an
    /// `/EP` that says of its encryption what `encryption` does, and in the
    /// catalog's `/AF` as well. The facade's `wrapper::wrap` makes a whole wrapper
    /// with it.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     encrypted_payload, CosDocument, DocumentBuilder, DocumentEditor, EmbeddedFile,
    /// #     PayloadEncryption,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let cover = Arc::new(CosDocument::open(builder.finish())?);
    /// # let sealed = b"%PDF-2.0 and the rest".to_vec();
    /// // A page that says what is needed to open the document that goes with it.
    /// let mut editor = DocumentEditor::new(cover);
    /// let payload = EmbeddedFile {
    ///     name: "contract.pdf".to_string(),
    ///     filename: "contract.pdf".to_string(),
    ///     data: sealed,
    ///     ..EmbeddedFile::default()
    /// };
    /// editor.attach_encrypted_payload(&payload, &PayloadEncryption::new("VendorCrypt"))?;
    /// let carried = encrypted_payload(&editor).ok_or("nothing is carried")?;
    /// assert_eq!(carried.filename, "contract.pdf");
    /// assert_eq!(carried.subtype.as_deref(), Some("VendorCrypt"));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// Those of [`DocumentEditor::attach_file`].
    pub fn attach_encrypted_payload(
        &mut self,
        file: &EmbeddedFile,
        encryption: &PayloadEncryption,
    ) -> Result<ObjRef, AttachError> {
        let _entry = self.enter("attach_encrypted_payload");
        self.attach(file, Some(encryption))
    }

    fn attach(
        &mut self,
        file: &EmbeddedFile,
        encryption: Option<&PayloadEncryption>,
    ) -> Result<ObjRef, AttachError> {
        let mut entries = self.files_to_change()?;
        let stated = self.file_stream(file, None)?;
        if entries.iter().any(|(key, _)| is_name(key, &file.name)) {
            return Err(AttachError::NameTaken(file.name.clone()));
        }
        // Everything that can refuse has refused, bar the tree writer; a
        // transaction puts back the two objects written before it if it does.
        self.transaction(|editor| {
            let stream = editor.put_file(stated, &file.data);
            let mut spec = editor.file_specification(&Dict::new(), file, Some(stream));
            if let Some(encryption) = encryption {
                let relationship = editor.name_object(FileRelationship::EncryptedPayload.name());
                spec.insert(editor.intern(b"AFRelationship"), relationship);
                let payload = encryption.dictionary(|name| editor.intern(name));
                spec.insert(editor.intern(b"EP"), Object::Dict(payload));
            }
            let r = editor.allocate();
            editor.put(r, Object::Dict(spec));
            let key = encode_text_string(&file.name, editor.text_version());
            entries.push((key.bytes, Object::Ref(r)));
            editor.file_entries(entries)?;
            if encryption.is_some() {
                editor.associate(r);
            }
            Ok(stream)
        })
    }

    /// Adds the file specification that is the object `r` to the catalog's `/AF`
    /// (14.13), after whatever is there.
    fn associate(&mut self, r: ObjRef) {
        let key = self.intern(b"AF");
        let Some(catalog) = self.catalog() else {
            return;
        };
        let listed = Resolve::resolve_key(self, &catalog, key);
        let mut listed = listed.as_array().unwrap_or_default().to_vec();
        listed.push(Object::Ref(r));
        self.update_catalog(|catalog| {
            catalog.insert(key, Object::Array(listed));
        });
        self.let_go(catalog.get_ref(key).into_iter().collect());
    }

    /// Embeds a file that is not to be one of the document's own: writes the stream that
    /// [`DocumentEditor::attach_file`] does, and files it nowhere. It is for a file
    /// specification of the caller's, above all a file-attachment annotation's `/FS`
    /// (12.5.6.15). [`EmbeddedFile::name`], which the document's own are filed by, is not
    /// read, nor is what a specification says of the file: its name and its description.
    ///
    /// Returns the stream. Nothing refers to it yet, and a save that collects garbage leaves
    /// out one that nothing then does ([`crate::WriteOptions::garbage_collect`]).
    ///
    /// A file at a place on a page, by an annotation that has a file specification of its own:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     CosDocument, Dict, DocumentBuilder, DocumentEditor, EmbeddedFile, Name, Object,
    /// #     PdfString,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// # let name = |name: &[u8]| editor.intern(name);
    /// # let mut specification = Dict::from_entries([
    /// #     (Name::TYPE, Object::Name(name(b"Filespec"))),
    /// #     (name(b"F"), Object::String(PdfString::literal(b"notes.txt".to_vec()))),
    /// # ]);
    /// # let mut pin = Dict::from_entries([
    /// #     (Name::SUBTYPE, Object::Name(name(b"FileAttachment"))),
    /// #     (name(b"Rect"), Object::Array([10, 60, 30, 80].map(Object::Int).to_vec())),
    /// # ]);
    /// let data = b"Measured on the 3rd.".to_vec();
    /// let stream = editor.embed_file(&EmbeddedFile { data, ..EmbeddedFile::default() })?;
    /// let file = Dict::from_entries([(editor.intern(b"F"), Object::Ref(stream))]);
    /// specification.insert(editor.intern(b"EF"), Object::Dict(file));
    /// pin.insert(editor.intern(b"FS"), Object::Dict(specification));
    /// editor.add_annotation(0, pin).ok_or("no page")?;
    /// let there = editor.entry_at("/Root/Pages/Kids/0/Annots/0/FS/EF/F")?;
    /// assert_eq!(there, Object::Ref(stream));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// [`AttachError::MimeType`] and [`AttachError::Date`], and then nothing was written.
    pub fn embed_file(&mut self, file: &EmbeddedFile) -> Result<ObjRef, AttachError> {
        let _entry = self.enter("embed_file");
        let stated = self.file_stream(file, None)?;
        Ok(self.put_file(stated, &file.data))
    }

    /// The file that is filed under `name`, as this editor has it: what
    /// [`DocumentEditor::attach_file`] was handed or the document came with, to look at, or
    /// to change and hand to [`DocumentEditor::replace_attached_file`].
    ///
    /// Bytes that are not those its checksum is of are the file all the same, and the
    /// document says so in its warnings ([`crate::embedded::embedded_file_data`]).
    ///
    /// # Errors
    ///
    /// [`AttachError::NotAttached`], [`AttachError::NameShared`] and
    /// [`AttachError::Unreadable`].
    pub fn attached_file(&self, name: &str) -> Result<EmbeddedFile, AttachError> {
        let entries = self
            .files_tree()
            .map_or_else(Vec::new, |tree| trees::name_tree_of(self, &tree));
        let (_, value) = filed(&entries, name)?;
        let read = || {
            let spec = Resolve::resolve(self, value);
            let spec = spec.as_dict()?;
            let stream = embedded::embedded_stream(self, spec)?;
            let data = embedded::embedded_file_data(self, stream).ok()?.data;
            let info = embedded::embedded_file_info(self, stream)?;
            Some(EmbeddedFile {
                name: name.to_owned(),
                filename: embedded::file_name(self, spec).unwrap_or_default(),
                description: self.description(spec),
                mime_type: info.mime_type,
                created: info.created,
                modified: info.modified,
                data,
            })
        };
        read().ok_or_else(|| AttachError::Unreadable(name.to_owned()))
    }

    /// Replaces the file that is filed under `file.name` by `file`.
    ///
    /// Its file specification is changed where it is, so whatever else has that — the
    /// catalog's `/AF`, an annotation that attaches it — has the new file as well. What it
    /// says beyond an [`EmbeddedFile`], such as an `/AFRelationship` or an item of a
    /// collection, stays; `/ID` and `/Thumb` are of the bytes and go with them. The bytes
    /// are a new stream, which says what [`DocumentEditor::attach_file`] has one say, and
    /// something that has the old one by a specification of its own keeps that; it is
    /// deleted where nothing has it. A type or a date that is the one the document stated
    /// is kept as it was stated, and what is not changed is not written: a stream stays
    /// that has these bytes, type and dates and a checksum that is theirs, or none.
    ///
    /// Returns the file's stream, a new one or the one that stays.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentBuilder, DocumentEditor, EmbeddedFile};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// # editor.attach_file(&EmbeddedFile {
    /// #     name: "sales".to_string(),
    /// #     data: b"month,total\nMay,120\n".to_vec(),
    /// #     ..EmbeddedFile::default()
    /// # })?;
    /// let mut table = editor.attached_file("sales")?;
    /// table.data.extend_from_slice(b"June,140\n");
    /// editor.replace_attached_file(&table)?;
    /// assert!(editor.attached_file("sales")?.data.ends_with(b"June,140\n"));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// [`AttachError`], and then **nothing was written**: no file is filed under the name,
    /// or more than one is; the MIME type or a date cannot be written; the tree, which is
    /// written anew where its entry had no object for the specification, goes on past what
    /// is read of it; or there is no catalog.
    pub fn replace_attached_file(&mut self, file: &EmbeddedFile) -> Result<ObjRef, AttachError> {
        let _entry = self.enter("replace_attached_file");
        let entries = self.files_to_change()?;
        let (at, value) = filed(&entries, &file.name)?;
        let value = value.clone();
        let (holder, was) = self.dictionary_that_is(&value).unwrap_or_default();
        let before = embedded::embedded_stream(self, &was).and_then(|r| self.file_before(r));
        let stays = before.as_ref().filter(|before| before.is_of(file));
        if let Some(Before { stream, .. }) = stays {
            // Its own stream, whatever of the rest there is to change.
            let stream = *stream;
            let spec = self.file_specification(&was, file, None);
            if spec != was {
                self.transaction(|editor| editor.put_specification(holder, spec, entries, at))?;
            }
            return Ok(stream);
        }
        let stated = self.file_stream(file, before.as_ref())?;
        let mut left = self.referred(&Object::Dict(was.clone()), holder);
        if holder.is_none() {
            left.extend(value.as_objref());
        }
        self.transaction(|editor| {
            let stream = editor.put_file(stated, &file.data);
            let spec = editor.file_specification(&was, file, Some(stream));
            editor.put_specification(holder, spec, entries, at)?;
            editor.let_go(left);
            Ok(stream)
        })
    }

    /// Takes the file that is filed under `name` out of the document's files: every entry
    /// of that name in the `/Names /EmbeddedFiles` tree, and its file specification in the
    /// catalog's `/AF`, by which it is the document's too (14.13). What only the
    /// specification had is deleted with it, its stream above all.
    ///
    /// A place in the document that says to go to the file, by a `/GoToE` action or a
    /// collection's `/D`, is left saying so.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     attachments, CosDocument, Detached, DocumentBuilder, DocumentEditor, EmbeddedFile,
    /// #     WriteOptions,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// let draft = EmbeddedFile {
    ///     name: "draft.txt".to_string(),
    ///     filename: "draft.txt".to_string(),
    ///     data: b"not to be sent".to_vec(),
    ///     ..EmbeddedFile::default()
    /// };
    /// editor.attach_file(&draft)?;
    /// let sent = Arc::new(CosDocument::open(editor.save(&WriteOptions::default()))?);
    ///
    /// let mut editor = DocumentEditor::new(sent);
    /// assert_eq!(editor.detach_file("draft.txt")?, Detached::Deleted);
    /// let saved = editor.save(&WriteOptions::default());
    /// assert!(!saved.windows(8).any(|bytes| bytes == b"not to b"));
    /// assert!(attachments(&CosDocument::open(saved)?).is_empty());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// [`AttachError`], and then **nothing was written**: no file is filed under the name,
    /// the tree goes on past what is read of it, or there is no catalog.
    pub fn detach_file(&mut self, name: &str) -> Result<Detached, AttachError> {
        let _entry = self.enter("detach_file");
        let detached = self.detach_files(&[name])?;
        // One name has one answer.
        Ok(detached.first().copied().unwrap_or(Detached::Deleted))
    }

    /// Takes each of the files that are filed under `names` out of the document's as
    /// [`DocumentEditor::detach_file`] does, the document and its tree being read once
    /// however many they are. Returns what became of each, in the order of the names.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     attachments, CosDocument, DocumentBuilder, DocumentEditor, EmbeddedFile, WriteOptions,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// # for name in ["a.csv", "b.exe", "c.exe"] {
    /// #     let (name, filename) = (name.to_string(), name.to_string());
    /// #     editor.attach_file(&EmbeddedFile { name, filename, ..Default::default() })?;
    /// # }
    /// let programs = ["b.exe", "c.exe"];
    /// let gone = editor.detach_files(&programs)?;
    /// assert_eq!(gone.len(), 2);
    /// let view = editor.view()?;
    /// assert_eq!(attachments(&view).len(), 1);
    ///
    /// // One that is not there, and all of them stay.
    /// assert!(editor.detach_files(&["a.csv", "b.exe"]).is_err());
    /// assert!(editor.attached_file("a.csv").is_ok());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// As [`DocumentEditor::detach_file`], for any of them, and then **nothing was
    /// written**.
    pub fn detach_files(&mut self, names: &[&str]) -> Result<Vec<Detached>, AttachError> {
        let _entry = self.enter("detach_files");
        if names.is_empty() {
            return Ok(Vec::new());
        }
        let asked: HashSet<&str> = names.iter().copied().collect();
        // Which specifications each name has, and the objects that each one's file is: one
        // specification can be filed under many names.
        let mut filed: HashMap<&str, Vec<usize>> = HashMap::new();
        let mut files: Vec<HashSet<u32>> = Vec::new();
        let mut specs: HashMap<u32, usize> = HashMap::new();
        let (mut stay, mut left) = (Vec::new(), Vec::new());
        for (key, value) in self.files_to_change()? {
            let Some(name) = asked.get(decode_text_string(&key).as_str()) else {
                stay.push((key, value));
                continue;
            };
            let file = filed.entry(name).or_default();
            left.extend(value.as_objref());
            let Some((holder, spec)) = self.dictionary_that_is(&value) else {
                continue;
            };
            let known = holder.and_then(|r| specs.get(&r.num).copied());
            file.push(known.unwrap_or(files.len()));
            if known.is_some() {
                continue;
            }
            let ef = Resolve::resolve_key(self, &spec, self.intern(b"EF"));
            let streams = ef.as_dict().into_iter().flat_map(|ef| ef.iter());
            let streams = streams.filter_map(|(_, stream)| self.stream_named(stream));
            files.push(streams.chain(holder).map(|r| r.num).collect());
            specs.extend(holder.map(|r| (r.num, files.len() - 1)));
            left.extend(self.referred(&Object::Dict(spec), holder));
        }
        if let Some(missing) = names.iter().find(|name| !filed.contains_key(*name)) {
            return Err(AttachError::NotAttached((*missing).to_owned()));
        }
        self.transaction(|editor| {
            editor.file_entries(stay)?;
            left.extend(editor.leave_associated(&specs.into_keys().collect()));
            let live = editor.let_go(left);
            let held: Vec<bool> = files.iter().map(|file| !file.is_disjoint(&live)).collect();
            let what = |name: &&str| {
                let mut files = filed.get(name).into_iter().flatten();
                match files.any(|file| held.get(*file) == Some(&true)) {
                    true => Detached::HeldElsewhere,
                    false => Detached::Deleted,
                }
            };
            Ok(names.iter().map(what).collect())
        })
    }

    /// The document's tree of files, as the names dictionary has it.
    fn files_tree(&self) -> Option<Object> {
        let key = self.intern(b"EmbeddedFiles");
        self.names_dictionary().0.get(key).cloned()
    }

    /// Every entry of the tree of files, for one that is to be written anew.
    pub(super) fn files_to_change(&self) -> Result<Vec<(Vec<u8>, Object)>, AttachError> {
        if self.catalog().is_none() {
            return Err(AttachError::NoCatalog);
        }
        self.files_tree()
            .map_or(Some(Vec::new()), |tree| {
                trees::whole_name_tree_of(self, &tree)
            })
            .ok_or(AttachError::Tree(TreeWriteError::ReadShort))
    }

    /// Writes the tree of files anew with `entries`, and with none of them takes it out of
    /// the names dictionary.
    pub(super) fn file_entries(
        &mut self,
        entries: Vec<(Vec<u8>, Object)>,
    ) -> Result<(), AttachError> {
        let old = self.files_tree();
        let root = if entries.is_empty() {
            None
        } else {
            let root = self.rewrite_name_tree(entries);
            Some(Object::Ref(root.map_err(AttachError::Tree)?))
        };
        self.set_names_entry(self.intern(b"EmbeddedFiles"), root);
        if let Some(old) = &old {
            self.retire(old, &[Name::KIDS]);
        }
        Ok(())
    }

    /// Deletes the files that the annotation `r` attached when it was `was`, to a place on
    /// its page by its `/FS` (12.5.6.15) or to itself by its `/AF` (14.13), and that it does
    /// not now, where nothing else in the document has them.
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{CosDocument, DocumentEditor, Object};
    /// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/annotations.pdf");
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(std::fs::read(file)?)?));
    /// # let mut place = None;
    /// # for page in 0..editor.page_count() {
    /// #     for at in 0..20 {
    /// #         let path = format!("/Root/Pages/Kids/{page}/Annots/{at}");
    /// #         if editor.object_at(&format!("{path}/FS")).is_ok() {
    /// #             place = Some((page, at, path));
    /// #         }
    /// #     }
    /// # }
    /// # let (page, at, path) = place.ok_or("no file is attached")?;
    /// // An annotation that attaches a file, `path` the place it is listed at.
    /// let pin = editor.annotation_object(page, at).ok_or("no annotation")?;
    /// let stream = editor.entry_at(&format!("{path}/FS/EF/F"))?.as_objref().ok_or("no file")?;
    /// let Some(Object::Dict(was)) = editor.get(pin) else { return Err("no dictionary".into()) };
    /// editor.remove_entry(&format!("{path}/FS"))?;
    /// assert!(editor.stream_bytes(stream).is_some(), "it is still in the document");
    /// editor.leave_files(pin, &was);
    /// assert!(editor.stream_bytes(stream).is_none());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn leave_files(&mut self, r: ObjRef, was: &Dict) {
        let _entry = self.enter("leave_files");
        let Some((r, now)) = self.dictionary_at(r) else {
            return;
        };
        let is_kept = |key: Name| now.get(key) == was.get(key);
        let left = self.files_of(was, r, is_kept);
        if !left.is_empty() {
            self.let_go(left);
        }
    }

    /// What `annotation`, of the object `holder`, refers to by the entries that say which
    /// files it attaches, but for those of them that are `kept`.
    pub(super) fn files_of(
        &self,
        annotation: &Dict,
        holder: ObjRef,
        kept: impl Fn(Name) -> bool,
    ) -> Vec<ObjRef> {
        let keys = [&b"FS"[..], b"AF"].map(|key| self.intern(key));
        let left = keys.into_iter().filter(|key| !kept(*key));
        left.filter_map(|key| Some(self.referred(annotation.get(key)?, Some(holder))))
            .flatten()
            .collect()
    }

    /// The dictionary that `value` is, with the object that it is where it is one.
    pub(super) fn dictionary_that_is(&self, value: &Object) -> Option<(Option<ObjRef>, Dict)> {
        match value {
            Object::Dict(dict) => Some((None, dict.clone())),
            other => {
                let (r, dict) = self.dictionary_at(other.as_objref()?)?;
                Some((Some(r), dict))
            }
        }
    }

    /// `/Desc` of a file specification.
    fn description(&self, spec: &Dict) -> Option<String> {
        let text = Resolve::resolve_key(self, spec, self.intern(b"Desc"));
        Some(decode_text_string(&text.as_string()?.bytes))
    }

    fn file_before(&self, stream: ObjRef) -> Option<Before> {
        if !self.is_stream(stream) {
            return None;
        }
        let object = Resolve::get(self, stream).ok()?;
        let dict = object.as_dict()?.clone();
        Some(Before {
            stream,
            info: embedded::info_of(self, &dict),
            data: self.stream_bytes(stream),
            dict,
        })
    }

    /// The dictionary of the stream that `file` is written as (Tables 44 and 45), in the
    /// place of the one that `before` is: with whatever else that says of these bytes,
    /// where it has them, and with a type and dates that it states as it states them.
    ///
    /// # Errors
    ///
    /// [`AttachError::MimeType`] and [`AttachError::Date`], for what `before` does not
    /// state.
    fn file_stream(
        &self,
        file: &EmbeddedFile,
        before: Option<&Before>,
    ) -> Result<Dict, AttachError> {
        let [subtype, params_key] = [&b"Subtype"[..], b"Params"].map(|key| self.intern(key));
        let was = before.map(|before| Resolve::resolve_key(self, &before.dict, params_key));
        let was = was.as_deref().and_then(Object::as_dict);
        let same = before.filter(|before| before.has_bytes_of(file));

        let mut dict = same.map_or_else(Dict::new, |before| before.dict.clone());
        for key in HOW_STORED {
            dict = without(&dict, self.intern(key));
        }
        dict.insert(Name::TYPE, self.name_object(b"EmbeddedFile"));
        match &file.mime_type {
            Some(mime) => {
                let kept = before
                    .filter(|before| before.info.mime_type.as_ref() == Some(mime))
                    .and_then(|before| before.dict.get(subtype).cloned());
                let writable = !mime.is_empty() && mime.bytes().all(|b| b.is_ascii_graphic());
                if kept.is_none() && !writable {
                    return Err(AttachError::MimeType(mime.clone()));
                }
                let mime = kept.unwrap_or_else(|| self.name_object(mime.as_bytes()));
                dict.insert(subtype, mime);
            }
            None => dict = without(&dict, subtype),
        }

        let mut params = same.and(was).cloned().unwrap_or_default();
        params.insert(self.intern(b"Size"), Object::Int(file.data.len() as i64));
        let checksum = tinker_pdf_crypto::md5::md5(&file.data).to_vec();
        params.insert(
            self.intern(b"CheckSum"),
            Object::String(PdfString::hex(checksum)),
        );
        let version = self.text_version();
        let info = before.map(|before| &before.info);
        let dates = [
            (
                &b"CreationDate"[..],
                file.created,
                info.and_then(|info| info.created),
            ),
            (
                b"ModDate",
                file.modified,
                info.and_then(|info| info.modified),
            ),
        ];
        for (key, date, stated) in dates {
            let key = self.intern(key);
            let Some(date) = date else {
                params = without(&params, key);
                continue;
            };
            let kept = was.filter(|_| stated == Some(date));
            let date = match kept.and_then(|was| was.get(key)) {
                Some(kept) => kept.clone(),
                None => {
                    let text = pdf_date(&date, version).ok_or(AttachError::Date(date))?;
                    Object::String(PdfString::literal(text.into_bytes()))
                }
            };
            params.insert(key, date);
        }
        dict.insert(params_key, Object::Dict(params));
        Ok(dict)
    }

    fn put_file(&mut self, dict: Dict, data: &[u8]) -> ObjRef {
        let stream = self.allocate();
        self.put_stream(
            stream,
            StreamData {
                dict,
                data: data.to_vec(),
            },
        );
        stream
    }

    /// The file specification (7.11.3) `was`, saying what `file` does, and that `stream` is
    /// its bytes where that is a new one.
    fn file_specification(&self, was: &Dict, file: &EmbeddedFile, stream: Option<ObjRef>) -> Dict {
        let version = self.text_version();
        let mut spec = was.clone();
        spec.insert(Name::TYPE, self.name_object(b"Filespec"));
        if embedded::file_name(self, was).as_ref() != Some(&file.filename) {
            let plain = PdfString::literal(byte_file_name(&file.filename));
            let text = encode_text_string(&file.filename, version);
            spec.insert(self.intern(b"F"), Object::String(plain));
            spec.insert(self.intern(b"UF"), Object::String(text));
        }
        let key = self.intern(b"Desc");
        if self.description(was) != file.description {
            match &file.description {
                Some(text) => {
                    spec.insert(key, Object::String(encode_text_string(text, version)));
                }
                None => spec = without(&spec, key),
            }
        }
        if let Some(stream) = stream {
            let key = self.intern(b"EF");
            let ef = Resolve::resolve_key(self, was, key);
            let mut ef = ef.as_dict().cloned().unwrap_or_default();
            for own in [&b"F"[..], b"UF"] {
                ef.insert(self.intern(own), Object::Ref(stream));
            }
            spec.insert(key, Object::Dict(ef));
        }
        embedded::follow(self, was, &mut spec);
        spec
    }

    /// Writes the specification of the file that is `entries[at]`: at `holder`, the object
    /// it is, or as one of its own that the tree is then written to name.
    fn put_specification(
        &mut self,
        holder: Option<ObjRef>,
        spec: Dict,
        mut entries: Vec<(Vec<u8>, Object)>,
        at: usize,
    ) -> Result<(), AttachError> {
        if let Some(r) = holder {
            self.put(r, Object::Dict(spec));
            return Ok(());
        }
        let r = self.allocate();
        self.put_stated(r, Object::Dict(spec));
        if let Some((_, value)) = entries.get_mut(at) {
            *value = Object::Ref(r);
        }
        self.file_entries(entries)
    }

    /// Takes the file specifications that are the objects `specs` out of the catalog's
    /// `/AF`. Returns the object that its array was, where the catalog has another now.
    fn leave_associated(&mut self, specs: &HashSet<u32>) -> Option<ObjRef> {
        let key = self.intern(b"AF");
        let catalog = self.catalog()?;
        let listed = Resolve::resolve_key(self, &catalog, key);
        let listed = listed.as_array()?;
        let is_gone = |item: &&Object| {
            let number = self.number_of(item);
            number.is_some_and(|number| specs.contains(&number))
        };
        let stay: Vec<Object> = listed
            .iter()
            .filter(|item| !is_gone(item))
            .cloned()
            .collect();
        if stay.len() == listed.len() {
            return None;
        }
        self.update_catalog(|catalog| {
            if stay.is_empty() {
                *catalog = without(catalog, key);
            } else {
                catalog.insert(key, Object::Array(stay));
            }
        });
        catalog.get_ref(key)
    }

    /// What `value`, which is of the object `holder` or of one that is not known, refers to.
    pub(super) fn referred(&self, value: &Object, holder: Option<ObjRef>) -> Vec<ObjRef> {
        let mut out = Vec::new();
        refs_in(value, &mut out, 0);
        // An object of the file that names one the file does not have names nothing, though
        // this editor may have put something under that number since.
        if !holder.is_some_and(|holder| self.overlay.contains_key(&holder.num)) {
            let most = self.doc.max_object_number();
            out.retain(|r| r.num <= most);
        }
        out
    }

    /// Deletes what the document no longer reaches of `left`, which something of it had, and
    /// all that they alone refer to. Returns the numbers of the objects it does reach.
    pub(super) fn let_go(&mut self, mut left: Vec<ObjRef>) -> HashSet<u32> {
        let live = self.reached(&self.merged_trailer(), &BTreeMap::new());
        let mut seen = HashSet::new();
        while let Some(r) = left.pop() {
            if live.contains(&r.num) || !seen.insert(r.num) {
                continue;
            }
            if let Some(object) = self.get(r) {
                left.extend(self.referred(&object, Some(r)));
                self.delete(r);
            }
        }
        live
    }
}

/// Whether the file that a tree has under `key` is the one that is called `name`.
pub(super) fn is_name(key: &[u8], name: &str) -> bool {
    decode_text_string(key) == name
}

/// Which of `entries` is filed under `name`, and what it has there.
pub(super) fn filed<'e>(
    entries: &'e [(Vec<u8>, Object)],
    name: &str,
) -> Result<(usize, &'e Object), AttachError> {
    let mut found = entries
        .iter()
        .enumerate()
        .filter(|(_, (key, _))| is_name(key, name));
    match (found.next(), found.next()) {
        (Some((at, (_, value))), None) => Ok((at, value)),
        (None, _) => Err(AttachError::NotAttached(name.to_owned())),
        (Some(_), Some(_)) => Err(AttachError::NameShared(name.to_owned())),
    }
}
